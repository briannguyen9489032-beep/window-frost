//! Per-user Windows startup registration (`HKCU\...\Run`).

use std::path::Path;

use crate::error::Win32Error;

/// Registry subkey under `HKEY_CURRENT_USER` storing per-user startup commands.
pub const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Registry value name used by Window Frost under the `Run` subkey.
pub const STARTUP_VALUE_NAME: &str = "WindowFrost";

/// Formats an executable path into a properly quoted Windows startup command string.
pub fn format_startup_command(exe_path: &Path) -> String {
    let raw = exe_path.as_os_str().to_string_lossy();
    let trimmed = raw.trim_matches('"');
    format!("\"{trimmed}\"")
}

/// Manages the `"WindowFrost"` value in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StartupEntry;

impl StartupEntry {
    /// Creates a handle for the standard per-user Window Frost startup entry.
    pub const fn new() -> Self {
        Self
    }

    /// Returns `true` when the startup registry value is present and non-empty.
    #[cfg(windows)]
    pub fn query_enabled(&self) -> Result<bool, Win32Error> {
        use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, WIN32_ERROR};
        use windows::Win32::System::Registry::{
            HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
            RegOpenKeyExW, RegQueryValueExW,
        };
        use windows::core::PCWSTR;

        let subkey_wide = to_wide_null(RUN_SUBKEY);
        let value_wide = to_wide_null(STARTUP_VALUE_NAME);

