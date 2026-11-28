//! Per-monitor DPI awareness v2 initialization.

use std::sync::Once;

static DPI_INIT: Once = Once::new();

/// Initializes Per-Monitor DPI Awareness v2 once before any HWND creation.
pub fn init_dpi_awareness() {
    #[cfg(windows)]
    DPI_INIT.call_once(|| {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    });
}
