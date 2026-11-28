//! Physical cursor coordinate sampling across multi-monitor desktops.

use wf_core::{CursorSample, CursorSource};

use crate::error::Win32Error;

/// Platform cursor source reading signed physical screen coordinates.
#[derive(Debug, Clone, Copy, Default)]
pub struct Win32CursorSource;

impl Win32CursorSource {
    /// Creates a new Win32 physical cursor source.
    pub const fn new() -> Self {
        Self
    }
}

/// Converts raw signed Win32 cursor coordinates into an active [`CursorSample`].
#[inline]
pub(crate) const fn cursor_sample_from_point(x: i32, y: i32) -> CursorSample {
    CursorSample { x, y, active: true }
}

impl CursorSource for Win32CursorSource {
    type Error = Win32Error;

    #[cfg(windows)]
    fn sample_cursor(&mut self) -> Result<CursorSample, Self::Error> {
        use windows::Win32::Foundation::{E_ACCESSDENIED, POINT};
        use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetPhysicalCursorPos};

        let mut pt = POINT::default();
        // SAFETY: `pt` is a valid stack-allocated `POINT` exclusively borrowed mutably
        // for the duration of `GetPhysicalCursorPos`.
        if unsafe { GetPhysicalCursorPos(&mut pt) }.is_ok() {
            return Ok(cursor_sample_from_point(pt.x, pt.y));
        }

        let mut fallback = POINT::default();
        // SAFETY: `fallback` is a valid stack-allocated `POINT` exclusively borrowed mutably
        // for the duration of `GetCursorPos`.
        match unsafe { GetCursorPos(&mut fallback) } {
            Ok(()) => Ok(cursor_sample_from_point(fallback.x, fallback.y)),
            // Locked desktop, UAC prompt, or non-interactive session denies cursor access;
            // report an inactive sample rather than treating it as a fatal error.
            Err(err) if err.code() == E_ACCESSDENIED => Ok(CursorSample::default()),
            Err(err) => Err(Win32Error::from_windows("GetCursorPos", err)),
        }
    }

    #[cfg(not(windows))]
    fn sample_cursor(&mut self) -> Result<CursorSample, Self::Error> {
        Ok(CursorSample::default())
    }
}

#[cfg(test)]
mod tests {
    use super::cursor_sample_from_point;

    #[test]
    fn negative_multi_monitor_coordinates_are_preserved() {
        let sample = cursor_sample_from_point(-1920, -450);
        assert!(sample.active);
        assert_eq!(sample.x, -1920);
        assert_eq!(sample.y, -450);
    }

    #[cfg(windows)]
    #[test]
    fn sample_cursor_succeeds_on_windows_desktop() {
        use wf_core::{CursorSample, CursorSource};

        let _ = crate::init_dpi_awareness();
        let mut source = super::Win32CursorSource::new();
        let sample = source.sample_cursor().expect(
            "Win32CursorSource::sample_cursor should succeed or report inactive on secure desktop",
        );
        if !sample.active {
            assert_eq!(sample, CursorSample::default());
        }
    }
}