        let mut raw_key = windows::Win32::System::Registry::HKEY::default();
        // SAFETY: `subkey_wide` is null-terminated UTF-16 and `raw_key` is a stack out-pointer.
        let open_err = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR::from_raw(subkey_wide.as_ptr()),
                Some(0),
                KEY_QUERY_VALUE,
                &mut raw_key,
            )
        };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if open_err != WIN32_ERROR(0) {
            return Err(win32_reg_error("RegOpenKeyExW", open_err));
        }
        let key = RegKeyGuard(raw_key);

        let mut value_type = REG_VALUE_TYPE::default();
        let mut byte_len: u32 = 0;
        // SAFETY: `key.0` is an open registry key, `value_wide` is null-terminated UTF-16, and
        // passing `None` for the data pointer queries the required byte length cleanly.
        let size_err = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR::from_raw(value_wide.as_ptr()),
                None,
                Some(&mut value_type),
                None,
                Some(&mut byte_len),
            )
        };
        if size_err == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if size_err != WIN32_ERROR(0) && size_err != ERROR_MORE_DATA {
            return Err(win32_reg_error("RegQueryValueExW", size_err));
        }
        if value_type != REG_SZ && value_type != REG_EXPAND_SZ {
            return Ok(false);
        }
        if byte_len < 2 {
            return Ok(false);
        }

        let mut buf = vec![0u8; byte_len as usize];
        let mut actual_len = byte_len;
        // SAFETY: `buf` is allocated with `byte_len` bytes, matching `actual_len`.
        let read_err = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR::from_raw(value_wide.as_ptr()),
                None,
                Some(&mut value_type),
                Some(buf.as_mut_ptr()),
                Some(&mut actual_len),
            )
        };
        if read_err == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if read_err != WIN32_ERROR(0) {
            return Err(win32_reg_error("RegQueryValueExW", read_err));
        }

        let utf16: Vec<u16> = buf[..(actual_len as usize).min(buf.len())]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .take_while(|&unit| unit != 0)
            .collect();
        let text = String::from_utf16_lossy(&utf16);
        Ok(!text.trim().is_empty())
    }

    /// Non-Windows stub returning `Ok(false)`.
    #[cfg(not(windows))]
    pub fn query_enabled(&self) -> Result<bool, Win32Error> {
        Ok(false)
    }

    /// Registers or removes the `"WindowFrost"` command in `HKCU\...\Run`.
    #[cfg(windows)]
    pub fn set_enabled(&self, exe_path: &Path, enabled: bool) -> Result<(), Win32Error> {
        use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
        use windows::Win32::System::Registry::{
            HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCreateKeyExW,
            RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
        };
        use windows::core::PCWSTR;

        let subkey_wide = to_wide_null(RUN_SUBKEY);
        let value_wide = to_wide_null(STARTUP_VALUE_NAME);

        if enabled {
            let mut raw_key = windows::Win32::System::Registry::HKEY::default();
            // SAFETY: `subkey_wide` is null-terminated UTF-16 and `raw_key` is a valid out-pointer.
            let create_err = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR::from_raw(subkey_wide.as_ptr()),
                    Some(0),
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut raw_key,
                    None,
                )
            };
            if create_err != WIN32_ERROR(0) {
                return Err(win32_reg_error("RegCreateKeyExW", create_err));
            }
            let key = RegKeyGuard(raw_key);

            let cmd = format_startup_command(exe_path);
            let cmd_wide = to_wide_null(&cmd);
            // SAFETY: `cmd_wide` is a valid null-terminated UTF-16 buffer whose byte slice has
            // length `cmd_wide.len() * size_of::<u16>()`.
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    cmd_wide.as_ptr().cast::<u8>(),
                    cmd_wide.len() * std::mem::size_of::<u16>(),
                )
            };
            // SAFETY: `key.0` is open with `KEY_SET_VALUE`, `value_wide` is null-terminated UTF-16,
            // and `bytes` is a valid `REG_SZ` UTF-16 slice including its terminating NUL.
            let set_err = unsafe {
                RegSetValueExW(
                    key.0,
                    PCWSTR::from_raw(value_wide.as_ptr()),
                    Some(0),
                    REG_SZ,
                    Some(bytes),
                )
            };
            if set_err != WIN32_ERROR(0) {
                return Err(win32_reg_error("RegSetValueExW", set_err));
            }
            Ok(())
        } else {
            let mut raw_key = windows::Win32::System::Registry::HKEY::default();
            // SAFETY: `subkey_wide` is null-terminated UTF-16 and `raw_key` is a valid out-pointer.
            let open_err = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR::from_raw(subkey_wide.as_ptr()),
                    Some(0),
                    KEY_SET_VALUE,
                    &mut raw_key,
                )
            };
            if open_err == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            if open_err != WIN32_ERROR(0) {
                return Err(win32_reg_error("RegOpenKeyExW", open_err));
            }
            let key = RegKeyGuard(raw_key);

            // SAFETY: `key.0` is open with `KEY_SET_VALUE` and `value_wide` is null-terminated UTF-16.
            let del_err = unsafe { RegDeleteValueW(key.0, PCWSTR::from_raw(value_wide.as_ptr())) };
            if del_err != WIN32_ERROR(0) && del_err != ERROR_FILE_NOT_FOUND {
                return Err(win32_reg_error("RegDeleteValueW", del_err));
            }
            Ok(())
        }
    }

    /// Non-Windows stub returning `Ok(())`.
    #[cfg(not(windows))]
    pub fn set_enabled(&self, _exe_path: &Path, _enabled: bool) -> Result<(), Win32Error> {
        Ok(())
    }
}

#[cfg(windows)]
struct RegKeyGuard(windows::Win32::System::Registry::HKEY);

#[cfg(windows)]
impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a valid `HKEY` opened by `RegOpenKeyExW` or `RegCreateKeyExW`
        // and owned exclusively by this guard.
        let _ = unsafe { windows::Win32::System::Registry::RegCloseKey(self.0) };
    }
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn win32_reg_error(
    context: &'static str,
    err: windows::Win32::Foundation::WIN32_ERROR,
) -> Win32Error {
    Win32Error::from_windows(context, windows::core::Error::from(err))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::format_startup_command;

    #[test]
    fn format_startup_command_quotes_paths_with_spaces() {
        let with_spaces = Path::new(r"C:\Program Files\Window Frost\window-frost.exe");
        assert_eq!(
            format_startup_command(with_spaces),
            r#""C:\Program Files\Window Frost\window-frost.exe""#
        );

        let without_spaces = Path::new(r"C:\Tools\window-frost.exe");
        assert_eq!(
            format_startup_command(without_spaces),
            r#""C:\Tools\window-frost.exe""#
        );

        let already_quoted = Path::new(r#""C:\Program Files\Window Frost\window-frost.exe""#);
        assert_eq!(
            format_startup_command(already_quoted),
            r#""C:\Program Files\Window Frost\window-frost.exe""#
        );
    }
}
