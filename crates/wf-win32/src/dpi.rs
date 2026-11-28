//! Per-monitor DPI awareness v2 initialization.

use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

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
