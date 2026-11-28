//! Hidden top-level tray icon host (NotifyIcon v4, Pause/Resume + Quit menu).

/// User or desktop event delivered by [`TrayHost`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    TogglePause,
    Quit,
    DisplayChanged,
}

/// Decodes a `NOTIFYICON_VERSION_4` `lParam` callback event (`LOWORD(lParam)`).
pub const fn decode_tray_event(lparam: isize) -> u32 {
    (lparam as usize & 0xFFFF) as u32
}

/// Decodes signed screen coordinates from `WPARAM` (`WM_CONTEXTMENU` / NotifyIcon v4).
pub const fn decode_signed_wparam_point(wparam: usize) -> (i32, i32) {
    let x = ((wparam & 0xFFFF) as u16 as i16) as i32;
    let y = (((wparam >> 16) & 0xFFFF) as u16 as i16) as i32;
    (x, y)
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::Once;

    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS,
        NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
        Shell_NotifyIconGetRect, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CREATESTRUCTW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
        DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, GWLP_USERDATA, GetCursorPos,
        GetWindowLongPtrW, HICON, ICONINFO, MF_SEPARATOR, MF_STRING, PostMessageW,
        RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, SetWindowLongPtrW,
        TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_CONTEXTMENU,
        WM_DISPLAYCHANGE, WM_DPICHANGED, WM_NCCREATE, WM_NULL, WM_RBUTTONUP, WNDCLASSEXW, WS_POPUP,
    };
    use windows::core::{PCWSTR, w};

    use super::{TrayCommand, decode_signed_wparam_point, decode_tray_event};
    use crate::error::Win32Error;

    const TRAY_CLASS_NAME: PCWSTR = w!("WindowFrostTrayOwnerClass");
    const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
    const NIN_KEYSELECT_MSG: u32 = NIN_SELECT + 1;
    const TRAY_ICON_ID: u32 = 1;
    const MENU_TOGGLE_PAUSE: u32 = 1001;
    const MENU_QUIT: u32 = 1002;

    static REGISTER_TRAY_CLASS: Once = Once::new();

    struct TrayState {
        commands: Vec<TrayCommand>,
        paused: bool,
        menu_open: bool,
        taskbar_created_msg: u32,
        icon: HICON,
    }

    impl TrayState {
        fn build_nid(&self, hwnd: HWND) -> NOTIFYICONDATAW {
            let mut nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_ICON_ID,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
                uCallbackMessage: WM_TRAY_CALLBACK,
                hIcon: self.icon,
                ..Default::default()
            };
            let tip = if self.paused {
                "Window Frost (Paused)"
            } else {
                "Window Frost"
            };
            copy_wide_into(&mut nid.szTip, tip);
            nid
        }

        fn add_icon(&self, hwnd: HWND) {
            let mut nid = self.build_nid(hwnd);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &nid);
                nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
            }
        }

        fn update_tip(&self, hwnd: HWND) {
            let mut nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_ICON_ID,
                uFlags: NIF_TIP | NIF_SHOWTIP,
                ..Default::default()
            };
            let tip = if self.paused {
                "Window Frost (Paused)"
            } else {
                "Window Frost"
            };
            copy_wide_into(&mut nid.szTip, tip);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }

        fn show_menu(&mut self, hwnd: HWND, event: u32, wparam: WPARAM) {
            if self.menu_open {
                return;
            }
            self.menu_open = true;

            let anchor = resolve_menu_anchor(hwnd, event, wparam);
            if let Ok(menu) = unsafe { CreatePopupMenu() } {
                let toggle_label = if self.paused {
                    w!("Resume Snowfall")
                } else {
                    w!("Pause Snowfall")
                };
                unsafe {
                    let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE_PAUSE as usize, toggle_label);
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                    let _ =
                        AppendMenuW(menu, MF_STRING, MENU_QUIT as usize, w!("Quit Window Frost"));
                    let _ = SetForegroundWindow(hwnd);
                }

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
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_SETFOCUS, &nid_focus);
                }

                if selected.0 as u32 == MENU_TOGGLE_PAUSE {
                    self.commands.push(TrayCommand::TogglePause);
                } else if selected.0 as u32 == MENU_QUIT {
                    self.commands.push(TrayCommand::Quit);
                }
            }

            self.menu_open = false;
        }
    }

    fn resolve_menu_anchor(hwnd: HWND, event: u32, wparam: WPARAM) -> POINT {
        if event == NIN_KEYSELECT_MSG || event == NIN_SELECT {
            let ident = NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: hwnd,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            if let Ok(rect) = unsafe { Shell_NotifyIconGetRect(&ident) } {
                return POINT {
                    x: (rect.left + rect.right) / 2,
                    y: rect.top,
                };
            }
        }

        let (wx, wy) = decode_signed_wparam_point(wparam.0);
        if event == WM_CONTEXTMENU && (wx != 0 || wy != 0) {
            return POINT { x: wx, y: wy };
        }

        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt).is_ok() } {
            return pt;
        }
        POINT { x: wx, y: wy }
    }

    unsafe extern "system" fn tray_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_NCCREATE {
            let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize) };
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }

        let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayState;
        if state_ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let state = unsafe { &mut *state_ptr };

        if msg == state.taskbar_created_msg && state.taskbar_created_msg != 0 {
            state.add_icon(hwnd);
            return LRESULT(0);
        }

        match msg {
            WM_TRAY_CALLBACK => {
                let event = decode_tray_event(lparam.0);
                if matches!(
                    event,
                    WM_CONTEXTMENU | WM_RBUTTONUP | NIN_KEYSELECT_MSG | NIN_SELECT
                ) {
                    state.show_menu(hwnd, event, wparam);
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                state.commands.push(TrayCommand::DisplayChanged);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn ensure_tray_class() -> Result<HINSTANCE, Win32Error> {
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
            if unsafe { RegisterClassExW(&wc) } == 0 {
                reg_ok = false;
            }
        });

        if !reg_ok {
            return Err(Win32Error::last_error("RegisterClassExW(tray) failed"));
        }
        Ok(hinstance)
    }

    /// Creates an original 16x16 frost crystal `HICON` programmatically.
    fn create_frost_icon() -> Result<HICON, Win32Error> {
        const SIZE: i32 = 16;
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
        let color_bmp: HBITMAP = match unsafe {
            CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut raw_bits, None, 0)
        } {
            Ok(bmp) => bmp,
            Err(e) => {
                unsafe {
                    let _ = DeleteDC(mem_dc);
                }
                return Err(Win32Error::from_windows("CreateDIBSection(icon) failed", e));
            }
        };

        let pixels = unsafe {
            std::slice::from_raw_parts_mut(raw_bits.cast::<u8>(), (SIZE * SIZE * 4) as usize)
        };
        for y in 0..SIZE {
            for x in 0..SIZE {
                let dx = (x as f32 + 0.5) - 8.0;
                let dy = (y as f32 + 0.5) - 8.0;
                let r = (dx * dx + dy * dy).sqrt();
                let on_axis = dx.abs() < 1.1 || dy.abs() < 1.1 || (dx.abs() - dy.abs()).abs() < 1.1;
                let alpha = if r <= 6.8 && (on_axis || r <= 2.4) {
                    ((1.0 - (r / 7.5).clamp(0.0, 1.0) * 0.25) * 255.0).round() as u8
                } else {
                    0
                };
                let idx = ((y * SIZE + x) * 4) as usize;
                // BGRA ice-white crystal
                pixels[idx] = 255;
                pixels[idx + 1] = 240;
                pixels[idx + 2] = 215;
                pixels[idx + 3] = alpha;
            }
        }

        let mask_bits = [0u8; 32]; // 16x16 monochrome mask (2 bytes stride * 16 rows)
        let mask_bmp = unsafe { CreateBitmap(SIZE, SIZE, 1, 1, Some(mask_bits.as_ptr().cast())) };
        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = unsafe { CreateIconIndirect(&icon_info) };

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
        state: Box<TrayState>,
    }

    impl TrayHost {
        /// Creates the hidden top-level owner window and registers the tray icon.
        pub fn new() -> Result<Self, Win32Error> {
            let hinstance = ensure_tray_class()?;
            let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
            let icon = create_frost_icon()?;
            let mut state = Box::new(TrayState {
                commands: Vec::new(),
                paused: false,
                menu_open: false,
                taskbar_created_msg,
                icon,
            });
            let state_ptr: *mut TrayState = &mut *state;

            // Hidden top-level window (NOT HWND_MESSAGE) so broadcasts like TaskbarCreated arrive.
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
                unsafe {
                    let _ = DestroyIcon(icon);
                }
                Win32Error::from_windows("CreateWindowExW(tray) failed", e)
            })?;

            state.add_icon(hwnd);
            Ok(Self { hwnd, state })
        }

        /// Drains pending tray and display commands.
        pub fn take_commands(&mut self) -> Vec<TrayCommand> {
            std::mem::take(&mut self.state.commands)
        }

        /// Updates the tray tooltip and menu pause/resume state.
        pub fn set_paused(&mut self, paused: bool) {
            self.state.paused = paused;
            self.state.update_tip(self.hwnd);
        }
    }

    impl Drop for TrayHost {
        fn drop(&mut self) {
            let nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                if !self.hwnd.0.is_null() {
                    let _ = SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                    let _ = DestroyWindow(self.hwnd);
                    self.hwnd = HWND::default();
                }
                if !self.state.icon.0.is_null() {
                    let _ = DestroyIcon(self.state.icon);
                    self.state.icon = HICON::default();
                }
            }
        }
    }
}

#[cfg(windows)]
pub use imp::TrayHost;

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

    pub fn set_paused(&mut self, _paused: bool) {}
}

#[cfg(test)]
mod tests {
    use super::{decode_signed_wparam_point, decode_tray_event};

    #[test]
    fn decodes_loword_tray_event_and_signed_menu_coords() {
        let lparam = ((0x0042isize) << 16) | 0x007B;
        assert_eq!(decode_tray_event(lparam), 0x007B);

        // Negative left-monitor coordinates packed into 16-bit halves of WPARAM.
        let x: i16 = -640;
        let y: i16 = -120;
        let wparam = ((y as u16 as usize) << 16) | (x as u16 as usize);
        assert_eq!(decode_signed_wparam_point(wparam), (-640, -120));
    }
}
