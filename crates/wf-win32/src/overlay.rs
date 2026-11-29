//! Per-monitor click-through layered overlay windows using top-down premultiplied BGRA DIBs.

use wf_core::{BgraTarget, DirtyRegionState, Frame, Rasterizer, Rect};

#[cfg(not(windows))]
use crate::error::Win32Error;

pub(crate) fn frame_for_monitor<'a>(frame: Frame<'a>, ui_scale: f32) -> Frame<'a> {
    let sanitized = if ui_scale.is_finite() && ui_scale > 0.0 {
        ui_scale.clamp(0.75, 2.5)
    } else {
        frame.ui_scale
    };
    Frame {
        ui_scale: sanitized,
        ..frame
    }
}

pub(crate) fn dirty_rect_to_window_local(screen: Rect, dirty: Option<Rect>) -> Option<[i32; 4]> {
    let clipped = dirty?.intersect(screen)?;
    if clipped == screen {
        return None;
    }
    Some([
        clipped.left - screen.left,
        clipped.top - screen.top,
        clipped.right - screen.left,
        clipped.bottom - screen.top,
    ])
}

/// Rasterizes `frame` into a caller-provided BGRA slice using `dirty` tracking, returning the
/// modified screen-space rectangle when window presentation is required.
pub(crate) fn render_tracked_rect_into_slice<R: Rasterizer>(
    rasterizer: &mut R,
    frame: Frame<'_>,
    screen: Rect,
    stride: usize,
    bytes: &mut [u8],
    dirty: &mut DirtyRegionState,
) -> Option<Rect> {
    rasterizer.draw_tracked_rect(
        frame,
        BgraTarget {
            screen,
            stride,
            bytes,
        },
        dirty,
    )
}

