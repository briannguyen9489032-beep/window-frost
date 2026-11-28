//! Physical monitor enumeration via EnumDisplayMonitors.

use std::collections::HashMap;

use wf_core::Rect;

use crate::error::Win32Error;

const MAX_DISPLAY_ADAPTERS: u32 = 256;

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

/// Reconciles enumerated monitors strictly against display adapter flags so
/// unmatched devices fail closed and mirror pseudo-monitors are excluded.
pub(crate) fn reconcile_monitors_with_adapters(
    entries: Vec<(String, Rect)>,
    adapter_flags: &HashMap<String, u32>,
) -> Result<Vec<Rect>, Win32Error> {
    let mut kept = Vec::with_capacity(entries.len());
    for (device, rect) in entries {
        if device.is_empty() {
            return Err(Win32Error::new(
                "enumerate_monitors",
                "monitor reported empty device name",
            ));
        }
        let Some(&flags) = adapter_flags.get(&device) else {
            return Err(Win32Error::new(
                "enumerate_monitors",
                "monitor device missing from display adapter scan",
            ));
        };
        if is_real_display_adapter(flags) {
            kept.push(rect);
        }
    }
    canonicalize_monitors(kept)
}

/// Enumerates all active display monitors in signed physical screen coordinates.
#[cfg(windows)]
pub fn enumerate_monitors() -> Result<Vec<Rect>, Win32Error> {
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
        MONITORINFO, MONITORINFOEXW,
    };
    use windows::core::{BOOL, PCWSTR};

    let mut adapter_flags: HashMap<String, u32> = HashMap::new();
    let mut exhausted_adapters = false;
    for idx in 0..MAX_DISPLAY_ADAPTERS {
        let mut dev = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), idx, &mut dev, 0).as_bool() } {
            exhausted_adapters = true;
            break;
        }
        let name = wide_z_lowercase(&dev.DeviceName);
        if !name.is_empty() {
            adapter_flags.insert(name, dev.StateFlags.0);
        }
    }
    if !exhausted_adapters {
        let mut extra = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if unsafe {
            EnumDisplayDevicesW(PCWSTR::null(), MAX_DISPLAY_ADAPTERS, &mut extra, 0).as_bool()
        } {
            return Err(Win32Error::new(
                "enumerate_monitors",
                "display adapter count exceeded enumeration bound",
            ));
        }
    }

    struct EnumState {
        entries: Vec<(String, Rect)>,
        failed: bool,
    }

    unsafe extern "system" fn enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let state = unsafe { &mut *(data.0 as *mut EnumState) };
        let mut info_ex = MONITORINFOEXW::default();
        info_ex.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !unsafe { GetMonitorInfoW(hmonitor, (&raw mut info_ex).cast::<MONITORINFO>()).as_bool() }
        {
            state.failed = true;
            return BOOL(0);
        }
        let device = wide_z_lowercase(&info_ex.szDevice);
        let r = info_ex.monitorInfo.rcMonitor;
        let rect = Rect::new(r.left, r.top, r.right, r.bottom);
        if !rect.is_empty() {
            state.entries.push((device, rect));
        }
        BOOL(1)
    }

    let mut state = EnumState {
        entries: Vec::new(),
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
    reconcile_monitors_with_adapters(state.entries, &adapter_flags)
}

#[cfg(not(windows))]
pub fn enumerate_monitors() -> Result<Vec<Rect>, Win32Error> {
    Err(Win32Error::new(
        "enumerate_monitors",
        "unsupported on non-Windows hosts",
    ))
}
