//! Hidden top-level tray icon host (NotifyIcon v4, weather preset, settings, pause, quit).

use wf_core::{Command, Rect, WeatherPreset, WindMode, WinterTheme};

/// User or desktop event delivered by [`TrayHost`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrayCommand {
    App(Command),
    DisplayChanged,
}

const MENU_TOGGLE_PAUSE: u32 = 1001;
const MENU_QUIT: u32 = 1002;
const MENU_CLEAR_SNOW: u32 = 1003;
const MENU_OPEN_SETTINGS: u32 = 1004;
const MENU_TRIGGER_SNOWPLOW: u32 = 1005;
const MENU_TRIGGER_SNOWMAN: u32 = 1006;
const MENU_SHAKE_ALL_SNOW: u32 = 1007;
const MENU_OPEN_RELEASE_PAGE: u32 = 1008;
const MENU_CHECK_UPDATES: u32 = 1009;
const MENU_AUTO_UPDATE_ON: u32 = 1010;
const MENU_AUTO_UPDATE_OFF: u32 = 1011;
const MENU_PRESET_LIGHT_FLURRY: u32 = 1101;
const MENU_PRESET_GENTLE_SNOW: u32 = 1102;
const MENU_PRESET_WINTER_STORM: u32 = 1103;
const MENU_PRESET_BLIZZARD: u32 = 1104;
const MENU_THEME_CLASSIC_FROST: u32 = 1201;
const MENU_THEME_ARCTIC_AURORA: u32 = 1202;
const MENU_THEME_MOONLIT_SILVER: u32 = 1203;
const MENU_THEME_COZY_HEARTH: u32 = 1204;
const MENU_THEME_HOLIDAY_SPARKLE: u32 = 1205;
const MENU_WIND_MODE_CALM: u32 = 1301;
const MENU_WIND_MODE_STEADY: u32 = 1302;
const MENU_WIND_MODE_GUSTY: u32 = 1303;
const MENU_WIND_MODE_SWIRLING: u32 = 1304;

/// Decodes a tray context menu item ID into a canonical [`Command`].
pub const fn decode_menu_command(menu_id: u32) -> Option<Command> {
    match menu_id {
        MENU_TOGGLE_PAUSE => Some(Command::TogglePause),
        MENU_QUIT => Some(Command::Quit),
        MENU_CLEAR_SNOW => Some(Command::ClearSnow),
        MENU_OPEN_SETTINGS => Some(Command::OpenSettings),
        MENU_TRIGGER_SNOWPLOW => Some(Command::TriggerSnowplow),
        MENU_TRIGGER_SNOWMAN => Some(Command::TriggerSnowman),
        MENU_SHAKE_ALL_SNOW => Some(Command::ShakeAllSnow),
        MENU_OPEN_RELEASE_PAGE => Some(Command::OpenReleasePage),
        MENU_CHECK_UPDATES => Some(Command::CheckForUpdates),
        MENU_AUTO_UPDATE_ON => Some(Command::SetAutoUpdateCheckEnabled(true)),
        MENU_AUTO_UPDATE_OFF => Some(Command::SetAutoUpdateCheckEnabled(false)),
        MENU_PRESET_LIGHT_FLURRY => Some(Command::SetPreset(WeatherPreset::LightFlurry)),
        MENU_PRESET_GENTLE_SNOW => Some(Command::SetPreset(WeatherPreset::GentleSnow)),
        MENU_PRESET_WINTER_STORM => Some(Command::SetPreset(WeatherPreset::WinterStorm)),
        MENU_PRESET_BLIZZARD => Some(Command::SetPreset(WeatherPreset::Blizzard)),
        MENU_THEME_CLASSIC_FROST => Some(Command::SetTheme(WinterTheme::ClassicFrost)),
        MENU_THEME_ARCTIC_AURORA => Some(Command::SetTheme(WinterTheme::ArcticAurora)),
        MENU_THEME_MOONLIT_SILVER => Some(Command::SetTheme(WinterTheme::MoonlitSilver)),
        MENU_THEME_COZY_HEARTH => Some(Command::SetTheme(WinterTheme::CozyHearth)),
        MENU_THEME_HOLIDAY_SPARKLE => Some(Command::SetTheme(WinterTheme::HolidaySparkle)),
        MENU_WIND_MODE_CALM => Some(Command::SetWindMode(WindMode::Calm)),
        MENU_WIND_MODE_STEADY => Some(Command::SetWindMode(WindMode::Steady)),
        MENU_WIND_MODE_GUSTY => Some(Command::SetWindMode(WindMode::Gusty)),
        MENU_WIND_MODE_SWIRLING => Some(Command::SetWindMode(WindMode::Swirling)),
        _ => None,
    }
}

/// Decodes a `NOTIFYICON_VERSION_4` `lParam` callback event (`LOWORD(lParam)`).
pub const fn decode_tray_event(lparam: isize) -> u32 {
    (lparam as usize & 0xFFFF) as u32
}

const TRAY_EVENT_CONTEXTMENU: u32 = 0x007B;
const TRAY_EVENT_NIN_SELECT: u32 = 0x0400;
const TRAY_EVENT_NIN_KEYSELECT: u32 = 0x0401;
const TRAY_EVENT_NIN_BALLOONUSERCLICK: u32 = 0x0405;

/// Returns `true` for `NOTIFYICON_VERSION_4` events that should open the tray menu.
///
/// Excludes `WM_RBUTTONUP` so a right-click gesture does not open the popup twice when
/// Explorer delivers `WM_RBUTTONUP` followed by `WM_CONTEXTMENU`.
pub const fn is_menu_trigger_event(event: u32) -> bool {
    matches!(
        event,
        TRAY_EVENT_CONTEXTMENU | TRAY_EVENT_NIN_SELECT | TRAY_EVENT_NIN_KEYSELECT
    )
}

