//! Modeless, Per-Monitor DPI-aware native Win32 Settings window.

use wf_core::{BatteryMode, WeatherPreset};

const BATTERY_MODES: [BatteryMode; 3] = [
    BatteryMode::AutoThrottle,
    BatteryMode::PauseOnBattery,
    BatteryMode::Full,
];

/// Maps a normalized snowfall intensity in `[0.0, 1.0]` to trackbar range `0..=100`.
///
/// Non-finite inputs fall back to `50`.
pub fn intensity_to_slider(val: f32) -> i32 {
    if !val.is_finite() {
        return 50;
    }
    (val.clamp(0.0, 1.0) * 100.0).round().clamp(0.0, 100.0) as i32
}

/// Maps a trackbar position in `0..=100` to normalized intensity in `[0.0, 1.0]`.
pub fn slider_to_intensity(pos: i32) -> f32 {
    pos.clamp(0, 100) as f32 / 100.0
}

/// Maps a normalized wind strength in `[-1.0, 1.0]` to trackbar range `0..=200` (`100` is `0.0`).
///
/// Non-finite inputs fall back to `100`.
pub fn wind_to_slider(val: f32) -> i32 {
    if !val.is_finite() {
        return 100;
    }
    ((val.clamp(-1.0, 1.0) + 1.0) * 100.0)
        .round()
        .clamp(0.0, 200.0) as i32
}

/// Maps a trackbar position in `0..=200` to normalized wind in `[-1.0, 1.0]`.
pub fn slider_to_wind(pos: i32) -> f32 {
    (pos.clamp(0, 200) - 100) as f32 / 100.0
}

/// Scales a 96-DPI pixel coordinate to `dpi` with `MulDiv`-equivalent integer rounding.
///
/// Treats `dpi == 0` as `96`.
pub const fn scale_dpi(px_96: i32, dpi: u32) -> i32 {
    let effective_dpi = if dpi == 0 { 96 } else { dpi as i64 };
    let numerator = px_96 as i64 * effective_dpi;
    let rounded = if numerator >= 0 {
        (numerator + 48) / 96
    } else {
        (numerator - 48) / 96
    };
    if rounded > i32::MAX as i64 {
        i32::MAX
    } else if rounded < i32::MIN as i64 {
        i32::MIN
    } else {
        rounded as i32
    }
}

/// Returns the combo-box index for `preset` within [`WeatherPreset::ALL`].
pub fn combo_index_for_preset(preset: WeatherPreset) -> usize {
    WeatherPreset::ALL
        .iter()
        .position(|&p| p == preset)
        .unwrap_or(1)
}

/// Resolves a [`WeatherPreset`] from a combo-box selection index.
pub fn preset_from_combo_index(idx: usize) -> Option<WeatherPreset> {
    WeatherPreset::ALL.get(idx).copied()
}

/// Returns the combo-box index for `mode`.
pub fn combo_index_for_battery_mode(mode: BatteryMode) -> usize {
    match mode {
        BatteryMode::AutoThrottle => 0,
        BatteryMode::PauseOnBattery => 1,
        BatteryMode::Full => 2,
    }
}

/// Resolves a [`BatteryMode`] from a combo-box selection index.
pub fn battery_mode_from_combo_index(idx: usize) -> Option<BatteryMode> {
    BATTERY_MODES.get(idx).copied()
}

fn format_intensity_percent(slider_pos: i32) -> String {
    let pct = slider_pos.clamp(0, 100);
    format!("{pct}%")
}

