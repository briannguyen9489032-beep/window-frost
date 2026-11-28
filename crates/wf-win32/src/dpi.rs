//! Per-monitor DPI awareness v2 initialization.

use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use wf_core::Rect;

static DPI_INIT: Once = Once::new();
static DPI_READY: AtomicBool = AtomicBool::new(false);

/// Initializes Per-Monitor DPI Awareness v2 once before any HWND creation.
///
/// Returns `true` when Per-Monitor (v2 or fallback v1) awareness is confirmed active.
pub fn init_dpi_awareness() -> bool {
    #[cfg(windows)]
    DPI_INIT.call_once(|| {
        use windows::Win32::UI::HiDpi::{
            AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetThreadDpiAwarenessContext,
            PROCESS_PER_MONITOR_DPI_AWARE, SetProcessDpiAwareness, SetProcessDpiAwarenessContext,
        };
        // SAFETY: Executed once via `DPI_INIT` before any HWND creation, passing valid
        // Win32 DPI-awareness constants with no pointer dereferences.
        unsafe {
            if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_ok() {
                DPI_READY.store(true, Ordering::Release);
                return;
            }
            let current = GetThreadDpiAwarenessContext();
            if AreDpiAwarenessContextsEqual(current, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
                .as_bool()
            {
                DPI_READY.store(true, Ordering::Release);
                return;
            }
            if SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE).is_ok()
                || AreDpiAwarenessContextsEqual(current, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE)
                    .as_bool()
            {
                DPI_READY.store(true, Ordering::Release);
            }
        }
    });
    DPI_READY.load(Ordering::Acquire)
}

/// Returns the primary system display scale factor (`1.0` at 96 DPI), clamped to `1.0..=2.5`.
///
/// Falls back to `1.0` if the system DPI query returns `0` or on non-Windows hosts.
pub fn primary_display_scale() -> f32 {
    #[cfg(windows)]
    {
        use windows::Win32::UI::HiDpi::GetDpiForSystem;
        // SAFETY: `GetDpiForSystem` takes no pointers and returns the system DPI scalar.
        let dpi = unsafe { GetDpiForSystem() };
        if dpi == 0 {
            1.0
        } else {
            (dpi as f32 / 96.0).clamp(1.0, 2.5)
        }
    }
    #[cfg(not(windows))]
    {
        1.0
    }
}

/// Returns the active display scale factor (`1.0` at 96 DPI, clamped to `1.0..=2.5`) for the
/// monitor containing or nearest `rect`, falling back to [`primary_display_scale`] on failure.
pub fn display_scale_for_rect(rect: Rect) -> f32 {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromRect};
        use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

        let win_rect = RECT {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        };
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        // SAFETY: `&win_rect` is a valid stack `RECT`; when `MonitorFromRect` returns a valid
        // `HMONITOR`, `GetDpiForMonitor` writes into stack-allocated `dpi_x` and `dpi_y`.
        unsafe {
            let hmon = MonitorFromRect(&win_rect, MONITOR_DEFAULTTONEAREST);
            if !hmon.is_invalid()
                && GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
                && dpi_x > 0
            {
                return (dpi_x as f32 / 96.0).clamp(1.0, 2.5);
            }
        }
        primary_display_scale()
    }
    #[cfg(not(windows))]
    {
        let _ = rect;
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::{display_scale_for_rect, primary_display_scale};
    use wf_core::Rect;

    #[test]
    fn primary_display_scale_is_within_expected_bounds() {
        let scale = primary_display_scale();
        assert!(scale.is_finite());
        assert!((1.0..=2.5).contains(&scale));
    }

    #[test]
    fn display_scale_for_rect_returns_finite_clamped_scale() {
        for rect in [
            Rect::new(0, 0, 1920, 1080),
            Rect::new(-1920, 0, 0, 1080),
            Rect::new(10, 10, 10, 10),
        ] {
            let scale = display_scale_for_rect(rect);
            assert!(scale.is_finite());
            assert!((1.0..=2.5).contains(&scale));
        }
    }
}