/// Returns `true` when the user clicked an active tray balloon toast notification.
pub const fn is_balloon_click_event(event: u32) -> bool {
    event == TRAY_EVENT_NIN_BALLOONUSERCLICK
}

/// Chooses the popup menu anchor point in signed screen coordinates.
///
/// Uses `cursor` when it falls inside `icon_rect` (mouse click on the icon);
/// otherwise anchors at the tray icon rect's top-center (keyboard activation),
/// falling back to `cursor` or `(0, 0)` only when no icon rect is available.
pub fn choose_menu_anchor(icon_rect: Option<Rect>, cursor: Option<(i32, i32)>) -> (i32, i32) {
    if let Some(rect) = icon_rect.filter(|r| !r.is_empty()) {
        if let Some((cx, cy)) = cursor
            && rect.contains(cx, cy)
        {
            return (cx, cy);
        }
        let center_x = rect.left + (rect.width() / 2);
        return (center_x, rect.top);
    }
    cursor.unwrap_or((0, 0))
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::sync::Once;
    use std::time::{Duration, Instant};

    use wf_core::{AppConfig, Command, Rect, WeatherPreset, WindMode, WinterTheme};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_RESPECT_QUIET_TIME,
        NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS, NIM_SETVERSION, NOTIFYICON_VERSION_4,
        NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CREATESTRUCTW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
        DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, EndMenu, GWLP_USERDATA,
        GetCursorPos, GetWindowLongPtrW, HICON, ICONINFO, MF_CHECKED, MF_POPUP, MF_SEPARATOR,
        MF_STRING, MF_UNCHECKED, PostMessageW, PostQuitMessage, RegisterClassExW,
        RegisterWindowMessageW, SetForegroundWindow, SetWindowLongPtrW, TPM_NONOTIFY,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_CLOSE, WM_DISPLAYCHANGE,
        WM_DPICHANGED, WM_ENDSESSION, WM_NCCREATE, WM_NULL, WM_QUERYENDSESSION, WNDCLASSEXW,
        WS_POPUP,
    };
    use windows::core::{PCWSTR, w};

    use super::{
        MENU_AUTO_UPDATE_OFF, MENU_AUTO_UPDATE_ON, MENU_CHECK_UPDATES, MENU_CLEAR_SNOW,
        MENU_OPEN_RELEASE_PAGE, MENU_OPEN_SETTINGS, MENU_PRESET_BLIZZARD, MENU_PRESET_GENTLE_SNOW,
        MENU_PRESET_LIGHT_FLURRY, MENU_PRESET_WINTER_STORM, MENU_QUIT, MENU_SHAKE_ALL_SNOW,
        MENU_THEME_ARCTIC_AURORA, MENU_THEME_CLASSIC_FROST, MENU_THEME_COZY_HEARTH,
        MENU_THEME_HOLIDAY_SPARKLE, MENU_THEME_MOONLIT_SILVER, MENU_TOGGLE_PAUSE,
        MENU_TRIGGER_SNOWMAN, MENU_TRIGGER_SNOWPLOW, MENU_WIND_MODE_CALM, MENU_WIND_MODE_GUSTY,
        MENU_WIND_MODE_STEADY, MENU_WIND_MODE_SWIRLING, TrayCommand, choose_menu_anchor,
        decode_menu_command, decode_tray_event, is_balloon_click_event, is_menu_trigger_event,
    };
    use crate::error::Win32Error;

    const TRAY_CLASS_NAME: PCWSTR = w!("WindowFrostTrayOwnerClass");
    const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
    const TRAY_ICON_ID: u32 = 1;
    const REREGISTER_RETRY_INTERVAL: Duration = Duration::from_millis(500);

    static REGISTER_TRAY_CLASS: Once = Once::new();

    struct TrayState {
        commands: Vec<TrayCommand>,
        paused: bool,
        active_preset: WeatherPreset,
        preset_is_custom: bool,
        active_theme: WinterTheme,
        active_wind_mode: WindMode,
        auto_update_check_enabled: bool,
        available_update: Option<String>,
        balloon_opens_releases: bool,
        menu_open: bool,
        menu_completed: bool,
        needs_reregister: bool,
        last_reregister_attempt: Option<Instant>,
        taskbar_created_msg: u32,
        icon: HICON,
    }

    const fn preset_menu_id(preset: WeatherPreset) -> u32 {
        match preset {
            WeatherPreset::LightFlurry => MENU_PRESET_LIGHT_FLURRY,
            WeatherPreset::GentleSnow => MENU_PRESET_GENTLE_SNOW,
            WeatherPreset::WinterStorm => MENU_PRESET_WINTER_STORM,
            WeatherPreset::Blizzard => MENU_PRESET_BLIZZARD,
        }
    }

    const fn theme_menu_id(theme: WinterTheme) -> u32 {
        match theme {
            WinterTheme::ClassicFrost => MENU_THEME_CLASSIC_FROST,
            WinterTheme::ArcticAurora => MENU_THEME_ARCTIC_AURORA,
            WinterTheme::MoonlitSilver => MENU_THEME_MOONLIT_SILVER,
            WinterTheme::CozyHearth => MENU_THEME_COZY_HEARTH,
            WinterTheme::HolidaySparkle => MENU_THEME_HOLIDAY_SPARKLE,
        }
    }

    const fn wind_mode_menu_id(mode: WindMode) -> u32 {
        match mode {
            WindMode::Calm => MENU_WIND_MODE_CALM,
            WindMode::Steady => MENU_WIND_MODE_STEADY,
            WindMode::Gusty => MENU_WIND_MODE_GUSTY,
            WindMode::Swirling => MENU_WIND_MODE_SWIRLING,
        }
    }

    fn to_wide_null(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct MenuOpenGuard<'a>(&'a RefCell<TrayState>);

    impl Drop for MenuOpenGuard<'_> {
        fn drop(&mut self) {
            let mut st = self.0.borrow_mut();
            st.menu_open = false;
            st.menu_completed = true;
        }
    }

    fn format_tray_tip(paused: bool, available_update: Option<&str>) -> String {
        match (paused, available_update) {
            (true, _) => "Window Frost (Paused)".to_string(),
            (false, Some(tag)) => format!("Window Frost - Update {tag} available"),
            (false, None) => "Window Frost".to_string(),
        }
    }

    fn build_full_nid(hwnd: HWND, icon: HICON, paused: bool) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: WM_TRAY_CALLBACK,
            hIcon: icon,
            ..Default::default()
        };
        let tip = format_tray_tip(paused, None);
        copy_wide_into(&mut nid.szTip, &tip);
        nid
    }

    fn add_tray_icon(hwnd: HWND, icon: HICON, paused: bool) -> Result<(), Win32Error> {
        let mut nid = build_full_nid(hwnd, icon, paused);
        // SAFETY: `nid` has valid `cbSize`, null-terminated UTF-16 `szTip`, and live `hwnd`/`icon`.
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() } {
            return Err(Win32Error::last_error("Shell_NotifyIconW(NIM_ADD) failed"));
        }
        nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // SAFETY: `nid` identifies the tray icon just registered on `hwnd` via `NIM_ADD`.
        if !unsafe { Shell_NotifyIconW(NIM_SETVERSION, &nid).as_bool() } {
            let err = Win32Error::last_error("Shell_NotifyIconW(NIM_SETVERSION) failed");
            // SAFETY: Roll back the registered tray icon on `hwnd` after `NIM_SETVERSION` failure.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            return Err(err);
        }
        Ok(())
    }

    fn update_tray_tip(hwnd: HWND, paused: bool, available_update: Option<&str>) {
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_TIP | NIF_SHOWTIP,
            ..Default::default()
        };
        let tip = format_tray_tip(paused, available_update);
        copy_wide_into(&mut nid.szTip, &tip);
        // SAFETY: `nid` has valid `cbSize`, live owner `hwnd`, and null-terminated UTF-16 `szTip`.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn resolve_menu_anchor(hwnd: HWND) -> POINT {
        let ident = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            ..Default::default()
        };
        // SAFETY: `ident` has `cbSize = size_of::<NOTIFYICONIDENTIFIER>()` and identifies `hwnd`'s tray icon.
        let icon_rect = unsafe { Shell_NotifyIconGetRect(&ident) }
            .ok()
            .map(|r| Rect::new(r.left, r.top, r.right, r.bottom));

        let mut cursor_pt = POINT::default();
        // SAFETY: `cursor_pt` is a valid mutable stack `POINT` for the call duration.
        let cursor = if unsafe { GetCursorPos(&mut cursor_pt).is_ok() } {
            Some((cursor_pt.x, cursor_pt.y))
        } else {
            None
        };

        let (x, y) = choose_menu_anchor(icon_rect, cursor);
        POINT { x, y }
    }

    fn show_menu(hwnd: HWND, cell: &RefCell<TrayState>) {
        let (
            paused,
            active_preset,
            preset_is_custom,
            active_theme,
            active_wind_mode,
            auto_update_check_enabled,
            available_update,
        ) = {
            let mut st = cell.borrow_mut();
            if st.menu_open {
                return;
            }
            st.menu_open = true;
            (
                st.paused,
                st.active_preset,
                st.preset_is_custom,
                st.active_theme,
                st.active_wind_mode,
                st.auto_update_check_enabled,
                st.available_update.clone(),
            )
        };
        let _guard = MenuOpenGuard(cell);

        let anchor = resolve_menu_anchor(hwnd);
        // SAFETY: `CreatePopupMenu` allocates an `HMENU` owned by the current thread.
        if let Ok(menu) = unsafe { CreatePopupMenu() } {
            if let Some(tag) = available_update.as_deref() {
                let dl_w = to_wide_null(&format!("Download Update ({tag})..."));
                // SAFETY: `menu` is valid and `dl_w` is null-terminated UTF-16.
                unsafe {
                    let _ = AppendMenuW(
                        menu,
                        MF_STRING,
                        MENU_OPEN_RELEASE_PAGE as usize,
                        PCWSTR(dl_w.as_ptr()),
                    );
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
            }
            // SAFETY: `CreatePopupMenu` creates the Weather Preset submenu.
            if let Ok(preset_menu) = unsafe { CreatePopupMenu() } {
                for preset in WeatherPreset::ALL {
                    let flags = MF_STRING
                        | if preset == active_preset && !preset_is_custom {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        };
                    let label_w = to_wide_null(preset.label());
                    // SAFETY: `preset_menu` is valid and `label_w` is null-terminated UTF-16.
                    unsafe {
                        let _ = AppendMenuW(
                            preset_menu,
                            flags,
                            preset_menu_id(preset) as usize,
                            PCWSTR(label_w.as_ptr()),
                        );
                    }
                }
                let preset_menu_title = if preset_is_custom {
                    w!("Weather Preset (Custom)")
                } else {
                    w!("Weather Preset")
                };
                // SAFETY: `menu` and `preset_menu` are valid popup menus on this thread.
                let attached = unsafe {
                    AppendMenuW(menu, MF_POPUP, preset_menu.0 as usize, preset_menu_title)
                };
                if attached.is_err() {
                    // SAFETY: `preset_menu` was not attached to `menu`, so destroy it to avoid leaking.
                    unsafe {
                        let _ = DestroyMenu(preset_menu);
                    }
                }
            }

            // SAFETY: `CreatePopupMenu` creates the Winter Theme submenu.
            if let Ok(theme_menu) = unsafe { CreatePopupMenu() } {
                for theme in WinterTheme::ALL {
                    let flags = MF_STRING
                        | if theme == active_theme {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        };
                    let label_w = to_wide_null(theme.label());
                    // SAFETY: `theme_menu` is valid and `label_w` is null-terminated UTF-16.
                    unsafe {
                        let _ = AppendMenuW(
                            theme_menu,
                            flags,
                            theme_menu_id(theme) as usize,
                            PCWSTR(label_w.as_ptr()),
                        );
                    }
                }
                // SAFETY: `menu` and `theme_menu` are valid popup menus on this thread.
                let attached = unsafe {
                    AppendMenuW(menu, MF_POPUP, theme_menu.0 as usize, w!("Winter Theme"))
                };
                if attached.is_err() {
                    // SAFETY: `theme_menu` was not attached to `menu`, so destroy it to avoid leaking.
                    unsafe {
                        let _ = DestroyMenu(theme_menu);
                    }
                }
            }

            // SAFETY: `CreatePopupMenu` creates the Wind Mode submenu.
            if let Ok(wind_menu) = unsafe { CreatePopupMenu() } {
                for mode in WindMode::ALL {
                    let flags = MF_STRING
                        | if mode == active_wind_mode {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        };
                    let label_w = to_wide_null(mode.label());
                    // SAFETY: `wind_menu` is valid and `label_w` is null-terminated UTF-16.
                    unsafe {
                        let _ = AppendMenuW(
                            wind_menu,
                            flags,
                            wind_mode_menu_id(mode) as usize,
                            PCWSTR(label_w.as_ptr()),
                        );
                    }
                }
                // SAFETY: `menu` and `wind_menu` are valid popup menus on this thread.
                let attached =
                    unsafe { AppendMenuW(menu, MF_POPUP, wind_menu.0 as usize, w!("Wind Mode")) };
                if attached.is_err() {
                    // SAFETY: `wind_menu` was not attached to `menu`, so destroy it to avoid leaking.
                    unsafe {
                        let _ = DestroyMenu(wind_menu);
                    }
                }
            }

            let toggle_label = if paused {
                w!("Resume Snowfall")
            } else {
                w!("Pause Snowfall")
            };
            // SAFETY: `menu` is a valid popup menu and `hwnd` is our tray owner window.
            unsafe {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    MENU_TRIGGER_SNOWPLOW as usize,
                    w!("Send Snowplow"),
                );
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    MENU_TRIGGER_SNOWMAN as usize,
                    w!("Build Snowman"),
                );
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    MENU_SHAKE_ALL_SNOW as usize,
                    w!("Shake All Snow"),
                );
                let _ = AppendMenuW(menu, MF_STRING, MENU_CLEAR_SNOW as usize, w!("Clear Snow"));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let auto_update_flags = MF_STRING
                    | if auto_update_check_enabled {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    };
                let auto_update_id = if auto_update_check_enabled {
                    MENU_AUTO_UPDATE_OFF
                } else {
                    MENU_AUTO_UPDATE_ON
                };
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    MENU_OPEN_SETTINGS as usize,
                    w!("Settings..."),
                );
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    MENU_CHECK_UPDATES as usize,
                    w!("Check for Updates..."),
                );
                let _ = AppendMenuW(
                    menu,
                    auto_update_flags,
                    auto_update_id as usize,
                    w!("Auto-Check for Updates"),
                );
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    MENU_OPEN_RELEASE_PAGE as usize,
                    w!("Releases Page..."),
                );
                let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE_PAUSE as usize, toggle_label);
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT as usize, w!("Quit Window Frost"));
                let _ = SetForegroundWindow(hwnd);
            }

            // SAFETY: `menu` and `hwnd` are valid; `TPM_RETURNCMD` returns the chosen ID synchronously.
            let selected = unsafe {
                TrackPopupMenuEx(
                    menu,
                    (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON).0,
                    anchor.x,
                    anchor.y,
                    hwnd,
                    None,
                )
            };

            // SAFETY: `DestroyMenu` frees `menu` and any attached submenus; `WM_NULL` clears menu focus.
            unsafe {
                let _ = DestroyMenu(menu);
                let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            }

            let nid_focus = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            // SAFETY: `nid_focus` identifies our registered tray icon.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_SETFOCUS, &nid_focus);
            }

            if let Some(cmd) = decode_menu_command(selected.0 as u32) {
                let mut st = cell.borrow_mut();
                match cmd {
                    Command::SetPreset(preset) => {
                        st.active_preset = preset;
                        st.preset_is_custom = false;
                        st.active_wind_mode = preset.default_wind_mode();
                    }
                    Command::SetTheme(theme) => st.active_theme = theme,
                    Command::SetWindMode(mode) => st.active_wind_mode = mode,
                    Command::SetAutoUpdateCheckEnabled(enabled) => {
                        st.auto_update_check_enabled = enabled;
                    }
                    _ => {}
                }
                st.commands.push(TrayCommand::App(cmd));
            }
        }
    }

    unsafe extern "system" fn tray_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_NCCREATE {
            // SAFETY: During `WM_NCCREATE`, Win32 passes a valid `CREATESTRUCTW` pointer in `lparam`.
            let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
            // SAFETY: `hwnd` is the tray owner window being created; `lpCreateParams` holds `state_ptr`.
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize) };
            // SAFETY: Forwarding `WM_NCCREATE` with Win32-supplied arguments to `DefWindowProcW`.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }

        // SAFETY: `hwnd` is a `TrayHost` window whose `GWLP_USERDATA` holds 0 or `state_ptr`.
        let cell_ptr =
            unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<TrayState>;
        if cell_ptr.is_null() {
            // SAFETY: `GWLP_USERDATA` is null; forward message arguments to `DefWindowProcW`.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        // SAFETY: `cell_ptr` points to the heap-allocated `RefCell<TrayState>` kept alive until
        // `TrayHost::drop` clears `GWLP_USERDATA` and destroys `hwnd` on this UI thread.
        let cell = unsafe { &*cell_ptr };

        let taskbar_created_msg = cell.borrow().taskbar_created_msg;
        if msg == taskbar_created_msg && taskbar_created_msg != 0 {
            let mut st = cell.borrow_mut();
            st.needs_reregister = true;
            st.last_reregister_attempt = None;
            return LRESULT(0);
        }

        match msg {
            WM_TRAY_CALLBACK => {
                let event = decode_tray_event(lparam.0);
                if is_menu_trigger_event(event) {
                    show_menu(hwnd, cell);
                } else if is_balloon_click_event(event) {
                    let mut st = cell.borrow_mut();
                    if st.balloon_opens_releases {
                        st.balloon_opens_releases = false;
                        st.commands.push(TrayCommand::App(Command::OpenReleasePage));
                    }
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                cell.borrow_mut().commands.push(TrayCommand::DisplayChanged);
                // SAFETY: `hwnd` and message arguments are valid for default display/DPI handling.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CLOSE => {
                let menu_open = {
                    let mut st = cell.borrow_mut();
                    st.commands.push(TrayCommand::App(Command::Quit));
                    st.menu_open
                };
                if menu_open {
                    // SAFETY: `EndMenu` cancels any active modal menu on this thread.
                    unsafe {
                        let _ = EndMenu();
                    }
                }
                // SAFETY: `PostQuitMessage` posts `WM_QUIT` to the thread message queue.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            WM_QUERYENDSESSION => LRESULT(1),
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    let menu_open = {
                        let mut st = cell.borrow_mut();
                        st.commands.push(TrayCommand::App(Command::Quit));
                        st.needs_reregister = false;
                        st.menu_open
                    };
                    if menu_open {
                        // SAFETY: `EndMenu` cancels any active modal menu on this thread.
                        unsafe {
                            let _ = EndMenu();
                        }
                    }
                    let nid = NOTIFYICONDATAW {
                        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                        hWnd: hwnd,
                        uID: TRAY_ICON_ID,
                        ..Default::default()
                    };
                    // SAFETY: `nid` identifies our registered tray icon and posts `WM_QUIT`.
                    unsafe {
                        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                        PostQuitMessage(0);
                    }
                }
                LRESULT(0)
            }
            // SAFETY: Forward unhandled window messages for `hwnd` to `DefWindowProcW`.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn ensure_tray_class() -> Result<HINSTANCE, Win32Error> {
        // SAFETY: Passing `None` queries the current process executable module handle.
        let hmodule = unsafe { GetModuleHandleW(None) }
            .map_err(|e| Win32Error::from_windows("GetModuleHandleW(tray) failed", e))?;
        let hinstance = HINSTANCE(hmodule.0);

        let mut reg_ok = true;
        REGISTER_TRAY_CLASS.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(tray_wndproc),
                hInstance: hinstance,
                lpszClassName: TRAY_CLASS_NAME,
                ..Default::default()
            };
            // SAFETY: `wc` has valid `cbSize`, static `TRAY_CLASS_NAME`, `tray_wndproc`, and
            // valid `hinstance`; guarded by `REGISTER_TRAY_CLASS` `Once`.
            if unsafe { RegisterClassExW(&wc) } == 0 {
                reg_ok = false;
            }
        });

        if !reg_ok {
            return Err(Win32Error::last_error("RegisterClassExW(tray) failed"));
        }
        Ok(hinstance)
    }

    fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
        let abx = bx - ax;
        let aby = by - ay;
        let len_sq = abx * abx + aby * aby;
        if len_sq <= f32::EPSILON {
            let dx = px - ax;
            let dy = py - ay;
            return (dx * dx + dy * dy).sqrt();
        }
        let t = (((px - ax) * abx + (py - ay) * aby) / len_sq).clamp(0.0, 1.0);
        let cx = ax + abx * t;
        let cy = ay + aby * t;
        let dx = px - cx;
        let dy = py - cy;
        (dx * dx + dy * dy).sqrt()
    }

    /// Creates an original 32x32 anti-aliased 6-pointed frost crystal `HICON` programmatically.
    pub(crate) fn create_frost_icon() -> Result<HICON, Win32Error> {
        const SIZE: i32 = 32;
        // SAFETY: Passing `None` creates a screen-compatible memory DC owned by this function.
        let mem_dc = unsafe { CreateCompatibleDC(None) };
        if mem_dc.0.is_null() {
            return Err(Win32Error::last_error("CreateCompatibleDC(icon) failed"));
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut raw_bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: `mem_dc` is valid, `bmi` describes a 32x32 32bpp top-down DIB, and `raw_bits`
        // receives the allocated DIB buffer pointer.
        let color_bmp: HBITMAP = match unsafe {
            CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut raw_bits, None, 0)
        } {
            Ok(bmp) => bmp,
            Err(e) => {
                // SAFETY: `mem_dc` is an owned DC cleaned up on `CreateDIBSection` failure.
                unsafe {
                    let _ = DeleteDC(mem_dc);
                }
                return Err(Win32Error::from_windows("CreateDIBSection(icon) failed", e));
            }
        };

        if raw_bits.is_null() {
            // SAFETY: `color_bmp` and `mem_dc` are owned handles cleaned up when `raw_bits` is null.
            unsafe {
                let _ = DeleteObject(color_bmp.into());
                let _ = DeleteDC(mem_dc);
            }
            return Err(Win32Error::new(
                "CreateDIBSection(icon)",
                "returned null bits pointer",
            ));
        }

        // SAFETY: `CreateDIBSection` succeeded with non-null `raw_bits` for a 32x32 32bpp DIB
        // (`32 * 32 * 4` bytes), exclusively accessed here while `color_bmp` is alive.
        let pixels = unsafe {
            std::slice::from_raw_parts_mut(raw_bits.cast::<u8>(), (SIZE * SIZE * 4) as usize)
        };
        let sector = std::f32::consts::FRAC_PI_3;
        let half_sector = std::f32::consts::FRAC_PI_6;
        for y in 0..SIZE {
            for x in 0..SIZE {
                let dx = (x as f32 + 0.5) - 16.0;
                let dy = (y as f32 + 0.5) - 16.0;
                let r = (dx * dx + dy * dy).sqrt();
                let a = (dy.atan2(dx).rem_euclid(sector) - half_sector).abs();
                let u = r * a.cos();
                let v = r * a.sin();

                let d_arm = dist_to_segment(u, v, 0.0, 0.0, 13.4, 0.0) - 1.12;
                let d_inner_branch = dist_to_segment(u, v, 5.1, 0.0, 7.5, 4.1) - 0.85;
                let d_outer_branch = dist_to_segment(u, v, 8.9, 0.0, 10.9, 3.4) - 0.80;
                let d_core = (u * 0.866_025_4 + v * 0.5) - 2.65;

                let sdf = d_arm.min(d_inner_branch).min(d_outer_branch).min(d_core);
                let cov = (0.75 - sdf).clamp(0.0, 1.0);
                let alpha = (cov * 255.0).round() as u8;
                let tip_t = (r / 14.0).clamp(0.0, 1.0);
                let idx = ((y * SIZE + x) * 4) as usize;
                // BGRA ice-white crystal with crisp pale-cyan tips
                pixels[idx] = 255;
                pixels[idx + 1] = (248.0 - tip_t * 14.0).round() as u8;
                pixels[idx + 2] = (234.0 - tip_t * 32.0).round() as u8;
                pixels[idx + 3] = alpha;
            }
        }

        let mask_bits = [0u8; 128]; // 32x32 monochrome mask (4 bytes stride * 32 rows)
        // SAFETY: `mask_bits` is a 128-byte array matching a 32x32 1bpp mask (4-byte stride * 32 rows).
        let mask_bmp = unsafe { CreateBitmap(SIZE, SIZE, 1, 1, Some(mask_bits.as_ptr().cast())) };
        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        // SAFETY: `icon_info` holds valid `mask_bmp` and `color_bmp` handles for the call duration.
        let icon = unsafe { CreateIconIndirect(&icon_info) };

        // SAFETY: `mask_bmp`, `color_bmp`, and `mem_dc` are owned by this function and unused after `CreateIconIndirect`.
        unsafe {
            if !mask_bmp.0.is_null() {
                let _ = DeleteObject(mask_bmp.into());
            }
            let _ = DeleteObject(color_bmp.into());
            let _ = DeleteDC(mem_dc);
        }

        icon.map_err(|e| Win32Error::from_windows("CreateIconIndirect failed", e))
    }

    fn copy_wide_into(dst: &mut [u16], text: &str) {
        dst.fill(0);
        let max_units = dst.len().saturating_sub(1);
        for (slot, unit) in dst.iter_mut().take(max_units).zip(text.encode_utf16()) {
            *slot = unit;
        }
    }

    /// Hidden top-level owner window managing the Windows system tray icon and menu.
    pub struct TrayHost {
        hwnd: HWND,
        state: *mut RefCell<TrayState>,
    }

    impl TrayHost {
        /// Creates the hidden top-level owner window and registers the tray icon.
        pub fn new() -> Result<Self, Win32Error> {
            let hinstance = ensure_tray_class()?;
            // SAFETY: `w!("TaskbarCreated")` is a static null-terminated UTF-16 string literal.
            let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
            let icon = create_frost_icon()?;
            let state_ptr: *mut RefCell<TrayState> =
                Box::into_raw(Box::new(RefCell::new(TrayState {
                    commands: Vec::new(),
                    paused: false,
                    active_preset: WeatherPreset::default(),
                    preset_is_custom: false,
                    active_theme: WinterTheme::default(),
                    active_wind_mode: WindMode::default(),
                    auto_update_check_enabled: true,
                    available_update: None,
                    balloon_opens_releases: false,
                    menu_open: false,
                    menu_completed: false,
                    needs_reregister: false,
                    last_reregister_attempt: None,
                    taskbar_created_msg,
                    icon,
                })));

            // Hidden top-level window (NOT HWND_MESSAGE) so broadcasts like TaskbarCreated arrive.
            // SAFETY: `TRAY_CLASS_NAME` is registered, `hinstance` is valid, and `state_ptr` is a
            // valid heap allocation passed as `lpCreateParams` for `WM_NCCREATE`.
            let hwnd = unsafe {
                CreateWindowExW(
                    Default::default(),
                    TRAY_CLASS_NAME,
                    w!("Window Frost Tray"),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(hinstance),
                    Some(state_ptr.cast::<c_void>()),
                )
            }
            .map_err(|e| {
                // SAFETY: `CreateWindowExW` failed so no `HWND` references `state_ptr`; `icon` and
                // `state_ptr` are uniquely owned and freed here.
                unsafe {
                    let _ = DestroyIcon(icon);
                    drop(Box::from_raw(state_ptr));
                }
                Win32Error::from_windows("CreateWindowExW(tray) failed", e)
            })?;

            if let Err(err) = add_tray_icon(hwnd, icon, false) {
                // SAFETY: `GWLP_USERDATA` is cleared before destroying `hwnd` on the creating
                // thread, after which `icon` and `state_ptr` have no remaining references.
                unsafe {
                    let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    let _ = DestroyWindow(hwnd);
                    let _ = DestroyIcon(icon);
                    drop(Box::from_raw(state_ptr));
                }
                return Err(err);
            }

            Ok(Self {
                hwnd,
                state: state_ptr,
            })
        }

        /// Drains pending tray and display commands.
        pub fn take_commands(&mut self) -> Vec<TrayCommand> {
            if self.state.is_null() {
                return Vec::new();
            }
            // SAFETY: `self.state` is non-null and remains valid for `&mut self` until `TrayHost::drop` on this UI thread.
            let cell = unsafe { &*self.state };
            std::mem::take(&mut cell.borrow_mut().commands)
        }

        /// Returns and clears whether a modal tray menu session completed since the last check.
        pub fn take_menu_activity(&mut self) -> bool {
            if self.state.is_null() {
                return false;
            }
            // SAFETY: `self.state` is non-null and remains valid for `&mut self` until `TrayHost::drop` on this UI thread.
            let cell = unsafe { &*self.state };
            let mut st = cell.borrow_mut();
            std::mem::take(&mut st.menu_completed)
        }

        /// Retries deferred `TaskbarCreated` icon registration outside the window procedure.
        pub fn maintain(&mut self) {
            if self.state.is_null() {
                return;
            }
            let now = Instant::now();
            let attempt = {
                // SAFETY: `self.state` is non-null and remains valid for `&mut self` until `TrayHost::drop` on this UI thread.
                let cell = unsafe { &*self.state };
                let mut st = cell.borrow_mut();
                if !st.needs_reregister {
                    return;
                }
                if let Some(last) = st.last_reregister_attempt
                    && now.saturating_duration_since(last) < REREGISTER_RETRY_INTERVAL
                {
                    return;
                }
                st.last_reregister_attempt = Some(now);
                (st.icon, st.paused)
            };

            if add_tray_icon(self.hwnd, attempt.0, attempt.1).is_ok() {
                // SAFETY: `self.state` is non-null and remains valid until `TrayHost::drop` on this UI thread.
                let cell = unsafe { &*self.state };
                let mut st = cell.borrow_mut();
                st.needs_reregister = false;
                st.last_reregister_attempt = None;
            }
        }

        /// Updates the tray tooltip and menu pause/resume state.
        pub fn set_paused(&mut self, paused: bool) {
            if self.state.is_null() {
                return;
            }
            let available = {
                // SAFETY: `self.state` remains valid until `TrayHost::drop`.
                let cell = unsafe { &*self.state };
                let mut st = cell.borrow_mut();
                st.paused = paused;
                st.available_update.clone()
            };
            update_tray_tip(self.hwnd, paused, available.as_deref());
        }

        /// Stores the latest available release tag and updates the tray tooltip.
        pub fn set_available_update(&mut self, tag: Option<&str>) {
            if self.state.is_null() {
                return;
            }
            let paused = {
                // SAFETY: `self.state` remains valid until `TrayHost::drop`.
                let cell = unsafe { &*self.state };
                let mut st = cell.borrow_mut();
                st.available_update = tag.map(ToOwned::to_owned);
                st.paused
            };
            update_tray_tip(self.hwnd, paused, tag);
        }

        /// Displays a Windows tray balloon/toast notification from the tray icon.
        pub fn show_notification(&mut self, title: &str, body: &str, open_releases_on_click: bool) {
            if self.state.is_null() {
                return;
            }
            {
                // SAFETY: `self.state` remains valid until `TrayHost::drop`.
                let cell = unsafe { &*self.state };
                cell.borrow_mut().balloon_opens_releases = open_releases_on_click;
            }
            let mut nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ICON_ID,
                uFlags: NIF_INFO,
                dwInfoFlags: NIIF_INFO | NIIF_RESPECT_QUIET_TIME,
                ..Default::default()
            };
            copy_wide_into(&mut nid.szInfoTitle, title);
            copy_wide_into(&mut nid.szInfo, body);
            // SAFETY: `nid` has valid `cbSize`, live `self.hwnd`, and null-terminated UTF-16 `szInfo`/`szInfoTitle`.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }

        /// Synchronizes tray menu state with the active application configuration.
        pub fn sync_config(&mut self, cfg: AppConfig) {
            if self.state.is_null() {
                return;
            }
            // SAFETY: `self.state` remains valid until `TrayHost::drop`.
            let cell = unsafe { &*self.state };
            let mut st = cell.borrow_mut();
            st.active_preset = cfg.preset;
            st.preset_is_custom = !cfg.matches_active_preset();
            st.active_theme = cfg.theme;
            st.active_wind_mode = cfg.wind_mode;
            st.auto_update_check_enabled = cfg.auto_update_check_enabled;
        }
    }

    impl Drop for TrayHost {
        fn drop(&mut self) {
            // SAFETY: `self.hwnd` is an owned window handle; clearing `GWLP_USERDATA` prevents
            // further window messages from dereferencing `self.state`.
            unsafe {
                if !self.hwnd.0.is_null() {
                    let _ = SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                }
            }
            let icon = if self.state.is_null() {
                HICON::default()
            } else {
                // SAFETY: `self.state` is non-null and still allocated; `GWLP_USERDATA` was cleared
                // and `&mut self` guarantees exclusive access while extracting `st.icon`.
                let cell = unsafe { &*self.state };
                let mut st = cell.borrow_mut();
                let ic = st.icon;
                st.icon = HICON::default();
                ic
            };
            let nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            // SAFETY: `nid` identifies the tray icon on `self.hwnd`; destroying `self.hwnd`,
            // `icon`, and freeing `self.state` via `Box::from_raw` runs once after `GWLP_USERDATA` is cleared.
            unsafe {
                if !self.hwnd.0.is_null() {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                    let _ = DestroyWindow(self.hwnd);
                    self.hwnd = HWND::default();
                }
                if !icon.0.is_null() {
                    let _ = DestroyIcon(icon);
                }
                if !self.state.is_null() {
                    drop(Box::from_raw(self.state));
                    self.state = std::ptr::null_mut();
                }
            }
        }
    }
}

