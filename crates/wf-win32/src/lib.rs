//! Windows 11 desktop integration for Window Frost.

#![allow(unsafe_code)]

pub mod config_store;
pub mod cursor;
pub mod dpi;
pub mod error;
pub mod instance;
pub mod monitors;
pub mod overlay;
pub mod power;
pub mod settings;
pub mod startup;
pub mod tracker;
pub mod tray;
pub mod update;

use std::time::Instant;

pub use config_store::ConfigStore;
pub use cursor::Win32CursorSource;
pub use dpi::{display_scale_for_rect, init_dpi_awareness, primary_display_scale};
pub use error::Win32Error;
pub use instance::SingleInstanceGuard;
pub use monitors::enumerate_monitors;
pub use overlay::OverlayPresenter;
pub use power::{PowerState, PowerThrottle, effective_throttle, sample_power_state};
pub use settings::SettingsWindow;
pub use startup::{StartupEntry, format_startup_command};
pub use tracker::DesktopTracker;
pub use tray::{TrayCommand, TrayHost};
pub use update::{
    UpdateCheckEvent, UpdateCheckKind, UpdateCheckOutcome, UpdateChecker, UpdateInstallOutcome,
    UpdateInstaller, UpdatePrompt, UpdatePromptOutcome, cleanup_previous_exe,
};

/// Drains queued Win32 messages (routing modeless dialog keyboard navigation to
/// `dialog_hwnd` when provided) and sleeps until `deadline` or new input arrives.
/// Returns `false` if `WM_QUIT` was received.
#[cfg(windows)]
pub fn pump_messages_until_with_dialog(deadline: Instant, dialog_hwnd: Option<isize>) -> bool {
    use std::ffi::c_void;

    use windows::Win32::Foundation::{HWND, WAIT_OBJECT_0};
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, IsDialogMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
        PM_REMOVE, PeekMessageW, QS_ALLINPUT, TranslateMessage, WM_QUIT,
    };

    loop {
        let mut msg = MSG::default();
        // SAFETY: `msg` is a valid stack-allocated `MSG` struct passed to `PeekMessageW`.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() } {
            if msg.message == WM_QUIT {
                return false;
            }
            if let Some(raw) = dialog_hwnd.filter(|&h| h != 0) {
                let dlg = HWND(raw as *mut c_void);
                // SAFETY: `dlg` is a non-null modeless dialog `HWND` provided by the caller and `msg` was populated by `PeekMessageW`.
                if unsafe { IsDialogMessageW(dlg, &msg).as_bool() } {
                    continue;
                }
            }
            // SAFETY: `msg` is a valid dequeued message that was not consumed as a dialog message.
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

        // SAFETY: Waits on the thread's message queue without handle array (`None`) until `wait_ms` elapses or input arrives.
        let wake =
            unsafe { MsgWaitForMultipleObjectsEx(None, wait_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if wake != WAIT_OBJECT_0 {
            return true;
        }
    }
}

/// Drains queued Win32 messages and sleeps until `deadline` or new input arrives.
/// Returns `false` if `WM_QUIT` was received.
#[cfg(windows)]
pub fn pump_messages_until(deadline: Instant) -> bool {
    pump_messages_until_with_dialog(deadline, None)
}

/// Sleeps until `deadline` on non-Windows hosts.
#[cfg(not(windows))]
pub fn pump_messages_until_with_dialog(deadline: Instant, _dialog_hwnd: Option<isize>) -> bool {
    let now = Instant::now();
    if deadline > now {
        std::thread::sleep(deadline - now);
    }
    true
}

/// Sleeps until `deadline` on non-Windows hosts.
#[cfg(not(windows))]
pub fn pump_messages_until(deadline: Instant) -> bool {
    pump_messages_until_with_dialog(deadline, None)
}

/// Validates that a manually launched release URL targets the HTTPS `github.com` host with a
/// non-empty path and no control or whitespace characters (callers pass `RELEASES_LATEST_URL`).
pub fn is_allowed_release_url(url: &str) -> bool {
    const PREFIX: &str = "https://github.com/";
    url.starts_with(PREFIX)
        && url.len() > PREFIX.len()
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Shows a native informational warning dialog if opening the manual releases page fails.
#[cfg(windows)]
pub fn show_release_page_error(owner_hwnd: Option<isize>, url: &str, details: &str) {
    let body = format!(
        "Could not open the Window Frost releases page in your default browser.\n\nURL: {url}\nDetails: {details}"
    );
    let wide_body: Vec<u16> = body.encode_utf16().chain(std::iter::once(0)).collect();
    let owner = owner_hwnd
        .filter(|&h| h != 0)
        .map(|h| windows::Win32::Foundation::HWND(h as *mut std::ffi::c_void));
    // SAFETY: `wide_body` is a live null-terminated UTF-16 buffer, caption is a static UTF-16
    // literal, and `owner` is either `None` or the live Settings dialog HWND on this UI thread.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
            owner,
            windows::core::PCWSTR(wide_body.as_ptr()),
            windows::core::w!("Window Frost — Releases Page"),
            windows::Win32::UI::WindowsAndMessaging::MB_OK
                | windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING
                | windows::Win32::UI::WindowsAndMessaging::MB_SETFOREGROUND,
        );
    }
}

