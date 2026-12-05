//! Cursor wake and snow-drift brushing simulation.

use wf_core::{CursorSample, DepthLayer};

use crate::rng::SplitMix64;

/// Maximum single-tick cursor displacement (in physical pixels) before treating
/// the transition as a teleport/reset rather than a continuous brush sweep.
pub const MAX_CONTINUOUS_SWEEP_PX: f32 = 400.0;

/// Radius around a moving cursor sweep that imparts an air-wake impulse to falling flakes.
pub const WAKE_RADIUS_PX: f32 = 48.0;

/// Base horizontal crater half-width when brushing snow drifts along a window ledge.
const BASE_BRUSH_RADIUS_PX: f32 = 16.0;

/// Maximum brushed-spray particles spawned by a single drift brush pass.
const MAX_SPRAY_PER_BRUSH: usize = 24;

/// Snow particle kicked up when the cursor sweeps through a settled drift.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrushedParticle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub sprite: u8,
    pub alpha: u8,
    pub ttl: f32,
    pub max_ttl: f32,
}

/// Tracks cursor motion and resolves wake impulses and snow-drift brushing.
#[derive(Debug, Clone)]
pub struct CursorBrushEngine {
    ui_scale: f32,
    active: bool,
    x: f32,
    y: f32,
    prev_x: f32,
    prev_y: f32,
    vx: f32,
    vy: f32,
    speed: f32,
    has_sweep: bool,
}

impl Default for CursorBrushEngine {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            active: false,
            x: 0.0,
            y: 0.0,
            prev_x: 0.0,
            prev_y: 0.0,
            vx: 0.0,
            vy: 0.0,
            speed: 0.0,
            has_sweep: false,
        }
    }
}

impl CursorBrushEngine {
    /// Creates a new cursor brush engine with no active cursor sample.
    pub fn new() -> Self {
        Self::default()
    }

    /// Updates the display scale used for cursor wake/brush radii, speed scaling, and spray particles.
    pub fn set_ui_scale(&mut self, scale: f32) {
        if scale.is_finite() {
            self.ui_scale = scale.clamp(0.75, 2.5);
        }
    }

    /// Resets all tracked cursor position, velocity, and sweep state while preserving display scale.
    pub fn reset(&mut self) {
        let ui_scale = self.ui_scale;
        *self = Self {
            ui_scale,
            ..Self::default()
        };
    }

    /// Returns whether a valid active cursor sample is currently tracked.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Returns the latest cursor velocity `(vx, vy)` in pixels per second.
    pub fn velocity(&self) -> (f32, f32) {
        (self.vx, self.vy)
    }

    /// Returns the latest cursor speed in pixels per second.
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// Returns the active sweep segment `((prev_x, prev_y), (x, y))` if the cursor moved this tick.
    pub fn sweep_segment(&self) -> Option<((f32, f32), (f32, f32))> {
        if self.active && self.has_sweep {
            Some(((self.prev_x, self.prev_y), (self.x, self.y)))
        } else {
            None
        }
    }

    /// Updates cursor tracking from the latest sample and elapsed tick duration `dt`.
    ///
    /// Resets cleanly when `sample` is `None`, `active == false`, or displacement exceeds
    /// [`MAX_CONTINUOUS_SWEEP_PX`]. A stationary cursor produces zero speed and no sweep.
    pub fn update_sample(&mut self, sample: Option<CursorSample>, dt: f32) {
        let Some(sample) = sample else {
            self.reset();
            return;
        };
        if !sample.active {
            self.reset();
            return;
        }

        let sx = sample.x as f32;
        let sy = sample.y as f32;

        if !self.active || !dt.is_finite() || dt <= 0.0 {
            self.anchor_at(sx, sy);
            return;
        }

        let dx = sx - self.x;
        let dy = sy - self.y;
        let dist = dx.hypot(dy);

        let max_sweep = MAX_CONTINUOUS_SWEEP_PX * self.ui_scale;
        if !dist.is_finite() || dist > max_sweep || dist == 0.0 {
            self.anchor_at(sx, sy);
            return;
        }

        let vx = dx / dt;
        let vy = dy / dt;
        let speed = dist / dt;
        if !vx.is_finite() || !vy.is_finite() || !speed.is_finite() {
            self.anchor_at(sx, sy);
            return;
        }

        self.prev_x = self.x;
        self.prev_y = self.y;
        self.x = sx;
        self.y = sy;
        self.vx = vx;
        self.vy = vy;
        self.speed = speed;
        self.has_sweep = true;
    }