#[cfg(windows)]
pub use imp::TrayHost;
#[cfg(windows)]
pub(crate) use imp::create_frost_icon;

#[cfg(not(windows))]
pub struct TrayHost;

#[cfg(not(windows))]
impl TrayHost {
    pub fn new() -> Result<Self, crate::error::Win32Error> {
        Err(crate::error::Win32Error::new(
            "TrayHost::new",
            "unsupported on non-Windows hosts",
        ))
    }

    pub fn take_commands(&mut self) -> Vec<TrayCommand> {
        Vec::new()
    }

    pub fn take_menu_activity(&mut self) -> bool {
        false
    }

    pub fn maintain(&mut self) {}

    pub fn set_paused(&mut self, _paused: bool) {}

    pub fn set_available_update(&mut self, _tag: Option<&str>) {}

    pub fn show_notification(&mut self, _title: &str, _body: &str, _open_releases_on_click: bool) {}

    pub fn sync_config(&mut self, _cfg: wf_core::AppConfig) {}
}

#[cfg(test)]
mod tests {
    use wf_core::{Command, Rect, WeatherPreset, WindMode, WinterTheme};

    use super::{
        choose_menu_anchor, decode_menu_command, decode_tray_event, is_balloon_click_event,
        is_menu_trigger_event,
    };

