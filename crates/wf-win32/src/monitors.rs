//! Physical monitor enumeration via EnumDisplayMonitors.

use wf_core::Rect;

use crate::error::Win32Error;

/// Validates, sorts deterministically, and deduplicates physical monitor rects.
pub(crate) fn canonicalize_monitors(monitors: Vec<Rect>) -> Result<Vec<Rect>, Win32Error> {
    let mut clean: Vec<Rect> = monitors.into_iter().filter(|m| !m.is_empty()).collect();
    clean.sort_unstable_by_key(|r| (r.left, r.top, r.right, r.bottom));
    clean.dedup();
    if clean.is_empty() {
        return Err(Win32Error::new(
            "enumerate_monitors",
            "no active non-empty monitors reported",
        ));
    }
    Ok(clean)
}

/// Enumerates all active display monitors in signed physical screen coordinates.
#[cfg(windows)]
pub fn enumerate_monitors() -> Result<Vec<Rect>, Win32Error> {
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows::core::BOOL;

    struct EnumState {
        monitors: Vec<Rect>,
        failed: bool,
    }

    unsafe extern "system" fn enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let state = unsafe { &mut *(data.0 as *mut EnumState) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !unsafe { GetMonitorInfoW(hmonitor, &mut info).as_bool() } {
            state.failed = true;
            return BOOL(0);
        }
        let r = info.rcMonitor;
        let rect = Rect::new(r.left, r.top, r.right, r.bottom);
        if !rect.is_empty() {
            state.monitors.push(rect);
        }
        BOOL(1)
    }

    let mut state = EnumState {
        monitors: Vec::new(),
        failed: false,
    };
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(enum_proc),
            LPARAM((&raw mut state) as isize),
        )
    };
    if !ok.as_bool() || state.failed {
        return Err(Win32Error::last_error("EnumDisplayMonitors failed"));
    }
    canonicalize_monitors(state.monitors)
}

#[cfg(not(windows))]
pub fn enumerate_monitors() -> Result<Vec<Rect>, Win32Error> {
    Err(Win32Error::new(
        "enumerate_monitors",
        "unsupported on non-Windows hosts",
    ))
}
