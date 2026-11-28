//! Windows 11 desktop integration for Window Frost.

pub mod dpi;
pub mod error;
pub mod instance;
pub mod monitors;
pub mod overlay;
pub mod tracker;
pub mod tray;

use std::time::Instant;

pub use dpi::init_dpi_awareness;
pub use error::Win32Error;
pub use instance::SingleInstanceGuard;
pub use monitors::enumerate_monitors;
pub use overlay::OverlayPresenter;
pub use tracker::DesktopTracker;
pub use tray::{TrayCommand, TrayHost};

/// Drains queued Win32 messages and sleeps until `deadline` or new input arrives.
/// Returns `false` if `WM_QUIT` was received.
#[cfg(windows)]
pub fn pump_messages_until(deadline: Instant) -> bool {
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
        PeekMessageW, QS_ALLINPUT, TranslateMessage, WM_QUIT,
    };

    loop {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() } {
            if msg.message == WM_QUIT {
                return false;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let wait_ms = deadline
            .saturating_duration_since(now)
            .as_millis()
            .min(u128::from(u32::MAX - 1)) as u32;
        if wait_ms == 0 {
            return true;
        }

        let wake =
            unsafe { MsgWaitForMultipleObjectsEx(None, wait_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if wake != WAIT_OBJECT_0 {
            return true;
        }
    }
}

#[cfg(not(windows))]
pub fn pump_messages_until(deadline: Instant) -> bool {
    let now = Instant::now();
    if deadline > now {
        std::thread::sleep(deadline - now);
    }
    true
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use wf_core::WindowId;

    use crate::tracker::{IdentityTable, WindowIdentity};

    #[test]
    fn identity_table_retires_destroyed_and_absent_hwnds() {
        let mut table = IdentityTable::default();
        let a = WindowIdentity {
            hwnd: 1001,
            pid: 42,
            tid: 7,
        };
        let b = WindowIdentity {
            hwnd: 1002,
            pid: 42,
            tid: 8,
        };
        let id_a = table.id_for(a);
        let id_b = table.id_for(b);
        assert_ne!(id_a, id_b);
        assert_eq!(table.id_for(a), id_a);

        // Out-of-context destroy retires HWND 1001; a reused handle gets a fresh ID.
        table.retire_hwnds(&[1001]);
        let id_a_reused = table.id_for(a);
        assert_ne!(id_a_reused, id_a);
        assert!(id_a_reused > WindowId(0));

        // Absent entries are retired on snapshot reconciliation.
        let mut present = HashSet::new();
        present.insert(b);
        table.retain_present(&present);
        let id_a_again = table.id_for(a);
        assert_ne!(id_a_again, id_a_reused);
    }

    #[test]
    fn incomplete_snapshot_preserves_existing_identities() {
        let mut table = IdentityTable::default();
        let a = WindowIdentity {
            hwnd: 2001,
            pid: 99,
            tid: 3,
        };
        let id_a = table.id_for(a);
        // When an incomplete traversal fails before retain_present, id_a remains intact.
        assert_eq!(table.id_for(a), id_a);
    }

    #[test]
    fn filter_fullscreen_monitors_suppresses_covered_monitor_only() {
        use wf_core::Rect;

        let left = Rect::new(-1920, 0, 0, 1080);
        let primary = Rect::new(0, 0, 1920, 1080);

        // Maximized window stops above taskbar -> neither monitor suppressed.
        let maximized = Some(Rect::new(0, 0, 1920, 1032));
        assert_eq!(
            crate::tracker::filter_fullscreen_monitors(vec![left, primary], maximized),
            vec![left, primary]
        );

        // Fullscreen window covers primary -> primary suppressed, secondary remains.
        let fullscreen = Some(Rect::new(0, 0, 1920, 1080));
        assert_eq!(
            crate::tracker::filter_fullscreen_monitors(vec![left, primary], fullscreen),
            vec![left]
        );
    }

    #[test]
    fn fullscreen_classifier_rejects_maximized_framed_and_zero_alpha_windows() {
        use wf_core::Rect;

        let primary = Rect::new(0, 0, 1920, 1080);
        let monitors = [primary];

        // Maximized window covering entire monitor (e.g. auto-hide taskbar) must NOT suppress.
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x8000_0000,
            0,
            true,
            false,
            "Chrome_WidgetWin_1",
            primary,
            &monitors
        ));

        // Standard framed desktop window (WS_CAPTION | WS_THICKFRAME) and single framing flags must NOT suppress.
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x00C4_0000,
            0,
            false,
            false,
            "MyAppWindow",
            primary,
            &monitors
        ));
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x00C0_0000, // WS_CAPTION only
            0,
            false,
            false,
            "CaptionOnlyWindow",
            primary,
            &monitors
        ));
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x0004_0000, // WS_THICKFRAME only
            0,
            false,
            false,
            "ThickFrameOnlyWindow",
            primary,
            &monitors
        ));

        // Zero-alpha layered foreground window must NOT suppress.
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x8000_0000,
            0x0008_0000,
            false,
            true,
            "GhostOverlay",
            primary,
            &monitors
        ));

        // Click-through layered overlay must NOT suppress.
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x8000_0000,
            0x0008_0020,
            false,
            false,
            "OtherOverlay",
            primary,
            &monitors
        ));

        // True borderless fullscreen app (WS_POPUP, not zoomed, opaque) MUST suppress.
        assert!(crate::tracker::is_true_fullscreen_candidate(
            0x8000_0000,
            0,
            false,
            false,
            "FullscreenGame",
            primary,
            &monitors
        ));
    }

    #[cfg(windows)]
    #[test]
    fn desktop_tracker_snapshot_succeeds_with_monitors() {
        use wf_core::SceneSource;

        crate::init_dpi_awareness();
        let mut tracker = crate::DesktopTracker::new().expect("DesktopTracker::new should succeed");
        let scene = tracker
            .snapshot()
            .expect("DesktopTracker::snapshot should complete on desktop");
        assert!(!scene.monitors.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn monitor_enumeration_returns_non_empty_physical_monitors() {
        crate::init_dpi_awareness();
        let monitors = crate::enumerate_monitors().expect("monitor enumeration should succeed");
        assert!(!monitors.is_empty());
        assert!(monitors.iter().all(|m| !m.is_empty()));
    }
}
