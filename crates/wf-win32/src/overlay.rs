//! Per-monitor click-through layered overlay windows using top-down premultiplied BGRA DIBs.

#[cfg(not(windows))]
use wf_core::{Frame, Rasterizer, Rect};

#[cfg(not(windows))]
use crate::error::Win32Error;

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::Once;
    use std::sync::atomic::{AtomicBool, Ordering};

    use wf_core::{BgraTarget, Frame, Rasterizer, Rect};
    use windows::Win32::Foundation::{
        COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
        HGDIOBJ, SelectObject,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_TOPMOST, RegisterClassExW, SW_HIDE,
        SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow,
        ULW_ALPHA, UpdateLayeredWindow, WM_DISPLAYCHANGE, WM_DPICHANGED, WNDCLASSEXW,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
        WS_POPUP,
    };
    use windows::core::{PCWSTR, w};

    use crate::error::Win32Error;

    const OVERLAY_CLASS_NAME: PCWSTR = w!("WindowFrostOverlayClass");
    static REGISTER_CLASS: Once = Once::new();
    static OVERLAY_DISPLAY_DIRTY: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn overlay_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if matches!(msg, WM_DISPLAYCHANGE | WM_DPICHANGED) {
            OVERLAY_DISPLAY_DIRTY.store(true, Ordering::Relaxed);
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn ensure_overlay_class() -> Result<HINSTANCE, Win32Error> {
        let hmodule = unsafe { GetModuleHandleW(None) }
            .map_err(|e| Win32Error::from_windows("GetModuleHandleW failed", e))?;
        let hinstance = HINSTANCE(hmodule.0);

        let mut reg_ok = true;
        REGISTER_CLASS.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: Default::default(), // Explicitly avoid CS_OWNDC and CS_CLASSDC.
                lpfnWndProc: Some(overlay_wndproc),
                hInstance: hinstance,
                lpszClassName: OVERLAY_CLASS_NAME,
                ..Default::default()
            };
            if unsafe { RegisterClassExW(&wc) } == 0 {
                reg_ok = false;
            }
        });

        if !reg_ok {
            return Err(Win32Error::last_error("RegisterClassExW(overlay) failed"));
        }
        Ok(hinstance)
    }

    struct MonitorOverlay {
        screen: Rect,
        hwnd: HWND,
        mem_dc: HDC,
        dib: HBITMAP,
        old_bitmap: HGDIOBJ,
        bits_ptr: *mut u8,
        byte_len: usize,
        stride: usize,
    }

    impl MonitorOverlay {
        fn new(hinstance: HINSTANCE, screen: Rect, visible: bool) -> Result<Self, Win32Error> {
            let width = screen.width();
            let height = screen.height();
            if width <= 0 || height <= 0 {
                return Err(Win32Error::new(
                    "MonitorOverlay::new",
                    "monitor rect must be non-empty",
                ));
            }

            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST;
            let hwnd = unsafe {
                CreateWindowExW(
                    ex_style,
                    OVERLAY_CLASS_NAME,
                    w!("Window Frost Overlay"),
                    WS_POPUP,
                    screen.left,
                    screen.top,
                    width,
                    height,
                    None,
                    None,
                    Some(hinstance),
                    None,
                )
            }
            .map_err(|e| Win32Error::from_windows("CreateWindowExW(overlay) failed", e))?;

            let mem_dc = unsafe { CreateCompatibleDC(None) };
            if mem_dc.0.is_null() {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return Err(Win32Error::last_error("CreateCompatibleDC failed"));
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // Top-down DIB.
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut raw_bits: *mut c_void = std::ptr::null_mut();
            let dib = unsafe {
                CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut raw_bits, None, 0)
            }
            .map_err(|e| {
                unsafe {
                    let _ = DeleteDC(mem_dc);
                    let _ = DestroyWindow(hwnd);
                }
                Win32Error::from_windows("CreateDIBSection failed", e)
            })?;

            if raw_bits.is_null() {
                unsafe {
                    let _ = DeleteObject(dib.into());
                    let _ = DeleteDC(mem_dc);
                    let _ = DestroyWindow(hwnd);
                }
                return Err(Win32Error::new(
                    "CreateDIBSection",
                    "returned null bits pointer",
                ));
            }

            let old_bitmap = unsafe { SelectObject(mem_dc, dib.into()) };
            if old_bitmap.0.is_null() {
                unsafe {
                    let _ = DeleteObject(dib.into());
                    let _ = DeleteDC(mem_dc);
                    let _ = DestroyWindow(hwnd);
                }
                return Err(Win32Error::last_error("SelectObject(DIB) failed"));
            }

            let stride = (width as usize) * 4;
            let byte_len = stride * (height as usize);
            let mut overlay = Self {
                screen,
                hwnd,
                mem_dc,
                dib,
                old_bitmap,
                bits_ptr: raw_bits.cast::<u8>(),
                byte_len,
                stride,
            };

            // Initialize fully transparent; show without activating only when visible.
            overlay.clear_transparent();
            overlay.present()?;
            if visible {
                overlay.set_visible(true);
            }

            Ok(overlay)
        }

        fn clear_transparent(&mut self) {
            let bytes = unsafe { std::slice::from_raw_parts_mut(self.bits_ptr, self.byte_len) };
            bytes.fill(0);
        }

        fn render_and_present<R: Rasterizer>(
            &mut self,
            rasterizer: &mut R,
            frame: Frame<'_>,
        ) -> Result<(), Win32Error> {
            {
                let bytes = unsafe { std::slice::from_raw_parts_mut(self.bits_ptr, self.byte_len) };
                rasterizer.draw(
                    frame,
                    BgraTarget {
                        screen: self.screen,
                        stride: self.stride,
                        bytes,
                    },
                );
            }
            self.present()
        }

        fn present(&self) -> Result<(), Win32Error> {
            let pt_dst = POINT {
                x: self.screen.left,
                y: self.screen.top,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let size = SIZE {
                cx: self.screen.width(),
                cy: self.screen.height(),
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            unsafe {
                UpdateLayeredWindow(
                    self.hwnd,
                    None,
                    Some(&pt_dst),
                    Some(&size),
                    Some(self.mem_dc),
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                )
            }
            .map_err(|e| Win32Error::from_windows("UpdateLayeredWindow failed", e))
        }

        fn set_visible(&self, visible: bool) {
            unsafe {
                let _ = ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
                if visible {
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_TOPMOST),
                        self.screen.left,
                        self.screen.top,
                        self.screen.width(),
                        self.screen.height(),
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
                    );
                }
            }
        }
    }

    impl Drop for MonitorOverlay {
        fn drop(&mut self) {
            unsafe {
                if !self.mem_dc.0.is_null() && !self.old_bitmap.0.is_null() {
                    let _ = SelectObject(self.mem_dc, self.old_bitmap);
                    self.old_bitmap = HGDIOBJ::default();
                }
                if !self.dib.0.is_null() {
                    let _ = DeleteObject(self.dib.into());
                    self.dib = HBITMAP::default();
                }
                if !self.mem_dc.0.is_null() {
                    let _ = DeleteDC(self.mem_dc);
                    self.mem_dc = HDC::default();
                }
                if !self.hwnd.0.is_null() {
                    let _ = DestroyWindow(self.hwnd);
                    self.hwnd = HWND::default();
                }
            }
        }
    }

    /// Manages one click-through topmost layered overlay per physical monitor.
    pub struct OverlayPresenter {
        hinstance: HINSTANCE,
        monitors: Vec<Rect>,
        overlays: Vec<MonitorOverlay>,
        visible: bool,
    }

    impl OverlayPresenter {
        /// Creates an empty presenter after registering the overlay window class.
        pub fn new() -> Result<Self, Win32Error> {
            let hinstance = ensure_overlay_class()?;
            Ok(Self {
                hinstance,
                monitors: Vec::new(),
                overlays: Vec::new(),
                visible: true,
            })
        }

        /// Rebuilds per-monitor DIBs and HWNDs whenever the physical monitor layout changes.
        pub fn sync_monitors(&mut self, monitors: &[Rect]) -> Result<(), Win32Error> {
            let non_empty: Vec<Rect> = monitors.iter().copied().filter(|m| !m.is_empty()).collect();
            if non_empty == self.monitors {
                return Ok(());
            }

            self.overlays.clear();
            self.monitors.clear();
            for rect in non_empty {
                let overlay = MonitorOverlay::new(self.hinstance, rect, self.visible)?;
                self.overlays.push(overlay);
                self.monitors.push(rect);
            }
            Ok(())
        }

        /// Returns and clears the display/DPI dirty flag signaled by overlay windows.
        pub fn take_display_dirty(&self) -> bool {
            OVERLAY_DISPLAY_DIRTY.swap(false, Ordering::AcqRel)
        }

        /// Destroys cached overlay windows/DIBs so the next `sync_monitors` rebuilds them.
        pub fn invalidate_all(&mut self) {
            self.overlays.clear();
            self.monitors.clear();
        }

        /// Rasterizes `frame` into each monitor's DIB and presents it via `UpdateLayeredWindow`.
        pub fn render_and_present<R: Rasterizer>(
            &mut self,
            rasterizer: &mut R,
            frame: Frame<'_>,
        ) -> Result<(), Win32Error> {
            for overlay in &mut self.overlays {
                overlay.render_and_present(rasterizer, frame)?;
            }
            Ok(())
        }

        /// Shows (`SW_SHOWNOACTIVATE`) or hides (`SW_HIDE`) all monitor overlays.
        pub fn set_visible(&mut self, visible: bool) {
            self.visible = visible;
            for overlay in &self.overlays {
                overlay.set_visible(visible);
            }
        }
    }
}

#[cfg(windows)]
pub use imp::OverlayPresenter;

#[cfg(not(windows))]
pub struct OverlayPresenter;

#[cfg(not(windows))]
impl OverlayPresenter {
    pub fn new() -> Result<Self, Win32Error> {
        Err(Win32Error::new(
            "OverlayPresenter::new",
            "unsupported on non-Windows hosts",
        ))
    }

    pub fn sync_monitors(&mut self, _monitors: &[Rect]) -> Result<(), Win32Error> {
        Ok(())
    }

    pub fn take_display_dirty(&self) -> bool {
        false
    }

    pub fn invalidate_all(&mut self) {}

    pub fn render_and_present<R: Rasterizer>(
        &mut self,
        _rasterizer: &mut R,
        _frame: Frame<'_>,
    ) -> Result<(), Win32Error> {
        Ok(())
    }

    pub fn set_visible(&mut self, _visible: bool) {}
}
