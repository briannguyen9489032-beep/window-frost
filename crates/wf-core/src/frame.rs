//! Borrowed per-frame simulation output primitives for rendering.

use crate::config::WinterTheme;
use crate::{Rect, WindowId};

/// Tracks the previous rendered screen, tile bitmask, and dirty bounding box for a persistent target buffer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirtyRegionState {
    pub last_screen: Option<Rect>,
    pub last_bounds: Option<Rect>,
    pub last_frost_rects: [Rect; 4],
    pub prev_tiles: Vec<u64>,
    pub prev_drift_hashes: Vec<u64>,
    pub tile_cols: u16,
    pub tile_rows: u16,
    pub last_frost_key: Option<(u32, u8, u16)>,
}

impl DirtyRegionState {
    /// Resets cached bounds so the next render performs a full-target redraw.
    pub fn invalidate(&mut self) {
        self.last_screen = None;
        self.last_bounds = None;
        self.last_frost_rects = [Rect::default(); 4];
        self.prev_tiles.clear();
        self.prev_drift_hashes.clear();
        self.tile_cols = 0;
        self.tile_rows = 0;
        self.last_frost_key = None;
    }
}

/// Visual depth layer for parallax snowfall and wind response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DepthLayer {
    Far,
    #[default]
    Mid,
    Near,
}

/// Single active snowflake to rasterize in signed physical screen space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flake {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub sprite: u8,
    pub alpha: u8,
    pub depth: DepthLayer,
    pub rotation_rad: f32,
    pub flutter_phase_rad: f32,
}

impl Flake {
    /// Creates a standard mid-layer flake with neutral rotation and flutter phase.
    pub const fn basic(x: f32, y: f32, radius: f32, sprite: u8, alpha: u8) -> Self {
        Self {
            x,
            y,
            radius,
            sprite,
            alpha,
            depth: DepthLayer::Mid,
            rotation_rad: 0.0,
            flutter_phase_rad: 0.0,
        }
    }
}

/// Contiguous horizontal snow drift span attached to `owner` along edge `y`.
///
/// Per-column heights reside in [`Frame::drift_contour`] at `[contour_start .. contour_start + contour_len)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriftSegment {
    pub owner: WindowId,
    pub x0: i32,
    pub y: i32,
    pub contour_start: u32,
    pub contour_len: u32,
}

impl DriftSegment {
    /// Returns the exclusive right-hand screen X coordinate (`x0 + contour_len`), saturating to `i32::MAX`.
    pub const fn x1(self) -> i32 {
        let sum = self.x0 as i64 + self.contour_len as i64;
        if sum > i32::MAX as i64 {
            i32::MAX
        } else {
            sum as i32
        }
    }
}

/// Falling snow clump shed during window drags, shakes, or close cascades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CascadeClump {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub angle_rad: f32,
    pub stretch: f32,
    pub alpha: u8,
    pub sprite: u8,
}

/// Stationary crystalline icicle attached below a window edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Icicle {
    pub owner: WindowId,
    pub x: f32,
    pub root_y: i32,
    pub length: f32,
    pub root_width: f32,
    pub alpha: u8,
    pub glint_phase_rad: f32,
}

/// Falling ice shard snapped from a moved, resized, or closed host window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FallingShard {
    pub x: f32,
    pub y: f32,
    pub length: f32,
    pub width: f32,
    pub angle_rad: f32,
    pub alpha: u8,
}

/// Horizontal facing direction for autonomous winter companions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Facing {
    Left,
    #[default]
    Right,
}

/// Animation phase for the taskbar mini snowplow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SnowplowPose {
    #[default]
    Entering,
    Plowing,
    Exiting,
}

/// Renderable state for an autonomous mini snowplow clearing taskbar snow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnowplowState {
    pub x: f32,
    pub baseline_y: f32,
    pub facing: Facing,
    pub pose: SnowplowPose,
    pub tread_phase: f32,
    pub beacon_phase: f32,
    /// Exposed taskbar/ledge horizontal clip bounds `[clip_x0, clip_x1)` (`clip_x0 >= clip_x1` means unclipped).
    pub clip_x0: i32,
    pub clip_x1: i32,
    /// Per-toy resolved monitor DPI scale (`<= 0.0` falls back to `Frame::ui_scale`).
    pub ui_scale: f32,
}

/// Lifecycle phase for the autonomous taskbar snowman companion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SnowmanPose {
    #[default]
    Rolling,
    Stacking,
    Idle,
    Melting,
}

