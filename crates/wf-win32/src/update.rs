//! Non-blocking background GitHub Release update checker, interactive prompt, and verified self-updater.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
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

/// Result reported by the non-blocking native Windows update confirmation dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdatePromptOutcome {
    InstallAccepted { tag: String },
    InstallDeclined { tag: String },
    OpenReleasesAccepted,
    OpenReleasesDeclined,
}

/// Result reported by the background SHA-256 verified update downloader & binary stager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateInstallOutcome {
    ReadyToRelaunch { exe_path: PathBuf, tag: String },
    Failed { tag: String, error: String },
}

struct SingleFlightTask<T> {
    rx: Option<Receiver<T>>,
    in_flight: bool,
}

impl<T: Send + 'static> SingleFlightTask<T> {
    const fn new() -> Self {
        Self {
            rx: None,
            in_flight: false,
        }
    }

    const fn is_in_flight(&self) -> bool {
        self.in_flight
    }

    fn start_with<F>(&mut self, thread_name: &str, work: F) -> bool
    where
        F: FnOnce() -> T + Send + 'static,
    {
        if self.in_flight {
            return false;
        }
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name(thread_name.to_string())
            .spawn(move || {
                let value = work();
                let _ = tx.send(value);
            });
        match spawned {
            Ok(_) => {
                self.rx = Some(rx);
                self.in_flight = true;
                true
            }
            Err(_) => false,
        }
    }

    fn poll(&mut self) -> Option<T> {
        let rx = self.rx.as_ref()?;
        match rx.try_recv() {
            Ok(value) => {
                self.rx = None;
                self.in_flight = false;
                Some(value)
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

/// Non-blocking single-flight background release checker.
pub struct UpdateChecker {
    task: SingleFlightTask<UpdateCheckEvent>,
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
            task: SingleFlightTask::new(),
        }
    }

    /// Returns `true` when a background check thread is currently active.
    pub const fn is_in_flight(&self) -> bool {
        self.task.is_in_flight()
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
        self.task.start_with("wf-update-check", move || {
            let outcome = runner();
            UpdateCheckEvent { kind, outcome }
        })
    }

    /// Polls for a finished check without blocking the UI/render loop.
    pub fn poll(&mut self) -> Option<UpdateCheckEvent> {
        self.task.poll()
    }
}

/// Non-blocking interactive prompt asking the user whether to install or fall back to GitHub Releases.
pub struct UpdatePrompt {
    task: SingleFlightTask<UpdatePromptOutcome>,
}

impl Default for UpdatePrompt {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdatePrompt {
    /// Creates an idle prompt controller with no open dialog.
    pub const fn new() -> Self {
        Self {
            task: SingleFlightTask::new(),
        }
    }

    /// Returns `true` when an interactive update dialog is currently open.
    pub const fn is_open(&self) -> bool {
        self.task.is_in_flight()
    }

    /// Opens a non-blocking Yes/No confirmation asking whether to download and install `tag`.
    pub fn show_install_prompt(&mut self, tag: &str, current_version: &str) -> bool {
        let tag_owned = tag.to_string();
        let current_owned = current_version.to_string();
        self.show_install_prompt_with(move || show_install_dialog(&tag_owned, &current_owned))
    }

    fn show_install_prompt_with<F>(&mut self, runner: F) -> bool
    where
        F: FnOnce() -> UpdatePromptOutcome + Send + 'static,
    {
        self.task.start_with("wf-update-prompt", runner)
    }

    /// Opens a non-blocking Yes/No dialog offering GitHub Releases after an in-app update error.
    pub fn show_error_fallback_prompt(&mut self, tag: &str, error: &str) -> bool {
        let tag_owned = tag.to_string();
        let err_owned = error.to_string();
        self.task.start_with("wf-update-err-prompt", move || {
            show_error_fallback_dialog(&tag_owned, &err_owned)
        })
    }

    /// Polls for the user's Yes/No response without blocking the render loop.
    pub fn poll(&mut self) -> Option<UpdatePromptOutcome> {
        self.task.poll()
    }
}

/// Non-blocking single-flight updater that downloads, verifies SHA-256, and swaps the executable.
pub struct UpdateInstaller {
    task: SingleFlightTask<UpdateInstallOutcome>,
}

impl Default for UpdateInstaller {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateInstaller {
    /// Creates an idle updater with no active download.
    pub const fn new() -> Self {
        Self {
            task: SingleFlightTask::new(),
        }
    }

    /// Returns `true` while an update download/installation is running.
    pub const fn is_in_flight(&self) -> bool {
        self.task.is_in_flight()
    }

    /// Starts background download, SHA-256 verification, and executable staging for `tag`.
    pub fn start_install(&mut self, tag: String, current_exe: PathBuf) -> bool {
        self.start_install_with(move || download_verify_and_stage_update(&tag, &current_exe))
    }

    fn start_install_with<F>(&mut self, runner: F) -> bool
    where
        F: FnOnce() -> UpdateInstallOutcome + Send + 'static,
    {
        self.task.start_with("wf-update-install", runner)
    }

    /// Polls for completion without blocking the render loop.
    pub fn poll(&mut self) -> Option<UpdateInstallOutcome> {
        self.task.poll()
    }
}

fn companion_path(exe_path: &Path, suffix: &str) -> Option<PathBuf> {
    let file_name = exe_path.file_name()?.to_string_lossy();
    Some(exe_path.with_file_name(format!("{file_name}{suffix}")))
}

/// Removes a leftover `<exe>.old` backup binary from an earlier in-place self-update.
pub fn cleanup_previous_exe(current_exe: &Path) {
    if let Some(old_path) = companion_path(current_exe, ".old") {
        let _ = fs::remove_file(old_path);
    }
}

/// Stages `verified_bytes` into `current_exe` via atomic rename-aside (`current -> .old`, `.new -> current`)
/// with rollback if the final rename fails.
pub fn stage_binary_replacement(current_exe: &Path, verified_bytes: &[u8]) -> Result<(), String> {
    if verified_bytes.len() < 2 || &verified_bytes[..2] != b"MZ" {
        return Err("downloaded update payload is not a valid Windows executable".to_string());
    }
    let Some(new_path) = companion_path(current_exe, ".new") else {
        return Err("current executable path has no filename".to_string());
    };
    let Some(old_path) = companion_path(current_exe, ".old") else {
        return Err("current executable path has no filename".to_string());
    };

    let write_result = (|| -> std::io::Result<()> {
        let mut file = File::create(&new_path)?;
        file.write_all(verified_bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&new_path);
        return Err(format!("failed to write staged update file: {err}"));
    }

    if old_path.exists()
        && let Err(err) = fs::remove_file(&old_path)
    {
        let _ = fs::remove_file(&new_path);
        return Err(format!("failed to clear previous backup binary: {err}"));
    }

    if let Err(err) = fs::rename(current_exe, &old_path) {
        let _ = fs::remove_file(&new_path);
        return Err(format!("failed to move current executable aside: {err}"));
    }

    if let Err(err) = fs::rename(&new_path, current_exe) {
        let _ = fs::rename(&old_path, current_exe);
        let _ = fs::remove_file(&new_path);
        return Err(format!("failed to activate updated executable: {err}"));
    }

    Ok(())
}

fn download_verify_and_stage_update(tag: &str, current_exe: &Path) -> UpdateInstallOutcome {
    let Some((exe_url, sha_url)) = wf_core::update::release_asset_urls(tag) else {
        return UpdateInstallOutcome::Failed {
            tag: tag.to_string(),
            error: format!("invalid release tag '{tag}'"),
        };
    };

    const MAX_SHA256_BYTES: usize = 4_096;
    const MAX_EXE_BYTES: usize = 32 * 1024 * 1024;

    let sha_bytes = match download_https_bytes(&sha_url, wf_core::APP_VERSION, MAX_SHA256_BYTES) {
        Ok(bytes) => bytes,
        Err(error) => {
            return UpdateInstallOutcome::Failed {
                tag: tag.to_string(),
                error,
            };
        }
    };
    let sha_text = String::from_utf8_lossy(&sha_bytes);
    let Some(expected_sha) = wf_core::parse_sha256_checksum(&sha_text) else {
        return UpdateInstallOutcome::Failed {
            tag: tag.to_string(),
            error: "release checksum file did not contain a valid SHA-256 digest".to_string(),
        };
    };

    let exe_bytes = match download_https_bytes(&exe_url, wf_core::APP_VERSION, MAX_EXE_BYTES) {
        Ok(bytes) => bytes,
        Err(error) => {
            return UpdateInstallOutcome::Failed {
                tag: tag.to_string(),
                error,
            };
        }
    };
    let actual_sha = wf_core::sha256_hex(&exe_bytes);
    if actual_sha != expected_sha {
        return UpdateInstallOutcome::Failed {
            tag: tag.to_string(),
            error: format!("SHA-256 checksum mismatch (expected {expected_sha}, got {actual_sha})"),
        };
    }

    match stage_binary_replacement(current_exe, &exe_bytes) {
        Ok(()) => UpdateInstallOutcome::ReadyToRelaunch {
            exe_path: current_exe.to_path_buf(),
            tag: tag.to_string(),
        },
        Err(error) => UpdateInstallOutcome::Failed {
            tag: tag.to_string(),
            error,
        },
    }
}

#[cfg(windows)]
fn to_wide_null(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn show_install_dialog(tag: &str, current_version: &str) -> UpdatePromptOutcome {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONINFORMATION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    };
    use windows::core::{PCWSTR, w};

    let body = format!(
        "A new version of Window Frost ({tag}) is available (installed: v{current_version}).\n\nDo you want to download and install this update now?"
    );
    let body_w = to_wide_null(&body);
    // SAFETY: `body_w` is a live null-terminated UTF-16 string and caption is a static literal; `hwnd` is `None`.
    let choice = unsafe {
        MessageBoxW(
            None,
            PCWSTR(body_w.as_ptr()),
            w!("Window Frost Update Available"),
            MB_YESNO | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST,
        )
    };
    if choice == IDYES {
        UpdatePromptOutcome::InstallAccepted {
            tag: tag.to_string(),
        }
    } else {
        UpdatePromptOutcome::InstallDeclined {
            tag: tag.to_string(),
        }
    }
}

#[cfg(not(windows))]
fn show_install_dialog(tag: &str, _current_version: &str) -> UpdatePromptOutcome {
    UpdatePromptOutcome::InstallDeclined {
        tag: tag.to_string(),
    }
}

#[cfg(windows)]
fn show_error_fallback_dialog(tag: &str, error: &str) -> UpdatePromptOutcome {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    };
    use windows::core::{PCWSTR, w};

    let body = format!(
        "Automatic update to {tag} could not complete:\n{error}\n\nOpen the GitHub Releases page in your browser to download it manually?"
    );
    let body_w = to_wide_null(&body);
    // SAFETY: `body_w` is a live null-terminated UTF-16 string and caption is a static literal; `hwnd` is `None`.
    let choice = unsafe {
        MessageBoxW(
            None,
            PCWSTR(body_w.as_ptr()),
            w!("Window Frost Update"),
            MB_YESNO | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST,
        )
    };
    if choice == IDYES {
        UpdatePromptOutcome::OpenReleasesAccepted
    } else {
        UpdatePromptOutcome::OpenReleasesDeclined
    }
}

#[cfg(not(windows))]
fn show_error_fallback_dialog(_tag: &str, _error: &str) -> UpdatePromptOutcome {
    UpdatePromptOutcome::OpenReleasesDeclined
}

#[cfg(windows)]
struct WinHttpHandle(*mut std::ffi::c_void);

#[cfg(windows)]
impl WinHttpHandle {
    fn new(handle: *mut std::ffi::c_void, context: &'static str) -> Result<Self, String> {
        if handle.is_null() {
            Err(crate::error::Win32Error::last_error(context).to_string())
        } else {
            Ok(Self(handle))
        }
    }
}

#[cfg(windows)]
impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is an owned non-null `HINTERNET` handle opened via WinHTTP.
            unsafe {
                let _ = windows::Win32::Networking::WinHttp::WinHttpCloseHandle(self.0);
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

#[cfg(windows)]
fn open_winhttp_session(
    current_version: &str,
    recv_timeout_ms: i32,
) -> Result<WinHttpHandle, String> {
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WinHttpOpen,
        WinHttpSetTimeouts,
    };
    use windows::core::PCWSTR;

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
    let session = WinHttpHandle::new(raw_session, "WinHttpOpen failed")?;
    // SAFETY: `session.0` is a valid WinHTTP session handle and timeouts are finite milliseconds.
    let _ = unsafe { WinHttpSetTimeouts(session.0, 5_000, 10_000, 10_000, recv_timeout_ms) };
    Ok(session)
}

#[cfg(windows)]
fn query_status_code(req: &WinHttpHandle) -> Result<u32, String> {
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpQueryHeaders,
    };
    use windows::core::PCWSTR;

    let mut status_code: u32 = 0;
    let mut status_len: u32 = size_of::<u32>() as u32;
    // SAFETY: `status_code` points to a mutable 4-byte buffer of size `status_len` for valid `req.0`.
    unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status_code).cast()),
            &mut status_len,
            std::ptr::null_mut(),
        )
    }
    .map_err(|err| {
        crate::error::Win32Error::from_windows("WinHttpQueryHeaders(STATUS_CODE)", err).to_string()
    })?;
    Ok(status_code)
}