/// No-op on non-Windows hosts when opening the manual releases page fails.
#[cfg(not(windows))]
pub fn show_release_page_error(_owner_hwnd: Option<isize>, _url: &str, _details: &str) {}

/// Opens the public Window Frost release page in the user's default browser when explicitly requested.
#[cfg(windows)]
pub fn open_release_page() -> Result<(), Win32Error> {
    let url = wf_core::config::RELEASES_LATEST_URL;
    if !is_allowed_release_url(url) {
        return Err(Win32Error::new(
            "open_release_page",
            "release URL failed HTTPS validation",
        ));
    }
    let wide_url: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: Verb `"open"` is a static null-terminated UTF-16 literal and `wide_url` is a
    // validated null-terminated `https://` UTF-16 string live for the synchronous `ShellExecuteW` call.
    let res = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::w!("open"),
            windows::core::PCWSTR(wide_url.as_ptr()),
            windows::core::PCWSTR::null(),
            windows::core::PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    let code = res.0 as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(Win32Error::new(
            "ShellExecuteW",
            format!("returned code {code}"),
        ))
    }
}

/// Returns an unsupported error on non-Windows hosts.
#[cfg(not(windows))]
pub fn open_release_page() -> Result<(), Win32Error> {
    Err(Win32Error::new(
        "open_release_page",
        "unsupported on non-Windows hosts",
    ))
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use wf_core::WindowId;

    use crate::monitors::{
        canonicalize_monitors, is_real_display_adapter, reconcile_monitors_with_adapters,
    };
    use crate::tracker::{
        DestroyedQueue, HookDestroyedRouter, IdentityTable, LayeredVisibility, MAX_DESTROYED_QUEUE,
        WindowIdentity, classify_layered_window,
    };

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
            LayeredVisibility::NotLayered,
            "Chrome_WidgetWin_1",
            primary,
            &monitors
        ));

        // Standard framed desktop window (WS_CAPTION | WS_THICKFRAME) and single framing flags must NOT suppress.
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x00C4_0000,
            0,
            false,
            LayeredVisibility::NotLayered,
            "MyAppWindow",
            primary,
            &monitors
        ));
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x00C0_0000, // WS_CAPTION only
            0,
            false,
            LayeredVisibility::NotLayered,
            "CaptionOnlyWindow",
            primary,
            &monitors
        ));
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x0004_0000, // WS_THICKFRAME only
            0,
            false,
            LayeredVisibility::NotLayered,
            "ThickFrameOnlyWindow",
            primary,
            &monitors
        ));

        // Zero-alpha layered foreground window must NOT suppress.
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x8000_0000,
            0x0008_0000,
            false,
            LayeredVisibility::Invisible,
            "GhostOverlay",
            primary,
            &monitors
        ));

        // Per-pixel / unknown layered foreground window must NOT suppress.
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x8000_0000,
            0x0008_0000,
            false,
            LayeredVisibility::PerPixelUnknown,
            "TranslucentLayeredApp",
            primary,
            &monitors
        ));

        // Click-through layered overlay must NOT suppress.
        assert!(!crate::tracker::is_true_fullscreen_candidate(
            0x8000_0000,
            0x0008_0020,
            false,
            LayeredVisibility::Invisible,
            "OtherOverlay",
            primary,
            &monitors
        ));

        // True borderless fullscreen app (WS_POPUP, not zoomed, opaque) MUST suppress.
        assert!(crate::tracker::is_true_fullscreen_candidate(
            0x8000_0000,
            0,
            false,
            LayeredVisibility::Opaque,
            "FullscreenGame",
            primary,
            &monitors
        ));
    }

    #[test]
    fn layered_classifier_distinguishes_opaque_invisible_and_per_pixel_unknown() {
        const WS_EX_LAYERED: u32 = 0x0008_0000;
        const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
        const LWA_COLORKEY: u32 = 0x0000_0001;
        const LWA_ALPHA: u32 = 0x0000_0002;

        assert_eq!(
            classify_layered_window(0, None),
            LayeredVisibility::NotLayered
        );
        assert_eq!(
            classify_layered_window(WS_EX_LAYERED | WS_EX_TRANSPARENT, Some((255, LWA_ALPHA))),
            LayeredVisibility::Invisible
        );
        assert_eq!(
            classify_layered_window(WS_EX_LAYERED, Some((0, LWA_ALPHA))),
            LayeredVisibility::Invisible
        );
        assert_eq!(
            classify_layered_window(WS_EX_LAYERED, None),
            LayeredVisibility::PerPixelUnknown
        );
        assert_eq!(
            classify_layered_window(WS_EX_LAYERED, Some((180, LWA_ALPHA))),
            LayeredVisibility::PerPixelUnknown
        );
        assert_eq!(
            classify_layered_window(WS_EX_LAYERED, Some((255, LWA_COLORKEY | LWA_ALPHA))),
            LayeredVisibility::PerPixelUnknown
        );
        assert_eq!(
            classify_layered_window(WS_EX_LAYERED, Some((255, LWA_ALPHA))),
            LayeredVisibility::Opaque
        );
    }

    #[test]
    fn destroy_queue_overflow_invalidates_identities_preserving_monotonic_ids() {
        let mut table = IdentityTable::default();
        let tracked = WindowIdentity {
            hwnd: 99999,
            pid: 55,
            tid: 9,
        };
        let before = table.id_for(tracked);

        let mut queue = DestroyedQueue::default();
        for h in 1..=(MAX_DESTROYED_QUEUE as isize + 1) {
            queue.record(h);
        }
        queue.drain_into(&mut table);

        let after = table.id_for(tracked);
        assert!(
            after > before,
            "overflow should invalidate known identities while preserving strictly increasing IDs"
        );
    }

    #[test]
    fn canonicalize_monitors_sorts_dedups_and_rejects_empty() {
        use wf_core::Rect;

        let primary = Rect::new(0, 0, 1920, 1080);
        let left = Rect::new(-1920, 0, 0, 1080);
        let empty = Rect::new(10, 10, 10, 50);

        let sorted = canonicalize_monitors(vec![primary, empty, left, primary])
            .expect("valid monitors should canonicalize");
        assert_eq!(sorted, vec![left, primary]);

        assert!(canonicalize_monitors(vec![empty]).is_err());
    }

    #[test]
    fn hook_destroyed_router_isolates_multiple_trackers() {
        let mut router = HookDestroyedRouter::default();
        router.register(101);
        router.register(202);

        let a = WindowIdentity {
            hwnd: 5000,
            pid: 10,
            tid: 1,
        };
        let b = WindowIdentity {
            hwnd: 5000,
            pid: 10,
            tid: 1,
        };

        let mut table_one = IdentityTable::default();
        let mut table_two = IdentityTable::default();
        let id_one_before = table_one.id_for(a);
        let id_two_before = table_two.id_for(b);

        router.record(101, 5000);
        // Draining tracker 202 must NOT consume notifications delivered to hook 101.
        router.drain_into(202, &mut table_two);
        assert_eq!(table_two.id_for(b), id_two_before);

        router.drain_into(101, &mut table_one);
        assert!(table_one.id_for(a) > id_one_before);

        router.unregister(101);
        router.unregister(202);
    }

    #[test]
    fn real_display_adapter_filter_rejects_mirror_and_unattached_devices() {
        const ATTACHED: u32 = 0x0000_0001;
        const MIRROR: u32 = 0x0000_0008;

        assert!(is_real_display_adapter(ATTACHED));
        assert!(!is_real_display_adapter(0));
        assert!(!is_real_display_adapter(ATTACHED | MIRROR));
    }

    #[test]
    fn reconcile_monitors_rejects_unmatched_device_and_filters_mirrors() {
        use wf_core::Rect;

        const ATTACHED: u32 = 0x0000_0001;
        const MIRROR: u32 = 0x0000_0008;

        let mut adapters = HashMap::new();
        adapters.insert(r"\\.\display1".to_string(), ATTACHED);
        adapters.insert(r"\\.\display2".to_string(), ATTACHED | MIRROR);

        let filtered = reconcile_monitors_with_adapters(
            vec![
                (r"\\.\display1".to_string(), Rect::new(0, 0, 1920, 1080)),
                (r"\\.\display2".to_string(), Rect::new(1920, 0, 3200, 720)),
            ],
            &adapters,
        )
        .expect("real + mirror devices should reconcile cleanly");
        assert_eq!(filtered, vec![Rect::new(0, 0, 1920, 1080)]);

        // Unmatched device missing from adapter scan must fail closed.
        let unmatched = reconcile_monitors_with_adapters(
            vec![
                (r"\\.\display1".to_string(), Rect::new(0, 0, 1920, 1080)),
                (r"\\.\display99".to_string(), Rect::new(1920, 0, 3840, 1080)),
            ],
            &adapters,
        );
        assert!(unmatched.is_err());
    }

    #[cfg(windows)]
    #[test]
    fn desktop_tracker_snapshot_succeeds_with_monitors() {
        use wf_core::SceneSource;

        let dpi_ok = crate::init_dpi_awareness();
        assert!(dpi_ok, "expected Per-Monitor DPI awareness on Windows");
        let mut tracker = crate::DesktopTracker::new().expect("DesktopTracker::new should succeed");
        let scene = tracker
            .snapshot()
            .expect("DesktopTracker::snapshot should complete on desktop");
        assert!(!scene.monitors.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn monitor_enumeration_returns_non_empty_physical_monitors() {
        let dpi_ok = crate::init_dpi_awareness();
        assert!(dpi_ok, "expected Per-Monitor DPI awareness on Windows");
        let monitors = crate::enumerate_monitors().expect("monitor enumeration should succeed");
        assert!(!monitors.is_empty());
        assert!(monitors.iter().all(|m| !m.is_empty()));
    }

    #[test]
    fn release_url_validation_allows_https_and_rejects_unsafe_schemes() {
        assert!(crate::is_allowed_release_url(
            wf_core::config::RELEASES_LATEST_URL
        ));
        assert!(!crate::is_allowed_release_url("https://"));
        assert!(!crate::is_allowed_release_url("https://github.com/"));
        assert!(!crate::is_allowed_release_url(
            "https://example.com/releases"
        ));
        assert!(!crate::is_allowed_release_url(
            "https://github.com/user/repo with space"
        ));
        assert!(!crate::is_allowed_release_url("http://example.com"));
        assert!(!crate::is_allowed_release_url("file:///C:/Windows/cmd.exe"));
        assert!(!crate::is_allowed_release_url("cmd.exe"));
        assert!(!crate::is_allowed_release_url("https://example.com/\nfoo"));
    }
}