    /// Computes a gentle radial and tangential wake velocity impulse `(ix, iy)` for a falling
    /// flake near the moving cursor sweep. Returns `(0.0, 0.0)` when stationary or inactive.
    pub fn flake_wake_impulse(&self, flake_x: f32, flake_y: f32, depth: DepthLayer) -> (f32, f32) {
        if !self.active
            || !self.has_sweep
            || self.speed <= 0.0
            || !flake_x.is_finite()
            || !flake_y.is_finite()
        {
            return (0.0, 0.0);
        }

        let sx = self.x - self.prev_x;
        let sy = self.y - self.prev_y;
        let seg_len_sq = sx * sx + sy * sy;
        let t = if seg_len_sq > 1e-6 {
            (((flake_x - self.prev_x) * sx + (flake_y - self.prev_y) * sy) / seg_len_sq)
                .clamp(0.0, 1.0)
        } else {
            1.0
        };

        let closest_x = self.prev_x + t * sx;
        let closest_y = self.prev_y + t * sy;
        let rx = flake_x - closest_x;
        let ry = flake_y - closest_y;
        let dist = rx.hypot(ry);

        let wake_radius = WAKE_RADIUS_PX * self.ui_scale;
        if !dist.is_finite() || dist >= wake_radius {
            return (0.0, 0.0);
        }

        let linear = 1.0 - (dist / wake_radius);
        let falloff = linear * linear;
        let depth_scale = match depth {
            DepthLayer::Near => 1.0,
            DepthLayer::Mid => 0.65,
            DepthLayer::Far => 0.30,
        };

        let dir_x = self.vx / self.speed;
        let dir_y = self.vy / self.speed;
        let (nx, ny) = if dist > 1e-3 {
            (rx / dist, ry / dist)
        } else {
            (-dir_y, dir_x)
        };

        let effective_speed = self.speed.min(900.0 * self.ui_scale);
        let radial = effective_speed * 0.22 * falloff * depth_scale;
        let tangential = effective_speed * 0.14 * falloff * depth_scale;

        (
            nx * radial + dir_x * tangential,
            ny * radial + dir_y * tangential,
        )
    }

    /// Carves a smooth crater into `cells` when the cursor sweep crosses `[owner_top - max_h, owner_top + 6]`,
    /// appends brushed spray particles into `out_spray`, and returns total removed drift mass.
    pub fn brush_drift_columns(
        &self,
        owner_left: i32,
        owner_top: i32,
        cells: &mut [u8],
        rng: &mut SplitMix64,
        out_spray: &mut Vec<BrushedParticle>,
    ) -> u32 {
        self.brush_drift_columns_with_caps(owner_left, owner_top, cells, None, rng, out_spray)
    }

