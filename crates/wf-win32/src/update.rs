//! Non-blocking background GitHub Release update checker using WinHTTP.

use std::sync::mpsc::{self, Receiver, TryRecvError};

/// Whether an update check was triggered automatically or by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateCheckKind {
    Automatic,
    Manual,
}

/// Result reported by checking the public GitHub Releases endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpdateAvailable { tag: String },
    UpToDate,
    Failed(String),
}

/// Completed background update check event ready for UI dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCheckEvent {
    pub kind: UpdateCheckKind,
    pub outcome: UpdateCheckOutcome,
}

/// Non-blocking single-flight background release checker.
pub struct UpdateChecker {
    rx: Option<Receiver<UpdateCheckEvent>>,
    in_flight: bool,
}

impl Default for UpdateChecker {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateChecker {
    /// Creates an idle update checker with no active network check.
    pub const fn new() -> Self {
        Self {
            rx: None,
            in_flight: false,
        }
    }

    /// Returns `true` when a background check thread is currently active.
    pub const fn is_in_flight(&self) -> bool {
        self.in_flight
    }

    /// Spawns a background update check if none is active. Returns `false` if already running.
    pub fn start_check(&mut self, kind: UpdateCheckKind) -> bool {
        self.start_check_with(kind, || {
            fetch_latest_release_outcome(wf_core::config::RELEASES_LATEST_URL, wf_core::APP_VERSION)
        })
    }

    fn start_check_with<F>(&mut self, kind: UpdateCheckKind, runner: F) -> bool
    where
        F: FnOnce() -> UpdateCheckOutcome + Send + 'static,
    {
        if self.in_flight {
            return false;
        }
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("wf-update-check".to_string())
            .spawn(move || {
                let outcome = runner();
                let _ = tx.send(UpdateCheckEvent { kind, outcome });
            });
        match spawned {
            Ok(_) => {
                self.rx = Some(rx);
                self.in_flight = true;
                true
            }
            Err(err) => {
                let (fallback_tx, fallback_rx) = mpsc::channel();
                let _ = fallback_tx.send(UpdateCheckEvent {
                    kind,
                    outcome: UpdateCheckOutcome::Failed(format!(
                        "failed to spawn update thread: {err}"
                    )),
                });
                self.rx = Some(fallback_rx);
                self.in_flight = true;
                true
            }
        }
    }

