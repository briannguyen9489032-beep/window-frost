//! Modeless, Per-Monitor DPI-aware native Win32 Settings window.

use wf_core::config::{
    DEFAULT_FLAKE_SIZE, DEFAULT_FROST_VIGNETTE, DEFAULT_MELT_SPEED, DEFAULT_SNOW_DEPTH,
};
use wf_core::{BatteryMode, Rect, WeatherPreset, WindMode, WinterTheme};

const BATTERY_MODES: [BatteryMode; 3] = [
    BatteryMode::AutoThrottle,
    BatteryMode::PauseOnBattery,
    BatteryMode::Full,
];

fn scale_to_slider(val: f32, min: i32, max: i32, default_pos: i32) -> i32 {
    if !val.is_finite() {
        return default_pos;
    }
    (val * 100.0).round().clamp(min as f32, max as f32) as i32
}

fn slider_to_scale(pos: i32, min: i32, max: i32) -> f32 {
    pos.clamp(min, max) as f32 / 100.0
}

/// Maps a normalized snowfall intensity in `[0.0, 1.0]` to trackbar range `0..=100`.
///
/// Non-finite inputs fall back to `50`.
pub fn intensity_to_slider(val: f32) -> i32 {
    scale_to_slider(val, 0, 100, 50)
}