#[cfg(windows)]
fn fetch_latest_release_outcome(url: &str, current_version: &str) -> UpdateCheckOutcome {
    use wf_core::{UpdateStatus, update};
    use windows::Win32::Networking::WinHttp::{
        INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_LOCATION, WinHttpConnect, WinHttpOpenRequest,
        WinHttpQueryHeaders, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    };
    use windows::core::{PCWSTR, w};

    let Some((host, path)) = update::parse_https_host_and_path(url) else {
        return UpdateCheckOutcome::Failed("invalid HTTPS release URL".to_string());
    };

    let session = match open_winhttp_session(current_version, 8_000) {
        Ok(h) => h,
        Err(err) => return UpdateCheckOutcome::Failed(err),
    };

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
    // SAFETY: `conn.0` is valid, `"HEAD"` is a static literal, and `path_w` is null-terminated UTF-16.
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

    let status_code = match query_status_code(&req) {
        Ok(code) => code,
        Err(err) => return UpdateCheckOutcome::Failed(err),
    };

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

#[cfg(windows)]
fn download_https_bytes(
    url: &str,
    current_version: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    use windows::Win32::Networking::WinHttp::{
        INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP, WinHttpConnect, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption,
    };
    use windows::core::{PCWSTR, w};

    let (host, path) = wf_core::update::parse_https_host_and_path(url)
        .ok_or_else(|| "invalid HTTPS asset URL".to_string())?;
    let session = open_winhttp_session(current_version, 30_000)?;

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
    let conn = WinHttpHandle::new(raw_conn, "WinHttpConnect failed")?;

    let path_w = to_wide_null(path);
    // SAFETY: `conn.0` is valid, `"GET"` is a static literal, and `path_w` is null-terminated UTF-16.
    let raw_req = unsafe {
        WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    let req = WinHttpHandle::new(raw_req, "WinHttpOpenRequest failed")?;

    let redirect_policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP.to_ne_bytes();
    // SAFETY: `req.0` is valid and `redirect_policy` is a 4-byte `DWORD` option buffer.
    unsafe {
        WinHttpSetOption(
            Some(req.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redirect_policy),
        )
    }
    .map_err(|err| {
        crate::error::Win32Error::from_windows("WinHttpSetOption(REDIRECT_POLICY)", err).to_string()
    })?;

    // SAFETY: `req.0` is a valid configured WinHTTP request handle.
    unsafe { WinHttpSendRequest(req.0, None, None, 0, 0, 0) }.map_err(|err| {
        crate::error::Win32Error::from_windows("WinHttpSendRequest", err).to_string()
    })?;

    // SAFETY: `req.0` completed `WinHttpSendRequest` successfully.
    unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) }.map_err(|err| {
        crate::error::Win32Error::from_windows("WinHttpReceiveResponse", err).to_string()
    })?;

    let status_code = query_status_code(&req)?;
    if status_code != 200 {
        return Err(format!("HTTP status {status_code}"));
    }

    let mut out = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let mut available: u32 = 0;
        // SAFETY: `req.0` is an open response handle and `available` receives byte count.
        unsafe { WinHttpQueryDataAvailable(req.0, &mut available) }.map_err(|err| {
            crate::error::Win32Error::from_windows("WinHttpQueryDataAvailable", err).to_string()
        })?;
        if available == 0 {
            break;
        }
        let mut remaining = available as usize;
        while remaining > 0 {
            let want = remaining.min(chunk.len()) as u32;
            let mut read: u32 = 0;
            // SAFETY: `chunk` has `want <= chunk.len()` bytes available for `WinHttpReadData`.
            unsafe { WinHttpReadData(req.0, chunk.as_mut_ptr().cast(), want, &mut read) }.map_err(
                |err| crate::error::Win32Error::from_windows("WinHttpReadData", err).to_string(),
            )?;
            if read == 0 {
                return Ok(out);
            }
            let got = read as usize;
            if out.len() + got > max_bytes {
                return Err(format!(
                    "downloaded update exceeded maximum allowed size ({max_bytes} bytes)"
                ));
            }
            out.extend_from_slice(&chunk[..got]);
            remaining = remaining.saturating_sub(got);
        }
    }
    Ok(out)
}