/// Renderable state for an autonomous miniature snowman.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnowmanState {
    pub x: f32,
    pub baseline_y: f32,
    pub facing: Facing,
    pub pose: SnowmanPose,
    pub visible_tiers: u8,
    pub tier_radii: [f32; 3],
    pub melt: f32,
    pub sway_phase: f32,
    pub scarf_color: u8,
    pub hat_style: u8,
    /// Per-toy resolved monitor DPI scale (`<= 0.0` falls back to `Frame::ui_scale`).
    pub ui_scale: f32,
    /// Horizontal spring-damped lean angle in radians (`-0.65..=0.65`, positive leans right).
    pub lean_rad: f32,
    /// Vertical squash-and-stretch factor (`-0.25..=0.35`, positive squashes vertically / widens horizontally).
    pub squash: f32,
    /// Oscillation phase in radians for twig-arm waving.
    pub wave_phase: f32,
    /// Blend `[0.0, 1.0]` controlling active twig-arm wave intensity.
    pub wave_strength: f32,
    /// Smooth horizontal gaze/face shift in `[-1.0, 1.0]` toward cursor or snowplow.
    pub look_x: f32,
    /// Per-tier vertical drop height in unscaled logical pixels (`>= 0.0`) above resting stacked height.
    pub tier_offsets_y: [f32; 3],
}

impl Default for SnowmanState {
    fn default() -> Self {
        Self {
            x: 0.0,
            baseline_y: 0.0,
            facing: Facing::Right,
            pose: SnowmanPose::Rolling,
            visible_tiers: 0,
            tier_radii: [0.0; 3],
            melt: 0.0,
            sway_phase: 0.0,
            scarf_color: 0,
            hat_style: 0,
            ui_scale: 1.0,
            lean_rad: 0.0,
            squash: 0.0,
            wave_phase: 0.0,
            wave_strength: 0.0,
            look_x: 0.0,
            tier_offsets_y: [0.0; 3],
        }
    }
}

/// Renderable loose snowball launched from a snowman knockdown, playful toss, or plow scoop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnowballState {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub baseline_y: f32,
    pub alpha: u8,
    pub spin_rad: f32,
    pub squash: f32,
    pub clip_x0: i32,
    pub clip_x1: i32,
    pub ui_scale: f32,
}

impl Default for SnowballState {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            radius: 0.0,
            baseline_y: 0.0,
            alpha: 255,
            spin_rad: 0.0,
            squash: 0.0,
            clip_x0: 0,
            clip_x1: 0,
            ui_scale: 1.0,
        }
    }
}

/// Borrowed simulation output for a single rendered frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct Frame<'a> {
    pub flakes: &'a [Flake],
    pub drifts: &'a [DriftSegment],
    pub drift_contour: &'a [u8],
    pub drift_overhangs: &'a [u8],
    pub clumps: &'a [CascadeClump],
    pub icicles: &'a [Icicle],
    pub shards: &'a [FallingShard],
    pub snowplows: &'a [SnowplowState],
    pub snowmen: &'a [SnowmanState],
    pub snowballs: &'a [SnowballState],
    pub theme: WinterTheme,
    pub frost_vignette: f32,
    pub ui_scale: f32,
    pub wind: f32,
}

impl<'a> Frame<'a> {
    /// Returns an empty frame referencing static empty slices.
    pub const fn empty() -> Self {
        Self {
            flakes: &[],
            drifts: &[],
            drift_contour: &[],
            drift_overhangs: &[],
            clumps: &[],
            icicles: &[],
            shards: &[],
            snowplows: &[],
            snowmen: &[],
            snowballs: &[],
            theme: WinterTheme::ClassicFrost,
            frost_vignette: 0.0,
            ui_scale: 1.0,
            wind: 0.0,
        }
    }

    /// Safely resolves the per-column height slice for `segment`, returning `None` on out-of-bounds.
    pub fn drift_heights(&self, segment: &DriftSegment) -> Option<&'a [u8]> {
        let start = usize::try_from(segment.contour_start).ok()?;
        let len = usize::try_from(segment.contour_len).ok()?;
        let end = start.checked_add(len)?;
        self.drift_contour.get(start..end)
    }

    /// Returns the clamped bezel overhang drop (in pixels) for drift `index`, falling back to `default_drop`.
    pub fn drift_overhang(&self, index: usize, default_drop: u8) -> u8 {
        self.drift_overhangs
            .get(index)
            .copied()
            .unwrap_or(default_drop)
    }
}

