//! Shared geometry, scene, frame, config, command, and platform traits for Window Frost.

pub mod command;
pub mod config;
pub mod frame;
pub mod scene;
pub mod update;

pub use command::{COMMAND_CATALOG, Command, CommandMeta, CommandOutcome, HostAction};
pub use config::{
    AppConfig, BatteryMode, CONFIG_SCHEMA_VERSION, WeatherPreset, WindMode, WinterTheme,
};
pub use frame::{
    CascadeClump, DepthLayer, DirtyRegionState, DriftSegment, Facing, FallingShard, Flake, Frame,
    Icicle, SnowballState, SnowmanPose, SnowmanState, SnowplowPose, SnowplowState,
    sculpted_drift_crest_height, smoothed_drift_height,
};
pub use scene::{CursorSample, CursorSource, Edge, Scene, SurfaceKind, WindowSurface};
pub use update::{
    APP_VERSION, SemVer, UpdateStatus, parse_sha256_checksum, release_asset_urls, sha256_hex,
};

/// Half-open rectangle `[left, right) x [top, bottom)` in signed physical screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    /// Creates a new rectangle from half-open coordinates.
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Returns the non-negative width in physical pixels.
    pub const fn width(self) -> i32 {
        let w = self.right as i64 - self.left as i64;
        if w <= 0 {
            0
        } else if w > i32::MAX as i64 {
            i32::MAX
        } else {
            w as i32
        }
    }

    /// Returns the non-negative height in physical pixels.
    pub const fn height(self) -> i32 {
        let h = self.bottom as i64 - self.top as i64;
        if h <= 0 {
            0
        } else if h > i32::MAX as i64 {
            i32::MAX
        } else {
            h as i32
        }
    }

    /// Returns `true` when the rectangle covers zero pixels.
    pub const fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    /// Returns `true` when `(x, y)` lies inside `[left, right) x [top, bottom)`.
    pub const fn contains(self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    /// Returns the intersection of two rectangles, or `None` if disjoint or empty.
    pub const fn intersect(self, other: Rect) -> Option<Rect> {
        let left = if self.left > other.left {
            self.left
        } else {
            other.left
        };
        let top = if self.top > other.top {
            self.top
        } else {
            other.top
        };
        let right = if self.right < other.right {
            self.right
        } else {
            other.right
        };
        let bottom = if self.bottom < other.bottom {
            self.bottom
        } else {
            other.bottom
        };
        let candidate = Rect::new(left, top, right, bottom);
        if candidate.is_empty() {
            None
        } else {
            Some(candidate)
        }
    }
}

/// Lifetime-generation window identifier so recycled handles cannot inherit stale snow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub u64);

/// Premultiplied 32-bit BGRA pixel buffer representing `screen` on one monitor.
pub struct BgraTarget<'a> {
    pub screen: Rect,
    pub stride: usize,
    pub bytes: &'a mut [u8],
}

/// Platform source that captures desktop monitors and window surfaces.
pub trait SceneSource {
    type Error;

    fn snapshot(&mut self) -> Result<Scene, Self::Error>;
}

/// Renderer that draws a [`Frame`] into a caller-owned [`BgraTarget`].
pub trait Rasterizer {
    fn draw(&mut self, frame: Frame<'_>, target: BgraTarget<'_>);

    /// Draws `frame` into a persistent `target` using `dirty` state, returning `true` when
    /// pixels were modified and presentation is required.
    fn draw_tracked(
        &mut self,
        frame: Frame<'_>,
        target: BgraTarget<'_>,
        dirty: &mut DirtyRegionState,
    ) -> bool {
        let screen = target.screen;
        self.draw(frame, target);
        dirty.last_screen = Some(screen);
        dirty.last_bounds = Some(screen);
        true
    }

    /// Draws `frame` into a persistent `target` using `dirty` state, returning the modified
    /// screen-space rectangle when presentation is required.
    fn draw_tracked_rect(
        &mut self,
        frame: Frame<'_>,
        target: BgraTarget<'_>,
        dirty: &mut DirtyRegionState,
    ) -> Option<Rect> {
        let screen = target.screen;
        if self.draw_tracked(frame, target, dirty) {
            Some(screen)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DriftSegment, Frame, Rect, WindowId};

    #[test]
    fn rect_width_height_and_empty() {
        let r = Rect::new(10, 20, 110, 70);
        assert_eq!(r.width(), 100);
        assert_eq!(r.height(), 50);
        assert!(!r.is_empty());

        let zero_w = Rect::new(10, 20, 10, 70);
        assert_eq!(zero_w.width(), 0);
        assert!(zero_w.is_empty());

        let inverted = Rect::new(50, 40, 10, 20);
        assert_eq!(inverted.width(), 0);
        assert_eq!(inverted.height(), 0);
        assert!(inverted.is_empty());
    }

    #[test]
    fn rect_negative_coords_and_half_open_contains() {
        let left_monitor = Rect::new(-1920, -120, 0, 960);
        assert_eq!(left_monitor.width(), 1920);
        assert_eq!(left_monitor.height(), 1080);
        assert!(left_monitor.contains(-1920, -120));
        assert!(left_monitor.contains(-1, 959));
        assert!(!left_monitor.contains(0, 0));
        assert!(!left_monitor.contains(-100, 960));
    }

    #[test]
    fn rect_intersect() {
        let a = Rect::new(-100, 0, 100, 50);
        let b = Rect::new(20, -10, 200, 30);
        assert_eq!(a.intersect(b), Some(Rect::new(20, 0, 100, 30)));

        let touching = Rect::new(100, 0, 200, 50);
        assert_eq!(a.intersect(touching), None);
    }

    #[test]
    fn rect_extreme_signed_bounds_do_not_overflow() {
        let huge = Rect::new(i32::MIN, -100, i32::MAX, 100);
        assert_eq!(huge.width(), i32::MAX);
        assert_eq!(huge.height(), 200);
        assert!(!huge.is_empty());

        let inverted = Rect::new(i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        assert_eq!(inverted.width(), 0);
        assert_eq!(inverted.height(), 0);
        assert!(inverted.is_empty());
    }

    #[test]
    fn frame_drift_heights_guards_bounds_and_overflow() {
        let contour = [1u8, 2, 3, 4];
        let frame = Frame {
            drift_contour: &contour,
            ..Frame::empty()
        };

        let valid = DriftSegment {
            owner: WindowId(1),
            x0: 10,
            y: 20,
            contour_start: 1,
            contour_len: 3,
        };
        assert_eq!(frame.drift_heights(&valid), Some(&[2u8, 3, 4][..]));
        assert_eq!(valid.x1(), 13);

        let overflow = DriftSegment {
            owner: WindowId(2),
            x0: i32::MAX - 5,
            y: 20,
            contour_start: u32::MAX - 1,
            contour_len: 10,
        };
        assert_eq!(frame.drift_heights(&overflow), None);
        assert_eq!(overflow.x1(), i32::MAX);
    }
}
