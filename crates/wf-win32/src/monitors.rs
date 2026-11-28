//! Physical monitor enumeration via EnumDisplayMonitors.

use wf_core::Rect;

use crate::error::Win32Error;

/// Enumerates all active display monitors in signed physical screen coordinates.
#[cfg(windows)]
pub fn enumerate_monitors() -> Result<Vec<Rect>, Win32Error> {
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows::core::BOOL;

    unsafe extern "system" fn enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<Rect>) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(hmonitor, &mut info).as_bool() } {
            let r = info.rcMonitor;
            let rect = Rect::new(r.left, r.top, r.right, r.bottom);
            if !rect.is_empty() {
                out.push(rect);
            }
        }
        BOOL(1)
    }

    let mut monitors: Vec<Rect> = Vec::new();
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(enum_proc),
            LPARAM((&raw mut monitors) as isize),
        )
    };
    if !ok.as_bool() {
        return Err(Win32Error::last_error("EnumDisplayMonitors failed"));
    }
    Ok(monitors)
}

#[cfg(not(windows))]
pub fn enumerate_monitors() -> Result<Vec<Rect>, Win32Error> {
    Err(Win32Error::new(
        "enumerate_monitors",
        "unsupported on non-Windows hosts",
    ))
}