#[cfg(not(windows))]
fn fetch_latest_release_outcome(_url: &str, _current_version: &str) -> UpdateCheckOutcome {
    UpdateCheckOutcome::Failed("unsupported on non-Windows hosts".to_string())
}

#[cfg(not(windows))]
fn download_https_bytes(
    _url: &str,
    _current_version: &str,
    _max_bytes: usize,
) -> Result<Vec<u8>, String> {
    Err("unsupported on non-Windows hosts".to_string())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};

    use super::{
        UpdateCheckKind, UpdateCheckOutcome, UpdateChecker, UpdateInstallOutcome, UpdateInstaller,
        UpdatePrompt, UpdatePromptOutcome, cleanup_previous_exe, stage_binary_replacement,
    };

    #[test]
    fn update_checker_prompt_and_installer_deduplicate_in_flight_requests() {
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
        assert_eq!(checker.poll(), None);

        let mut prompt = UpdatePrompt::new();
        assert!(!prompt.is_open());
        let p_barrier = Arc::new(Barrier::new(2));
        let p_worker = Arc::clone(&p_barrier);
        assert!(prompt.show_install_prompt_with(move || {
            p_worker.wait();
            UpdatePromptOutcome::InstallAccepted {
                tag: "v0.9.0".to_string(),
            }
        }));
        assert!(prompt.is_open());
        assert!(!prompt.show_install_prompt_with(|| {
            UpdatePromptOutcome::InstallDeclined {
                tag: "v0.9.0".to_string(),
            }
        }));
        p_barrier.wait();
        let p_deadline = Instant::now() + Duration::from_secs(2);
        let p_out = loop {
            if let Some(ev) = prompt.poll() {
                break ev;
            }
            assert!(Instant::now() < p_deadline);
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(
            p_out,
            UpdatePromptOutcome::InstallAccepted {
                tag: "v0.9.0".to_string()
            }
        );
        assert!(!prompt.is_open());

        let mut installer = UpdateInstaller::new();
        assert!(!installer.is_in_flight());
        let i_barrier = Arc::new(Barrier::new(2));
        let i_worker = Arc::clone(&i_barrier);
        assert!(installer.start_install_with(move || {
            i_worker.wait();
            UpdateInstallOutcome::Failed {
                tag: "v0.9.0".to_string(),
                error: "mock".to_string(),
            }
        }));
        assert!(installer.is_in_flight());
        assert!(
            !installer.start_install_with(|| UpdateInstallOutcome::Failed {
                tag: "v0.9.0".to_string(),
                error: "dup".to_string(),
            })
        );
        i_barrier.wait();
        let i_deadline = Instant::now() + Duration::from_secs(2);
        let i_out = loop {
            if let Some(ev) = installer.poll() {
                break ev;
            }
            assert!(Instant::now() < i_deadline);
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(!installer.is_in_flight());
        assert_eq!(
            i_out,
            UpdateInstallOutcome::Failed {
                tag: "v0.9.0".to_string(),
                error: "mock".to_string(),
            }
        );
    }

    #[test]
    fn stage_binary_replacement_swaps_valid_pe_and_cleanup_removes_old() {
        let dir = std::env::temp_dir().join(format!("wf-stage-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        let exe_path = dir.join("window-frost.exe");
        let old_path = dir.join("window-frost.exe.old");
        let new_path = dir.join("window-frost.exe.new");

        let original_bytes = b"MZ-old-build-payload";
        let updated_bytes = b"MZ-new-build-payload";
        fs::write(&exe_path, original_bytes).expect("write original exe");

        // Rejects invalid non-PE payload without modifying original binary.
        let err = stage_binary_replacement(&exe_path, b"NOT-A-PE")
            .expect_err("non-MZ payload must be rejected");
        assert!(err.contains("valid Windows executable"));
        assert_eq!(fs::read(&exe_path).unwrap(), original_bytes);
        assert!(!old_path.exists());
        assert!(!new_path.exists());

        // Valid payload swaps current -> .old and .new -> current cleanly.
        stage_binary_replacement(&exe_path, updated_bytes).expect("staging valid PE should pass");
        assert_eq!(fs::read(&exe_path).unwrap(), updated_bytes);
        assert_eq!(fs::read(&old_path).unwrap(), original_bytes);
        assert!(!new_path.exists());

        // Startup cleanup removes leftover .old binary.
        cleanup_previous_exe(&exe_path);
        assert!(!old_path.exists());
        assert_eq!(fs::read(&exe_path).unwrap(), updated_bytes);

        let _ = fs::remove_dir_all(&dir);
    }
}
