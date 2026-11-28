//! Z-ordered desktop window tracker with DWM bounds, cloak filtering, and destroy hook.

use std::collections::{HashMap, HashSet};

use wf_core::{Edge, Rect, WindowId};
#[cfg(not(windows))]
use wf_core::{Scene, SceneSource, WindowSurface};

#[cfg(not(windows))]
use crate::error::Win32Error;

/// Unique handle + thread/process identity so recycled HWNDs never inherit stale snow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct WindowIdentity {
    pub hwnd: isize,
    pub pid: u32,
    pub tid: u32,
}

pub(crate) const MAX_DESTROYED_QUEUE: usize = 4096;

/// Out-of-context HWND destroy buffer with fail-closed overflow invalidation.
#[derive(Debug, Default)]
pub(crate) struct DestroyedQueue {
    hwnds: HashSet<isize>,
    overflowed: bool,
}

impl DestroyedQueue {
    pub fn record(&mut self, hwnd: isize) {
        if hwnd == 0 || self.overflowed {
            return;
        }
        if self.hwnds.len() < MAX_DESTROYED_QUEUE {
            self.hwnds.insert(hwnd);
        } else {
            self.overflowed = true;
        }
    }

    pub fn drain_into(&mut self, identities: &mut IdentityTable) {
        if self.overflowed {
            self.hwnds.clear();
            self.overflowed = false;
            identities.invalidate_all_retaining_counter();
            return;
        }
        if !self.hwnds.is_empty() {
            let drained: Vec<isize> = self.hwnds.drain().collect();
            identities.retire_hwnds(&drained);
        }
    }
}

/// Routes `EVENT_OBJECT_DESTROY` notifications to the owning `HWINEVENTHOOK`.
#[derive(Debug, Default)]
pub(crate) struct HookDestroyedRouter {
    queues: HashMap<isize, DestroyedQueue>,
}

impl HookDestroyedRouter {
    pub fn register(&mut self, hook_key: isize) {
        if hook_key != 0 {
            self.queues.entry(hook_key).or_default();
        }
    }

    pub fn unregister(&mut self, hook_key: isize) {
        self.queues.remove(&hook_key);
    }

    pub fn record(&mut self, hook_key: isize, hwnd: isize) {
        if let Some(queue) = self.queues.get_mut(&hook_key) {
            queue.record(hwnd);
        }
    }

    pub fn drain_into(&mut self, hook_key: isize, identities: &mut IdentityTable) {
        if let Some(queue) = self.queues.get_mut(&hook_key) {
            queue.drain_into(identities);
        }
    }
}

/// Opacity classification of a top-level window for settling and fullscreen suppression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayeredVisibility {
    NotLayered,
    Opaque,
    Invisible,
    PerPixelUnknown,
}

/// Classifies layered windows cleanly, distinguishing per-pixel `UpdateLayeredWindow` surfaces
/// (`attrs == None`) from opaque or explicitly zero-alpha windows.
pub(crate) const fn classify_layered_window(
    ex_style: u32,
    attrs: Option<(u8, u32)>,
) -> LayeredVisibility {
    const WS_EX_LAYERED_BIT: u32 = 0x0008_0000;
    const WS_EX_TRANSPARENT_BIT: u32 = 0x0000_0020;
    const LWA_COLORKEY_BIT: u32 = 0x0000_0001;
    const LWA_ALPHA_BIT: u32 = 0x0000_0002;

    if (ex_style & WS_EX_LAYERED_BIT) == 0 {
        return LayeredVisibility::NotLayered;
    }
    if (ex_style & WS_EX_TRANSPARENT_BIT) != 0 {
        return LayeredVisibility::Invisible;
    }
    match attrs {
        Some((alpha, flags)) => {
            if (flags & LWA_ALPHA_BIT) != 0 && alpha == 0 {
                LayeredVisibility::Invisible
            } else if (flags & LWA_COLORKEY_BIT) != 0
                || ((flags & LWA_ALPHA_BIT) != 0 && alpha < 255)
            {
                LayeredVisibility::PerPixelUnknown
            } else {
                LayeredVisibility::Opaque
            }
        }
        None => LayeredVisibility::PerPixelUnknown,
    }
}