    /// Carves a smooth crater into `cells`, redistributes displaced powder onto adjacent furrow
    /// shoulders capped by `caps`, appends brushed spray particles into `out_spray`, and returns
    /// total removed drift mass.
    pub fn brush_drift_columns_with_caps(
        &self,
        owner_left: i32,
        owner_top: i32,
        cells: &mut [u8],
        caps: Option<&[u8]>,
        rng: &mut SplitMix64,
        out_spray: &mut Vec<BrushedParticle>,
    ) -> u32 {
        const SPRAY_SPRITES: [u8; 4] = [3, 0, 6, 3];
        if !self.active || !self.has_sweep || self.speed <= 0.0 || cells.is_empty() {
            return 0;
        }

        let max_h = cells.iter().copied().max().unwrap_or(0);
        if max_h == 0 {
            return 0;
        }

        let band_top = (i64::from(owner_top) - i64::from(max_h)) as f32;
        let band_bottom = (i64::from(owner_top) + 6) as f32;

        let Some((sweep_left, sweep_right)) = self.clip_sweep_x_to_y_band(band_top, band_bottom)
        else {
            return 0;
        };

        let scale = self.ui_scale;
        let speed_norm = (self.speed / (800.0 * scale)).clamp(0.0, 1.0);
        let brush_radius = (BASE_BRUSH_RADIUS_PX + speed_norm * 10.0) * scale;
        let strength = 0.35 + 0.65 * (self.speed / (300.0 * scale)).clamp(0.0, 1.0);

        let left_i64 = i64::from(owner_left);
        let right_i64 = left_i64 + cells.len() as i64;
        let query_left = (sweep_left - brush_radius).floor() as i64;
        let query_right = (sweep_right + brush_radius).ceil() as i64;

        if query_right <= left_i64 || query_left >= right_i64 {
            return 0;
        }

        let col_start = (query_left - left_i64).clamp(0, cells.len() as i64) as usize;
        let col_end = (query_right - left_i64).clamp(0, cells.len() as i64) as usize;
        if col_start >= col_end {
            return 0;
        }

        let mut removed_mass = 0u32;
        let mut carved_cols = 0usize;
        let span = col_end - col_start;
        let spray_stride = (span / MAX_SPRAY_PER_BRUSH).max(1);
        let mut spawned = 0usize;

        for (offset, cell) in cells[col_start..col_end].iter_mut().enumerate() {
            let old_h = *cell;
            if old_h == 0 {
                continue;
            }

            let col_x = (left_i64 + (col_start + offset) as i64) as f32 + 0.5;
            let dx = if col_x < sweep_left {
                sweep_left - col_x
            } else if col_x > sweep_right {
                col_x - sweep_right
            } else {
                0.0
            };

            if dx >= brush_radius {
                continue;
            }

            let u = (1.0 - dx / brush_radius).clamp(0.0, 1.0);
            let smooth = u * u * (3.0 - 2.0 * u);
            let keep_frac = (1.0 - strength * smooth).clamp(0.0, 1.0);
            let new_h = (f32::from(old_h) * keep_frac)
                .floor()
                .clamp(0.0, f32::from(old_h)) as u8;

            let delta = old_h.saturating_sub(new_h);
            if delta == 0 {
                continue;
            }

            *cell = new_h;
            removed_mass = removed_mass.saturating_add(u32::from(delta));

            if carved_cols.is_multiple_of(spray_stride) && spawned < MAX_SPRAY_PER_BRUSH {
                let max_ttl = rng.range_f32(0.35, 0.85);
                let px_y = owner_top as f32 - f32::from(old_h) * rng.range_f32(0.2, 0.9);
                let vx = self.vx * rng.range_f32(0.18, 0.45) + rng.range_f32(-45.0, 45.0) * scale;
                let loft_min = 12.0 + 16.0 * speed_norm;
                let loft_max = 48.0 + 40.0 * speed_norm;
                let vy =
                    self.vy * rng.range_f32(0.10, 0.25) - rng.range_f32(loft_min, loft_max) * scale;
                out_spray.push(BrushedParticle {
                    x: col_x,
                    y: px_y,
                    vx,
                    vy,
                    radius: rng.range_f32(1.2, 2.7) * scale,
                    sprite: SPRAY_SPRITES[(rng.next_u64() & 3) as usize],
                    alpha: rng.range_f32(180.0, 240.0).round() as u8,
                    ttl: max_ttl,
                    max_ttl,
                });
                spawned += 1;
            }
            carved_cols += 1;
        }

        if removed_mass >= 4 {
            let rim_mass = ((removed_mass * 28) / 100).max(2);
            let lead_mass = (rim_mass * 65) / 100;
            let trail_mass = rim_mass.saturating_sub(lead_mass);
            let default_cap = max_h.saturating_add((4.0 * scale).round().max(4.0) as u8);
            let shoulder_w = (8.0 * scale).round().clamp(6.0, 24.0) as usize;
            let left_range = col_start.saturating_sub(shoulder_w)..col_start;
            let right_range = col_end..(col_end + shoulder_w).min(cells.len());
            let (left_mass, right_mass) = if self.vx >= 0.0 {
                (trail_mass, lead_mass)
            } else {
                (lead_mass, trail_mass)
            };
            deposit_rim_shoulder(cells, caps, left_range, true, default_cap, left_mass);
            deposit_rim_shoulder(cells, caps, right_range, false, default_cap, right_mass);
        }

        removed_mass
    }

    fn anchor_at(&mut self, x: f32, y: f32) {
        self.active = true;
        self.x = x;
        self.y = y;
        self.prev_x = x;
        self.prev_y = y;
        self.vx = 0.0;
        self.vy = 0.0;
        self.speed = 0.0;
        self.has_sweep = false;
    }

