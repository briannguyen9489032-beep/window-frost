//! Desktop scene contracts: monitors, window/taskbar surfaces, and cursor sampling.

use crate::{Rect, WindowId};

/// Category of a tracked desktop surface in a [`Scene`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SurfaceKind {
    #[default]
    AppWindow,
    Taskbar,
    MonitorBottom,
    DesktopIcon,
}

/// Edge of a surface along which snow or icicles attach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Edge {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

/// Visible desktop surface ordered front-to-back in a [`Scene`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowSurface {
    pub id: WindowId,
    pub rect: Rect,
    pub kind: SurfaceKind,
    pub settle_edge: Edge,
    pub can_settle: bool,
}

impl WindowSurface {
    /// Creates an application window surface settling along its top edge.
    pub const fn app(id: WindowId, rect: Rect, can_settle: bool) -> Self {
        Self {
            id,
            rect,
            kind: SurfaceKind::AppWindow,
            settle_edge: Edge::Top,
            can_settle,
        }
    }

    /// Creates a taskbar surface with an explicit settle edge.
    pub const fn taskbar(id: WindowId, rect: Rect, settle_edge: Edge, can_settle: bool) -> Self {
        Self {
            id,
            rect,
            kind: SurfaceKind::Taskbar,
            settle_edge,
            can_settle,
        }
    }

    /// Creates a desktop icon surface settling along its top edge.
    pub const fn desktop_icon(id: WindowId, rect: Rect, can_settle: bool) -> Self {
        Self {
            id,
            rect,
            kind: SurfaceKind::DesktopIcon,
            settle_edge: Edge::Top,
            can_settle,
        }
    }
}

/// Signed physical cursor position sample for pass-through snow interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CursorSample {
    pub x: i32,
    pub y: i32,
    pub active: bool,
}

/// Snapshot of physical monitors, front-to-back surfaces, and optional cursor sample.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scene {
    pub monitors: Vec<Rect>,
    pub surfaces: Vec<WindowSurface>,
    pub cursor: Option<CursorSample>,
}

/// Platform source that samples physical cursor coordinates.
pub trait CursorSource {
    type Error;

    fn sample_cursor(&mut self) -> Result<CursorSample, Self::Error>;
}