/// Evaluates the 15-tap smoothed drift crest height at `col_idx` (clamped `0.0..=heights[col_idx]`).
#[inline]
pub fn smoothed_drift_height(heights: &[u8], col_idx: usize) -> f32 {
    let Some(&raw_h) = heights.get(col_idx) else {
        return 0.0;
    };
    if raw_h == 0 {
        return 0.0;
    }
    let last_col = heights.len() - 1;
    let h_m7 = f32::from(heights[col_idx.saturating_sub(7)]);
    let h_m6 = f32::from(heights[col_idx.saturating_sub(6)]);
    let h_m5 = f32::from(heights[col_idx.saturating_sub(5)]);
    let h_m4 = f32::from(heights[col_idx.saturating_sub(4)]);
    let h_m3 = f32::from(heights[col_idx.saturating_sub(3)]);
    let h_m2 = f32::from(heights[col_idx.saturating_sub(2)]);
    let h_m1 = f32::from(heights[col_idx.saturating_sub(1)]);
    let center_h = f32::from(raw_h);
    let h_p1 = f32::from(heights[(col_idx + 1).min(last_col)]);
    let h_p2 = f32::from(heights[(col_idx + 2).min(last_col)]);
    let h_p3 = f32::from(heights[(col_idx + 3).min(last_col)]);
    let h_p4 = f32::from(heights[(col_idx + 4).min(last_col)]);
    let h_p5 = f32::from(heights[(col_idx + 5).min(last_col)]);
    let h_p6 = f32::from(heights[(col_idx + 6).min(last_col)]);
    let h_p7 = f32::from(heights[(col_idx + 7).min(last_col)]);
    (0.004 * (h_m7 + h_p7)
        + 0.008 * (h_m6 + h_p6)
        + 0.012 * (h_m5 + h_p5)
        + 0.020 * (h_m4 + h_p4)
        + 0.032 * (h_m3 + h_p3)
        + 0.050 * (h_m2 + h_p2)
        + 0.075 * (h_m1 + h_p1)
        + 0.598 * center_h)
        .clamp(0.0, center_h)
}

/// Evaluates the canonical sculpted snowbank crest height at `col_idx` (15-tap smoothing plus
/// quarter-sine open-end shoulder rounding when `heights.len() >= 16`).
#[inline]
pub fn sculpted_drift_crest_height(heights: &[u8], col_idx: usize) -> f32 {
    let mut h = smoothed_drift_height(heights, col_idx);
    if h <= 0.0 {
        return 0.0;
    }
    if heights.len() >= 16 {
        let last_col = heights.len() - 1;
        let max_shoulder = ((heights.len() / 4) as f32).clamp(5.0, 24.0);
        if heights[0] >= 4 {
            let shoulder_w = (f32::from(heights[0]) * 0.85).clamp(5.0, max_shoulder);
            let dist_left = col_idx as f32;
            if dist_left < shoulder_w {
                let frac = ((dist_left + 0.5) / shoulder_w).clamp(0.0, 1.0);
                h *= (frac * std::f32::consts::FRAC_PI_2).sin();
            }
        }
        if heights[last_col] >= 4 {
            let shoulder_w = (f32::from(heights[last_col]) * 0.85).clamp(5.0, max_shoulder);
            let dist_right = (last_col - col_idx) as f32;
            if dist_right < shoulder_w {
                let frac = ((dist_right + 0.5) / shoulder_w).clamp(0.0, 1.0);
                h *= (frac * std::f32::consts::FRAC_PI_2).sin();
            }
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::DirtyRegionState;
    use crate::Rect;

    #[test]
    fn dirty_region_state_defaults_and_invalidates_frost_rects() {
        let mut state = DirtyRegionState::default();
        assert_eq!(state.last_screen, None);
        assert_eq!(state.last_bounds, None);
        assert_eq!(state.last_frost_rects, [Rect::default(); 4]);

        let sample_rect = Rect::new(0, 0, 120, 120);
        state.last_screen = Some(Rect::new(0, 0, 1920, 1080));
        state.last_bounds = Some(Rect::new(10, 20, 30, 40));
        state.last_frost_rects = [sample_rect; 4];
        state.prev_tiles = vec![0xABCD_EF01];
        state.prev_drift_hashes = vec![0x1234_5678];
        state.tile_cols = 30;
        state.tile_rows = 17;
        state.last_frost_key = Some((1.0f32.to_bits(), 0, 128));

        state.invalidate();
        assert_eq!(state.last_screen, None);
        assert_eq!(state.last_bounds, None);
        assert_eq!(state.last_frost_rects, [Rect::default(); 4]);
        assert!(state.prev_tiles.is_empty());
        assert!(state.prev_drift_hashes.is_empty());
        assert_eq!(state.tile_cols, 0);
        assert_eq!(state.tile_rows, 0);
        assert_eq!(state.last_frost_key, None);
    }

    #[test]
    fn canonical_crest_height_smooths_spikes_and_rounds_open_shoulders() {
        use super::{sculpted_drift_crest_height, smoothed_drift_height};

        let mut spike = vec![2u8; 32];
        spike[16] = 20;
        let s = smoothed_drift_height(&spike, 16);
        assert!(
            s > 12.0 && s < 13.5,
            "expected ~12.76 smoothed spike, got {s}"
        );
        assert_eq!(smoothed_drift_height(&[0, 10, 0], 1), 5.98);
        assert_eq!(smoothed_drift_height(&[0, 10, 0], 0), 0.0);

        let bar = vec![24u8; 32];
        let edge = sculpted_drift_crest_height(&bar, 0);
        let mid = sculpted_drift_crest_height(&bar, 16);
        assert!(
            edge > 0.0 && edge < 4.0,
            "expected tapered left shoulder, got {edge}"
        );
        assert!((mid - 24.0).abs() < 1e-3);
    }
}