    #[test]
    fn decodes_loword_tray_event_and_chooses_icon_rect_or_cursor_anchor() {
        let lparam = ((0x0042isize) << 16) | 0x007B;
        assert_eq!(decode_tray_event(lparam), 0x007B);

        let icon = Rect::new(1780, 1040, 1804, 1080);
        // Mouse click inside icon rect uses exact cursor position.
        assert_eq!(
            choose_menu_anchor(Some(icon), Some((1790, 1060))),
            (1790, 1060)
        );
        // Keyboard shortcut (cursor elsewhere) anchors to top-center of icon rect.
        assert_eq!(
            choose_menu_anchor(Some(icon), Some((200, 200))),
            (1792, 1040)
        );
        // Negative-origin left-monitor tray icon preserves signed coordinates.
        let left_icon = Rect::new(-160, 1040, -120, 1080);
        assert_eq!(choose_menu_anchor(Some(left_icon), None), (-140, 1040));
        // Missing icon rect falls back to cursor.
        assert_eq!(choose_menu_anchor(None, Some((300, 400))), (300, 400));
    }

    #[test]
    fn menu_trigger_filter_accepts_context_and_select_rejects_rbuttonup() {
        assert!(is_menu_trigger_event(0x007B)); // WM_CONTEXTMENU
        assert!(is_menu_trigger_event(0x0400)); // NIN_SELECT
        assert!(is_menu_trigger_event(0x0401)); // NIN_KEYSELECT
        assert!(!is_menu_trigger_event(0x0205)); // WM_RBUTTONUP
        assert!(!is_menu_trigger_event(0x0202)); // WM_LBUTTONUP
        assert!(is_balloon_click_event(0x0405)); // NIN_BALLOONUSERCLICK
        assert!(!is_balloon_click_event(0x0400));
    }

