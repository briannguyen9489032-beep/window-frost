//! Error type for Win32 desktop integration.

use std::fmt;

/// Error returned by Win32 overlay, monitor, tracker, or tray operations.
#[derive(Debug, Clone)]
pub struct Win32Error {
    context: &'static str,
    code: Option<u32>,
    message: String,
}

impl Win32Error {
    /// Creates an error with an explicit message.
    pub fn new(context: &'static str, message: impl Into<String>) -> Self {
        Self {
            context,
            code: None,
            message: message.into(),
        }
    }

    /// Creates an error from a Win32 error code.
    pub fn from_code(context: &'static str, code: u32, message: impl Into<String>) -> Self {
        Self {
            context,
            code: Some(code),
            message: message.into(),
        }
    }

    #[cfg(windows)]
    pub(crate) fn from_windows(context: &'static str, err: windows::core::Error) -> Self {
        Self {
            context,
            code: Some(err.code().0 as u32),
            message: err.message(),
        }
    }

    #[cfg(windows)]
    pub(crate) fn last_error(context: &'static str) -> Self {
        let err = windows::core::Error::from_thread();
        Self::from_windows(context, err)
    }
}

impl fmt::Display for Win32Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            Some(code) => write!(f, "{} (0x{:08X}): {}", self.context, code, self.message),
            None => write!(f, "{}: {}", self.context, self.message),
        }
    }
}

impl std::error::Error for Win32Error {}