fn format_wind_percent(slider_pos: i32) -> String {
    let pct = slider_pos.clamp(0, 200) - 100;
    if pct > 0 {
        format!("+{pct}%")
    } else {
        format!("{pct}%")
    }
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::sync::Once;

    use wf_core::{AppConfig, BatteryMode, Command, WeatherPreset};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_BTNFACE, CreateFontW, DEFAULT_CHARSET,
        DEFAULT_PITCH, DeleteObject, FF_DONTCARE, FW_NORMAL, HBRUSH, HFONT, OUT_DEFAULT_PRECIS,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Controls::{
        ICC_BAR_CLASSES, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
        TBM_SETPOS, TBM_SETRANGE, TBM_SETTICFREQ, TBS_AUTOTICKS, TRACKBAR_CLASSW,
    };
    use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
    use windows::Win32::UI::WindowsAndMessaging::{
        BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX, BS_PUSHBUTTON, CB_ADDSTRING,
        CB_GETCURSEL, CB_SETCURSEL, CBN_SELCHANGE, CBS_DROPDOWNLIST, CREATESTRUCTW, CW_USEDEFAULT,
        CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, HMENU,
        IDC_ARROW, IsIconic, IsWindowVisible, LoadCursorW, RegisterClassExW, SW_HIDE, SW_RESTORE,
        SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendMessageW, SetForegroundWindow,
        SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
        WM_CLOSE, WM_COMMAND, WM_DPICHANGED, WM_HSCROLL, WM_NCCREATE, WM_SETFONT, WM_USER,
        WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP,
        WS_VISIBLE, WS_VSCROLL,
    };
    use windows::core::{PCWSTR, w};

    use super::{
        BATTERY_MODES, battery_mode_from_combo_index, combo_index_for_battery_mode,
        combo_index_for_preset, format_intensity_percent, format_wind_percent, intensity_to_slider,
        preset_from_combo_index, scale_dpi, slider_to_intensity, slider_to_wind, wind_to_slider,
    };
    use crate::error::Win32Error;

    const SETTINGS_CLASS_NAME: PCWSTR = w!("WindowFrostSettingsClass");
    const CLIENT_WIDTH_96: i32 = 420;
    const CLIENT_HEIGHT_96: i32 = 382;

    const ID_PRESET_COMBO: u16 = 101;
    const ID_INTENSITY_SLIDER: u16 = 102;
    const ID_INTENSITY_VALUE: u16 = 103;
    const ID_WIND_SLIDER: u16 = 104;
    const ID_WIND_VALUE: u16 = 105;
    const ID_CHK_ACCUMULATION: u16 = 106;
    const ID_CHK_TASKBAR_SNOW: u16 = 107;
    const ID_CHK_CURSOR_BRUSH: u16 = 108;
    const ID_CHK_ICICLES: u16 = 109;
    const ID_CHK_TOYS: u16 = 110;
    const ID_CHK_STARTUP: u16 = 111;
    const ID_BATTERY_COMBO: u16 = 112;
    const ID_BTN_CLEAR: u16 = 113;
    const ID_BTN_PAUSE: u16 = 114;
    const ID_BTN_CLOSE: u16 = 115;
    /// Dialog cancel command ID (`IDCANCEL`), sent by `IsDialogMessageW` on Escape.
    const ID_DIALOG_CANCEL: u16 = 2;

    const ID_LBL_PRESET: u16 = 201;
    const ID_LBL_INTENSITY: u16 = 202;
    const ID_LBL_WIND: u16 = 203;
    const ID_LBL_BATTERY: u16 = 204;

    const BST_UNCHECKED_VAL: usize = 0;
    const BST_CHECKED_VAL: usize = 1;
    const SS_RIGHT_STYLE: u32 = 0x0000_0002;
    const TBM_GETPOS: u32 = WM_USER;

    static REGISTER_SETTINGS_CLASS: Once = Once::new();
    static INIT_CONTROLS: Once = Once::new();

    #[derive(Clone, Copy, Default)]
    struct ChildControls {
        lbl_preset: HWND,
        preset_combo: HWND,
        lbl_intensity: HWND,
        intensity_slider: HWND,
        intensity_value: HWND,
        lbl_wind: HWND,
        wind_slider: HWND,
        wind_value: HWND,
        chk_accumulation: HWND,
        chk_taskbar_snow: HWND,
        chk_cursor_brush: HWND,
        chk_icicles: HWND,
        chk_toys: HWND,
        chk_startup: HWND,
        lbl_battery: HWND,
        battery_combo: HWND,
        btn_clear: HWND,
        btn_pause: HWND,
        btn_close: HWND,
    }

    impl ChildControls {
        fn all_hwnds(self) -> [HWND; 19] {
            [
                self.lbl_preset,
                self.preset_combo,
                self.lbl_intensity,
                self.intensity_slider,
                self.intensity_value,
                self.lbl_wind,
                self.wind_slider,
                self.wind_value,
                self.chk_accumulation,
                self.chk_taskbar_snow,
                self.chk_cursor_brush,
                self.chk_icicles,
                self.chk_toys,
                self.chk_startup,
                self.lbl_battery,
                self.battery_combo,
                self.btn_clear,
                self.btn_pause,
                self.btn_close,
            ]
        }
    }

    struct SettingsState {
        controls: ChildControls,
        font: HFONT,
        commands: Vec<Command>,
        syncing: bool,
        last_paused: Option<bool>,
    }

    struct SyncGuard<'a>(&'a RefCell<SettingsState>);

    impl Drop for SyncGuard<'_> {
        fn drop(&mut self) {
            self.0.borrow_mut().syncing = false;
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn battery_mode_label(mode: BatteryMode) -> &'static str {
        match mode {
            BatteryMode::AutoThrottle => "Auto Throttle",
            BatteryMode::PauseOnBattery => "Pause on Battery",
            BatteryMode::Full => "Full",
        }
    }

    fn effective_window_dpi(hwnd: HWND) -> u32 {
        // SAFETY: `hwnd` is a valid top-level window owned by this thread.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 { 96 } else { dpi }
    }

    fn create_ui_font(dpi: u32) -> HFONT {
        let height = -scale_dpi(12, dpi);
        // SAFETY: `CreateFontW` receives valid scalar parameters and a static UTF-16 face name.
        unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                DEFAULT_PITCH.0 as u32 | FF_DONTCARE.0 as u32,
                w!("Segoe UI"),
            )
        }
    }

    fn apply_font_to_children(controls: &ChildControls, font: HFONT) {
        if font.0.is_null() {
            return;
        }
        for child in controls.all_hwnds() {
            if !child.0.is_null() {
                // SAFETY: `child` is a valid child HWND and `font` is an active owned HFONT.
                unsafe {
                    let _ = SendMessageW(
                        child,
                        WM_SETFONT,
                        Some(WPARAM(font.0 as usize)),
                        Some(LPARAM(1)),
                    );
                }
            }
        }
    }

    fn set_control_rect(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, dpi: u32) {
        if hwnd.0.is_null() {
            return;
        }
        // SAFETY: `hwnd` is a valid child HWND whose size/position is updated within the parent.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                scale_dpi(x, dpi),
                scale_dpi(y, dpi),
                scale_dpi(w, dpi),
                scale_dpi(h, dpi),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    fn layout_children(controls: &ChildControls, dpi: u32) {
        set_control_rect(controls.lbl_preset, 16, 19, 120, 20, dpi);
        set_control_rect(controls.preset_combo, 144, 16, 260, 140, dpi);

        set_control_rect(controls.lbl_intensity, 16, 56, 120, 20, dpi);
        set_control_rect(controls.intensity_slider, 144, 52, 204, 28, dpi);
        set_control_rect(controls.intensity_value, 356, 56, 48, 20, dpi);

        set_control_rect(controls.lbl_wind, 16, 94, 120, 20, dpi);
        set_control_rect(controls.wind_slider, 144, 90, 204, 28, dpi);
        set_control_rect(controls.wind_value, 356, 94, 48, 20, dpi);

        set_control_rect(controls.chk_accumulation, 16, 130, 388, 22, dpi);
        set_control_rect(controls.chk_taskbar_snow, 16, 156, 388, 22, dpi);
        set_control_rect(controls.chk_cursor_brush, 16, 182, 388, 22, dpi);
        set_control_rect(controls.chk_icicles, 16, 208, 388, 22, dpi);
        set_control_rect(controls.chk_toys, 16, 234, 388, 22, dpi);
        set_control_rect(controls.chk_startup, 16, 260, 388, 22, dpi);

        set_control_rect(controls.lbl_battery, 16, 299, 120, 20, dpi);
        set_control_rect(controls.battery_combo, 144, 296, 260, 120, dpi);

        set_control_rect(controls.btn_clear, 16, 338, 104, 28, dpi);
        set_control_rect(controls.btn_pause, 128, 338, 140, 28, dpi);
        set_control_rect(controls.btn_close, 316, 338, 88, 28, dpi);
    }

    fn set_window_text_str(hwnd: HWND, text: &str) {
        let wide = to_wide_null(text);
        // SAFETY: `hwnd` is valid and `wide` is null-terminated UTF-16 for the call duration.
        unsafe {
            let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
        }
    }

    fn add_combo_item(combo: HWND, label: &str) {
        let wide = to_wide_null(label);
        // SAFETY: `combo` is a valid COMBOBOX HWND and `wide` is a null-terminated UTF-16 string.
        unsafe {
            let _ = SendMessageW(
                combo,
                CB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(wide.as_ptr() as isize)),
            );
        }
    }

    fn set_combo_selection(combo: HWND, index: usize) {
        // SAFETY: `combo` is a valid COMBOBOX HWND.
        let current =
            unsafe { SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))) };
        if current.0 != index as isize {
            // SAFETY: `combo` is a valid COMBOBOX HWND.
            unsafe {
                let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0)));
            }
        }
    }

    fn set_trackbar_pos(slider: HWND, pos: i32) {
        // SAFETY: `slider` is a valid trackbar HWND.
        let current = unsafe { SendMessageW(slider, TBM_GETPOS, Some(WPARAM(0)), Some(LPARAM(0))) };
        if current.0 as i32 != pos {
            // SAFETY: `slider` is a valid trackbar HWND.
            unsafe {
                let _ = SendMessageW(
                    slider,
                    TBM_SETPOS,
                    Some(WPARAM(1)),
                    Some(LPARAM(pos as isize)),
                );
            }
        }
    }

    fn set_checkbox(chk: HWND, checked: bool) {
        let target = if checked {
            BST_CHECKED_VAL
        } else {
            BST_UNCHECKED_VAL
        };
        // SAFETY: `chk` is a valid checkbox button HWND.
        let current = unsafe { SendMessageW(chk, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))) };
        if current.0 as usize != target {
            // SAFETY: `chk` is a valid checkbox button HWND.
            unsafe {
                let _ = SendMessageW(chk, BM_SETCHECK, Some(WPARAM(target)), Some(LPARAM(0)));
            }
        }
    }

    fn read_checkbox(chk: HWND) -> bool {
        // SAFETY: `chk` is a valid checkbox button HWND.
        let state = unsafe { SendMessageW(chk, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))) };
        state.0 as usize == BST_CHECKED_VAL
    }

    fn create_child(
        parent: HWND,
        hinstance: HINSTANCE,
        class_name: PCWSTR,
        text: PCWSTR,
        style: u32,
        control_id: u16,
    ) -> Result<HWND, Win32Error> {
        // SAFETY: `parent` and `hinstance` are valid and `class_name`/`text` are static null-terminated UTF-16 literals.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                text,
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | style),
                0,
                0,
                0,
                0,
                Some(parent),
                Some(HMENU(control_id as usize as *mut c_void)),
                Some(hinstance),
                None,
            )
        }
        .map_err(|e| Win32Error::from_windows("CreateWindowExW(settings child) failed", e))
    }

    fn create_children(parent: HWND, hinstance: HINSTANCE) -> Result<ChildControls, Win32Error> {
        let lbl_preset = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!("Weather Preset:"),
            0,
            ID_LBL_PRESET,
        )?;
        let preset_combo = create_child(
            parent,
            hinstance,
            w!("COMBOBOX"),
            w!(""),
            CBS_DROPDOWNLIST as u32 | WS_TABSTOP.0 | WS_VSCROLL.0,
            ID_PRESET_COMBO,
        )?;
        for preset in WeatherPreset::ALL {
            add_combo_item(preset_combo, preset.label());
        }

        let lbl_intensity = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!("Intensity:"),
            0,
            ID_LBL_INTENSITY,
        )?;
        let intensity_slider = create_child(
            parent,
            hinstance,
            TRACKBAR_CLASSW,
            w!(""),
            WS_TABSTOP.0 | TBS_AUTOTICKS,
            ID_INTENSITY_SLIDER,
        )?;
        // SAFETY: `intensity_slider` is a valid trackbar HWND just created above.
        unsafe {
            let _ = SendMessageW(
                intensity_slider,
                TBM_SETRANGE,
                Some(WPARAM(1)),
                Some(LPARAM((100isize) << 16)),
            );
            let _ = SendMessageW(
                intensity_slider,
                TBM_SETTICFREQ,
                Some(WPARAM(25)),
                Some(LPARAM(0)),
            );
        }
        let intensity_value = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!("50%"),
            SS_RIGHT_STYLE,
            ID_INTENSITY_VALUE,
        )?;

        let lbl_wind = create_child(parent, hinstance, w!("STATIC"), w!("Wind:"), 0, ID_LBL_WIND)?;
        let wind_slider = create_child(
            parent,
            hinstance,
            TRACKBAR_CLASSW,
            w!(""),
            WS_TABSTOP.0 | TBS_AUTOTICKS,
            ID_WIND_SLIDER,
        )?;
        // SAFETY: `wind_slider` is a valid trackbar HWND just created above.
        unsafe {
            let _ = SendMessageW(
                wind_slider,
                TBM_SETRANGE,
                Some(WPARAM(1)),
                Some(LPARAM((200isize) << 16)),
            );
            let _ = SendMessageW(
                wind_slider,
                TBM_SETTICFREQ,
                Some(WPARAM(50)),
                Some(LPARAM(0)),
            );
        }
        let wind_value = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!("0%"),
            SS_RIGHT_STYLE,
            ID_WIND_VALUE,
        )?;

        let chk_style = BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0;
        let chk_accumulation = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Accumulate snow on windows"),
            chk_style,
            ID_CHK_ACCUMULATION,
        )?;
        let chk_taskbar_snow = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Accumulate snow on taskbar"),
            chk_style,
            ID_CHK_TASKBAR_SNOW,
        )?;
        let chk_cursor_brush = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Cursor snow brush"),
            chk_style,
            ID_CHK_CURSOR_BRUSH,
        )?;
        let chk_icicles = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Under-window icicles"),
            chk_style,
            ID_CHK_ICICLES,
        )?;
        let chk_toys = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Taskbar winter toys"),
            chk_style,
            ID_CHK_TOYS,
        )?;
        let chk_startup = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Launch at Windows startup"),
            chk_style,
            ID_CHK_STARTUP,
        )?;

        let lbl_battery = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!("Battery Mode:"),
            0,
            ID_LBL_BATTERY,
        )?;
        let battery_combo = create_child(
            parent,
            hinstance,
            w!("COMBOBOX"),
            w!(""),
            CBS_DROPDOWNLIST as u32 | WS_TABSTOP.0 | WS_VSCROLL.0,
            ID_BATTERY_COMBO,
        )?;
        for mode in BATTERY_MODES {
            add_combo_item(battery_combo, battery_mode_label(mode));
        }

        let btn_style = BS_PUSHBUTTON as u32 | WS_TABSTOP.0;
        let btn_clear = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Clear Snow"),
            btn_style,
            ID_BTN_CLEAR,
        )?;
        let btn_pause = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Pause Snowfall"),
            btn_style,
            ID_BTN_PAUSE,
        )?;
        let btn_close = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Close"),
            btn_style,
            ID_BTN_CLOSE,
        )?;

        Ok(ChildControls {
            lbl_preset,
            preset_combo,
            lbl_intensity,
            intensity_slider,
            intensity_value,
            lbl_wind,
            wind_slider,
            wind_value,
            chk_accumulation,
            chk_taskbar_snow,
            chk_cursor_brush,
            chk_icicles,
            chk_toys,
            chk_startup,
            lbl_battery,
            battery_combo,
            btn_clear,
            btn_pause,
            btn_close,
        })
    }

    fn apply_state_to_controls(cell: &RefCell<SettingsState>, cfg: AppConfig, paused: bool) {
        let cfg = cfg.sanitized();
        let (controls, prev_paused) = {
            let mut st = cell.borrow_mut();
            st.syncing = true;
            (st.controls, st.last_paused)
        };
        let _guard = SyncGuard(cell);

        set_combo_selection(controls.preset_combo, combo_index_for_preset(cfg.preset));

        let intensity_pos = intensity_to_slider(cfg.intensity);
        set_trackbar_pos(controls.intensity_slider, intensity_pos);
        set_window_text_str(
            controls.intensity_value,
            &format_intensity_percent(intensity_pos),
        );

        let wind_pos = wind_to_slider(cfg.wind);
        set_trackbar_pos(controls.wind_slider, wind_pos);
        set_window_text_str(controls.wind_value, &format_wind_percent(wind_pos));

        set_checkbox(controls.chk_accumulation, cfg.accumulation_enabled);
        set_checkbox(controls.chk_taskbar_snow, cfg.taskbar_snow_enabled);
        set_checkbox(controls.chk_cursor_brush, cfg.cursor_brush_enabled);
        set_checkbox(controls.chk_icicles, cfg.icicles_enabled);
        set_checkbox(controls.chk_toys, cfg.toys_enabled);
        set_checkbox(controls.chk_startup, cfg.startup_enabled);

        set_combo_selection(
            controls.battery_combo,
            combo_index_for_battery_mode(cfg.battery_mode),
        );

        if prev_paused != Some(paused) {
            let pause_label = if paused {
                "Resume Snowfall"
            } else {
                "Pause Snowfall"
            };
            set_window_text_str(controls.btn_pause, pause_label);
            cell.borrow_mut().last_paused = Some(paused);
        }
    }

    fn handle_command(hwnd: HWND, cell: &RefCell<SettingsState>, wparam: WPARAM) {
        let ctrl_id = (wparam.0 & 0xFFFF) as u16;
        let notif = ((wparam.0 >> 16) & 0xFFFF) as u16;

        let (syncing, controls) = {
            let st = cell.borrow();
            (st.syncing, st.controls)
        };
        if syncing {
            return;
        }

        let cmd = match ctrl_id {
            ID_PRESET_COMBO if notif == CBN_SELCHANGE as u16 => {
                // SAFETY: `controls.preset_combo` is a valid COMBOBOX child HWND.
                let idx = unsafe {
                    SendMessageW(
                        controls.preset_combo,
                        CB_GETCURSEL,
                        Some(WPARAM(0)),
                        Some(LPARAM(0)),
                    )
                };
                if idx.0 >= 0 {
                    preset_from_combo_index(idx.0 as usize).map(Command::SetPreset)
                } else {
                    None
                }
            }
            ID_BATTERY_COMBO if notif == CBN_SELCHANGE as u16 => {
                // SAFETY: `controls.battery_combo` is a valid COMBOBOX child HWND.
                let idx = unsafe {
                    SendMessageW(
                        controls.battery_combo,
                        CB_GETCURSEL,
                        Some(WPARAM(0)),
                        Some(LPARAM(0)),
                    )
                };
                if idx.0 >= 0 {
                    battery_mode_from_combo_index(idx.0 as usize).map(Command::SetBatteryMode)
                } else {
                    None
                }
            }
            ID_CHK_ACCUMULATION if notif == BN_CLICKED as u16 => Some(
                Command::SetAccumulationEnabled(read_checkbox(controls.chk_accumulation)),
            ),
            ID_CHK_TASKBAR_SNOW if notif == BN_CLICKED as u16 => Some(
                Command::SetTaskbarSnowEnabled(read_checkbox(controls.chk_taskbar_snow)),
            ),
            ID_CHK_CURSOR_BRUSH if notif == BN_CLICKED as u16 => Some(
                Command::SetCursorBrushEnabled(read_checkbox(controls.chk_cursor_brush)),
            ),
            ID_CHK_ICICLES if notif == BN_CLICKED as u16 => Some(Command::SetIciclesEnabled(
                read_checkbox(controls.chk_icicles),
            )),
            ID_CHK_TOYS if notif == BN_CLICKED as u16 => {
                Some(Command::SetToysEnabled(read_checkbox(controls.chk_toys)))
            }
            ID_CHK_STARTUP if notif == BN_CLICKED as u16 => Some(Command::SetStartupEnabled(
                read_checkbox(controls.chk_startup),
            )),
            ID_BTN_CLEAR if notif == BN_CLICKED as u16 => Some(Command::ClearSnow),
            ID_BTN_PAUSE if notif == BN_CLICKED as u16 => Some(Command::TogglePause),
            id if id == ID_DIALOG_CANCEL || (id == ID_BTN_CLOSE && notif == BN_CLICKED as u16) => {
                // SAFETY: `hwnd` is the settings window; hiding avoids destroying or quitting.
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                None
            }
            _ => None,
        };

        if let Some(command) = cmd {
            cell.borrow_mut().commands.push(command);
        }
    }

    fn handle_hscroll(cell: &RefCell<SettingsState>, lparam: LPARAM) {
        if lparam.0 == 0 {
            return;
        }
        let (syncing, controls) = {
            let st = cell.borrow();
            (st.syncing, st.controls)
        };
        if syncing {
            return;
        }

        if lparam.0 == controls.intensity_slider.0 as isize {
            // SAFETY: `controls.intensity_slider` is a valid trackbar HWND.
            let pos = unsafe {
                SendMessageW(
                    controls.intensity_slider,
                    TBM_GETPOS,
                    Some(WPARAM(0)),
                    Some(LPARAM(0)),
                )
            }
            .0 as i32;
            set_window_text_str(controls.intensity_value, &format_intensity_percent(pos));
            cell.borrow_mut()
                .commands
                .push(Command::SetIntensity(slider_to_intensity(pos)));
        } else if lparam.0 == controls.wind_slider.0 as isize {
            // SAFETY: `controls.wind_slider` is a valid trackbar HWND.
            let pos = unsafe {
                SendMessageW(
                    controls.wind_slider,
                    TBM_GETPOS,
                    Some(WPARAM(0)),
                    Some(LPARAM(0)),
                )
            }
            .0 as i32;
            set_window_text_str(controls.wind_value, &format_wind_percent(pos));
            cell.borrow_mut()
                .commands
                .push(Command::SetWind(slider_to_wind(pos)));
        }
    }

    fn handle_dpi_changed(
        hwnd: HWND,
        cell: &RefCell<SettingsState>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) {
        let raw_dpi = (wparam.0 & 0xFFFF) as u32;
        let dpi = if raw_dpi == 0 {
            effective_window_dpi(hwnd)
        } else {
            raw_dpi
        };

        if lparam.0 != 0 {
            // SAFETY: For `WM_DPICHANGED`, Windows passes a valid `*const RECT` in `lparam`.
            let suggested = unsafe { &*(lparam.0 as *const RECT) };
            // SAFETY: `hwnd` is valid and `suggested` specifies the DPI-suggested window bounds.
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }

        let controls = cell.borrow().controls;
        let new_font = create_ui_font(dpi);
        if !new_font.0.is_null() {
            apply_font_to_children(&controls, new_font);
            let old_font = {
                let mut st = cell.borrow_mut();
                let prev = st.font;
                st.font = new_font;
                prev
            };
            if !old_font.0.is_null() {
                // SAFETY: `old_font` is no longer assigned to any child control and is owned by `SettingsState`.
                unsafe {
                    let _ = DeleteObject(old_font.into());
                }
            }
        }
        layout_children(&controls, dpi);
    }

    unsafe extern "system" fn settings_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_NCCREATE {
            // SAFETY: On `WM_NCCREATE`, `lparam` points to a valid `CREATESTRUCTW` supplied by Windows.
            let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
            // SAFETY: `lpCreateParams` is the `Box::into_raw` pointer passed to `CreateWindowExW`.
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize) };
            // SAFETY: Forwarding `WM_NCCREATE` to `DefWindowProcW` with unchanged arguments.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }

        // SAFETY: Reading `GWLP_USERDATA` installed in `WM_NCCREATE` and cleared before `SettingsState` drops.
        let cell_ptr =
            unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<SettingsState>;
        if cell_ptr.is_null() {
            // SAFETY: No state attached yet or already detached during teardown.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        // SAFETY: `cell_ptr` stays valid and thread-affine until `SettingsWindow::drop` clears `GWLP_USERDATA`.
        let cell = unsafe { &*cell_ptr };

        match msg {
            WM_COMMAND => {
                handle_command(hwnd, cell, wparam);
                LRESULT(0)
            }
            WM_HSCROLL => {
                handle_hscroll(cell, lparam);
                LRESULT(0)
            }
            WM_DPICHANGED => {
                handle_dpi_changed(hwnd, cell, wparam, lparam);
                LRESULT(0)
            }
            WM_CLOSE => {
                // SAFETY: Hide the modeless settings window instead of destroying it or quitting the app.
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                LRESULT(0)
            }
            // SAFETY: Unhandled messages delegate to `DefWindowProcW`.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn ensure_settings_environment() -> Result<HINSTANCE, Win32Error> {
        let mut icc_ok = true;
        INIT_CONTROLS.call_once(|| {
            let icc_full = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_BAR_CLASSES | ICC_STANDARD_CLASSES,
            };
            let icc_bar = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_BAR_CLASSES,
            };
            // SAFETY: Both `INITCOMMONCONTROLSEX` structs are properly sized; if ComCtl32 v6 is not
            // manifested in the host binary, `ICC_STANDARD_CLASSES` returns FALSE, so fall back to
            // `ICC_BAR_CLASSES` for trackbar registration while user32 provides standard controls.
            unsafe {
                if !InitCommonControlsEx(&icc_full).as_bool()
                    && !InitCommonControlsEx(&icc_bar).as_bool()
                {
                    icc_ok = false;
                }
            }
        });
        if !icc_ok {
            return Err(Win32Error::new(
                "InitCommonControlsEx",
                "failed to initialize common controls",
            ));
        }

        // SAFETY: `GetModuleHandleW(None)` retrieves the current executable module handle.
        let hmodule = unsafe { GetModuleHandleW(None) }
            .map_err(|e| Win32Error::from_windows("GetModuleHandleW(settings) failed", e))?;
        let hinstance = HINSTANCE(hmodule.0);

        let mut reg_ok = true;
        REGISTER_SETTINGS_CLASS.call_once(|| {
            // SAFETY: `IDC_ARROW` is a standard system cursor resource.
            let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(settings_wndproc),
                hInstance: hinstance,
                hCursor: cursor,
                hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as usize as *mut c_void),
                lpszClassName: SETTINGS_CLASS_NAME,
                ..Default::default()
            };
            // SAFETY: `wc` is fully initialized with a static class name and valid `hInstance`.
            if unsafe { RegisterClassExW(&wc) } == 0 {
                reg_ok = false;
            }
        });

        if !reg_ok {
            return Err(Win32Error::last_error("RegisterClassExW(settings) failed"));
        }
        Ok(hinstance)
    }

    fn size_window_for_client_dpi(
        hwnd: HWND,
        style: WINDOW_STYLE,
        ex_style: WINDOW_EX_STYLE,
        dpi: u32,
    ) {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: scale_dpi(CLIENT_WIDTH_96, dpi),
            bottom: scale_dpi(CLIENT_HEIGHT_96, dpi),
        };
        // SAFETY: `rect` is a valid mutable `RECT` passed to `AdjustWindowRectExForDpi`.
        let adjusted = unsafe { AdjustWindowRectExForDpi(&mut rect, style, false, ex_style, dpi) };
        let (outer_w, outer_h) = if adjusted.is_ok() {
            (rect.right - rect.left, rect.bottom - rect.top)
        } else {
            (
                scale_dpi(CLIENT_WIDTH_96 + 16, dpi),
                scale_dpi(CLIENT_HEIGHT_96 + 40, dpi),
            )
        };
        // SAFETY: `hwnd` is a valid top-level window whose size is updated while preserving position.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                outer_w,
                outer_h,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    /// Modeless, Per-Monitor DPI-aware native Win32 Settings window.
    pub struct SettingsWindow {
        hwnd: HWND,
        state: *mut RefCell<SettingsState>,
    }

    impl SettingsWindow {
        /// Creates a hidden modeless settings window initialized with `initial`.
        pub fn new(initial: AppConfig) -> Result<Self, Win32Error> {
            let hinstance = ensure_settings_environment()?;
            let state_ptr: *mut RefCell<SettingsState> =
                Box::into_raw(Box::new(RefCell::new(SettingsState {
                    controls: ChildControls::default(),
                    font: HFONT::default(),
                    commands: Vec::new(),
                    syncing: false,
                    last_paused: None,
                })));

            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
            let ex_style = WINDOW_EX_STYLE(0);

            // SAFETY: Class is registered and `state_ptr` lives until cleanup on error or `Drop`.
            let hwnd = unsafe {
                CreateWindowExW(
                    ex_style,
                    SETTINGS_CLASS_NAME,
                    w!("Window Frost Settings"),
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    scale_dpi(CLIENT_WIDTH_96, 96),
                    scale_dpi(CLIENT_HEIGHT_96, 96),
                    None,
                    None,
                    Some(hinstance),
                    Some(state_ptr.cast::<c_void>()),
                )
            }
            .map_err(|e| {
                // SAFETY: Window creation failed; `state_ptr` was not retained by any live HWND.
                unsafe {
                    drop(Box::from_raw(state_ptr));
                }
                Win32Error::from_windows("CreateWindowExW(settings) failed", e)
            })?;

            let dpi = effective_window_dpi(hwnd);
            size_window_for_client_dpi(hwnd, style, ex_style, dpi);

            let controls = match create_children(hwnd, hinstance) {
                Ok(c) => c,
                Err(err) => {
                    // SAFETY: Clear `GWLP_USERDATA` before destroying `hwnd` and freeing `state_ptr`.
                    unsafe {
                        let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        let _ = DestroyWindow(hwnd);
                        drop(Box::from_raw(state_ptr));
                    }
                    return Err(err);
                }
            };

            let font = create_ui_font(dpi);
            {
                // SAFETY: `state_ptr` is uniquely owned on this thread during construction.
                let cell = unsafe { &*state_ptr };
                let mut st = cell.borrow_mut();
                st.controls = controls;
                st.font = font;
            }

            apply_font_to_children(&controls, font);
            layout_children(&controls, dpi);

            let mut window = Self {
                hwnd,
                state: state_ptr,
            };
            window.sync_config(initial, false);
            Ok(window)
        }

        /// Shows and focuses the settings window.
        pub fn show(&mut self) {
            if self.hwnd.0.is_null() {
                return;
            }
            // SAFETY: `self.hwnd` is a valid top-level window owned by this `SettingsWindow`.
            unsafe {
                let cmd = if IsIconic(self.hwnd).as_bool() {
                    SW_RESTORE
                } else {
                    SW_SHOW
                };
                let _ = ShowWindow(self.hwnd, cmd);
                let _ = SetForegroundWindow(self.hwnd);
            }
        }

        /// Hides the settings window without destroying it.
        pub fn hide(&mut self) {
            if self.hwnd.0.is_null() {
                return;
            }
            // SAFETY: `self.hwnd` is a valid top-level window owned by this `SettingsWindow`.
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }

        /// Returns `true` when the settings window is currently visible.
        pub fn is_visible(&self) -> bool {
            if self.hwnd.0.is_null() {
                return false;
            }
            // SAFETY: `self.hwnd` is a valid window handle owned by this `SettingsWindow`.
            unsafe { IsWindowVisible(self.hwnd).as_bool() }
        }

        /// Returns the raw `HWND` value for `IsDialogMessageW` when visible, or `None`.
        pub fn dialog_hwnd_raw(&self) -> Option<isize> {
            if self.is_visible() {
                Some(self.hwnd.0 as isize)
            } else {
                None
            }
        }

        /// Synchronizes all controls with `cfg` and `paused` without emitting spurious commands.
        pub fn sync_config(&mut self, cfg: AppConfig, paused: bool) {
            if self.state.is_null() {
                return;
            }
            // SAFETY: `self.state` remains valid until `Drop` on the owning thread.
            let cell = unsafe { &*self.state };
            apply_state_to_controls(cell, cfg, paused);
        }

        /// Drains pending user commands generated by settings controls.
        pub fn take_commands(&mut self) -> Vec<Command> {
            if self.state.is_null() {
                return Vec::new();
            }
            // SAFETY: `self.state` remains valid until `Drop` on the owning thread.
            let cell = unsafe { &*self.state };
            std::mem::take(&mut cell.borrow_mut().commands)
        }
    }

    impl Drop for SettingsWindow {
        fn drop(&mut self) {
            if !self.hwnd.0.is_null() {
                // SAFETY: Detach `GWLP_USERDATA` before destroying the window so teardown messages cannot read freed state.
                unsafe {
                    let _ = SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                    let _ = DestroyWindow(self.hwnd);
                }
                self.hwnd = HWND::default();
            }
            if !self.state.is_null() {
                let font = {
                    // SAFETY: Window is destroyed and `GWLP_USERDATA` cleared; `self.state` has exclusive access here.
                    let cell = unsafe { &*self.state };
                    let mut st = cell.borrow_mut();
                    let f = st.font;
                    st.font = HFONT::default();
                    f
                };
                if !font.0.is_null() {
                    // SAFETY: `font` is owned by `SettingsState` and no live controls reference it after `DestroyWindow`.
                    unsafe {
                        let _ = DeleteObject(font.into());
                    }
                }
                // SAFETY: `self.state` was allocated via `Box::into_raw` and is freed exactly once here.
                unsafe {
                    drop(Box::from_raw(self.state));
                }
                self.state = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(windows)]
pub use imp::SettingsWindow;

/// Stub settings window for non-Windows targets.
#[cfg(not(windows))]
pub struct SettingsWindow;

#[cfg(not(windows))]
impl SettingsWindow {
    /// Returns an unsupported error on non-Windows hosts.
    pub fn new(_initial: wf_core::AppConfig) -> Result<Self, crate::error::Win32Error> {
        Err(crate::error::Win32Error::new(
            "SettingsWindow::new",
            "unsupported on non-Windows hosts",
        ))
    }

    /// No-op on non-Windows hosts.
    pub fn show(&mut self) {}

    /// No-op on non-Windows hosts.
    pub fn hide(&mut self) {}

    /// Always returns `false` on non-Windows hosts.
    pub fn is_visible(&self) -> bool {
        false
    }

    /// Always returns `None` on non-Windows hosts.
    pub fn dialog_hwnd_raw(&self) -> Option<isize> {
        None
    }

    /// No-op on non-Windows hosts.
    pub fn sync_config(&mut self, _cfg: wf_core::AppConfig, _paused: bool) {}

    /// Always returns an empty list on non-Windows hosts.
    pub fn take_commands(&mut self) -> Vec<wf_core::Command> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use wf_core::{BatteryMode, WeatherPreset};

    use super::{
        SettingsWindow, battery_mode_from_combo_index, combo_index_for_battery_mode,
        combo_index_for_preset, format_intensity_percent, format_wind_percent, intensity_to_slider,
        preset_from_combo_index, scale_dpi, slider_to_intensity, slider_to_wind, wind_to_slider,
    };

    #[test]
    fn intensity_slider_round_trip_clamps_and_handles_non_finite() {
        assert_eq!(intensity_to_slider(0.0), 0);
        assert_eq!(intensity_to_slider(0.5), 50);
        assert_eq!(intensity_to_slider(1.0), 100);
        assert_eq!(intensity_to_slider(-0.5), 0);
        assert_eq!(intensity_to_slider(2.5), 100);
        assert_eq!(intensity_to_slider(f32::NAN), 50);
        assert_eq!(intensity_to_slider(f32::INFINITY), 50);
        assert_eq!(intensity_to_slider(f32::NEG_INFINITY), 50);

        assert!((slider_to_intensity(-10) - 0.0).abs() < f32::EPSILON);
        assert!((slider_to_intensity(0) - 0.0).abs() < f32::EPSILON);
        assert!((slider_to_intensity(50) - 0.5).abs() < f32::EPSILON);
        assert!((slider_to_intensity(100) - 1.0).abs() < f32::EPSILON);
        assert!((slider_to_intensity(250) - 1.0).abs() < f32::EPSILON);

        for pos in 0..=100 {
            let val = slider_to_intensity(pos);
            assert!((0.0..=1.0).contains(&val));
            assert_eq!(intensity_to_slider(val), pos);
        }
    }

    #[test]
    fn wind_slider_round_trip_centers_at_hundred_and_handles_non_finite() {
        assert_eq!(wind_to_slider(-1.0), 0);
        assert_eq!(wind_to_slider(0.0), 100);
        assert_eq!(wind_to_slider(0.12), 112);
        assert_eq!(wind_to_slider(1.0), 200);
        assert_eq!(wind_to_slider(-3.0), 0);
        assert_eq!(wind_to_slider(3.0), 200);
        assert_eq!(wind_to_slider(f32::NAN), 100);
        assert_eq!(wind_to_slider(f32::INFINITY), 100);
        assert_eq!(wind_to_slider(f32::NEG_INFINITY), 100);

        assert!((slider_to_wind(-25) - (-1.0)).abs() < f32::EPSILON);
        assert!((slider_to_wind(0) - (-1.0)).abs() < f32::EPSILON);
        assert!((slider_to_wind(100) - 0.0).abs() < f32::EPSILON);
        assert!((slider_to_wind(200) - 1.0).abs() < f32::EPSILON);
        assert!((slider_to_wind(500) - 1.0).abs() < f32::EPSILON);

        for pos in 0..=200 {
            let val = slider_to_wind(pos);
            assert!((-1.0..=1.0).contains(&val));
            assert_eq!(wind_to_slider(val), pos);
        }
    }

    #[test]
    fn scale_dpi_rounds_correctly_and_defaults_zero_to_96() {
        assert_eq!(scale_dpi(100, 96), 100);
        assert_eq!(scale_dpi(100, 0), 100);
        assert_eq!(scale_dpi(100, 144), 150);
        assert_eq!(scale_dpi(100, 192), 200);
        assert_eq!(scale_dpi(12, 120), 15);
        // 1 * 144 = 144; (144 + 48) / 96 = 2 (rounds 1.5 up)
        assert_eq!(scale_dpi(1, 144), 2);
        // Negative values round symmetrically
        assert_eq!(scale_dpi(-12, 144), -18);
    }

    #[test]
    fn preset_combo_mapping_round_trips_all_presets() {
        for (expected_idx, &preset) in WeatherPreset::ALL.iter().enumerate() {
            let idx = combo_index_for_preset(preset);
            assert_eq!(idx, expected_idx);
            assert_eq!(preset_from_combo_index(idx), Some(preset));
        }
        assert_eq!(preset_from_combo_index(WeatherPreset::ALL.len()), None);
        assert_eq!(preset_from_combo_index(usize::MAX), None);
    }

    #[test]
    fn battery_mode_combo_mapping_round_trips_all_modes() {
        let all = [
            BatteryMode::AutoThrottle,
            BatteryMode::PauseOnBattery,
            BatteryMode::Full,
        ];
        for (expected_idx, &mode) in all.iter().enumerate() {
            let idx = combo_index_for_battery_mode(mode);
            assert_eq!(idx, expected_idx);
            assert_eq!(battery_mode_from_combo_index(idx), Some(mode));
        }
        assert_eq!(battery_mode_from_combo_index(all.len()), None);
        assert_eq!(battery_mode_from_combo_index(99), None);
    }

    #[test]
    fn percent_label_formatting_matches_expected_signs() {
        assert_eq!(format_intensity_percent(50), "50%");
        assert_eq!(format_intensity_percent(150), "100%");
        assert_eq!(format_wind_percent(100), "0%");
        assert_eq!(format_wind_percent(112), "+12%");
        assert_eq!(format_wind_percent(65), "-35%");
    }

    #[cfg(windows)]
    #[test]
    fn settings_window_lifecycle_sync_and_visibility_work() {
        use std::ffi::c_void;
        use std::time::Instant;

        use wf_core::AppConfig;
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_CLOSE};

        let _ = crate::init_dpi_awareness();
        let mut win = SettingsWindow::new(AppConfig::default())
            .expect("SettingsWindow::new should succeed on Windows");
        assert!(!win.is_visible());
        assert_eq!(win.dialog_hwnd_raw(), None);
        assert!(win.take_commands().is_empty());

        // Programmatic sync must not emit user commands.
        let updated = AppConfig {
            preset: WeatherPreset::WinterStorm,
            intensity: 0.78,
            wind: -0.25,
            startup_enabled: true,
            battery_mode: BatteryMode::PauseOnBattery,
            ..AppConfig::default()
        };
        win.sync_config(updated, true);
        assert!(win.take_commands().is_empty());

        win.show();
        assert!(win.is_visible());
        let raw_hwnd = win
            .dialog_hwnd_raw()
            .expect("visible settings window should expose dialog HWND");

        // Closing via WM_CLOSE must hide without destroying or posting WM_QUIT.
        // SAFETY: `raw_hwnd` is the live window handle owned by `win` for the test scope.
        unsafe {
            let _ = SendMessageW(
                HWND(raw_hwnd as *mut c_void),
                WM_CLOSE,
                Some(WPARAM(0)),
                Some(LPARAM(0)),
            );
        }
        assert!(!win.is_visible());
        assert_eq!(win.dialog_hwnd_raw(), None);
        assert!(crate::pump_messages_until_with_dialog(
            Instant::now(),
            win.dialog_hwnd_raw()
        ));

        // Re-showing after WM_CLOSE must succeed.
        win.show();
        assert!(win.is_visible());
        assert!(crate::pump_messages_until_with_dialog(
            Instant::now(),
            win.dialog_hwnd_raw()
        ));

        // Escape / IDCANCEL (ctrl_id == 2) via WM_COMMAND must also hide without quitting.
        let cancel_hwnd = win
            .dialog_hwnd_raw()
            .expect("re-shown settings window should expose dialog HWND");
        // SAFETY: `cancel_hwnd` is the live window handle owned by `win` for the test scope.
        unsafe {
            let _ = SendMessageW(
                HWND(cancel_hwnd as *mut c_void),
                windows::Win32::UI::WindowsAndMessaging::WM_COMMAND,
                Some(WPARAM(2)),
                Some(LPARAM(0)),
            );
        }
        assert!(!win.is_visible());
        assert_eq!(win.dialog_hwnd_raw(), None);
        assert!(crate::pump_messages_until_with_dialog(
            Instant::now(),
            win.dialog_hwnd_raw()
        ));

        win.show();
        assert!(win.is_visible());

        win.hide();
        assert!(!win.is_visible());
        assert_eq!(win.dialog_hwnd_raw(), None);
    }
}