    #[test]
    fn decode_menu_command_maps_all_known_ids_and_rejects_unknown() {
        assert_eq!(decode_menu_command(1001), Some(Command::TogglePause));
        assert_eq!(decode_menu_command(1002), Some(Command::Quit));
        assert_eq!(decode_menu_command(1003), Some(Command::ClearSnow));
        assert_eq!(decode_menu_command(1004), Some(Command::OpenSettings));
        assert_eq!(decode_menu_command(1005), Some(Command::TriggerSnowplow));
        assert_eq!(decode_menu_command(1006), Some(Command::TriggerSnowman));
        assert_eq!(decode_menu_command(1007), Some(Command::ShakeAllSnow));
        assert_eq!(decode_menu_command(1008), Some(Command::OpenReleasePage));
        assert_eq!(decode_menu_command(1009), Some(Command::CheckForUpdates));
        assert_eq!(
            decode_menu_command(1010),
            Some(Command::SetAutoUpdateCheckEnabled(true))
        );
        assert_eq!(
            decode_menu_command(1011),
            Some(Command::SetAutoUpdateCheckEnabled(false))
        );
        assert_eq!(
            decode_menu_command(1101),
            Some(Command::SetPreset(WeatherPreset::LightFlurry))
        );
        assert_eq!(
            decode_menu_command(1102),
            Some(Command::SetPreset(WeatherPreset::GentleSnow))
        );
        assert_eq!(
            decode_menu_command(1103),
            Some(Command::SetPreset(WeatherPreset::WinterStorm))
        );
        assert_eq!(
            decode_menu_command(1104),
            Some(Command::SetPreset(WeatherPreset::Blizzard))
        );
        assert_eq!(
            decode_menu_command(1201),
            Some(Command::SetTheme(WinterTheme::ClassicFrost))
        );
        assert_eq!(
            decode_menu_command(1202),
            Some(Command::SetTheme(WinterTheme::ArcticAurora))
        );
        assert_eq!(
            decode_menu_command(1203),
            Some(Command::SetTheme(WinterTheme::MoonlitSilver))
        );
        assert_eq!(
            decode_menu_command(1204),
            Some(Command::SetTheme(WinterTheme::CozyHearth))
        );
        assert_eq!(
            decode_menu_command(1205),
            Some(Command::SetTheme(WinterTheme::HolidaySparkle))
        );
        assert_eq!(
            decode_menu_command(1301),
            Some(Command::SetWindMode(WindMode::Calm))
        );
        assert_eq!(
            decode_menu_command(1302),
            Some(Command::SetWindMode(WindMode::Steady))
        );
        assert_eq!(
            decode_menu_command(1303),
            Some(Command::SetWindMode(WindMode::Gusty))
        );
        assert_eq!(
            decode_menu_command(1304),
            Some(Command::SetWindMode(WindMode::Swirling))
        );

        assert_eq!(decode_menu_command(0), None);
        assert_eq!(decode_menu_command(1000), None);
        assert_eq!(decode_menu_command(1012), None);
        assert_eq!(decode_menu_command(1100), None);
        assert_eq!(decode_menu_command(1105), None);
        assert_eq!(decode_menu_command(1200), None);
        assert_eq!(decode_menu_command(1206), None);
        assert_eq!(decode_menu_command(1300), None);
        assert_eq!(decode_menu_command(1305), None);
        assert_eq!(decode_menu_command(u32::MAX), None);
    }
}