/// Maps a trackbar position in `0..=100` to normalized intensity in `[0.0, 1.0]`.
pub fn slider_to_intensity(pos: i32) -> f32 {
    slider_to_scale(pos, 0, 100)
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

/// Maps flake size multiplier in `[0.5, 2.0]` to trackbar range `50..=200`.
///
/// Non-finite inputs fall back to the default `120`.
pub fn flake_size_to_slider(val: f32) -> i32 {
    scale_to_slider(val, 50, 200, (DEFAULT_FLAKE_SIZE * 100.0).round() as i32)
}

/// Maps a trackbar position in `50..=200` to flake size multiplier in `[0.5, 2.0]`.
pub fn slider_to_flake_size(pos: i32) -> f32 {
    slider_to_scale(pos, 50, 200)
}

/// Maps snow depth multiplier in `[0.3, 2.0]` to trackbar range `30..=200`.
///
/// Non-finite inputs fall back to the default `135`.
pub fn snow_depth_to_slider(val: f32) -> i32 {
    scale_to_slider(val, 30, 200, (DEFAULT_SNOW_DEPTH * 100.0).round() as i32)
}

/// Maps a trackbar position in `30..=200` to snow depth multiplier in `[0.3, 2.0]`.
pub fn slider_to_snow_depth(pos: i32) -> f32 {
    slider_to_scale(pos, 30, 200)
}

/// Maps melt speed multiplier in `[0.0, 2.0]` to trackbar range `0..=200`.
///
/// Non-finite inputs fall back to the default melt speed (`DEFAULT_MELT_SPEED`).
pub fn melt_speed_to_slider(val: f32) -> i32 {
    scale_to_slider(val, 0, 200, (DEFAULT_MELT_SPEED * 100.0).round() as i32)
}

/// Maps a trackbar position in `0..=200` to melt speed multiplier in `[0.0, 2.0]`.
pub fn slider_to_melt_speed(pos: i32) -> f32 {
    slider_to_scale(pos, 0, 200)
}

/// Maps corner frost vignette intensity in `[0.0, 1.0]` to trackbar range `0..=100`.
///
/// Non-finite inputs fall back to the default `30`.
pub fn frost_vignette_to_slider(val: f32) -> i32 {
    scale_to_slider(val, 0, 100, (DEFAULT_FROST_VIGNETTE * 100.0).round() as i32)
}

/// Maps a trackbar position in `0..=100` to corner frost vignette in `[0.0, 1.0]`.
pub fn slider_to_frost_vignette(pos: i32) -> f32 {
    slider_to_scale(pos, 0, 100)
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

/// Returns the combo-box index for `theme` within [`WinterTheme::ALL`].
pub fn combo_index_for_theme(theme: WinterTheme) -> usize {
    WinterTheme::ALL
        .iter()
        .position(|&t| t == theme)
        .unwrap_or(0)
}

/// Resolves a [`WinterTheme`] from a combo-box selection index.
pub fn theme_from_combo_index(idx: usize) -> Option<WinterTheme> {
    WinterTheme::ALL.get(idx).copied()
}

/// Returns the combo-box index for `mode` within [`WindMode::ALL`].
pub fn combo_index_for_wind_mode(mode: WindMode) -> usize {
    WindMode::ALL.iter().position(|&m| m == mode).unwrap_or(2)
}

/// Resolves a [`WindMode`] from a combo-box selection index.
pub fn wind_mode_from_combo_index(idx: usize) -> Option<WindMode> {
    WindMode::ALL.get(idx).copied()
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

/// Returns `true` when Windows `AppsUseLightTheme` registry value selects dark mode (`0`).
pub const fn is_dark_theme_reg_value(apps_use_light_theme: Option<u32>) -> bool {
    matches!(apps_use_light_theme, Some(0))
}

/// Clamps `window` into `work_area` so moved or disconnected off-monitor windows remain visible.
///
/// When `window` fits within `work_area` along an axis, its entire span stays inside `work_area`.
/// When `window` exceeds `work_area` along an axis, its top/left edge is aligned to `work_area`.
pub(crate) fn clamp_window_rect_to_work_area(window: Rect, work_area: Rect) -> (i32, i32) {
    if work_area.is_empty() {
        return (window.left, window.top);
    }
    let win_w = window.width();
    let win_h = window.height();
    let work_w = work_area.width();
    let work_h = work_area.height();

    let x = if win_w <= work_w {
        let max_left = (work_area.right as i64 - win_w as i64) as i32;
        window.left.clamp(work_area.left, max_left)
    } else {
        work_area.left
    };
    let y = if win_h <= work_h {
        let max_top = (work_area.bottom as i64 - win_h as i64) as i32;
        window.top.clamp(work_area.top, max_top)
    } else {
        work_area.top
    };
    (x, y)
}

/// Computes a layout DPI (`72..=window_dpi`) so the settings window fits both width and height of `work_area`.
pub(crate) fn fit_layout_dpi_to_work_area(
    window_dpi: u32,
    work_area_width: i32,
    work_area_height: i32,
    client_width_96: i32,
    client_height_96: i32,
    non_client_width_px: i32,
    non_client_height_px: i32,
) -> u32 {
    let base_dpi = if window_dpi < 96 { 96 } else { window_dpi };
    let fit_axis = |work_area: i32, client_96: i32, nc: i32| -> u32 {
        if work_area <= 0 || client_96 <= 0 {
            return base_dpi;
        }
        let available = work_area - nc.max(0) - 8;
        let min_dpi = if available < client_96 { 72 } else { 96 };
        let max_client = available.max(scale_dpi(client_96, min_dpi));
        let current_client = scale_dpi(client_96, base_dpi);
        if current_client <= max_client {
            base_dpi
        } else {
            let scaled = ((i64::from(max_client) * 96) / i64::from(client_96)) as i32;
            (scaled as u32).clamp(min_dpi, base_dpi)
        }
    };
    let dpi_w = fit_axis(work_area_width, client_width_96, non_client_width_px);
    let dpi_h = fit_axis(work_area_height, client_height_96, non_client_height_px);
    dpi_w.min(dpi_h).clamp(72, base_dpi)
}

fn format_percent_clamped(slider_pos: i32, min: i32, max: i32) -> String {
    let pct = slider_pos.clamp(min, max);
    format!("{pct}%")
}

fn format_intensity_percent(slider_pos: i32) -> String {
    format_percent_clamped(slider_pos, 0, 100)
}

fn format_wind_percent(slider_pos: i32) -> String {
    let pct = slider_pos.clamp(0, 200) - 100;
    if pct > 0 {
        format!("+{pct}%")
    } else {
        format!("{pct}%")
    }
}

fn format_preset_label(is_custom: bool) -> &'static str {
    if is_custom {
        "Preset (Custom):"
    } else {
        "Weather Preset:"
    }
}

pub(crate) fn should_emit_preset_command(
    notif: u16,
    selchange_code: u16,
    selendok_code: u16,
    selendcancel_code: u16,
    is_custom: bool,
    is_dropped: bool,
    selchange_pending: &mut bool,
) -> bool {
    if notif == selchange_code {
        if is_dropped {
            // Defer emission while the dropdown list is open so Escape/cancel never mutates or
            // persists config or erases custom tuning.
            *selchange_pending = true;
            false
        } else {
            *selchange_pending = false;
            true
        }
    } else if notif == selendok_code {
        let was_pending = *selchange_pending;
        *selchange_pending = false;
        was_pending || is_custom
    } else if notif == selendcancel_code {
        *selchange_pending = false;
        false
    } else {
        false
    }
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::sync::Once;

    use wf_core::{AppConfig, BatteryMode, Command, Rect, WeatherPreset, WindMode, WinterTheme};
    use windows::Win32::Foundation::{
        COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WIN32_ERROR, WPARAM,
    };
    use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
    use windows::Win32::Graphics::Gdi::{
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_BTNFACE, CreateFontW, CreateSolidBrush,
        DEFAULT_CHARSET, DEFAULT_PITCH, DeleteObject, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD,
        FillRect, GetMonitorInfoW, HBRUSH, HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTONEAREST,
        MONITORINFO, MonitorFromWindow, OPAQUE, OUT_DEFAULT_PRECIS, SetBkColor, SetBkMode,
        SetTextColor,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_DWORD, REG_VALUE_TYPE, RegCloseKey,
        RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::Win32::UI::Controls::{
        ICC_BAR_CLASSES, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
        SetWindowTheme, TBM_SETPOS, TBM_SETRANGE, TBM_SETTICFREQ, TBS_AUTOTICKS, TRACKBAR_CLASSW,
    };
    use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
    use windows::Win32::UI::WindowsAndMessaging::{
        BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX, BS_PUSHBUTTON, CB_ADDSTRING,
        CB_GETCURSEL, CB_SETCURSEL, CBN_SELCHANGE, CBN_SELENDCANCEL, CBN_SELENDOK,
        CBS_DROPDOWNLIST, CREATESTRUCTW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyWindow, GWLP_USERDATA, GetClientRect, GetWindowLongPtrW, GetWindowRect,
        HICON, HMENU, ICON_BIG, ICON_SMALL, IDC_ARROW, IsIconic, IsWindowVisible, LoadCursorW,
        RegisterClassExW, SW_HIDE, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
        SetWindowTextW, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND,
        WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DPICHANGED,
        WM_ERASEBKGND, WM_HSCROLL, WM_NCCREATE, WM_SETFONT, WM_SETICON, WM_SETTINGCHANGE, WM_USER,
        WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP,
        WS_VISIBLE, WS_VSCROLL,
    };
    use windows::core::{PCWSTR, w};

    use super::{
        BATTERY_MODES, battery_mode_from_combo_index, clamp_window_rect_to_work_area,
        combo_index_for_battery_mode, combo_index_for_preset, combo_index_for_theme,
        combo_index_for_wind_mode, fit_layout_dpi_to_work_area, flake_size_to_slider,
        format_intensity_percent, format_percent_clamped, format_preset_label, format_wind_percent,
        frost_vignette_to_slider, intensity_to_slider, is_dark_theme_reg_value,
        melt_speed_to_slider, preset_from_combo_index, scale_dpi, should_emit_preset_command,
        slider_to_flake_size, slider_to_frost_vignette, slider_to_intensity, slider_to_melt_speed,
        slider_to_snow_depth, slider_to_wind, snow_depth_to_slider, theme_from_combo_index,
        wind_mode_from_combo_index, wind_to_slider,
    };
    use crate::error::Win32Error;

    const SETTINGS_CLASS_NAME: PCWSTR = w!("WindowFrostSettingsClass");
    const CLIENT_WIDTH_96: i32 = 500;
    const CLIENT_HEIGHT_96: i32 = 458;

    const ID_PRESET_COMBO: u16 = 101;
    const ID_THEME_COMBO: u16 = 102;
    const ID_INTENSITY_SLIDER: u16 = 103;
    const ID_INTENSITY_VALUE: u16 = 104;
    const ID_WIND_SLIDER: u16 = 105;
    const ID_WIND_VALUE: u16 = 106;
    const ID_FLAKE_SIZE_SLIDER: u16 = 107;
    const ID_FLAKE_SIZE_VALUE: u16 = 108;
    const ID_SNOW_DEPTH_SLIDER: u16 = 109;
    const ID_SNOW_DEPTH_VALUE: u16 = 110;
    const ID_MELT_SPEED_SLIDER: u16 = 111;
    const ID_MELT_SPEED_VALUE: u16 = 112;
    const ID_FROST_VIGNETTE_SLIDER: u16 = 113;
    const ID_FROST_VIGNETTE_VALUE: u16 = 114;
    const ID_CHK_ACCUMULATION: u16 = 115;
    const ID_CHK_TASKBAR_SNOW: u16 = 116;
    const ID_CHK_CURSOR_BRUSH: u16 = 117;
    const ID_CHK_ICICLES: u16 = 118;
    const ID_CHK_STARTUP: u16 = 120;
    const ID_BATTERY_COMBO: u16 = 121;
    const ID_BTN_SNOWPLOW: u16 = 122;
    const ID_BTN_SNOWMAN: u16 = 123;
    const ID_BTN_SHAKE: u16 = 124;
    const ID_BTN_CLEAR: u16 = 125;
    const ID_BTN_PAUSE: u16 = 126;
    const ID_BTN_CLOSE: u16 = 127;
    const ID_WIND_MODE_COMBO: u16 = 128;
    const ID_BTN_UPDATES: u16 = 129;
    const ID_CHK_DESKTOP_ICONS: u16 = 130;
    const ID_CHK_SNOWMAN: u16 = 131;
    const ID_CHK_SNOWPLOW: u16 = 132;
    /// Dialog cancel command ID (`IDCANCEL`), sent by `IsDialogMessageW` on Escape.
    const ID_DIALOG_CANCEL: u16 = 2;

    const ID_HDR_ATMOSPHERE: u16 = 201;
    const ID_HDR_SNOW: u16 = 202;
    const ID_HDR_FEATURES: u16 = 203;
    const ID_HDR_ACTIONS: u16 = 204;
    const ID_LBL_PRESET: u16 = 205;
    const ID_LBL_THEME: u16 = 206;
    const ID_LBL_INTENSITY: u16 = 207;
    const ID_LBL_WIND: u16 = 208;
    const ID_LBL_FLAKE_SIZE: u16 = 209;
    const ID_LBL_SNOW_DEPTH: u16 = 210;
    const ID_LBL_MELT_SPEED: u16 = 211;
    const ID_LBL_FROST_VIGNETTE: u16 = 212;
    const ID_LBL_BATTERY: u16 = 213;
    const ID_LBL_WIND_MODE: u16 = 214;
    const ID_LBL_VERSION: u16 = 215;

    const BST_UNCHECKED_VAL: usize = 0;
    const BST_CHECKED_VAL: usize = 1;
    const SS_RIGHT_STYLE: u32 = 0x0000_0002;
    const TBM_GETPOS: u32 = WM_USER;

    const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
        COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
    }

    #[derive(Clone, Copy)]
    struct ThemePalette {
        bg: COLORREF,
        fg: COLORREF,
        muted: COLORREF,
        is_dark: bool,
    }

    impl ThemePalette {
        const fn for_dark(is_dark: bool) -> Self {
            if is_dark {
                Self {
                    bg: rgb(0x1E, 0x22, 0x2B),
                    fg: rgb(0xED, 0xF2, 0xFA),
                    muted: rgb(0x8F, 0xA3, 0xBF),
                    is_dark: true,
                }
            } else {
                Self {
                    bg: rgb(0xF6, 0xF8, 0xFC),
                    fg: rgb(0x18, 0x20, 0x2C),
                    muted: rgb(0x5C, 0x6D, 0x85),
                    is_dark: false,
                }
            }
        }
    }

    struct RegKeyGuard(HKEY);

    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` was opened by `RegOpenKeyExW` and is closed exactly once here.
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    fn detect_dark_theme() -> bool {
        let mut raw_key = HKEY::default();
        // SAFETY: Registry subkey literal is static null-terminated UTF-16 and `raw_key` is stack-owned.
        let open_err = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                Some(0),
                KEY_QUERY_VALUE,
                &mut raw_key,
            )
        };
        if open_err != WIN32_ERROR(0) {
            return false;
        }
        let key = RegKeyGuard(raw_key);

        let mut value_type = REG_VALUE_TYPE::default();
        let mut dword_bytes = [0u8; 4];
        let mut byte_len = dword_bytes.len() as u32;
        // SAFETY: `key.0` is an open registry key, value name is static UTF-16, and `dword_bytes`
        // holds 4 bytes matching `byte_len`.
        let query_err = unsafe {
            RegQueryValueExW(
                key.0,
                w!("AppsUseLightTheme"),
                None,
                Some(&mut value_type),
                Some(dword_bytes.as_mut_ptr()),
                Some(&mut byte_len),
            )
        };
        if query_err == WIN32_ERROR(0) && value_type == REG_DWORD && byte_len == 4 {
            is_dark_theme_reg_value(Some(u32::from_le_bytes(dword_bytes)))
        } else {
            false
        }
    }

    fn apply_dwm_chrome(hwnd: HWND, is_dark: bool) {
        let dark_mode: i32 = i32::from(is_dark);
        let corner_round: i32 = 2; // DWMWCP_ROUND
        // SAFETY: `hwnd` is a valid top-level window and each attribute pointer points to a
        // stack-allocated `i32` (`4` bytes) for the call duration; failures on older Windows builds are ignored.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(20),
                (&raw const dark_mode).cast(),
                size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(33),
                (&raw const corner_round).cast(),
                size_of::<i32>() as u32,
            );
        }
    }

    fn set_theme_for_controls(hwnds: &[HWND], sub_app: PCWSTR, sub_id: PCWSTR) {
        for &child in hwnds {
            if !child.0.is_null() {
                // SAFETY: `child` is a valid child HWND and `sub_app`/`sub_id` are null or static null-terminated UTF-16 literals.
                unsafe {
                    let _ = SetWindowTheme(child, sub_app, sub_id);
                }
            }
        }
    }

    fn apply_control_themes(controls: &ChildControls, is_dark: bool) {
        let explorer_theme = if is_dark {
            w!("DarkMode_Explorer")
        } else {
            w!("Explorer")
        };
        let explorer_controls = [
            controls.btn_snowplow,
            controls.btn_snowman,
            controls.btn_shake,
            controls.btn_clear,
            controls.btn_pause,
            controls.btn_close,
            controls.btn_updates,
            controls.intensity_slider,
            controls.wind_slider,
            controls.flake_size_slider,
            controls.snow_depth_slider,
            controls.melt_speed_slider,
            controls.frost_vignette_slider,
        ];
        set_theme_for_controls(&explorer_controls, explorer_theme, PCWSTR::null());

        let combo_theme = if is_dark {
            w!("DarkMode_CFD")
        } else {
            PCWSTR::null()
        };
        let combo_controls = [
            controls.preset_combo,
            controls.theme_combo,
            controls.wind_mode_combo,
            controls.battery_combo,
        ];
        set_theme_for_controls(&combo_controls, combo_theme, PCWSTR::null());

        let (chk_app, chk_id) = if is_dark {
            (w!(""), w!(""))
        } else {
            (PCWSTR::null(), PCWSTR::null())
        };
        let checkbox_controls = [
            controls.chk_accumulation,
            controls.chk_taskbar_snow,
            controls.chk_desktop_icons,
            controls.chk_icicles,
            controls.chk_cursor_brush,
            controls.chk_startup,
            controls.chk_snowman,
            controls.chk_snowplow,
        ];
        set_theme_for_controls(&checkbox_controls, chk_app, chk_id);
    }

    static REGISTER_SETTINGS_CLASS: Once = Once::new();
    static INIT_CONTROLS: Once = Once::new();

    #[derive(Clone, Copy, Default)]
    struct ChildControls {
        hdr_atmosphere: HWND,
        lbl_preset: HWND,
        preset_combo: HWND,
        lbl_theme: HWND,
        theme_combo: HWND,
        lbl_wind_mode: HWND,
        wind_mode_combo: HWND,
        hdr_snow: HWND,
        lbl_intensity: HWND,
        intensity_slider: HWND,
        intensity_value: HWND,
        lbl_wind: HWND,
        wind_slider: HWND,
        wind_value: HWND,
        lbl_flake_size: HWND,
        flake_size_slider: HWND,
        flake_size_value: HWND,
        lbl_snow_depth: HWND,
        snow_depth_slider: HWND,
        snow_depth_value: HWND,
        lbl_melt_speed: HWND,
        melt_speed_slider: HWND,
        melt_speed_value: HWND,
        lbl_frost_vignette: HWND,
        frost_vignette_slider: HWND,
        frost_vignette_value: HWND,
        hdr_features: HWND,
        chk_accumulation: HWND,
        chk_taskbar_snow: HWND,
        chk_desktop_icons: HWND,
        chk_icicles: HWND,
        chk_cursor_brush: HWND,
        chk_startup: HWND,
        chk_snowman: HWND,
        chk_snowplow: HWND,
        hdr_actions: HWND,
        lbl_battery: HWND,
        battery_combo: HWND,
        btn_snowplow: HWND,
        btn_snowman: HWND,
        btn_shake: HWND,
        btn_clear: HWND,
        btn_pause: HWND,
        btn_close: HWND,
        lbl_version: HWND,
        btn_updates: HWND,
    }

    impl ChildControls {
        fn section_headings(self) -> [HWND; 4] {
            [
                self.hdr_atmosphere,
                self.hdr_snow,
                self.hdr_features,
                self.hdr_actions,
            ]
        }

        fn is_section_heading(self, hwnd: HWND) -> bool {
            !hwnd.0.is_null() && self.section_headings().contains(&hwnd)
        }

        fn regular_hwnds(self) -> [HWND; 42] {
            [
                self.lbl_preset,
                self.preset_combo,
                self.lbl_theme,
                self.theme_combo,
                self.lbl_wind_mode,
                self.wind_mode_combo,
                self.lbl_intensity,
                self.intensity_slider,
                self.intensity_value,
                self.lbl_wind,
                self.wind_slider,
                self.wind_value,
                self.lbl_flake_size,
                self.flake_size_slider,
                self.flake_size_value,
                self.lbl_snow_depth,
                self.snow_depth_slider,
                self.snow_depth_value,
                self.lbl_melt_speed,
                self.melt_speed_slider,
                self.melt_speed_value,
                self.lbl_frost_vignette,
                self.frost_vignette_slider,
                self.frost_vignette_value,
                self.chk_accumulation,
                self.chk_taskbar_snow,
                self.chk_desktop_icons,
                self.chk_icicles,
                self.chk_cursor_brush,
                self.chk_startup,
                self.chk_snowman,
                self.chk_snowplow,
                self.lbl_battery,
                self.battery_combo,
                self.btn_snowplow,
                self.btn_snowman,
                self.btn_shake,
                self.btn_clear,
                self.btn_pause,
                self.btn_close,
                self.lbl_version,
                self.btn_updates,
            ]
        }
    }

    struct SettingsState {
        controls: ChildControls,
        font: HFONT,
        section_font: HFONT,
        bg_brush: HBRUSH,
        palette: ThemePalette,
        commands: Vec<Command>,
        syncing: bool,
        last_paused: Option<bool>,
        last_preset_custom: Option<bool>,
        preset_selchange_pending: bool,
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

    fn create_ui_font(dpi: u32, weight: i32) -> HFONT {
        let height = -scale_dpi(12, dpi);
        // SAFETY: `CreateFontW` receives valid scalar parameters and a static UTF-16 face name.
        unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                weight,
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

    fn apply_font_list(hwnds: &[HWND], font: HFONT) {
        if font.0.is_null() {
            return;
        }
        for &child in hwnds {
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

    fn apply_fonts_to_children(controls: &ChildControls, font: HFONT, section_font: HFONT) {
        apply_font_list(&controls.regular_hwnds(), font);
        apply_font_list(&controls.section_headings(), section_font);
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

    fn layout_slider_row(lbl: HWND, slider: HWND, val: HWND, y: i32, dpi: u32) {
        set_control_rect(lbl, 16, y + 2, 128, 17, dpi);
        set_control_rect(slider, 152, y, 270, 21, dpi);
        set_control_rect(val, 428, y + 2, 56, 17, dpi);
    }

    fn layout_children(controls: &ChildControls, dpi: u32) {
        set_control_rect(controls.hdr_atmosphere, 16, 6, 220, 15, dpi);
        set_control_rect(controls.lbl_version, 244, 6, 240, 15, dpi);
        set_control_rect(controls.lbl_preset, 16, 26, 128, 18, dpi);
        set_control_rect(controls.preset_combo, 152, 23, 332, 160, dpi);
        set_control_rect(controls.lbl_theme, 16, 50, 128, 18, dpi);
        set_control_rect(controls.theme_combo, 152, 47, 332, 160, dpi);
        set_control_rect(controls.lbl_wind_mode, 16, 74, 128, 18, dpi);
        set_control_rect(controls.wind_mode_combo, 152, 71, 332, 160, dpi);

        set_control_rect(controls.hdr_snow, 16, 98, 468, 15, dpi);
        layout_slider_row(
            controls.lbl_intensity,
            controls.intensity_slider,
            controls.intensity_value,
            115,
            dpi,
        );
        layout_slider_row(
            controls.lbl_wind,
            controls.wind_slider,
            controls.wind_value,
            136,
            dpi,
        );
        layout_slider_row(
            controls.lbl_flake_size,
            controls.flake_size_slider,
            controls.flake_size_value,
            157,
            dpi,
        );
        layout_slider_row(
            controls.lbl_snow_depth,
            controls.snow_depth_slider,
            controls.snow_depth_value,
            178,
            dpi,
        );
        layout_slider_row(
            controls.lbl_melt_speed,
            controls.melt_speed_slider,
            controls.melt_speed_value,
            199,
            dpi,
        );
        layout_slider_row(
            controls.lbl_frost_vignette,
            controls.frost_vignette_slider,
            controls.frost_vignette_value,
            220,
            dpi,
        );

        set_control_rect(controls.hdr_features, 16, 246, 468, 15, dpi);
        set_control_rect(controls.chk_accumulation, 16, 263, 228, 18, dpi);
        set_control_rect(controls.chk_taskbar_snow, 256, 263, 228, 18, dpi);
        set_control_rect(controls.chk_desktop_icons, 16, 282, 228, 18, dpi);
        set_control_rect(controls.chk_icicles, 256, 282, 228, 18, dpi);
        set_control_rect(controls.chk_cursor_brush, 16, 301, 228, 18, dpi);
        set_control_rect(controls.chk_startup, 256, 301, 228, 18, dpi);
        set_control_rect(controls.chk_snowman, 16, 320, 228, 18, dpi);
        set_control_rect(controls.chk_snowplow, 256, 320, 228, 18, dpi);

        set_control_rect(controls.hdr_actions, 16, 344, 468, 15, dpi);
        set_control_rect(controls.lbl_battery, 16, 365, 128, 18, dpi);
        set_control_rect(controls.battery_combo, 152, 362, 332, 140, dpi);

        set_control_rect(controls.btn_snowplow, 16, 390, 148, 24, dpi);
        set_control_rect(controls.btn_snowman, 174, 390, 148, 24, dpi);
        set_control_rect(controls.btn_shake, 332, 390, 152, 24, dpi);

        set_control_rect(controls.btn_clear, 16, 420, 104, 24, dpi);
        set_control_rect(controls.btn_pause, 128, 420, 126, 24, dpi);
        set_control_rect(controls.btn_updates, 262, 420, 130, 24, dpi);
        set_control_rect(controls.btn_close, 400, 420, 84, 24, dpi);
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

    fn is_combo_dropped(combo: HWND) -> bool {
        const CB_GETDROPPEDSTATE: u32 = 0x0157;
        // SAFETY: `combo` is a valid COMBOBOX HWND on the settings UI thread.
        unsafe { SendMessageW(combo, CB_GETDROPPEDSTATE, Some(WPARAM(0)), Some(LPARAM(0))).0 != 0 }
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

    struct SliderRowSpec {
        label_text: PCWSTR,
        label_id: u16,
        slider_id: u16,
        value_text: PCWSTR,
        value_id: u16,
        min: i32,
        max: i32,
        tic_freq: i32,
    }

    fn create_slider_row(
        parent: HWND,
        hinstance: HINSTANCE,
        spec: SliderRowSpec,
    ) -> Result<(HWND, HWND, HWND), Win32Error> {
        let lbl = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            spec.label_text,
            0,
            spec.label_id,
        )?;
        let slider = create_child(
            parent,
            hinstance,
            TRACKBAR_CLASSW,
            w!(""),
            WS_TABSTOP.0 | TBS_AUTOTICKS,
            spec.slider_id,
        )?;
        let range = (((spec.max as isize) & 0xFFFF) << 16) | ((spec.min as isize) & 0xFFFF);
        // SAFETY: `slider` is a valid trackbar HWND just created above.
        unsafe {
            let _ = SendMessageW(slider, TBM_SETRANGE, Some(WPARAM(1)), Some(LPARAM(range)));
            let _ = SendMessageW(
                slider,
                TBM_SETTICFREQ,
                Some(WPARAM(spec.tic_freq as usize)),
                Some(LPARAM(0)),
            );
        }
        let val = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            spec.value_text,
            SS_RIGHT_STYLE,
            spec.value_id,
        )?;
        Ok((lbl, slider, val))
    }

    fn create_children(parent: HWND, hinstance: HINSTANCE) -> Result<ChildControls, Win32Error> {
        let hdr_atmosphere = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!("Atmosphere"),
            0,
            ID_HDR_ATMOSPHERE,
        )?;
        let lbl_version = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!(""),
            SS_RIGHT_STYLE,
            ID_LBL_VERSION,
        )?;
        set_window_text_str(
            lbl_version,
            &format!("Window Frost v{} — Offline", env!("CARGO_PKG_VERSION")),
        );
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

        let lbl_theme = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!("Winter Theme:"),
            0,
            ID_LBL_THEME,
        )?;
        let theme_combo = create_child(
            parent,
            hinstance,
            w!("COMBOBOX"),
            w!(""),
            CBS_DROPDOWNLIST as u32 | WS_TABSTOP.0 | WS_VSCROLL.0,
            ID_THEME_COMBO,
        )?;
        for theme in WinterTheme::ALL {
            add_combo_item(theme_combo, theme.label());
        }

        let lbl_wind_mode = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!("Wind Mode:"),
            0,
            ID_LBL_WIND_MODE,
        )?;
        let wind_mode_combo = create_child(
            parent,
            hinstance,
            w!("COMBOBOX"),
            w!(""),
            CBS_DROPDOWNLIST as u32 | WS_TABSTOP.0 | WS_VSCROLL.0,
            ID_WIND_MODE_COMBO,
        )?;
        for mode in WindMode::ALL {
            add_combo_item(wind_mode_combo, mode.label());
        }

        let hdr_snow = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!("Snow & Physics"),
            0,
            ID_HDR_SNOW,
        )?;
        let (lbl_intensity, intensity_slider, intensity_value) = create_slider_row(
            parent,
            hinstance,
            SliderRowSpec {
                label_text: w!("Intensity:"),
                label_id: ID_LBL_INTENSITY,
                slider_id: ID_INTENSITY_SLIDER,
                value_text: w!("50%"),
                value_id: ID_INTENSITY_VALUE,
                min: 0,
                max: 100,
                tic_freq: 25,
            },
        )?;
        let (lbl_wind, wind_slider, wind_value) = create_slider_row(
            parent,
            hinstance,
            SliderRowSpec {
                label_text: w!("Wind:"),
                label_id: ID_LBL_WIND,
                slider_id: ID_WIND_SLIDER,
                value_text: w!("0%"),
                value_id: ID_WIND_VALUE,
                min: 0,
                max: 200,
                tic_freq: 50,
            },
        )?;
        let (lbl_flake_size, flake_size_slider, flake_size_value) = create_slider_row(
            parent,
            hinstance,
            SliderRowSpec {
                label_text: w!("Flake Size:"),
                label_id: ID_LBL_FLAKE_SIZE,
                slider_id: ID_FLAKE_SIZE_SLIDER,
                value_text: w!("120%"),
                value_id: ID_FLAKE_SIZE_VALUE,
                min: 50,
                max: 200,
                tic_freq: 25,
            },
        )?;
        let (lbl_snow_depth, snow_depth_slider, snow_depth_value) = create_slider_row(
            parent,
            hinstance,
            SliderRowSpec {
                label_text: w!("Snow Depth:"),
                label_id: ID_LBL_SNOW_DEPTH,
                slider_id: ID_SNOW_DEPTH_SLIDER,
                value_text: w!("135%"),
                value_id: ID_SNOW_DEPTH_VALUE,
                min: 30,
                max: 200,
                tic_freq: 25,
            },
        )?;
        let (lbl_melt_speed, melt_speed_slider, melt_speed_value) = create_slider_row(
            parent,
            hinstance,
            SliderRowSpec {
                label_text: w!("Melt Speed:"),
                label_id: ID_LBL_MELT_SPEED,
                slider_id: ID_MELT_SPEED_SLIDER,
                value_text: w!("35%"),
                value_id: ID_MELT_SPEED_VALUE,
                min: 0,
                max: 200,
                tic_freq: 50,
            },
        )?;
        let (lbl_frost_vignette, frost_vignette_slider, frost_vignette_value) = create_slider_row(
            parent,
            hinstance,
            SliderRowSpec {
                label_text: w!("Corner Frost:"),
                label_id: ID_LBL_FROST_VIGNETTE,
                slider_id: ID_FROST_VIGNETTE_SLIDER,
                value_text: w!("30%"),
                value_id: ID_FROST_VIGNETTE_VALUE,
                min: 0,
                max: 100,
                tic_freq: 25,
            },
        )?;

        let hdr_features = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!("Features"),
            0,
            ID_HDR_FEATURES,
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
        let chk_desktop_icons = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Snow on desktop icons"),
            chk_style,
            ID_CHK_DESKTOP_ICONS,
        )?;
        let chk_icicles = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Under-window icicles"),
            chk_style,
            ID_CHK_ICICLES,
        )?;
        let chk_cursor_brush = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Cursor snow brush"),
            chk_style,
            ID_CHK_CURSOR_BRUSH,
        )?;
        let chk_startup = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Launch at Windows startup"),
            chk_style,
            ID_CHK_STARTUP,
        )?;
        let chk_snowman = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Taskbar snowman"),
            chk_style,
            ID_CHK_SNOWMAN,
        )?;
        let chk_snowplow = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Taskbar snowplow"),
            chk_style,
            ID_CHK_SNOWPLOW,
        )?;

        let hdr_actions = create_child(
            parent,
            hinstance,
            w!("STATIC"),
            w!("Actions & Power"),
            0,
            ID_HDR_ACTIONS,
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
        let btn_snowplow = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Send Snowplow"),
            btn_style,
            ID_BTN_SNOWPLOW,
        )?;
        let btn_snowman = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Build Snowman"),
            btn_style,
            ID_BTN_SNOWMAN,
        )?;
        let btn_shake = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Shake Snow!"),
            btn_style,
            ID_BTN_SHAKE,
        )?;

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
        let btn_updates = create_child(
            parent,
            hinstance,
            w!("BUTTON"),
            w!("Releases Page..."),
            btn_style,
            ID_BTN_UPDATES,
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
            hdr_atmosphere,
            lbl_preset,
            preset_combo,
            lbl_theme,
            theme_combo,
            lbl_wind_mode,
            wind_mode_combo,
            hdr_snow,
            lbl_intensity,
            intensity_slider,
            intensity_value,
            lbl_wind,
            wind_slider,
            wind_value,
            lbl_flake_size,
            flake_size_slider,
            flake_size_value,
            lbl_snow_depth,
            snow_depth_slider,
            snow_depth_value,
            lbl_melt_speed,
            melt_speed_slider,
            melt_speed_value,
            lbl_frost_vignette,
            frost_vignette_slider,
            frost_vignette_value,
            hdr_features,
            chk_accumulation,
            chk_taskbar_snow,
            chk_desktop_icons,
            chk_icicles,
            chk_cursor_brush,
            chk_startup,
            chk_snowman,
            chk_snowplow,
            hdr_actions,
            lbl_battery,
            battery_combo,
            btn_snowplow,
            btn_snowman,
            btn_shake,
            btn_clear,
            btn_pause,
            btn_close,
            lbl_version,
            btn_updates,
        })
    }

    fn apply_state_to_controls(cell: &RefCell<SettingsState>, cfg: AppConfig, paused: bool) {
        let cfg = cfg.sanitized();
        let controls = cell.borrow().controls;
        let preset_dropped = is_combo_dropped(controls.preset_combo);
        let (prev_paused, prev_custom) = {
            let mut st = cell.borrow_mut();
            st.syncing = true;
            if !preset_dropped {
                st.preset_selchange_pending = false;
            }
            (st.last_paused, st.last_preset_custom)
        };
        let _guard = SyncGuard(cell);

        let is_custom = !cfg.matches_active_preset();
        if prev_custom != Some(is_custom) {
            set_window_text_str(controls.lbl_preset, format_preset_label(is_custom));
            cell.borrow_mut().last_preset_custom = Some(is_custom);
        }
        if !preset_dropped {
            set_combo_selection(controls.preset_combo, combo_index_for_preset(cfg.preset));
        }
        set_combo_selection(controls.theme_combo, combo_index_for_theme(cfg.theme));
        set_combo_selection(
            controls.wind_mode_combo,
            combo_index_for_wind_mode(cfg.wind_mode),
        );

        let intensity_pos = intensity_to_slider(cfg.intensity);
        set_trackbar_pos(controls.intensity_slider, intensity_pos);
        set_window_text_str(
            controls.intensity_value,
            &format_intensity_percent(intensity_pos),
        );

        let wind_pos = wind_to_slider(cfg.wind);
        set_trackbar_pos(controls.wind_slider, wind_pos);
        set_window_text_str(controls.wind_value, &format_wind_percent(wind_pos));

        let flake_pos = flake_size_to_slider(cfg.flake_size);
        set_trackbar_pos(controls.flake_size_slider, flake_pos);
        set_window_text_str(
            controls.flake_size_value,
            &format_percent_clamped(flake_pos, 50, 200),
        );

        let depth_pos = snow_depth_to_slider(cfg.snow_depth);
        set_trackbar_pos(controls.snow_depth_slider, depth_pos);
        set_window_text_str(
            controls.snow_depth_value,
            &format_percent_clamped(depth_pos, 30, 200),
        );

        let melt_pos = melt_speed_to_slider(cfg.melt_speed);
        set_trackbar_pos(controls.melt_speed_slider, melt_pos);
        set_window_text_str(
            controls.melt_speed_value,
            &format_percent_clamped(melt_pos, 0, 200),
        );

        let frost_pos = frost_vignette_to_slider(cfg.frost_vignette);
        set_trackbar_pos(controls.frost_vignette_slider, frost_pos);
        set_window_text_str(
            controls.frost_vignette_value,
            &format_percent_clamped(frost_pos, 0, 100),
        );

        set_checkbox(controls.chk_accumulation, cfg.accumulation_enabled);
        set_checkbox(controls.chk_taskbar_snow, cfg.taskbar_snow_enabled);
        set_checkbox(controls.chk_desktop_icons, cfg.desktop_icons_enabled);
        set_checkbox(controls.chk_icicles, cfg.icicles_enabled);
        set_checkbox(controls.chk_cursor_brush, cfg.cursor_brush_enabled);
        set_checkbox(controls.chk_startup, cfg.startup_enabled);
        set_checkbox(controls.chk_snowman, cfg.snowman_enabled);
        set_checkbox(controls.chk_snowplow, cfg.snowplow_enabled);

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

    fn read_combo_cursel(combo: HWND) -> Option<usize> {
        // SAFETY: `combo` is a valid COMBOBOX child HWND.
        let idx = unsafe { SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))) };
        if idx.0 >= 0 {
            Some(idx.0 as usize)
        } else {
            None
        }
    }

    fn handle_command(hwnd: HWND, cell: &RefCell<SettingsState>, wparam: WPARAM) {
        let ctrl_id = (wparam.0 & 0xFFFF) as u16;
        let notif = ((wparam.0 >> 16) & 0xFFFF) as u16;

        let (syncing, controls, is_custom, mut selchange_pending) = {
            let st = cell.borrow();
            (
                st.syncing,
                st.controls,
                st.last_preset_custom.unwrap_or(false),
                st.preset_selchange_pending,
            )
        };
        if syncing {
            return;
        }

        let cmd = match ctrl_id {
            ID_PRESET_COMBO => {
                let is_dropped = is_combo_dropped(controls.preset_combo);
                let emit = should_emit_preset_command(
                    notif,
                    CBN_SELCHANGE as u16,
                    CBN_SELENDOK as u16,
                    CBN_SELENDCANCEL as u16,
                    is_custom,
                    is_dropped,
                    &mut selchange_pending,
                );
                cell.borrow_mut().preset_selchange_pending = selchange_pending;
                if emit {
                    read_combo_cursel(controls.preset_combo)
                        .and_then(preset_from_combo_index)
                        .map(Command::SetPreset)
                } else {
                    None
                }
            }
            ID_THEME_COMBO if notif == CBN_SELCHANGE as u16 => {
                read_combo_cursel(controls.theme_combo)
                    .and_then(theme_from_combo_index)
                    .map(Command::SetTheme)
            }
            ID_WIND_MODE_COMBO if notif == CBN_SELCHANGE as u16 => {
                read_combo_cursel(controls.wind_mode_combo)
                    .and_then(wind_mode_from_combo_index)
                    .map(Command::SetWindMode)
            }
            ID_BATTERY_COMBO if notif == CBN_SELCHANGE as u16 => {
                read_combo_cursel(controls.battery_combo)
                    .and_then(battery_mode_from_combo_index)
                    .map(Command::SetBatteryMode)
            }
            ID_CHK_ACCUMULATION if notif == BN_CLICKED as u16 => Some(
                Command::SetAccumulationEnabled(read_checkbox(controls.chk_accumulation)),
            ),
            ID_CHK_TASKBAR_SNOW if notif == BN_CLICKED as u16 => Some(
                Command::SetTaskbarSnowEnabled(read_checkbox(controls.chk_taskbar_snow)),
            ),
            ID_CHK_DESKTOP_ICONS if notif == BN_CLICKED as u16 => Some(
                Command::SetDesktopIconsEnabled(read_checkbox(controls.chk_desktop_icons)),
            ),
            ID_CHK_CURSOR_BRUSH if notif == BN_CLICKED as u16 => Some(
                Command::SetCursorBrushEnabled(read_checkbox(controls.chk_cursor_brush)),
            ),
            ID_CHK_ICICLES if notif == BN_CLICKED as u16 => Some(Command::SetIciclesEnabled(
                read_checkbox(controls.chk_icicles),
            )),
            ID_CHK_SNOWMAN if notif == BN_CLICKED as u16 => Some(Command::SetSnowmanEnabled(
                read_checkbox(controls.chk_snowman),
            )),
            ID_CHK_SNOWPLOW if notif == BN_CLICKED as u16 => Some(Command::SetSnowplowEnabled(
                read_checkbox(controls.chk_snowplow),
            )),
            ID_CHK_STARTUP if notif == BN_CLICKED as u16 => Some(Command::SetStartupEnabled(
                read_checkbox(controls.chk_startup),
            )),
            ID_BTN_SNOWPLOW if notif == BN_CLICKED as u16 => Some(Command::TriggerSnowplow),
            ID_BTN_SNOWMAN if notif == BN_CLICKED as u16 => Some(Command::TriggerSnowman),
            ID_BTN_SHAKE if notif == BN_CLICKED as u16 => Some(Command::ShakeAllSnow),
            ID_BTN_CLEAR if notif == BN_CLICKED as u16 => Some(Command::ClearSnow),
            ID_BTN_PAUSE if notif == BN_CLICKED as u16 => Some(Command::TogglePause),
            ID_BTN_UPDATES if notif == BN_CLICKED as u16 => Some(Command::OpenReleasePage),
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

    fn read_trackbar_pos(slider: HWND) -> i32 {
        // SAFETY: `slider` is a valid trackbar HWND.
        unsafe { SendMessageW(slider, TBM_GETPOS, Some(WPARAM(0)), Some(LPARAM(0))) }.0 as i32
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

        let target = lparam.0;
        let update = if target == controls.intensity_slider.0 as isize {
            let pos = read_trackbar_pos(controls.intensity_slider);
            set_window_text_str(controls.intensity_value, &format_intensity_percent(pos));
            Some(Command::SetIntensity(slider_to_intensity(pos)))
        } else if target == controls.wind_slider.0 as isize {
            let pos = read_trackbar_pos(controls.wind_slider);
            set_window_text_str(controls.wind_value, &format_wind_percent(pos));
            Some(Command::SetWind(slider_to_wind(pos)))
        } else if target == controls.flake_size_slider.0 as isize {
            let pos = read_trackbar_pos(controls.flake_size_slider);
            set_window_text_str(
                controls.flake_size_value,
                &format_percent_clamped(pos, 50, 200),
            );
            Some(Command::SetFlakeSize(slider_to_flake_size(pos)))
        } else if target == controls.snow_depth_slider.0 as isize {
            let pos = read_trackbar_pos(controls.snow_depth_slider);
            set_window_text_str(
                controls.snow_depth_value,
                &format_percent_clamped(pos, 30, 200),
            );
            Some(Command::SetSnowDepth(slider_to_snow_depth(pos)))
        } else if target == controls.melt_speed_slider.0 as isize {
            let pos = read_trackbar_pos(controls.melt_speed_slider);
            set_window_text_str(
                controls.melt_speed_value,
                &format_percent_clamped(pos, 0, 200),
            );
            Some(Command::SetMeltSpeed(slider_to_melt_speed(pos)))
        } else if target == controls.frost_vignette_slider.0 as isize {
            let pos = read_trackbar_pos(controls.frost_vignette_slider);
            set_window_text_str(
                controls.frost_vignette_value,
                &format_percent_clamped(pos, 0, 100),
            );
            Some(Command::SetFrostVignette(slider_to_frost_vignette(pos)))
        } else {
            None
        };

        if let Some(cmd) = update {
            cell.borrow_mut().commands.push(cmd);
        }
    }

    fn refresh_theme_resources(hwnd: HWND, cell: &RefCell<SettingsState>, is_dark: bool) {
        let palette = ThemePalette::for_dark(is_dark);
        // SAFETY: `CreateSolidBrush` takes a plain `COLORREF` scalar.
        let new_brush = unsafe { CreateSolidBrush(palette.bg) };
        let old_brush = {
            let mut st = cell.borrow_mut();
            st.palette = palette;
            if !new_brush.0.is_null() {
                let prev = st.bg_brush;
                st.bg_brush = new_brush;
                prev
            } else {
                HBRUSH::default()
            }
        };
        if !old_brush.0.is_null() {
            // SAFETY: `old_brush` was replaced in `SettingsState` and is owned by it.
            unsafe {
                let _ = DeleteObject(old_brush.into());
            }
        }
        apply_dwm_chrome(hwnd, is_dark);
        let controls = cell.borrow().controls;
        apply_control_themes(&controls, is_dark);
        // SAFETY: `hwnd` is a valid top-level window invalidated to repaint with updated theme colors.
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, true);
        }
    }

    fn delete_font_if_valid(font: HFONT) {
        if !font.0.is_null() {
            // SAFETY: `font` is an owned `HFONT` no longer assigned to any live control.
            unsafe {
                let _ = DeleteObject(font.into());
            }
        }
    }

    fn handle_dpi_changed(
        hwnd: HWND,
        cell: &RefCell<SettingsState>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) {
        let raw_dpi = (wparam.0 & 0xFFFF) as u32;
        let window_dpi = if raw_dpi == 0 {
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

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let ex_style = WINDOW_EX_STYLE(0);
        let dpi = size_window_for_client_dpi(hwnd, style, ex_style, window_dpi);

        let controls = cell.borrow().controls;
        let new_font = create_ui_font(dpi, FW_NORMAL.0 as i32);
        let new_section_font = create_ui_font(dpi, FW_SEMIBOLD.0 as i32);
        if !new_font.0.is_null() {
            apply_font_list(&controls.regular_hwnds(), new_font);
            let old_font = {
                let mut st = cell.borrow_mut();
                let prev = st.font;
                st.font = new_font;
                prev
            };
            delete_font_if_valid(old_font);
        }
        if !new_section_font.0.is_null() {
            apply_font_list(&controls.section_headings(), new_section_font);
            let old_section = {
                let mut st = cell.borrow_mut();
                let prev = st.section_font;
                st.section_font = new_section_font;
                prev
            };
            delete_font_if_valid(old_section);
        }
        refresh_theme_resources(hwnd, cell, detect_dark_theme());
        layout_children(&controls, dpi);
    }

    fn apply_ctl_colors(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        brush: HBRUSH,
        bg: COLORREF,
        fg: COLORREF,
    ) -> LRESULT {
        if !brush.0.is_null() {
            let hdc = HDC(wparam.0 as *mut c_void);
            // SAFETY: `hdc` is the device context provided by Windows for `WM_CTLCOLOR*`.
            unsafe {
                SetTextColor(hdc, fg);
                SetBkColor(hdc, bg);
                SetBkMode(hdc, OPAQUE);
            }
            LRESULT(brush.0 as isize)
        } else {
            // SAFETY: No custom brush available; delegate to `DefWindowProcW`.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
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
            WM_ERASEBKGND => {
                let brush = cell.borrow().bg_brush;
                if !brush.0.is_null() {
                    let hdc = HDC(wparam.0 as *mut c_void);
                    let mut rc = RECT::default();
                    // SAFETY: `hwnd` and `hdc` are valid for `WM_ERASEBKGND` and `brush` is an owned `HBRUSH`.
                    unsafe {
                        if GetClientRect(hwnd, &mut rc).is_ok() {
                            let _ = FillRect(hdc, &rc, brush);
                            return LRESULT(1);
                        }
                    }
                }
                // SAFETY: Fallback to `DefWindowProcW` if custom erase could not paint.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT => {
                let (brush, palette, controls) = {
                    let st = cell.borrow();
                    (st.bg_brush, st.palette, st.controls)
                };
                let target_hwnd = HWND(lparam.0 as *mut c_void);
                let fg = if msg == WM_CTLCOLORSTATIC
                    && (controls.is_section_heading(target_hwnd)
                        || target_hwnd == controls.lbl_version)
                {
                    palette.muted
                } else {
                    palette.fg
                };
                apply_ctl_colors(hwnd, msg, wparam, lparam, brush, palette.bg, fg)
            }
            WM_SETTINGCHANGE => {
                let is_dark = detect_dark_theme();
                if is_dark != cell.borrow().palette.is_dark {
                    refresh_theme_resources(hwnd, cell, is_dark);
                }
                // SAFETY: Forward `WM_SETTINGCHANGE` for standard system handling.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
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
        window_dpi: u32,
    ) -> u32 {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: scale_dpi(CLIENT_WIDTH_96, window_dpi),
            bottom: scale_dpi(CLIENT_HEIGHT_96, window_dpi),
        };
        // SAFETY: `rect` is a valid mutable `RECT` passed to `AdjustWindowRectExForDpi`.
        let adjusted =
            unsafe { AdjustWindowRectExForDpi(&mut rect, style, false, ex_style, window_dpi) };
        let (non_client_w, non_client_h) = if adjusted.is_ok() {
            (
                (rect.right - rect.left) - scale_dpi(CLIENT_WIDTH_96, window_dpi),
                (rect.bottom - rect.top) - scale_dpi(CLIENT_HEIGHT_96, window_dpi),
            )
        } else {
            (scale_dpi(16, window_dpi), scale_dpi(40, window_dpi))
        };
        let (work_w, work_h) = nearest_work_area(hwnd).map_or((0, 0), |r| (r.width(), r.height()));
        let dpi = fit_layout_dpi_to_work_area(
            window_dpi,
            work_w,
            work_h,
            CLIENT_WIDTH_96,
            CLIENT_HEIGHT_96,
            non_client_w,
            non_client_h,
        );

        let mut fit_rect = RECT {
            left: 0,
            top: 0,
            right: scale_dpi(CLIENT_WIDTH_96, dpi),
            bottom: scale_dpi(CLIENT_HEIGHT_96, dpi),
        };
        // SAFETY: `fit_rect` is a valid mutable `RECT` passed to `AdjustWindowRectExForDpi` at
        // the monitor's actual `window_dpi` because Windows renders non-client chrome at `window_dpi`.
        let fit_adjusted =
            unsafe { AdjustWindowRectExForDpi(&mut fit_rect, style, false, ex_style, window_dpi) };
        let (outer_w, outer_h) = if fit_adjusted.is_ok() {
            (
                fit_rect.right - fit_rect.left,
                fit_rect.bottom - fit_rect.top,
            )
        } else {
            (
                scale_dpi(CLIENT_WIDTH_96, dpi) + non_client_w,
                scale_dpi(CLIENT_HEIGHT_96, dpi) + non_client_h,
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
        dpi
    }

    fn nearest_work_area(hwnd: HWND) -> Option<Rect> {
        // SAFETY: `hwnd` is a valid window handle and `MONITOR_DEFAULTTONEAREST` resolves the nearest active monitor.
        let hmonitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if hmonitor.0.is_null() {
            return None;
        }
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `hmonitor` is non-null from `MonitorFromWindow` and `mi` has `cbSize` initialized.
        if !unsafe { GetMonitorInfoW(hmonitor, &mut mi) }.as_bool() {
            return None;
        }
        Some(Rect::new(
            mi.rcWork.left,
            mi.rcWork.top,
            mi.rcWork.right,
            mi.rcWork.bottom,
        ))
    }

    fn clamp_window_to_nearest_work_area(hwnd: HWND) {
        let mut win_rc = RECT::default();
        // SAFETY: `hwnd` is a valid top-level window and `win_rc` is stack-allocated.
        if unsafe { GetWindowRect(hwnd, &mut win_rc) }.is_err() {
            return;
        }
        let Some(work_area) = nearest_work_area(hwnd) else {
            return;
        };
        let window_rect = Rect::new(win_rc.left, win_rc.top, win_rc.right, win_rc.bottom);
        let (clamped_x, clamped_y) = clamp_window_rect_to_work_area(window_rect, work_area);
        if clamped_x != win_rc.left || clamped_y != win_rc.top {
            // SAFETY: `hwnd` is a valid top-level window repositioned inside the nearest monitor work area.
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    clamped_x,
                    clamped_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }

    /// Modeless, Per-Monitor DPI-aware native Win32 Settings window.
    pub struct SettingsWindow {
        hwnd: HWND,
        state: *mut RefCell<SettingsState>,
        window_icon: Option<HICON>,
    }

    impl SettingsWindow {
        /// Creates a hidden modeless settings window initialized with `initial`.
        pub fn new(initial: AppConfig) -> Result<Self, Win32Error> {
            let hinstance = ensure_settings_environment()?;
            let is_dark = detect_dark_theme();
            let palette = ThemePalette::for_dark(is_dark);
            // SAFETY: `CreateSolidBrush` takes a plain `COLORREF` scalar.
            let bg_brush = unsafe { CreateSolidBrush(palette.bg) };
            let state_ptr: *mut RefCell<SettingsState> =
                Box::into_raw(Box::new(RefCell::new(SettingsState {
                    controls: ChildControls::default(),
                    font: HFONT::default(),
                    section_font: HFONT::default(),
                    bg_brush,
                    palette,
                    commands: Vec::new(),
                    syncing: false,
                    last_paused: None,
                    last_preset_custom: None,
                    preset_selchange_pending: false,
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
                // SAFETY: Window creation failed; `bg_brush` and `state_ptr` are uniquely owned and freed here.
                unsafe {
                    if !bg_brush.0.is_null() {
                        let _ = DeleteObject(bg_brush.into());
                    }
                    drop(Box::from_raw(state_ptr));
                }
                Win32Error::from_windows("CreateWindowExW(settings) failed", e)
            })?;

            apply_dwm_chrome(hwnd, is_dark);

            let dpi = size_window_for_client_dpi(hwnd, style, ex_style, effective_window_dpi(hwnd));

            let controls = match create_children(hwnd, hinstance) {
                Ok(c) => c,
                Err(err) => {
                    // SAFETY: Clear `GWLP_USERDATA` before destroying `hwnd`, deleting `bg_brush`, and freeing `state_ptr`.
                    unsafe {
                        let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        let _ = DestroyWindow(hwnd);
                        if !bg_brush.0.is_null() {
                            let _ = DeleteObject(bg_brush.into());
                        }
                        drop(Box::from_raw(state_ptr));
                    }
                    return Err(err);
                }
            };

            let font = create_ui_font(dpi, FW_NORMAL.0 as i32);
            let section_font = create_ui_font(dpi, FW_SEMIBOLD.0 as i32);
            {
                // SAFETY: `state_ptr` is uniquely owned on this thread during construction.
                let cell = unsafe { &*state_ptr };
                let mut st = cell.borrow_mut();
                st.controls = controls;
                st.font = font;
                st.section_font = section_font;
            }

            apply_control_themes(&controls, is_dark);
            apply_fonts_to_children(&controls, font, section_font);
            layout_children(&controls, dpi);

            let window_icon = crate::tray::create_frost_icon()
                .ok()
                .filter(|icon| !icon.0.is_null());
            if let Some(icon) = window_icon {
                // SAFETY: `hwnd` is a valid top-level window and `icon` is owned by `SettingsWindow` for its lifetime.
                unsafe {
                    let _ = SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(ICON_BIG as usize)),
                        Some(LPARAM(icon.0 as isize)),
                    );
                    let _ = SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(ICON_SMALL as usize)),
                        Some(LPARAM(icon.0 as isize)),
                    );
                }
            }

            let mut window = Self {
                hwnd,
                state: state_ptr,
                window_icon,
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
            let was_iconic = unsafe { IsIconic(self.hwnd).as_bool() };
            if !was_iconic {
                clamp_window_to_nearest_work_area(self.hwnd);
            }
            // SAFETY: `self.hwnd` is a valid top-level window owned by this `SettingsWindow`.
            unsafe {
                let cmd = if was_iconic { SW_RESTORE } else { SW_SHOW };
                let _ = ShowWindow(self.hwnd, cmd);
                if was_iconic {
                    clamp_window_to_nearest_work_area(self.hwnd);
                }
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
                let (font, section_font, bg_brush) = {
                    // SAFETY: Window is destroyed and `GWLP_USERDATA` cleared; `self.state` has exclusive access here.
                    let cell = unsafe { &*self.state };
                    let mut st = cell.borrow_mut();
                    let f = st.font;
                    let sf = st.section_font;
                    let b = st.bg_brush;
                    st.font = HFONT::default();
                    st.section_font = HFONT::default();
                    st.bg_brush = HBRUSH::default();
                    (f, sf, b)
                };
                delete_font_if_valid(font);
                delete_font_if_valid(section_font);
                if !bg_brush.0.is_null() {
                    // SAFETY: `bg_brush` is owned by `SettingsState` and unused after `DestroyWindow`.
                    unsafe {
                        let _ = DeleteObject(bg_brush.into());
                    }
                }
                // SAFETY: `self.state` was allocated via `Box::into_raw` and is freed exactly once here.
                unsafe {
                    drop(Box::from_raw(self.state));
                }
                self.state = std::ptr::null_mut();
            }
            if let Some(icon) = self.window_icon.take()
                && !icon.0.is_null()
            {
                // SAFETY: `icon` is uniquely owned by `SettingsWindow` and `self.hwnd` has already been destroyed.
                unsafe {
                    let _ = DestroyIcon(icon);
                }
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
    use wf_core::{BatteryMode, Rect, WeatherPreset, WindMode, WinterTheme};

    use super::{
        SettingsWindow, battery_mode_from_combo_index, clamp_window_rect_to_work_area,
        combo_index_for_battery_mode, combo_index_for_preset, combo_index_for_theme,
        fit_layout_dpi_to_work_area, flake_size_to_slider, format_intensity_percent,
        format_percent_clamped, format_preset_label, format_wind_percent, frost_vignette_to_slider,
        intensity_to_slider, is_dark_theme_reg_value, melt_speed_to_slider,
        preset_from_combo_index, scale_dpi, slider_to_flake_size, slider_to_frost_vignette,
        slider_to_intensity, slider_to_melt_speed, slider_to_snow_depth, slider_to_wind,
        snow_depth_to_slider, theme_from_combo_index, wind_to_slider,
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
        assert_eq!(format_percent_clamped(120, 50, 200), "120%");
        assert_eq!(format_percent_clamped(10, 50, 200), "50%");
        assert_eq!(format_preset_label(false), "Weather Preset:");
        assert_eq!(format_preset_label(true), "Preset (Custom):");
    }

    #[test]
    fn theme_combo_mapping_round_trips_all_themes() {
        for (expected_idx, &theme) in WinterTheme::ALL.iter().enumerate() {
            let idx = combo_index_for_theme(theme);
            assert_eq!(idx, expected_idx);
            assert_eq!(theme_from_combo_index(idx), Some(theme));
        }
        assert_eq!(theme_from_combo_index(WinterTheme::ALL.len()), None);
        assert_eq!(theme_from_combo_index(usize::MAX), None);
    }

    #[test]
    fn wind_mode_combo_mapping_round_trips_all_modes() {
        use super::{combo_index_for_wind_mode, wind_mode_from_combo_index};

        for (expected_idx, &mode) in WindMode::ALL.iter().enumerate() {
            let idx = combo_index_for_wind_mode(mode);
            assert_eq!(idx, expected_idx);
            assert_eq!(wind_mode_from_combo_index(idx), Some(mode));
        }
        assert_eq!(wind_mode_from_combo_index(WindMode::ALL.len()), None);
        assert_eq!(wind_mode_from_combo_index(usize::MAX), None);
    }

    #[test]
    fn visual_tuning_sliders_round_trip_clamp_and_handle_non_finite() {
        // Flake size: 50..=200 -> 0.50..=2.00, default 120
        assert_eq!(flake_size_to_slider(1.2), 120);
        assert_eq!(flake_size_to_slider(0.1), 50);
        assert_eq!(flake_size_to_slider(5.0), 200);
        assert_eq!(flake_size_to_slider(f32::NAN), 120);
        assert_eq!(flake_size_to_slider(f32::INFINITY), 120);
        for pos in 50..=200 {
            let v = slider_to_flake_size(pos);
            assert!((0.5..=2.0).contains(&v));
            assert_eq!(flake_size_to_slider(v), pos);
        }

        // Snow depth: 30..=200 -> 0.30..=2.00, default 135
        assert_eq!(snow_depth_to_slider(1.35), 135);
        assert_eq!(snow_depth_to_slider(0.0), 30);
        assert_eq!(snow_depth_to_slider(4.0), 200);
        assert_eq!(snow_depth_to_slider(f32::NAN), 135);
        for pos in 30..=200 {
            let v = slider_to_snow_depth(pos);
            assert!((0.3..=2.0).contains(&v));
            assert_eq!(snow_depth_to_slider(v), pos);
        }

        // Melt speed: 0..=200 -> 0.00..=2.00, default matches DEFAULT_MELT_SPEED
        let default_melt_pos = (wf_core::config::DEFAULT_MELT_SPEED * 100.0).round() as i32;
        assert_eq!(melt_speed_to_slider(0.12), 12);
        assert_eq!(melt_speed_to_slider(-1.0), 0);
        assert_eq!(melt_speed_to_slider(5.0), 200);
        assert_eq!(melt_speed_to_slider(f32::NEG_INFINITY), default_melt_pos);
        for pos in 0..=200 {
            let v = slider_to_melt_speed(pos);
            assert!((0.0..=2.0).contains(&v));
            assert_eq!(melt_speed_to_slider(v), pos);
        }

        // Frost vignette: 0..=100 -> 0.00..=1.00, default 30
        assert_eq!(frost_vignette_to_slider(0.30), 30);
        assert_eq!(frost_vignette_to_slider(-0.5), 0);
        assert_eq!(frost_vignette_to_slider(2.0), 100);
        assert_eq!(frost_vignette_to_slider(f32::NAN), 30);
        for pos in 0..=100 {
            let v = slider_to_frost_vignette(pos);
            assert!((0.0..=1.0).contains(&v));
            assert_eq!(frost_vignette_to_slider(v), pos);
        }
    }

    #[test]
    fn dark_theme_registry_value_classification_matches_windows_contract() {
        assert!(is_dark_theme_reg_value(Some(0)));
        assert!(!is_dark_theme_reg_value(Some(1)));
        assert!(!is_dark_theme_reg_value(Some(2)));
        assert!(!is_dark_theme_reg_value(None));
    }

    #[test]
    fn clamp_window_rect_keeps_in_bounds_and_recovers_off_monitor_windows() {
        let primary = Rect::new(0, 0, 1920, 1040);

        // Already inside work area: stays unchanged.
        let inside = Rect::new(200, 120, 720, 700);
        assert_eq!(clamp_window_rect_to_work_area(inside, primary), (200, 120));

        // Disconnected right-side monitor: clamped fully inside primary work area.
        let disconnected_right = Rect::new(2400, 150, 2920, 730);
        let (x, y) = clamp_window_rect_to_work_area(disconnected_right, primary);
        assert_eq!((x, y), (1920 - 520, 150));
        assert!(x >= primary.left && x + disconnected_right.width() <= primary.right);
        assert!(y >= primary.top && y + disconnected_right.height() <= primary.bottom);

        // Partially past bottom-right corner (e.g. taskbar overlap): pulled back into work area.
        let partial_br = Rect::new(1600, 700, 2120, 1280);
        let (x, y) = clamp_window_rect_to_work_area(partial_br, primary);
        assert_eq!((x, y), (1400, 460));
        assert!(x >= primary.left && x + partial_br.width() <= primary.right);
        assert!(y >= primary.top && y + partial_br.height() <= primary.bottom);

        // Negative-origin left monitor: off-left/off-top clamps to work area bounds.
        let left_monitor = Rect::new(-1920, 0, 0, 1040);
        let off_left = Rect::new(-2200, -100, -1680, 480);
        let (x, y) = clamp_window_rect_to_work_area(off_left, left_monitor);
        assert_eq!((x, y), (-1920, 0));
        assert!(left_monitor.contains(x, y));

        // Oversized window larger than work area pins top-left inside work area without panicking.
        let oversized = Rect::new(-400, 900, 1200, 1900);
        let small_work = Rect::new(100, 50, 900, 650);
        let (x, y) = clamp_window_rect_to_work_area(oversized, small_work);
        assert_eq!((x, y), (100, 50));
        assert!(small_work.contains(x, y));

        // Empty work area leaves coordinates untouched.
        let empty = Rect::new(100, 100, 100, 100);
        assert_eq!(clamp_window_rect_to_work_area(inside, empty), (200, 120));
    }

    #[test]
    fn fit_layout_dpi_keeps_fitting_monitors_and_compacts_short_work_areas() {
        // 1080p @ 200% DPI (192 DPI) with 500x458 logical client fits cleanly inside 1920x984 work area.
        assert_eq!(
            fit_layout_dpi_to_work_area(192, 1920, 984, 500, 458, 16, 60),
            192
        );
        // Portrait 768x1318 @ 200% DPI compacts width so client + non-client stays <= 768px.
        let fitted_portrait = fit_layout_dpi_to_work_area(192, 768, 1318, 500, 458, 16, 60);
        assert!((96..192).contains(&fitted_portrait));
        assert!(scale_dpi(500, fitted_portrait) + 16 <= 768);
        // 720p @ 150% DPI (144 DPI) short work area compacts height so client + non-client stays <= 672px.
        let fitted_720 = fit_layout_dpi_to_work_area(144, 1280, 672, 500, 458, 16, 48);
        assert!((96..144).contains(&fitted_720));
        assert!(scale_dpi(458, fitted_720) + 48 <= 672);
    }

    #[test]
    fn settings_window_clamps_back_to_primary_after_secondary_4k_unplug() {
        let primary_work = Rect::new(0, 0, 1920, 1040);
        let restored_from_4k = Rect::new(2500, 300, 3500, 1216);
        let (x, y) = clamp_window_rect_to_work_area(restored_from_4k, primary_work);
        assert!(x >= primary_work.left && x + restored_from_4k.width() <= primary_work.right);
        assert!(y >= primary_work.top && y + restored_from_4k.height() <= primary_work.bottom);

        let portrait_neg_work = Rect::new(-1080, 0, 0, 1880);
        let (px, py) = clamp_window_rect_to_work_area(restored_from_4k, portrait_neg_work);
        assert!(
            px >= portrait_neg_work.left
                && px + restored_from_4k.width() <= portrait_neg_work.right
        );
        assert!(
            py >= portrait_neg_work.top
                && py + restored_from_4k.height() <= portrait_neg_work.bottom
        );
    }

    #[test]
    fn preset_combo_selendok_resets_custom_without_double_firing_on_selchange() {
        use super::should_emit_preset_command;

        const SELCHANGE: u16 = 1;
        const SELENDOK: u16 = 9;
        const SELENDCANCEL: u16 = 10;

        // 1) Dropped dropdown: browsing via SELCHANGE is deferred (0 emits) until SELENDOK commits (1 emit).
        let mut pending = false;
        assert!(!should_emit_preset_command(
            SELCHANGE,
            SELCHANGE,
            SELENDOK,
            SELENDCANCEL,
            true,
            true,
            &mut pending
        ));
        assert!(pending);
        assert!(should_emit_preset_command(
            SELENDOK,
            SELCHANGE,
            SELENDOK,
            SELENDCANCEL,
            true,
            false,
            &mut pending
        ));
        assert!(!pending);

        // 2) Dropped dropdown: browsing via SELCHANGE then Escape/click-away (SELENDCANCEL) emits 0 commands!
        assert!(!should_emit_preset_command(
            SELCHANGE,
            SELCHANGE,
            SELENDOK,
            SELENDCANCEL,
            true,
            true,
            &mut pending
        ));
        assert!(pending);
        assert!(!should_emit_preset_command(
            SELENDCANCEL,
            SELCHANGE,
            SELENDOK,
            SELENDCANCEL,
            true,
            false,
            &mut pending
        ));
        assert!(!pending);

        // 3) Closed dropdown: arrow key sends SELCHANGE with is_dropped=false: emits immediately, SELENDOK no-op.
        assert!(should_emit_preset_command(
            SELCHANGE,
            SELCHANGE,
            SELENDOK,
            SELENDCANCEL,
            false,
            false,
            &mut pending
        ));
        assert!(!pending);
        assert!(!should_emit_preset_command(
            SELENDOK,
            SELCHANGE,
            SELENDOK,
            SELENDCANCEL,
            false,
            false,
            &mut pending
        ));

        // 4) Re-selecting already-active preset while Custom sends SELENDOK only: must fire!
        assert!(should_emit_preset_command(
            SELENDOK,
            SELCHANGE,
            SELENDOK,
            SELENDCANCEL,
            true,
            false,
            &mut pending
        ));
        assert!(!pending);

        // 5) Re-selecting already-active preset when NOT Custom: no-op.
        assert!(!should_emit_preset_command(
            SELENDOK,
            SELCHANGE,
            SELENDOK,
            SELENDCANCEL,
            false,
            false,
            &mut pending
        ));
    }

    #[cfg(windows)]
    #[test]
    fn settings_window_lifecycle_sync_and_visibility_work() {
        use std::ffi::c_void;
        use std::time::Instant;

        use wf_core::{AppConfig, Command};
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            CBN_SELENDCANCEL, CBN_SELENDOK, SendMessageW, WM_CLOSE, WM_COMMAND,
        };

        let _ = crate::init_dpi_awareness();
        let mut win = SettingsWindow::new(AppConfig::default())
            .expect("SettingsWindow::new should succeed on Windows");
        assert!(!win.is_visible());
        assert_eq!(win.dialog_hwnd_raw(), None);
        assert!(win.take_commands().is_empty());

        // Programmatic sync must not emit user commands.
        let updated = AppConfig {
            preset: WeatherPreset::WinterStorm,
            theme: WinterTheme::ArcticAurora,
            intensity: 0.78,
            wind: -0.25,
            flake_size: 1.55,
            snow_depth: 1.65,
            melt_speed: 0.75,
            frost_vignette: 0.45,
            startup_enabled: true,
            battery_mode: BatteryMode::PauseOnBattery,
            ..AppConfig::default()
        };
        assert!(!updated.matches_active_preset());
        win.sync_config(updated, true);
        assert!(win.take_commands().is_empty());

        win.show();
        assert!(win.is_visible());
        let raw_hwnd = win
            .dialog_hwnd_raw()
            .expect("visible settings window should expose dialog HWND");

        // Verify bottom-right [Close] button lies strictly inside the live client rectangle.
        // SAFETY: `raw_hwnd` is the live settings window and `GetDlgItem`/`ClientToScreen`/`GetWindowRect`
        // operate on valid handles and stack-allocated structs for this test scope.
        unsafe {
            use windows::Win32::Foundation::{POINT, RECT};
            use windows::Win32::Graphics::Gdi::ClientToScreen;
            use windows::Win32::UI::WindowsAndMessaging::{
                GetClientRect, GetDlgItem, GetWindowRect,
            };

            let dlg = HWND(raw_hwnd as *mut c_void);
            let mut client_rc = RECT::default();
            assert!(GetClientRect(dlg, &mut client_rc).is_ok());
            let mut client_origin = POINT { x: 0, y: 0 };
            assert!(ClientToScreen(dlg, &mut client_origin).as_bool());
            let close_btn = GetDlgItem(Some(dlg), 127).expect("ID_BTN_CLOSE child should exist");
            let mut btn_rc = RECT::default();
            assert!(GetWindowRect(close_btn, &mut btn_rc).is_ok());
            assert!(btn_rc.left >= client_origin.x);
            assert!(btn_rc.top >= client_origin.y);
            assert!(btn_rc.right <= client_origin.x + client_rc.right);
            assert!(btn_rc.bottom <= client_origin.y + client_rc.bottom);

            for feature_id in [130, 131, 132] {
                let child = GetDlgItem(Some(dlg), feature_id)
                    .expect("new feature checkbox child should exist");
                let mut chk_rc = RECT::default();
                assert!(GetWindowRect(child, &mut chk_rc).is_ok());
                assert!(chk_rc.left >= client_origin.x);
                assert!(chk_rc.top >= client_origin.y);
                assert!(chk_rc.right <= client_origin.x + client_rc.right);
                assert!(chk_rc.bottom <= client_origin.y + client_rc.bottom);
            }
        }

        // Canceling preset dropdown (CBN_SELENDCANCEL) after syncing emits zero commands.
        // SAFETY: `raw_hwnd` is the live settings window HWND for this test scope.
        unsafe {
            let _ = SendMessageW(
                HWND(raw_hwnd as *mut c_void),
                WM_COMMAND,
                Some(WPARAM(((CBN_SELENDCANCEL as usize) << 16) | 101)),
                Some(LPARAM(0)),
            );
        }
        assert!(win.take_commands().is_empty());

        // Re-selecting active preset while Custom (CBN_SELENDOK) emits Command::SetPreset.
        // SAFETY: `raw_hwnd` is the live settings window HWND for this test scope.
        unsafe {
            let _ = SendMessageW(
                HWND(raw_hwnd as *mut c_void),
                WM_COMMAND,
                Some(WPARAM(((CBN_SELENDOK as usize) << 16) | 101)),
                Some(LPARAM(0)),
            );
        }
        assert_eq!(
            win.take_commands(),
            vec![Command::SetPreset(WeatherPreset::WinterStorm)]
        );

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