    fn clip_sweep_x_to_y_band(&self, band_top: f32, band_bottom: f32) -> Option<(f32, f32)> {
        let y0 = self.prev_y;
        let y1 = self.y;
        let min_y = y0.min(y1);
        let max_y = y0.max(y1);

        if max_y < band_top || min_y > band_bottom {
            return None;
        }

        let dy = y1 - y0;
        let (t_min, t_max) = if dy.abs() < 1e-6 {
            (0.0, 1.0)
        } else {
            let ta = (band_top - y0) / dy;
            let tb = (band_bottom - y0) / dy;
            (ta.min(tb).clamp(0.0, 1.0), ta.max(tb).clamp(0.0, 1.0))
        };

        if t_min > t_max {
            return None;
        }

        let dx = self.x - self.prev_x;
        let cx0 = self.prev_x + t_min * dx;
        let cx1 = self.prev_x + t_max * dx;
        Some((cx0.min(cx1), cx0.max(cx1)))
    }
}

fn deposit_rim_shoulder(
    cells: &mut [u8],
    caps: Option<&[u8]>,
    range: std::ops::Range<usize>,
    from_right_end: bool,
    default_cap: u8,
    mut mass: u32,
) {
    let len = range.len();
    if len == 0 || mass == 0 {
        return;
    }
    while mass > 0 {
        let mut added_any = false;
        for step in 0..len {
            if mass == 0 {
                break;
            }
            let idx = if from_right_end {
                range.end - 1 - step
            } else {
                range.start + step
            };
            let cap = caps
                .and_then(|c| c.get(idx).copied())
                .unwrap_or(default_cap);
            if cap == 0 || cells[idx] >= cap {
                continue;
            }
            cells[idx] += 1;
            mass -= 1;
            added_any = true;
            if step == 0 && len >= 3 && mass > 0 && cells[idx] < cap {
                cells[idx] += 1;
                mass -= 1;
            }
        }
        if !added_any {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use wf_core::{CursorSample, DepthLayer};

    use super::{BrushedParticle, CursorBrushEngine};
    use crate::rng::SplitMix64;

    #[test]
    fn stationary_cursor_produces_zero_drift_mass_change_and_zero_spray() {
        let mut engine = CursorBrushEngine::new();
        let mut rng = SplitMix64::new(11);
        let mut cells = vec![12u8; 120];
        let mut spray: Vec<BrushedParticle> = Vec::new();

        engine.update_sample(
            Some(CursorSample {
                x: 160,
                y: 95,
                active: true,
            }),
            1.0 / 60.0,
        );
        engine.update_sample(
            Some(CursorSample {
                x: 160,
                y: 95,
                active: true,
            }),
            1.0 / 60.0,
        );

        assert_eq!(engine.speed(), 0.0);
        assert_eq!(engine.velocity(), (0.0, 0.0));
        assert!(engine.sweep_segment().is_none());
        assert_eq!(
            engine.flake_wake_impulse(165.0, 96.0, DepthLayer::Near),
            (0.0, 0.0)
        );

        let removed = engine.brush_drift_columns(100, 100, &mut cells, &mut rng, &mut spray);
        assert_eq!(removed, 0);
        assert!(spray.is_empty());
        assert!(cells.iter().all(|&h| h == 12));
    }

    #[test]
    fn fast_sweep_across_ledge_carves_smooth_crater_and_spawns_spray() {
        let mut engine = CursorBrushEngine::new();
        let mut rng = SplitMix64::new(42);
        let mut cells = vec![14u8; 160];
        let mut spray: Vec<BrushedParticle> = Vec::new();

        engine.update_sample(
            Some(CursorSample {
                x: 140,
                y: 94,
                active: true,
            }),
            1.0 / 60.0,
        );
        engine.update_sample(
            Some(CursorSample {
                x: 220,
                y: 96,
                active: true,
            }),
            1.0 / 60.0,
        );

        assert!(engine.speed() > 1000.0);
        assert!(engine.sweep_segment().is_some());

        let removed = engine.brush_drift_columns(100, 100, &mut cells, &mut rng, &mut spray);
        assert!(removed > 0);
        assert!(!spray.is_empty());

        // Center of sweep should be carved deeply while far edges stay intact.
        assert!(cells[80] < 14);
        assert_eq!(cells[0], 14);
        assert_eq!(cells[159], 14);
    }

    #[test]
    fn jump_over_400px_and_inactive_samples_reset_cleanly() {
        let mut engine = CursorBrushEngine::new();
        let mut rng = SplitMix64::new(7);
        let mut cells = vec![10u8; 200];
        let mut spray: Vec<BrushedParticle> = Vec::new();

        engine.update_sample(
            Some(CursorSample {
                x: 50,
                y: 95,
                active: true,
            }),
            1.0 / 60.0,
        );
        // Jump > 400px across the snow ledge: must reset without brushing across it.
        engine.update_sample(
            Some(CursorSample {
                x: 520,
                y: 95,
                active: true,
            }),
            1.0 / 60.0,
        );

        assert_eq!(engine.speed(), 0.0);
        assert!(engine.sweep_segment().is_none());
        let removed = engine.brush_drift_columns(100, 100, &mut cells, &mut rng, &mut spray);
        assert_eq!(removed, 0);
        assert!(spray.is_empty());

        // Normal move followed by inactive/None resets cleanly.
        engine.update_sample(
            Some(CursorSample {
                x: 540,
                y: 95,
                active: true,
            }),
            1.0 / 60.0,
        );
        assert!(engine.speed() > 0.0);

        engine.update_sample(
            Some(CursorSample {
                x: 560,
                y: 95,
                active: false,
            }),
            1.0 / 60.0,
        );
        assert!(!engine.is_active());
        assert_eq!(engine.speed(), 0.0);

        engine.update_sample(None, 1.0 / 60.0);
        assert!(!engine.is_active());
        assert!(engine.sweep_segment().is_none());
    }

    #[test]
    fn wake_impulse_scales_with_depth_and_vanishes_far_away() {
        let mut engine = CursorBrushEngine::new();
        engine.update_sample(
            Some(CursorSample {
                x: 200,
                y: 200,
                active: true,
            }),
            1.0 / 60.0,
        );
        engine.update_sample(
            Some(CursorSample {
                x: 230,
                y: 200,
                active: true,
            }),
            1.0 / 60.0,
        );

        let (near_x, near_y) = engine.flake_wake_impulse(215.0, 210.0, DepthLayer::Near);
        let (mid_x, mid_y) = engine.flake_wake_impulse(215.0, 210.0, DepthLayer::Mid);
        let (far_x, far_y) = engine.flake_wake_impulse(215.0, 210.0, DepthLayer::Far);

        let near_mag = near_x.hypot(near_y);
        let mid_mag = mid_x.hypot(mid_y);
        let far_mag = far_x.hypot(far_y);

        assert!(near_mag > mid_mag);
        assert!(mid_mag > far_mag);
        assert!(far_mag > 0.0);
        assert_eq!(
            engine.flake_wake_impulse(500.0, 500.0, DepthLayer::Near),
            (0.0, 0.0)
        );
    }

    #[test]
    fn brushing_plows_raised_snow_rim_respecting_caps() {
        let mut engine = CursorBrushEngine::new();
        let mut rng = SplitMix64::new(99);
        let mut cells = vec![10u8; 160];
        let mut caps = vec![16u8; 160];
        // Occluded edge columns stay at cap=0 and height=0.
        for i in 0..10 {
            cells[i] = 0;
            caps[i] = 0;
        }
        let mut spray = Vec::new();

        engine.update_sample(
            Some(CursorSample {
                x: 160,
                y: 94,
                active: true,
            }),
            1.0 / 60.0,
        );
        engine.update_sample(
            Some(CursorSample {
                x: 200,
                y: 96,
                active: true,
            }),
            1.0 / 60.0,
        );

        let removed = engine.brush_drift_columns_with_caps(
            100,
            100,
            &mut cells,
            Some(&caps),
            &mut rng,
            &mut spray,
        );
        assert!(removed > 0);
        assert!(cells[80] < 10, "center trough must be carved below 10");
        assert!(
            cells[10..160].iter().any(|&h| h > 10 && h <= 16),
            "expected raised plowed snow rim adjacent to brushed crater"
        );
        assert!(
            cells[0..10].iter().all(|&h| h == 0),
            "zero-cap occluded columns must stay strictly zero"
        );
    }
}