/// Allocates monotonic `WindowId`s and retires identities when absent or destroyed.
#[derive(Debug, Default)]
pub(crate) struct IdentityTable {
    next_id: u64,
    known: HashMap<WindowIdentity, WindowId>,
}

impl IdentityTable {
    pub fn retire_hwnds(&mut self, destroyed_hwnds: &[isize]) {
        if destroyed_hwnds.is_empty() {
            return;
        }
        self.known
            .retain(|identity, _| !destroyed_hwnds.contains(&identity.hwnd));
    }

    pub fn invalidate_all_retaining_counter(&mut self) {
        self.known.clear();
    }

    pub fn id_for(&mut self, identity: WindowIdentity) -> WindowId {
        if let Some(&id) = self.known.get(&identity) {
            return id;
        }
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = WindowId(self.next_id);
        self.known.insert(identity, id);
        id
    }

    pub fn retain_present(&mut self, present: &HashSet<WindowIdentity>) {
        self.known.retain(|identity, _| present.contains(identity));
    }
}

/// Classifies whether a visible, uncloaked foreground window is true borderless fullscreen.
pub(crate) fn is_true_fullscreen_candidate(
    style: u32,
    ex_style: u32,
    is_zoomed: bool,
    layered_visibility: LayeredVisibility,
    class_name: &str,
    rect: Rect,
    monitors: &[Rect],
) -> bool {
    const WS_CAPTION_BITS: u32 = 0x00C0_0000;
    const WS_THICKFRAME_BIT: u32 = 0x0004_0000;
    const WS_EX_LAYERED_BIT: u32 = 0x0008_0000;
    const WS_EX_TRANSPARENT_BIT: u32 = 0x0000_0020;

    if is_zoomed
        || matches!(
            layered_visibility,
            LayeredVisibility::Invisible | LayeredVisibility::PerPixelUnknown
        )
    {
        return false;
    }
    if (style & WS_CAPTION_BITS) == WS_CAPTION_BITS || (style & WS_THICKFRAME_BIT) != 0 {
        return false;
    }
    if (ex_style & WS_EX_LAYERED_BIT) != 0 && (ex_style & WS_EX_TRANSPARENT_BIT) != 0 {
        return false;
    }
    if matches!(
        class_name,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) {
        return false;
    }
    monitors.iter().any(|m| {
        !m.is_empty()
            && rect.left <= m.left
            && rect.top <= m.top
            && rect.right >= m.right
            && rect.bottom >= m.bottom
    })
}

/// Filters out monitors completely covered by a fullscreen foreground window.
pub(crate) fn filter_fullscreen_monitors(
    monitors: Vec<Rect>,
    fullscreen_fg_rect: Option<Rect>,
) -> Vec<Rect> {
    let Some(fg) = fullscreen_fg_rect else {
        return monitors;
    };
    monitors
        .into_iter()
        .filter(|m| {
            !(fg.left <= m.left && fg.top <= m.top && fg.right >= m.right && fg.bottom >= m.bottom)
        })
        .collect()
}