#[cfg(test)]
pub(crate) fn render_tracked_into_slice<R: Rasterizer>(
    rasterizer: &mut R,
    frame: Frame<'_>,
    screen: Rect,
    stride: usize,
    bytes: &mut [u8],
    dirty: &mut DirtyRegionState,
) -> bool {
    render_tracked_rect_into_slice(rasterizer, frame, screen, stride, bytes, dirty).is_some()
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::Once;
    use std::sync::atomic::{AtomicBool, Ordering};

    use wf_core::{DirtyRegionState, Frame, Rasterizer, Rect};
    use windows::Win32::Foundation::{
        COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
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
        ULW_ALPHA, UPDATELAYEREDWINDOWINFO, UpdateLayeredWindowIndirect, WM_DISPLAYCHANGE,
        WM_DPICHANGED, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };
    use windows::core::{PCWSTR, w};

    use super::{dirty_rect_to_window_local, render_tracked_rect_into_slice};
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
        // SAFETY: Forwarding message arguments received from Win32 for `hwnd` to `DefWindowProcW`.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn ensure_overlay_class() -> Result<HINSTANCE, Win32Error> {
        // SAFETY: Passing `None` queries the current process executable module handle.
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
            // SAFETY: `wc` has valid `cbSize`, static `OVERLAY_CLASS_NAME`, `overlay_wndproc`,
            // and valid `hinstance`; guarded by `REGISTER_CLASS` `Once`.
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
        ui_scale: f32,
        hwnd: HWND,
        mem_dc: HDC,
        dib: HBITMAP,
        old_bitmap: HGDIOBJ,
        bits_ptr: *mut u8,
        byte_len: usize,
        stride: usize,
        dirty: DirtyRegionState,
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
            // SAFETY: `OVERLAY_CLASS_NAME` is registered and `hinstance` is valid; creates an
            // unowned popup overlay window covering `screen`.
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

            // SAFETY: Passing `None` creates a screen-compatible memory DC owned by `MonitorOverlay`.
            let mem_dc = unsafe { CreateCompatibleDC(None) };
            if mem_dc.0.is_null() {
                // SAFETY: `hwnd` was just created and is destroyed on failure before returning.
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
            // SAFETY: `mem_dc` is valid, `bmi` describes a non-empty 32bpp top-down DIB, and
            // `raw_bits` receives the pixel buffer pointer.
            let dib = unsafe {
                CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut raw_bits, None, 0)
            }
            .map_err(|e| {
                // SAFETY: `mem_dc` and `hwnd` are owned handles cleaned up on `CreateDIBSection` failure.
                unsafe {
                    let _ = DeleteDC(mem_dc);
                    let _ = DestroyWindow(hwnd);
                }
                Win32Error::from_windows("CreateDIBSection failed", e)
            })?;

            if raw_bits.is_null() {
                // SAFETY: `dib`, `mem_dc`, and `hwnd` are owned handles cleaned up when `raw_bits` is null.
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

            // SAFETY: `mem_dc` and `dib` are valid owned GDI handles; `old_bitmap` is saved to restore on drop.
            let old_bitmap = unsafe { SelectObject(mem_dc, dib.into()) };
            if old_bitmap.0.is_null() {
                // SAFETY: `dib`, `mem_dc`, and `hwnd` are owned handles cleaned up on `SelectObject` failure.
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
                ui_scale: crate::dpi::display_scale_for_rect(screen),
                hwnd,
                mem_dc,
                dib,
                old_bitmap,
                bits_ptr: raw_bits.cast::<u8>(),
                byte_len,
                stride,
                dirty: DirtyRegionState::default(),
            };

            // Initialize fully transparent; show without activating only when visible.
            overlay.clear_transparent();
            overlay.present(None)?;
            if visible {
                overlay.set_visible(true);
            }

            Ok(overlay)
        }

        fn clear_transparent(&mut self) {
            // SAFETY: `self.bits_ptr` points to the live top-down DIB allocation of `self.byte_len`
            // bytes created by `CreateDIBSection` and is exclusively borrowed via `&mut self`.
            let bytes = unsafe { std::slice::from_raw_parts_mut(self.bits_ptr, self.byte_len) };
            bytes.fill(0);
            self.dirty.invalidate();
        }

        fn render_and_present<R: Rasterizer>(
            &mut self,
            rasterizer: &mut R,
            frame: Frame<'_>,
        ) -> Result<(), Win32Error> {
            let changed_rect = {
                // SAFETY: `self.bits_ptr` points to the live top-down DIB allocation of `self.byte_len`
                // bytes created by `CreateDIBSection` and is exclusively borrowed via `&mut self`.
                let bytes = unsafe { std::slice::from_raw_parts_mut(self.bits_ptr, self.byte_len) };
                render_tracked_rect_into_slice(
                    rasterizer,
                    super::frame_for_monitor(frame, self.ui_scale),
                    self.screen,
                    self.stride,
                    bytes,
                    &mut self.dirty,
                )
            };
            if let Some(dirty_rect) = changed_rect {
                self.present(Some(dirty_rect))?;
            }
            Ok(())
        }

        fn present(&self, dirty_screen_rect: Option<Rect>) -> Result<(), Win32Error> {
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
            let dirty_local = dirty_rect_to_window_local(self.screen, dirty_screen_rect).map(
                |[left, top, right, bottom]| RECT {
                    left,
                    top,
                    right,
                    bottom,
                },
            );
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                hdcDst: HDC::default(),
                pptDst: &pt_dst,
                psize: &size,
                hdcSrc: self.mem_dc,
                pptSrc: &pt_src,
                crKey: COLORREF(0),
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: dirty_local
                    .as_ref()
                    .map_or(std::ptr::null(), std::ptr::from_ref),
            };

            // SAFETY: `self.hwnd` is a valid `WS_EX_LAYERED` window and `self.mem_dc` has the
            // matching `size` DIB selected; all pointer fields inside `info` live on stack for the
            // full duration of the synchronous `UpdateLayeredWindowIndirect` call, and `prcDirty`
            // is strictly clipped within `[0, size.cx] x [0, size.cy]`.
            unsafe { UpdateLayeredWindowIndirect(self.hwnd, &info) }
                .ok()
                .map_err(|e| Win32Error::from_windows("UpdateLayeredWindowIndirect failed", e))
        }

        fn set_visible(&self, visible: bool) {
            // SAFETY: `self.hwnd` is a valid overlay window handle owned by `self`.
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
            // SAFETY: Restores `old_bitmap` before deleting `dib` and `mem_dc`, then destroys
            // `hwnd`; each handle is owned by `self` and cleaned up once in `Drop`.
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
            for overlay in &mut self.overlays {
                overlay.dirty.invalidate();
            }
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

#[cfg(test)]
mod tests {
    use wf_core::{BgraTarget, DirtyRegionState, Flake, Frame, Rasterizer, Rect};

    use super::render_tracked_into_slice;

    struct TrackedTestRasterizer {
        draw_calls: usize,
    }

    impl Rasterizer for TrackedTestRasterizer {
        fn draw(&mut self, frame: Frame<'_>, target: BgraTarget<'_>) {
            self.draw_calls += 1;
            target.bytes.fill(0);
            if !frame.flakes.is_empty() && target.bytes.len() >= 4 {
                target.bytes[0..4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }

        fn draw_tracked(
            &mut self,
            frame: Frame<'_>,
            target: BgraTarget<'_>,
            dirty: &mut DirtyRegionState,
        ) -> bool {
            let screen = target.screen;
            let has_primitives = !frame.flakes.is_empty();
            if dirty.last_screen != Some(screen) {
                self.draw(frame, target);
                dirty.last_screen = Some(screen);
                dirty.last_bounds = has_primitives.then_some(screen);
                return true;
            }
            if dirty.last_bounds.is_none() && !has_primitives {
                return false;
            }
            self.draw(frame, target);
            dirty.last_bounds = has_primitives.then_some(screen);
            true
        }
    }

    #[test]
    fn render_tracked_into_slice_skips_consecutive_empty_frames_and_respects_invalidate() {
        let mut rasterizer = TrackedTestRasterizer { draw_calls: 0 };
        let screen = Rect::new(0, 0, 8, 8);
        let stride = 8 * 4;
        let mut bytes = vec![0xAAu8; 8 * stride];
        let mut dirty = DirtyRegionState::default();

        // Initial empty frame performs full clear and requests present.
        assert!(render_tracked_into_slice(
            &mut rasterizer,
            Frame::empty(),
            screen,
            stride,
            &mut bytes,
            &mut dirty,
        ));
        assert_eq!(rasterizer.draw_calls, 1);
        assert!(bytes.iter().all(|&b| b == 0));

        // Second consecutive empty frame skips draw and present.
        assert!(!render_tracked_into_slice(
            &mut rasterizer,
            Frame::empty(),
            screen,
            stride,
            &mut bytes,
            &mut dirty,
        ));
        assert_eq!(rasterizer.draw_calls, 1);

        // Invalidating dirty state forces full clear and present on the next empty frame.
        dirty.invalidate();
        assert!(render_tracked_into_slice(
            &mut rasterizer,
            Frame::empty(),
            screen,
            stride,
            &mut bytes,
            &mut dirty,
        ));
        assert_eq!(rasterizer.draw_calls, 2);

        // Subsequent empty frame skips again.
        assert!(!render_tracked_into_slice(
            &mut rasterizer,
            Frame::empty(),
            screen,
            stride,
            &mut bytes,
            &mut dirty,
        ));
        assert_eq!(rasterizer.draw_calls, 2);

        // Appearing primitive draws and requests present.
        let flakes = [Flake::basic(4.0, 4.0, 2.0, 0, 255)];
        assert!(render_tracked_into_slice(
            &mut rasterizer,
            Frame {
                flakes: &flakes,
                ..Frame::empty()
            },
            screen,
            stride,
            &mut bytes,
            &mut dirty,
        ));
        assert_eq!(rasterizer.draw_calls, 3);
        assert_eq!(&bytes[0..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn mixed_dpi_monitors_receive_distinct_per_monitor_ui_scales() {
        use super::frame_for_monitor;

        struct ScaleRecorder {
            seen: Vec<(Rect, f32)>,
        }

        impl Rasterizer for ScaleRecorder {
            fn draw(&mut self, frame: Frame<'_>, target: BgraTarget<'_>) {
                self.seen.push((target.screen, frame.ui_scale));
                target.bytes.fill(0);
            }

            fn draw_tracked(
                &mut self,
                frame: Frame<'_>,
                target: BgraTarget<'_>,
                dirty: &mut DirtyRegionState,
            ) -> bool {
                let screen = target.screen;
                self.draw(frame, target);
                dirty.last_screen = Some(screen);
                true
            }
        }

        let mut recorder = ScaleRecorder { seen: Vec::new() };
        let primary = Rect::new(0, 0, 16, 16);
        let secondary = Rect::new(-3840, 0, 0, 16);
        let mut buf_primary = vec![0u8; 16 * 16 * 4];
        let mut buf_secondary = vec![0u8; 16 * 3840 * 4];
        let mut dirty_primary = DirtyRegionState::default();
        let mut dirty_secondary = DirtyRegionState::default();

        let shared_frame = Frame {
            ui_scale: 1.0,
            ..Frame::empty()
        };

        assert!(render_tracked_into_slice(
            &mut recorder,
            frame_for_monitor(shared_frame, 1.0),
            primary,
            16 * 4,
            &mut buf_primary,
            &mut dirty_primary,
        ));
        assert!(render_tracked_into_slice(
            &mut recorder,
            frame_for_monitor(shared_frame, 2.0),
            secondary,
            3840 * 4,
            &mut buf_secondary,
            &mut dirty_secondary,
        ));

        assert_eq!(recorder.seen, vec![(primary, 1.0), (secondary, 2.0)]);
        assert_eq!(frame_for_monitor(shared_frame, f32::NAN).ui_scale, 1.0);
        assert_eq!(frame_for_monitor(shared_frame, 0.0).ui_scale, 1.0);
    }

    #[test]
    fn dirty_rect_to_window_local_clips_negative_origins_and_treats_fullscreen_as_none() {
        use super::dirty_rect_to_window_local;

        let monitor = Rect::new(-1920, -1080, 0, 0);
        assert_eq!(dirty_rect_to_window_local(monitor, None), None);
        assert_eq!(dirty_rect_to_window_local(monitor, Some(monitor)), None);
        assert_eq!(
            dirty_rect_to_window_local(monitor, Some(Rect::new(10, 10, 50, 50))),
            None
        );

        // Crosses monitor edge -> clipped cleanly to window-local [0, 1920] x [0, 1080].
        assert_eq!(
            dirty_rect_to_window_local(monitor, Some(Rect::new(-1940, -200, -1800, 50))),
            Some([0, 880, 120, 1080])
        );
        assert_eq!(
            dirty_rect_to_window_local(monitor, Some(Rect::new(-100, -500, -20, -400))),
            Some([1820, 580, 1900, 680])
        );
    }
}