    /// Polls for a finished check without blocking the UI/render loop.
    pub fn poll(&mut self) -> Option<UpdateCheckEvent> {
        let rx = self.rx.as_ref()?;
        match rx.try_recv() {
            Ok(event) => {
                self.rx = None;
                self.in_flight = false;
                Some(event)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                self.in_flight = false;
                None
            }
        }
    }
}

#[cfg(windows)]
fn fetch_latest_release_outcome(url: &str, current_version: &str) -> UpdateCheckOutcome {
    use std::ffi::c_void;
    use wf_core::{UpdateStatus, update};
    use windows::Win32::Networking::WinHttp::{
        INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION,
        WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WinHttpSetTimeouts,
    };
    use windows::core::{PCWSTR, w};

    struct WinHttpHandle(*mut c_void);

    impl WinHttpHandle {
        fn new(handle: *mut c_void, context: &'static str) -> Result<Self, String> {
            if handle.is_null() {
                Err(crate::error::Win32Error::last_error(context).to_string())
            } else {
                Ok(Self(handle))
            }
        }
    }

    impl Drop for WinHttpHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an owned non-null `HINTERNET` handle opened via WinHTTP.
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
                self.0 = std::ptr::null_mut();
            }
        }
    }

    fn to_wide_null(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let Some((host, path)) = update::parse_https_host_and_path(url) else {
        return UpdateCheckOutcome::Failed("invalid HTTPS release URL".to_string());
    };

    let ua_w = to_wide_null(&format!("WindowFrost/{current_version}"));
    // SAFETY: `ua_w` is a live null-terminated UTF-16 user-agent string.
    let mut raw_session = unsafe {
        WinHttpOpen(
            PCWSTR(ua_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if raw_session.is_null() {
        // SAFETY: Retry `WinHttpOpen` with `WINHTTP_ACCESS_TYPE_DEFAULT_PROXY` using valid `ua_w`.
        raw_session = unsafe {
            WinHttpOpen(
                PCWSTR(ua_w.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        };
    }
    let session = match WinHttpHandle::new(raw_session, "WinHttpOpen failed") {
        Ok(h) => h,
        Err(err) => return UpdateCheckOutcome::Failed(err),
    };

    // SAFETY: `session.0` is a valid WinHTTP session handle and timeouts are finite milliseconds.
    let _ = unsafe { WinHttpSetTimeouts(session.0, 5_000, 5_000, 5_000, 8_000) };

    let host_w = to_wide_null(host);
    // SAFETY: `session.0` is valid and `host_w` is null-terminated UTF-16.
    let raw_conn = unsafe {
        WinHttpConnect(
            session.0,
            PCWSTR(host_w.as_ptr()),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        )
    };
    let conn = match WinHttpHandle::new(raw_conn, "WinHttpConnect failed") {
        Ok(h) => h,
        Err(err) => return UpdateCheckOutcome::Failed(err),
    };

    let path_w = to_wide_null(path);
    // SAFETY: `conn.0` is valid, `"HEAD"` is a static null-terminated UTF-16 literal, and `path_w` is valid.
    let raw_req = unsafe {
        WinHttpOpenRequest(
            conn.0,
            w!("HEAD"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    let req = match WinHttpHandle::new(raw_req, "WinHttpOpenRequest failed") {
        Ok(h) => h,
        Err(err) => return UpdateCheckOutcome::Failed(err),
    };

    let disable_redirects = WINHTTP_DISABLE_REDIRECTS.to_ne_bytes();
    // SAFETY: `req.0` is a valid request handle and `disable_redirects` is a 4-byte `DWORD` buffer.
    if let Err(err) = unsafe {
        WinHttpSetOption(
            Some(req.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&disable_redirects),
        )
    } {
        return UpdateCheckOutcome::Failed(
            crate::error::Win32Error::from_windows("WinHttpSetOption(DISABLE_REDIRECTS)", err)
                .to_string(),
        );
    }

    // SAFETY: `req.0` is a valid configured WinHTTP request handle with empty headers and body.
    if let Err(err) = unsafe { WinHttpSendRequest(req.0, None, None, 0, 0, 0) } {
        return UpdateCheckOutcome::Failed(
            crate::error::Win32Error::from_windows("WinHttpSendRequest", err).to_string(),
        );
    }

    // SAFETY: `req.0` completed `WinHttpSendRequest` successfully.
    if let Err(err) = unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) } {
        return UpdateCheckOutcome::Failed(
            crate::error::Win32Error::from_windows("WinHttpReceiveResponse", err).to_string(),
        );
    }

    let mut status_code: u32 = 0;
    let mut status_len: u32 = size_of::<u32>() as u32;
    // SAFETY: `status_code` points to a mutable 4-byte buffer of size `status_len`.
    if let Err(err) = unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status_code).cast()),
            &mut status_len,
            std::ptr::null_mut(),
        )
    } {
        return UpdateCheckOutcome::Failed(
            crate::error::Win32Error::from_windows("WinHttpQueryHeaders(STATUS_CODE)", err)
                .to_string(),
        );
    }

    match status_code {
        301 | 302 | 303 | 307 | 308 => {
            let mut loc_buf = vec![0u16; 2048];
            let mut loc_bytes: u32 = (loc_buf.len() * size_of::<u16>()) as u32;
            // SAFETY: `loc_buf` is a live mutable UTF-16 buffer whose byte capacity is `loc_bytes`.
            if let Err(err) = unsafe {
                WinHttpQueryHeaders(
                    req.0,
                    WINHTTP_QUERY_LOCATION,
                    PCWSTR::null(),
                    Some(loc_buf.as_mut_ptr().cast()),
                    &mut loc_bytes,
                    std::ptr::null_mut(),
                )
            } {
                return UpdateCheckOutcome::Failed(
                    crate::error::Win32Error::from_windows("WinHttpQueryHeaders(LOCATION)", err)
                        .to_string(),
                );
            }
            let units = (loc_bytes as usize / size_of::<u16>()).min(loc_buf.len());
            let location = String::from_utf16_lossy(&loc_buf[..units]);
            let Some(tag) = update::extract_release_tag_from_location(&location) else {
                return UpdateCheckOutcome::UpToDate;
            };
            match update::evaluate_release_tag(current_version, tag) {
                UpdateStatus::UpdateAvailable { tag, .. } => {
                    UpdateCheckOutcome::UpdateAvailable { tag }
                }
                UpdateStatus::UpToDate { .. } => UpdateCheckOutcome::UpToDate,
                UpdateStatus::InvalidTag => UpdateCheckOutcome::Failed(format!(
                    "unrecognized release tag '{tag}' in Location header"
                )),
            }
        }
        200 | 404 => UpdateCheckOutcome::UpToDate,
        other => UpdateCheckOutcome::Failed(format!("HTTP status {other}")),
    }
}

#[cfg(not(windows))]
fn fetch_latest_release_outcome(_url: &str, _current_version: &str) -> UpdateCheckOutcome {
    UpdateCheckOutcome::Failed("unsupported on non-Windows hosts".to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};

    use super::{UpdateCheckKind, UpdateCheckOutcome, UpdateChecker};

    #[test]
    fn update_checker_deduplicates_in_flight_requests_and_polls_result() {
        let mut checker = UpdateChecker::new();
        assert!(!checker.is_in_flight());
        assert_eq!(checker.poll(), None);

        let barrier = Arc::new(Barrier::new(2));
        let worker_barrier = Arc::clone(&barrier);
        assert!(checker.start_check_with(UpdateCheckKind::Manual, move || {
            worker_barrier.wait();
            UpdateCheckOutcome::UpdateAvailable {
                tag: "v0.9.0".to_string(),
            }
        }));
        assert!(checker.is_in_flight());
        // Concurrent check is rejected while first request is still running.
        assert!(!checker.start_check_with(UpdateCheckKind::Automatic, || {
            UpdateCheckOutcome::UpToDate
        }));
        assert_eq!(checker.poll(), None);

        barrier.wait();
        let deadline = Instant::now() + Duration::from_secs(2);
        let event = loop {
            if let Some(ev) = checker.poll() {
                break ev;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for mock UpdateChecker event"
            );
            std::thread::sleep(Duration::from_millis(5));
        };

        assert!(!checker.is_in_flight());
        assert_eq!(event.kind, UpdateCheckKind::Manual);
        assert_eq!(
            event.outcome,
            UpdateCheckOutcome::UpdateAvailable {
                tag: "v0.9.0".to_string()
            }
        );
        assert_eq!(checker.poll(), None);
    }
}