/// Classifies a top-level taskbar window into its snow-settling edge and eligibility.
pub(crate) fn classify_taskbar_surface(
    class_name: &str,
    rect: Rect,
    monitors: &[Rect],
) -> Option<(Edge, bool)> {
    if !matches!(class_name, "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") || rect.is_empty() {
        return None;
    }

    let monitor = monitors
        .iter()
        .copied()
        .filter(|m| !m.is_empty())
        .filter_map(|m| {
            let inter = rect.intersect(m)?;
            let area = (inter.width() as i64) * (inter.height() as i64);
            Some((m, area))
        })
        .max_by_key(|&(_, area)| area)
        .map(|(m, _)| m)?;

    if rect.width() >= rect.height() {
        if rect.height() < 20 {
            return Some((Edge::Top, false));
        }
        let mon_mid_y = monitor.top as i64 + (monitor.height() as i64) / 2;
        if (rect.bottom as i64) >= (monitor.bottom as i64) - 8 && (rect.top as i64) > mon_mid_y {
            Some((Edge::Top, true))
        } else {
            Some((Edge::Bottom, false))
        }
    } else {
        let cx = rect.left as i64 + (rect.width() as i64) / 2;
        let mon_mid_x = monitor.left as i64 + (monitor.width() as i64) / 2;
        if cx < mon_mid_x {
            Some((Edge::Right, false))
        } else {
            Some((Edge::Left, false))
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::sync::{Mutex, OnceLock};

    use wf_core::{Edge, Rect, Scene, SceneSource, WindowSurface};
    use windows::Win32::Foundation::{
        ERROR_INVALID_WINDOW_HANDLE, GetLastError, HWND, RECT, SetLastError,
    };
    use windows::Win32::Graphics::Dwm::{
        DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
    use windows::Win32::UI::WindowsAndMessaging::{
        EVENT_OBJECT_DESTROY, GA_ROOT, GW_HWNDNEXT, GWL_EXSTYLE, GWL_STYLE, GetAncestor,
        GetClassNameW, GetDesktopWindow, GetForegroundWindow, GetLayeredWindowAttributes,
        GetShellWindow, GetTopWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed,
        LAYERED_WINDOW_ATTRIBUTES_FLAGS, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT,
        WINEVENT_SKIPOWNPROCESS, WS_CHILD, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW,
    };

    use super::{
        HookDestroyedRouter, IdentityTable, LayeredVisibility, WindowIdentity,
        classify_layered_window, classify_taskbar_surface, filter_fullscreen_monitors,
        is_true_fullscreen_candidate,
    };
    use crate::error::Win32Error;
    use crate::monitors::enumerate_monitors;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum TrackedKind {
        App,
        Taskbar(Edge),
    }

    const MAX_TRAVERSAL_STEPS: usize = 4096;
    const MAX_TRAVERSAL_RETRIES: usize = 3;

    static DESTROYED_ROUTER: OnceLock<Mutex<HookDestroyedRouter>> = OnceLock::new();

    fn destroyed_router() -> &'static Mutex<HookDestroyedRouter> {
        DESTROYED_ROUTER.get_or_init(|| Mutex::new(HookDestroyedRouter::default()))
    }

    fn read_layered_attrs(hwnd: HWND, ex_style: u32) -> Option<(u8, u32)> {
        if (ex_style & WS_EX_LAYERED.0) == 0 {
            return None;
        }
        let mut alpha = 255u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        // SAFETY: `alpha` and `flags` point to valid stack variables for the call duration;
        // Win32 validates `hwnd` and returns an error if the handle is invalid.
        if unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)) }
            .is_ok()
        {
            Some((alpha, flags.0))
        } else {
            None
        }
    }

    unsafe extern "system" fn on_object_destroy(
        hook: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        id_object: i32,
        id_child: i32,
        _event_thread: u32,
        _event_time: u32,
    ) {
        if event == EVENT_OBJECT_DESTROY
            && id_object == OBJID_WINDOW.0
            && id_child == 0
            && !hook.0.is_null()
            && !hwnd.0.is_null()
            && let Ok(mut router) = destroyed_router().lock()
        {
            router.record(hook.0 as isize, hwnd.0 as isize);
        }
    }

    /// Captures visible, uncloaked desktop windows front-to-back using DWM bounds.
    pub struct DesktopTracker {
        self_pid: u32,
        identities: IdentityTable,
        destroy_hook: HWINEVENTHOOK,
    }

    impl DesktopTracker {
        /// Creates a new tracker and installs an out-of-context top-level destroy hook.
        pub fn new() -> Result<Self, Win32Error> {
            // SAFETY: `GetCurrentProcessId` is a thread-safe query taking no pointers.
            let self_pid = unsafe { GetCurrentProcessId() };
            // SAFETY: `on_object_destroy` matches `WINEVENTPROC` and `WINEVENT_OUTOFCONTEXT`
            // requires no injected DLL (`hmodWinEventProc = None`).
            let destroy_hook = unsafe {
                SetWinEventHook(
                    EVENT_OBJECT_DESTROY,
                    EVENT_OBJECT_DESTROY,
                    None,
                    Some(on_object_destroy),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if destroy_hook.0.is_null() {
                return Err(Win32Error::last_error("SetWinEventHook failed"));
            }
            if let Ok(mut router) = destroyed_router().lock() {
                router.register(destroy_hook.0 as isize);
            }
            Ok(Self {
                self_pid,
                identities: IdentityTable::default(),
                destroy_hook,
            })
        }

        fn drain_destroyed(&mut self) {
            if let Ok(mut router) = destroyed_router().lock() {
                router.drain_into(self.destroy_hook.0 as isize, &mut self.identities);
            }
        }

        fn traverse_top_level(
            &self,
            desktop: HWND,
            shell: HWND,
            monitors: &[Rect],
        ) -> Result<Vec<(WindowIdentity, Rect, TrackedKind, bool)>, Win32Error> {
            use windows::Win32::Foundation::WIN32_ERROR;

            let mut visited: HashSet<isize> = HashSet::with_capacity(256);
            let mut collected: Vec<(WindowIdentity, Rect, TrackedKind, bool)> =
                Vec::with_capacity(64);

            for attempt in 0..MAX_TRAVERSAL_RETRIES {
                visited.clear();
                collected.clear();

                // SAFETY: `SetLastError` sets thread-local error state with no aliasing.
                unsafe { SetLastError(WIN32_ERROR(0)) };
                let mut completed = false;
                let mut retry = false;
                // SAFETY: `GetTopWindow(None)` queries the top-level desktop Z-order.
                let mut current = match unsafe { GetTopWindow(None) } {
                    Ok(hwnd) if !hwnd.0.is_null() => Some(hwnd),
                    Ok(_) => {
                        completed = true;
                        None
                    }
                    Err(e) => {
                        // SAFETY: `GetLastError` reads thread-local Win32 error state.
                        let last = unsafe { GetLastError() };
                        if e.code().0 == 0 || last == WIN32_ERROR(0) {
                            completed = true;
                        } else if attempt + 1 < MAX_TRAVERSAL_RETRIES {
                            retry = true;
                        }
                        None
                    }
                };

                while let Some(hwnd) = current {
                    if visited.len() >= MAX_TRAVERSAL_STEPS || !visited.insert(hwnd.0 as isize) {
                        completed = false;
                        break;
                    }

                    // SAFETY: `SetLastError` resets thread-local error state before query.
                    unsafe { SetLastError(WIN32_ERROR(0)) };
                    let mut pid = 0u32;
                    // SAFETY: `pid` points to a valid stack `u32` for the call duration.
                    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
                    if tid == 0 {
                        // SAFETY: `GetLastError` reads thread-local Win32 error state.
                        let err = unsafe { GetLastError() };
                        if err == ERROR_INVALID_WINDOW_HANDLE && attempt + 1 < MAX_TRAVERSAL_RETRIES
                        {
                            retry = true;
                        }
                        completed = false;
                        break;
                    } else if let Some((rect, kind, can_settle)) =
                        self.inspect_window(hwnd, pid, desktop, shell, monitors)
                    {
                        collected.push((
                            WindowIdentity {
                                hwnd: hwnd.0 as isize,
                                pid,
                                tid,
                            },
                            rect,
                            kind,
                            can_settle,
                        ));
                    }

                    // SAFETY: `SetLastError` resets thread-local error state before `GetWindow`.
                    unsafe { SetLastError(WIN32_ERROR(0)) };
                    // SAFETY: `hwnd` is a top-level handle from the current Z-order walk.
                    match unsafe { GetWindow(hwnd, GW_HWNDNEXT) } {
                        Ok(next) if !next.0.is_null() => current = Some(next),
                        Ok(_) => {
                            completed = true;
                            break;
                        }
                        Err(e) => {
                            // SAFETY: `GetLastError` reads thread-local Win32 error state.
                            let last = unsafe { GetLastError() };
                            if e.code().0 == 0 || last == WIN32_ERROR(0) {
                                completed = true;
                            } else if attempt + 1 < MAX_TRAVERSAL_RETRIES {
                                retry = true;
                            }
                            break;
                        }
                    }
                }

                if completed {
                    return Ok(collected);
                }
                if !retry {
                    break;
                }
            }

            Err(Win32Error::new(
                "traverse_top_level",
                "incomplete z-order traversal; retaining prior scene",
            ))
        }

        fn inspect_window(
            &self,
            hwnd: HWND,
            pid: u32,
            desktop: HWND,
            shell: HWND,
            monitors: &[Rect],
        ) -> Option<(Rect, TrackedKind, bool)> {
            if pid == self.self_pid || hwnd == desktop || hwnd == shell {
                return None;
            }
            // SAFETY: `GetAncestor` safely returns `HWND(null)` if `hwnd` became invalid.
            if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
                return None;
            }

            // SAFETY: `GetWindowLongPtrW` reads window style bits for `hwnd`.
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
            if (style & WS_CHILD.0) != 0 {
                return None;
            }
            // SAFETY: `IsWindowVisible` inspects visibility flags of `hwnd`.
            if !unsafe { IsWindowVisible(hwnd).as_bool() } {
                return None;
            }
            // SAFETY: `IsIconic` inspects minimized state of `hwnd`.
            if unsafe { IsIconic(hwnd).as_bool() } {
                return None;
            }

            let mut cloaked: u32 = 0;
            // SAFETY: `cloaked` is a stack `u32` matching `size_of::<u32>()` bytes.
            let cloak_res = unsafe {
                DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAKED,
                    (&raw mut cloaked).cast::<c_void>(),
                    size_of::<u32>() as u32,
                )
            };
            if cloak_res.is_ok() && cloaked != 0 {
                return None;
            }

            // SAFETY: `GetWindowLongPtrW` reads extended style bits for `hwnd`.
            let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
            let layered_vis = classify_layered_window(ex_style, read_layered_attrs(hwnd, ex_style));
            if matches!(
                layered_vis,
                LayeredVisibility::Invisible | LayeredVisibility::PerPixelUnknown
            ) {
                return None;
            }

            let class_name = read_class_name(hwnd);
            if matches!(class_name.as_str(), "Progman" | "WorkerW") {
                return None;
            }

            let rect = read_physical_bounds(hwnd)?;
            if rect.is_empty() {
                return None;
            }

            if let Some((edge, can_settle)) = classify_taskbar_surface(&class_name, rect, monitors)
            {
                return Some((rect, TrackedKind::Taskbar(edge), can_settle));
            }

            let is_shell_or_tool_class = matches!(
                class_name.as_str(),
                "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "NotifyIconOverflowWindow"
                    | "Windows.UI.Core.CoreWindow"
            );
            let is_tool_only =
                (ex_style & WS_EX_TOOLWINDOW.0) != 0 && (ex_style & WS_EX_APPWINDOW.0) == 0;
            let is_noactivate = (ex_style & WS_EX_NOACTIVATE.0) != 0;

            let can_settle = !(is_shell_or_tool_class || is_tool_only || is_noactivate);
            Some((rect, TrackedKind::App, can_settle))
        }
        fn foreground_fullscreen_rect(
            &self,
            monitors: &[Rect],
            desktop: HWND,
            shell: HWND,
        ) -> Option<Rect> {
            // SAFETY: `GetForegroundWindow` takes no pointers and returns the foreground `HWND` or null.
            let fg = unsafe { GetForegroundWindow() };
            if fg.0.is_null() || fg == desktop || fg == shell {
                return None;
            }
            let mut pid = 0u32;
            // SAFETY: `pid` points to a valid stack `u32` for the call duration.
            let tid = unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) };
            if tid == 0 || pid == self.self_pid {
                return None;
            }
            // SAFETY: `IsWindowVisible` and `IsIconic` safely inspect state for `fg`.
            if !unsafe { IsWindowVisible(fg).as_bool() } || unsafe { IsIconic(fg).as_bool() } {
                return None;
            }
            let mut cloaked: u32 = 0;
            // SAFETY: `cloaked` is a valid stack `u32` matching `size_of::<u32>()` bytes.
            if unsafe {
                DwmGetWindowAttribute(
                    fg,
                    DWMWA_CLOAKED,
                    (&raw mut cloaked).cast::<c_void>(),
                    size_of::<u32>() as u32,
                )
            }
            .is_ok()
                && cloaked != 0
            {
                return None;
            }
            let cls = read_class_name(fg);
            // SAFETY: `GetWindowLongPtrW` reads style bits for `fg` without aliasing.
            let style = unsafe { GetWindowLongPtrW(fg, GWL_STYLE) } as u32;
            // SAFETY: `GetWindowLongPtrW` reads extended style bits for `fg` without aliasing.
            let ex_style = unsafe { GetWindowLongPtrW(fg, GWL_EXSTYLE) } as u32;
            // SAFETY: `IsZoomed` safely queries maximized state for `fg`.
            let is_zoomed = unsafe { IsZoomed(fg).as_bool() };
            let layered_visibility =
                classify_layered_window(ex_style, read_layered_attrs(fg, ex_style));
            let rect = read_physical_bounds(fg)?;
            is_true_fullscreen_candidate(
                style,
                ex_style,
                is_zoomed,
                layered_visibility,
                &cls,
                rect,
                monitors,
            )
            .then_some(rect)
        }
    }

    impl Drop for DesktopTracker {
        fn drop(&mut self) {
            if !self.destroy_hook.0.is_null() {
                let hook_key = self.destroy_hook.0 as isize;
                // SAFETY: `self.destroy_hook` is a non-null `HWINEVENTHOOK` created by
                // `SetWinEventHook` on this thread and unhooked once in `Drop`.
                unsafe {
                    let _ = UnhookWinEvent(self.destroy_hook);
                }
                if let Ok(mut router) = destroyed_router().lock() {
                    router.unregister(hook_key);
                }
                self.destroy_hook = HWINEVENTHOOK(std::ptr::null_mut());
            }
        }
    }

    impl SceneSource for DesktopTracker {
        type Error = Win32Error;

        fn snapshot(&mut self) -> Result<Scene, Self::Error> {
            self.drain_destroyed();
            let raw_monitors = enumerate_monitors()?;
            // SAFETY: `GetDesktopWindow` and `GetShellWindow` query process-global handles.
            let (desktop, shell) = unsafe { (GetDesktopWindow(), GetShellWindow()) };
            let entries = self.traverse_top_level(desktop, shell, &raw_monitors)?;
            let fullscreen_fg = self.foreground_fullscreen_rect(&raw_monitors, desktop, shell);
            let monitors = filter_fullscreen_monitors(raw_monitors, fullscreen_fg);

            let mut present = HashSet::with_capacity(entries.len());
            let mut surfaces = Vec::with_capacity(entries.len());
            for (identity, rect, kind, can_settle) in entries {
                present.insert(identity);
                let id = self.identities.id_for(identity);
                let surface = match kind {
                    TrackedKind::App => WindowSurface::app(id, rect, can_settle),
                    TrackedKind::Taskbar(edge) => {
                        WindowSurface::taskbar(id, rect, edge, can_settle)
                    }
                };
                surfaces.push(surface);
            }
            self.identities.retain_present(&present);

            Ok(Scene {
                monitors,
                surfaces,
                cursor: None,
            })
        }
    }

    fn read_class_name(hwnd: HWND) -> String {
        let mut buf = [0u16; 128];
        // SAFETY: `buf` is a valid mutable 128-element `u16` stack buffer bounded by the slice length.
        let len = unsafe { GetClassNameW(hwnd, &mut buf) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }

    fn read_physical_bounds(hwnd: HWND) -> Option<Rect> {
        let mut rect = RECT::default();
        // SAFETY: `rect` is a valid mutable stack `RECT` matching `size_of::<RECT>()` bytes.
        let dwm_res = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut rect).cast::<c_void>(),
                size_of::<RECT>() as u32,
            )
        };
        if dwm_res.is_ok() {
            return Some(Rect::new(rect.left, rect.top, rect.right, rect.bottom));
        }
        // SAFETY: `rect` is a valid mutable stack `RECT` for the call duration.
        if unsafe { GetWindowRect(hwnd, &mut rect).is_ok() } {
            return Some(Rect::new(rect.left, rect.top, rect.right, rect.bottom));
        }
        None
    }
}

