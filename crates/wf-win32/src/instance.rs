//! Named-mutex single-instance guard so launching twice does not duplicate overlays.

use crate::error::Win32Error;

/// Holds an OS named mutex for the lifetime of the desktop process.
pub struct SingleInstanceGuard {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
}

impl SingleInstanceGuard {
    /// Acquires `name`, returning `Ok(None)` if another instance already holds it.
    #[cfg(windows)]
    pub fn acquire(name: &str) -> Result<Option<Self>, Win32Error> {
        use windows::Win32::Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, SetLastError, WIN32_ERROR,
        };
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::core::PCWSTR;

        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { SetLastError(WIN32_ERROR(0)) };
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
            .map_err(|e| Win32Error::from_windows("CreateMutexW failed", e))?;
        let last = unsafe { GetLastError() };
        if last == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Ok(None);
        }
        Ok(Some(Self { handle }))
    }

    #[cfg(not(windows))]
    pub fn acquire(_name: &str) -> Result<Option<Self>, Win32Error> {
        Ok(Some(Self {}))
    }
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.handle);
            }
            self.handle = windows::Win32::Foundation::HANDLE::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SingleInstanceGuard;

    #[test]
    fn single_instance_guard_blocks_duplicate_and_releases_on_drop() {
        let name = format!("Local\\WindowFrostTestMutex_{}", std::process::id());
        let first = SingleInstanceGuard::acquire(&name)
            .expect("first acquire should succeed")
            .expect("first acquire should own mutex");

        let duplicate = SingleInstanceGuard::acquire(&name).expect("duplicate check should work");
        assert!(duplicate.is_none());

        drop(first);

        let reacquired = SingleInstanceGuard::acquire(&name)
            .expect("reacquire after drop should succeed")
            .expect("mutex should be free after drop");
        drop(reacquired);
    }
}
