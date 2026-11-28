//! Physical monitor enumeration via EnumDisplayMonitors.

use wf_core::Rect;

use crate::error::Win32Error;

/// Returns `true` for active desktop display adapters and `false` for unattached or mirror pseudo-devices.
pub(crate) const fn is_real_display_adapter(state_flags: u32) -> bool {
    const DISPLAY_DEVICE_ATTACHED_TO_DESKTOP_BIT: u32 = 0x0000_0001;
    const DISPLAY_DEVICE_MIRRORING_DRIVER_BIT: u32 = 0x0000_0008;
    (state_flags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP_BIT) != 0
        && (state_flags & DISPLAY_DEVICE_MIRRORING_DRIVER_BIT) == 0
}

#[cfg(windows)]
fn wide_z_lowercase(buf: &[u16]) -> String {
    let end = buf.iter().position(|&ch| ch == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).to_ascii_lowercase()
}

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
    use std::collections::HashMap;

    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
        MONITORINFO, MONITORINFOEXW,
    };
    use windows::core::{BOOL, PCWSTR};

    let mut adapter_flags: HashMap<String, u32> = HashMap::new();
    for idx in 0..256u32 {
        let mut dev = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), idx, &mut dev, 0).as_bool() } {
            break;
        }
        let name = wide_z_lowercase(&dev.DeviceName);
        if !name.is_empty() {
            adapter_flags.insert(name, dev.StateFlags.0);
        }
    }

    struct EnumState<'a> {
        monitors: Vec<Rect>,
        adapter_flags: &'a HashMap<String, u32>,
        failed: bool,
    }

    unsafe extern "system" fn enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let state = unsafe { &mut *(data.0 as *mut EnumState<'_>) };
        let mut info_ex = MONITORINFOEXW::default();
        info_ex.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !unsafe { GetMonitorInfoW(hmonitor, (&raw mut info_ex).cast::<MONITORINFO>()).as_bool() }
        {
            state.failed = true;
            return BOOL(0);
        }
        let device = wide_z_lowercase(&info_ex.szDevice);
        if let Some(&flags) = state.adapter_flags.get(&device)
            && !is_real_display_adapter(flags)
        {
            return BOOL(1);
        }
        let r = info_ex.monitorInfo.rcMonitor;
        let rect = Rect::new(r.left, r.top, r.right, r.bottom);
        if !rect.is_empty() {
            state.monitors.push(rect);
        }
        BOOL(1)
    }

    let mut state = EnumState {
        monitors: Vec::new(),
        adapter_flags: &adapter_flags,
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