#[cfg(windows)]
pub use imp::DesktopTracker;

#[cfg(not(windows))]
pub struct DesktopTracker;

#[cfg(not(windows))]
impl DesktopTracker {
    pub fn new() -> Result<Self, Win32Error> {
        Err(Win32Error::new(
            "DesktopTracker::new",
            "unsupported on non-Windows hosts",
        ))
    }
}

#[cfg(not(windows))]
impl SceneSource for DesktopTracker {
    type Error = Win32Error;

    fn snapshot(&mut self) -> Result<Scene, Self::Error> {
        Err(Win32Error::new(
            "DesktopTracker::snapshot",
            "unsupported on non-Windows hosts",
        ))
    }
}

#[cfg(test)]
mod tests {
    use wf_core::{Edge, Rect};

    use super::classify_taskbar_surface;

    #[test]
    fn classify_taskbar_surface_handles_primary_edges_autohide_and_secondary() {
        let primary = Rect::new(0, 0, 1920, 1080);
        let left_mon = Rect::new(-1920, 0, 0, 1080);
        let monitors = [left_mon, primary];

        // Bottom primary taskbar settles snow along its top edge.
        assert_eq!(
            classify_taskbar_surface("Shell_TrayWnd", Rect::new(0, 1032, 1920, 1080), &monitors),
            Some((Edge::Top, true))
        );

        // Auto-hide 2px bottom sliver does not settle snow.
        assert_eq!(
            classify_taskbar_surface("Shell_TrayWnd", Rect::new(0, 1078, 1920, 1080), &monitors),
            Some((Edge::Top, false))
        );

        // Top-docked taskbar returns Bottom edge and does not settle.
        assert_eq!(
            classify_taskbar_surface("Shell_TrayWnd", Rect::new(0, 0, 1920, 48), &monitors),
            Some((Edge::Bottom, false))
        );

        // Left-docked vertical taskbar returns Right edge and does not settle.
        assert_eq!(
            classify_taskbar_surface("Shell_TrayWnd", Rect::new(0, 0, 60, 1080), &monitors),
            Some((Edge::Right, false))
        );

        // Right-docked vertical taskbar returns Left edge and does not settle.
        assert_eq!(
            classify_taskbar_surface("Shell_TrayWnd", Rect::new(1860, 0, 1920, 1080), &monitors),
            Some((Edge::Left, false))
        );

        // Secondary taskbar on negative-origin monitor settles along its top edge.
        assert_eq!(
            classify_taskbar_surface(
                "Shell_SecondaryTrayWnd",
                Rect::new(-1920, 1032, 0, 1080),
                &monitors
            ),
            Some((Edge::Top, true))
        );

        // Non-taskbar window classes are ignored.
        assert_eq!(
            classify_taskbar_surface("Progman", Rect::new(0, 1032, 1920, 1080), &monitors),
            None
        );
        assert_eq!(
            classify_taskbar_surface("Notepad", Rect::new(0, 1032, 1920, 1080), &monitors),
            None
        );
    }
}
