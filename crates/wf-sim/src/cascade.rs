//! Window motion tracking (jitter vs drag vs shake) and cascading snow clumps.

use std::collections::HashMap;

use wf_core::{CascadeClump, DepthLayer, Rect, WindowId};

use crate::occlusion::ExposedLedge;
use crate::rng::SplitMix64;
use crate::wind::WindField;

/// Maximum number of simultaneous falling cascade clumps tracked by [`CascadeEngine`].
pub const MAX_CLUMPS: usize = 512;

const CASCADE_GRAVITY_PX_PER_SEC2: f32 = 320.0;
const CASCADE_MAX_FALL_SPEED: f32 = 520.0;
const WIND_DRAG_RATE: f32 = 3.2;
const DEFAULT_CLUMP_TTL_SECS: f32 = 12.0;
const TARGET_CLUMP_MASS: u32 = 6;

/// Qualitative classification of tracked window movement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MotionKind {
    Stationary,
    Jitter,
    GentleDrag,
    VigorousShake,
}

/// Smoothed velocity and shake state for a tracked window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowMotion {
    pub vx: f32,
    pub vy: f32,
    pub shake_impulse: f32,
    pub kind: MotionKind,
}

impl Default for WindowMotion {
    fn default() -> Self {
        Self {
            vx: 0.0,
            vy: 0.0,
            shake_impulse: 0.0,
            kind: MotionKind::Stationary,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct TrackedWindow {
    prev_rect: Rect,
    anchor_left: i32,
    anchor_top: i32,
    vx: f32,
    vy: f32,
    shake_impulse: f32,
    pending_dt: f32,
    stationary_time: f32,
    kind: MotionKind,
}

/// Tracks per-window displacement, smoothed velocity, and back-and-forth shake energy
/// while ignoring 1-pixel DWM position jitter around the resting anchor.
#[derive(Debug, Clone, Default)]
pub struct WindowMotionTracker {
    windows: HashMap<WindowId, TrackedWindow>,
}

impl WindowMotionTracker {
    /// Creates an empty motion tracker.
    pub fn new() -> Self {
        Self {
            windows: HashMap::new(),
        }
    }

    /// Updates motion state for `id` given its latest `rect` and frame delta `dt` (seconds).
    pub fn update(&mut self, id: WindowId, rect: Rect, dt: f32) -> WindowMotion {
        let Some(entry) = self.windows.get_mut(&id) else {
            self.windows.insert(
                id,
                TrackedWindow {
                    prev_rect: rect,
                    anchor_left: rect.left,
                    anchor_top: rect.top,
                    vx: 0.0,
                    vy: 0.0,
                    shake_impulse: 0.0,
                    pending_dt: 0.0,
                    stationary_time: 0.0,
                    kind: MotionKind::Stationary,
                },
            );
            return WindowMotion::default();
        };

        if !dt.is_finite() || dt <= 0.0 {
            return WindowMotion {
                vx: entry.vx,
                vy: entry.vy,
                shake_impulse: entry.shake_impulse,
                kind: entry.kind,
            };
        }

        if rect.left == entry.prev_rect.left && rect.top == entry.prev_rect.top {
            let decay = (-dt * 8.0).exp();
            let shake_decay = (-dt * 4.5).exp();
            entry.vx *= decay;
            entry.vy *= decay;
            entry.shake_impulse *= shake_decay;
            if entry.vx.abs() < 0.5 {
                entry.vx = 0.0;
            }
            if entry.vy.abs() < 0.5 {
                entry.vy = 0.0;
            }
            if entry.shake_impulse < 0.005 {
                entry.shake_impulse = 0.0;
            }
            entry.stationary_time += dt;
            if entry.stationary_time >= 0.12 {
                entry.anchor_left = rect.left;
                entry.anchor_top = rect.top;
                entry.pending_dt = 0.0;
            }
            entry.prev_rect = rect;
            entry.kind = MotionKind::Stationary;
            return WindowMotion {
                vx: entry.vx,
                vy: entry.vy,
                shake_impulse: entry.shake_impulse,
                kind: entry.kind,
            };
        }

        entry.stationary_time = 0.0;
        let dx_anchor = i64::from(rect.left) - i64::from(entry.anchor_left);
        let dy_anchor = i64::from(rect.top) - i64::from(entry.anchor_top);

        if dx_anchor.abs() <= 1 && dy_anchor.abs() <= 1 {
            // Stay inside the 1px jitter envelope without injecting velocity or shake impulse.
            entry.pending_dt = (entry.pending_dt + dt).min(0.25);
            let decay = (-dt * 6.0).exp();
            entry.vx *= decay;
            entry.vy *= decay;
            entry.shake_impulse *= (-dt * 4.5).exp();
            if entry.vx.abs() < 0.5 {
                entry.vx = 0.0;
            }
            if entry.vy.abs() < 0.5 {
                entry.vy = 0.0;
            }
            if entry.shake_impulse < 0.005 {
                entry.shake_impulse = 0.0;
            }
            entry.prev_rect = rect;
            entry.kind = MotionKind::Jitter;
            return WindowMotion {
                vx: entry.vx,
                vy: entry.vy,
                shake_impulse: entry.shake_impulse,
                kind: entry.kind,
            };
        }

        let eff_dt = (entry.pending_dt + dt).clamp(1.0 / 240.0, 0.25);
        let inst_vx = (dx_anchor as f32) / eff_dt;
        let inst_vy = (dy_anchor as f32) / eff_dt;

        let prev_vx = entry.vx;
        let prev_vy = entry.vy;
        let alpha = 1.0 - (-eff_dt * 14.0).exp();
        entry.vx += alpha * (inst_vx - entry.vx);
        entry.vy += alpha * (inst_vy - entry.vy);

        entry.shake_impulse *= (-eff_dt * 3.0).exp();
        let prev_speed = prev_vx.hypot(prev_vy);
        let inst_speed = inst_vx.hypot(inst_vy);
        let dot = inst_vx * prev_vx + inst_vy * prev_vy;
        let dv = (inst_vx - prev_vx).hypot(inst_vy - prev_vy);

        if dot < 0.0 && prev_speed > 80.0 && inst_speed > 80.0 {
            let reversal_boost = (dv / 1400.0).clamp(0.05, 0.95);
            entry.shake_impulse = (entry.shake_impulse + reversal_boost).min(2.0);
        } else if dv > 900.0 {
            let jerk_boost = ((dv - 900.0) / 3000.0).clamp(0.0, 0.25);
            entry.shake_impulse = (entry.shake_impulse + jerk_boost).min(2.0);
        }

        entry.anchor_left = rect.left;
        entry.anchor_top = rect.top;
        entry.prev_rect = rect;
        entry.pending_dt = 0.0;
        entry.kind = if entry.shake_impulse >= 0.40 {
            MotionKind::VigorousShake
        } else {
            MotionKind::GentleDrag
        };

        WindowMotion {
            vx: entry.vx,
            vy: entry.vy,
            shake_impulse: entry.shake_impulse,
            kind: entry.kind,
        }
    }

    /// Returns the most recently computed motion state for `id`, if tracked.
    pub fn motion(&self, id: WindowId) -> Option<WindowMotion> {
        self.windows.get(&id).map(|entry| WindowMotion {
            vx: entry.vx,
            vy: entry.vy,
            shake_impulse: entry.shake_impulse,
            kind: entry.kind,
        })
    }

    /// Removes a window from tracking.
    pub fn remove(&mut self, id: WindowId) {
        self.windows.remove(&id);
    }

    /// Retains only windows for which `keep` returns `true`.
    pub fn retain<F>(&mut self, mut keep: F)
    where
        F: FnMut(&WindowId) -> bool,
    {
        self.windows.retain(|id, _| keep(id));
    }

    /// Clears all tracked window state.
    pub fn clear(&mut self) {
        self.windows.clear();
    }
}

#[derive(Debug, Clone)]
struct ActiveClump {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    radius: f32,
    angle_rad: f32,
    spin_rate: f32,
    stretch: f32,
    alpha: u8,
    sprite: u8,
    mass: u8,
    ttl: f32,
}

/// Manages falling snow clumps shed by closed, dragged, or shaken windows.
#[derive(Debug, Clone, Default)]
pub struct CascadeEngine {
    clumps: Vec<ActiveClump>,
}

impl CascadeEngine {
    /// Creates an empty cascade engine.
    pub fn new() -> Self {
        Self { clumps: Vec::new() }
    }

    /// Returns the number of active falling clumps.
    pub fn clump_count(&self) -> usize {
        self.clumps.len()
    }

    /// Removes all active clumps.
    pub fn clear(&mut self) {
        self.clumps.clear();
    }

    /// Populates `out` with renderable [`CascadeClump`] snapshots of all active clumps.
    pub fn fill_frame_clumps(&self, out: &mut Vec<CascadeClump>) {
        out.clear();
        out.extend(self.clumps.iter().map(|c| CascadeClump {
            x: c.x,
            y: c.y,
            radius: c.radius,
            angle_rad: c.angle_rad,
            stretch: c.stretch,
            alpha: c.alpha,
            sprite: c.sprite,
        }));
    }

    /// Converts a closed window's accumulated drift `cells` into falling clumps proportional to mass.
    pub fn spawn_from_closed_pile(
        &mut self,
        top_y: i32,
        left_x: i32,
        cells: &[u8],
        rng: &mut SplitMix64,
    ) {
        let total_mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
        if total_mass == 0 {
            return;
        }
        let remaining_cap = MAX_CLUMPS.saturating_sub(self.clumps.len());
        if remaining_cap == 0 {
            return;
        }

        let mass_per_clump = TARGET_CLUMP_MASS.max(total_mass.div_ceil(remaining_cap as u32));
        let mut next_target = ((mass_per_clump as f32) * rng.range_f32(0.75, 1.25))
            .round()
            .max(1.0) as u32;
        let mut acc_mass = 0u32;
        let mut consumed_mass = 0u32;
        let mut weighted_x = 0.0_f32;

        let flush = |engine: &mut Self, mass: &mut u32, wx: &mut f32, rng: &mut SplitMix64| {
            if *mass > 0 && engine.clumps.len() < MAX_CLUMPS {
                let center_x = left_x as f32 + (*wx / *mass as f32) + 0.5;
                let spawn_x = center_x + rng.range_f32(-3.5, 3.5);
                let spawn_y = top_y as f32 + rng.range_f32(-7.0, 2.0);
                engine.push_clump(
                    spawn_x,
                    spawn_y,
                    *mass,
                    rng.range_f32(-42.0, 42.0),
                    rng.range_f32(8.0, 96.0),
                    rng,
                );
            }
            *mass = 0;
            *wx = 0.0;
        };

        for (idx, &height) in cells.iter().enumerate() {
            if self.clumps.len() >= MAX_CLUMPS {
                break;
            }
            if height == 0 {
                if acc_mass > 0 {
                    flush(self, &mut acc_mass, &mut weighted_x, rng);
                    next_target = ((mass_per_clump as f32) * rng.range_f32(0.75, 1.25))
                        .round()
                        .max(1.0) as u32;
                }
                continue;
            }

            let mut rem = u32::from(height);
            while rem > 0 && self.clumps.len() < MAX_CLUMPS {
                let rem_mass = total_mass.saturating_sub(consumed_mass);
                let cap_floor =
                    rem_mass.div_ceil((MAX_CLUMPS.saturating_sub(self.clumps.len())).max(1) as u32);
                let target_here = next_target.max(cap_floor);
                let need = target_here.saturating_sub(acc_mass).max(1);
                let take = rem.min(need);
                acc_mass += take;
                consumed_mass += take;
                weighted_x += (idx as f32) * (take as f32);
                rem -= take;
                if acc_mass >= target_here {
                    flush(self, &mut acc_mass, &mut weighted_x, rng);
                    next_target = ((mass_per_clump as f32) * rng.range_f32(0.75, 1.25))
                        .round()
                        .max(1.0) as u32;
                }
            }
        }

        flush(self, &mut acc_mass, &mut weighted_x, rng);
    }

    /// Sheds chunks from `cells` proportional to `shake_impulse` with window `velocity = (vx, vy)`,
    /// clears shed cells, and returns the number of clumps spawned.
    pub fn spawn_from_shake(
        &mut self,
        top_y: i32,
        left_x: i32,
        cells: &mut [u8],
        shake_impulse: f32,
        velocity: (f32, f32),
        rng: &mut SplitMix64,
    ) -> usize {
        let (vx, vy) = velocity;
        if !shake_impulse.is_finite() || shake_impulse <= 0.02 {
            return 0;
        }
        let total_mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
        if total_mass == 0 {
            return 0;
        }
        let remaining_cap = MAX_CLUMPS.saturating_sub(self.clumps.len());
        if remaining_cap == 0 {
            return 0;
        }

        let shed_ratio = (0.38 * shake_impulse.max(0.0)).min(0.42);
        let target_shed_mass = (total_mass as f32 * shed_ratio).round() as u32;
        if target_shed_mass == 0 {
            return 0;
        }

        let min_chunk_width = if target_shed_mass <= 40 {
            1
        } else {
            (cells.len() / remaining_cap).max(6)
        };
        let max_shake_clumps = remaining_cap.min(20);
        let mut chunks: Vec<(usize, usize)> = Vec::new();
        let mut i = 0usize;
        while i < cells.len() {
            if cells[i] == 0 {
                i += 1;
                continue;
            }
            let start = i;
            let desired_width = if target_shed_mass <= 40 {
                2 + rng.range_usize(3)
            } else {
                min_chunk_width.max(6 + rng.range_usize(14))
            };
            let desired_mass = if target_shed_mass <= 40 {
                target_shed_mass.max(TARGET_CLUMP_MASS)
            } else {
                TARGET_CLUMP_MASS * (1 + rng.range_usize(4) as u32)
            };
            let mut chunk_mass = 0u32;
            while i < cells.len()
                && cells[i] > 0
                && (i - start) < desired_width
                && chunk_mass < desired_mass
            {
                chunk_mass += u32::from(cells[i]);
                i += 1;
            }
            chunks.push((start, i));
        }

        // Deterministic Fisher-Yates shuffle so chunks break off unevenly across the ledge.
        for idx in (1..chunks.len()).rev() {
            let swap_idx = rng.range_usize(idx + 1);
            chunks.swap(idx, swap_idx);
        }

        let safe_vx = if vx.is_finite() {
            vx.clamp(-600.0, 600.0)
        } else {
            0.0
        };
        let safe_vy = if vy.is_finite() {
            vy.clamp(-400.0, 400.0)
        } else {
            0.0
        };

        let mut shed_mass = 0u32;
        let mut spawned = 0usize;

        for (start, end) in chunks {
            if shed_mass >= target_shed_mass
                || spawned >= max_shake_clumps
                || self.clumps.len() >= MAX_CLUMPS
            {
                break;
            }
            let mut chunk_mass = 0u32;
            let mut weighted_x = 0.0_f32;
            for (col, slot) in cells[start..end].iter_mut().enumerate() {
                let h = u32::from(*slot);
                if h > 0 {
                    chunk_mass += h;
                    weighted_x += ((start + col) as f32) * (h as f32);
                    *slot = 0;
                }
            }
            if chunk_mass == 0 {
                continue;
            }

            let center_x = left_x as f32 + (weighted_x / chunk_mass as f32) + 0.5;
            let clump_vx = safe_vx * 0.55 + rng.range_f32(-75.0, 75.0);
            let clump_vy = (safe_vy * 0.25 + rng.range_f32(12.0, 88.0)).max(10.0);
            let spawn_y = top_y as f32 + rng.range_f32(1.0, 4.5);
            self.push_clump(center_x, spawn_y, chunk_mass, clump_vx, clump_vy, rng);
            shed_mass += chunk_mass;
            spawned += 1;
        }

        spawned
    }

    /// Advances falling clumps by `dt` seconds, integrating gravity, wind drag, spin/stretch,
    /// swept collision against `ledges` (invoking `on_land(owner, hit_x, mass)`), and bounds culling.
    pub fn step(
        &mut self,
        dt: f32,
        sim_time: f32,
        wind: &WindField,
        monitors: &[Rect],
        ledges: &[ExposedLedge],
        mut on_land: impl FnMut(WindowId, i32, u8),
    ) {
        if !dt.is_finite() || dt <= 0.0 || self.clumps.is_empty() {
            return;
        }

        let substeps = ((dt / 0.05).ceil() as usize).clamp(1, 32);
        let sub_dt = dt / (substeps as f32);
        let drag_blend = 1.0 - (-WIND_DRAG_RATE * sub_dt).exp();

        let mut i = 0usize;
        while i < self.clumps.len() {
            let mut landed = false;
            let mut expired = false;

            for step_idx in 0..substeps {
                let t_now = sim_time + (step_idx as f32) * sub_dt;
                let clump = &mut self.clumps[i];

                clump.ttl -= sub_dt;
                if clump.ttl <= 0.0 {
                    expired = true;
                    break;
                }

                let target_vx = wind.sample_vx(t_now, clump.x, clump.y, DepthLayer::Mid);
                clump.vx += (target_vx - clump.vx) * drag_blend;
                clump.vy =
                    (clump.vy + CASCADE_GRAVITY_PX_PER_SEC2 * sub_dt).min(CASCADE_MAX_FALL_SPEED);

                let prev_x = clump.x;
                let prev_y = clump.y;
                let new_x = prev_x + clump.vx * sub_dt;
                let new_y = prev_y + clump.vy * sub_dt;

                clump.x = new_x;
                clump.y = new_y;
                clump.angle_rad += clump.spin_rate * sub_dt;
                clump.stretch = 1.0 + (clump.vy.abs() / 900.0).clamp(0.0, 0.22);

                if new_y > prev_y
                    && let Some((owner, hit_x)) =
                        find_earliest_ledge_hit(prev_x, prev_y, new_x, new_y, ledges)
                {
                    let mass = clump.mass;
                    if mass > 0 {
                        on_land(owner, hit_x, mass);
                    }
                    landed = true;
                    break;
                }

                if !is_clump_within_monitors(new_x, new_y, monitors) {
                    expired = true;
                    break;
                }
            }

            if landed || expired {
                self.clumps.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn push_clump(&mut self, x: f32, y: f32, mass: u32, vx: f32, vy: f32, rng: &mut SplitMix64) {
        if self.clumps.len() >= MAX_CLUMPS || mass == 0 {
            return;
        }
        const CLUMP_SPRITES: [u8; 4] = [0, 2, 5, 6];
        let clamped_mass = mass.min(u32::from(u8::MAX)) as u8;
        let base_radius = (2.0 + (f32::from(clamped_mass)).sqrt() * 0.92).clamp(2.0, 7.6);
        let radius = (base_radius * rng.range_f32(0.85, 1.18)).clamp(1.8, 8.4);
        let angle_rad = rng.range_f32(0.0, std::f32::consts::TAU);
        let spin_rate = rng.range_f32(-5.5, 5.5);
        let stretch = rng.range_f32(0.88, 1.45);
        let alpha = (205.0 + rng.range_f32(0.0, 45.0)).round() as u8;
        let sprite = CLUMP_SPRITES[rng.range_usize(CLUMP_SPRITES.len())];

        self.clumps.push(ActiveClump {
            x,
            y,
            vx,
            vy,
            radius,
            angle_rad,
            spin_rate,
            stretch,
            alpha,
            sprite,
            mass: clamped_mass,
            ttl: DEFAULT_CLUMP_TTL_SECS,
        });
    }
}

fn find_earliest_ledge_hit(
    prev_x: f32,
    prev_y: f32,
    new_x: f32,
    new_y: f32,
    ledges: &[ExposedLedge],
) -> Option<(WindowId, i32)> {
    let dy = new_y - prev_y;
    if dy <= 0.0 {
        return None;
    }

    let mut best_t = f32::INFINITY;
    let mut best_hit: Option<(WindowId, i32)> = None;

    for ledge in ledges {
        if ledge.max_height == 0 || ledge.x0 >= ledge.x1 {
            continue;
        }
        let ledge_y = ledge.y as f32;
        if prev_y < ledge_y && new_y >= ledge_y {
            let t = ((ledge_y - prev_y) / dy).clamp(0.0, 1.0);
            if t < best_t {
                let hit_x = (prev_x + (new_x - prev_x) * t).floor() as i32;
                if hit_x >= ledge.x0 && hit_x < ledge.x1 {
                    best_t = t;
                    best_hit = Some((ledge.owner, hit_x));
                }
            }
        }
    }

    best_hit
}

fn is_clump_within_monitors(x: f32, y: f32, monitors: &[Rect]) -> bool {
    let mut has_non_empty = false;
    let mut column_bottom: Option<i32> = None;
    let mut near_edge_bottom: Option<i32> = None;

    for m in monitors {
        if m.is_empty() {
            continue;
        }
        has_non_empty = true;
        if x >= m.left as f32 && x < m.right as f32 {
            column_bottom = Some(column_bottom.map_or(m.bottom, |b| b.max(m.bottom)));
        } else if x >= m.left as f32 - 8.0 && x < m.right as f32 + 8.0 {
            near_edge_bottom = Some(near_edge_bottom.map_or(m.bottom, |b| b.max(m.bottom)));
        }
    }

    if !has_non_empty {
        return true;
    }
    if let Some(bottom) = column_bottom.or(near_edge_bottom) {
        y <= bottom as f32 + 12.0
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_tracker_distinguishes_jitter_drag_and_vigorous_shake() {
        let mut tracker = WindowMotionTracker::new();
        let dt = 1.0 / 60.0;

        // 1px DWM jitter around (100, 100) must produce zero velocity and zero shake impulse.
        let jitter_id = WindowId(1);
        tracker.update(jitter_id, Rect::new(100, 100, 500, 400), dt);
        let jitter_rects = [
            Rect::new(101, 100, 501, 400),
            Rect::new(100, 101, 500, 401),
            Rect::new(101, 101, 501, 401),
            Rect::new(100, 100, 500, 400),
        ];
        for r in jitter_rects {
            let m = tracker.update(jitter_id, r, dt);
            assert_eq!(m.kind, MotionKind::Jitter);
            assert_eq!(m.vx, 0.0);
            assert_eq!(m.vy, 0.0);
            assert_eq!(m.shake_impulse, 0.0);
        }

        // Gentle steady drag produces smooth velocity and negligible shake impulse.
        let drag_id = WindowId(2);
        tracker.update(drag_id, Rect::new(100, 100, 500, 400), dt);
        let mut drag_motion = WindowMotion::default();
        for step in 1..=15 {
            let x = 100 + step * 3;
            drag_motion = tracker.update(drag_id, Rect::new(x, 100, x + 400, 400), dt);
        }
        assert_eq!(drag_motion.kind, MotionKind::GentleDrag);
        assert!(drag_motion.vx > 50.0);
        assert!(drag_motion.shake_impulse < 0.2);

        // Vigorous back-and-forth shake produces strong shake impulse.
        let shake_id = WindowId(3);
        tracker.update(shake_id, Rect::new(200, 100, 600, 400), dt);
        let mut max_shake_impulse = 0.0_f32;
        let mut saw_vigorous = false;
        for step in 0..8 {
            let x = if step % 2 == 0 { 245 } else { 195 };
            let m = tracker.update(shake_id, Rect::new(x, 100, x + 400, 400), dt);
            max_shake_impulse = max_shake_impulse.max(m.shake_impulse);
            if m.kind == MotionKind::VigorousShake {
                saw_vigorous = true;
            }
        }
        assert!(saw_vigorous);
        assert!(max_shake_impulse > drag_motion.shake_impulse * 4.0);
    }

    #[test]
    fn closed_pile_spawns_clumps_proportional_to_accumulated_mass() {
        let mut rng_small = SplitMix64::new(42);
        let mut rng_large = SplitMix64::new(42);

        let mut engine_small = CascadeEngine::new();
        let mut engine_large = CascadeEngine::new();

        let small_pile = vec![2u8; 40]; // total mass = 80
        let large_pile = vec![12u8; 40]; // total mass = 480

        engine_small.spawn_from_closed_pile(100, 50, &small_pile, &mut rng_small);
        engine_large.spawn_from_closed_pile(100, 50, &large_pile, &mut rng_large);

        assert!(engine_small.clump_count() > 0);
        assert!(engine_large.clump_count() > engine_small.clump_count() * 3);

        // Respects MAX_CLUMPS cap even on a massive wide drift.
        let mut engine_capped = CascadeEngine::new();
        let huge_pile = vec![18u8; 3000];
        engine_capped.spawn_from_closed_pile(10, 0, &huge_pile, &mut rng_large);
        assert!(engine_capped.clump_count() <= MAX_CLUMPS);
        assert!(engine_capped.clump_count() > 450);

        let mut frame_clumps = Vec::new();
        engine_small.fill_frame_clumps(&mut frame_clumps);
        assert_eq!(frame_clumps.len(), engine_small.clump_count());

        engine_small.clear();
        assert_eq!(engine_small.clump_count(), 0);
    }

    #[test]
    fn high_shake_impulse_sheds_significantly_more_mass_than_gentle_move() {
        let mut rng_gentle = SplitMix64::new(99);
        let mut rng_shake = SplitMix64::new(99);

        let mut engine_gentle = CascadeEngine::new();
        let mut engine_shake = CascadeEngine::new();

        let mut gentle_cells = vec![10u8; 80]; // 800 total mass
        let mut shake_cells = vec![10u8; 80]; // 800 total mass

        let gentle_spawned = engine_gentle.spawn_from_shake(
            120,
            100,
            &mut gentle_cells,
            0.05,
            (40.0, 0.0),
            &mut rng_gentle,
        );
        let shake_spawned = engine_shake.spawn_from_shake(
            120,
            100,
            &mut shake_cells,
            1.10,
            (450.0, 0.0),
            &mut rng_shake,
        );

        let gentle_remaining: u32 = gentle_cells.iter().map(|&h| u32::from(h)).sum();
        let shake_remaining: u32 = shake_cells.iter().map(|&h| u32::from(h)).sum();
        let gentle_shed = 800 - gentle_remaining;
        let shake_shed = 800 - shake_remaining;

        assert!(shake_spawned > gentle_spawned);
        assert!(shake_shed > gentle_shed * 4);
    }

    #[test]
    fn cascading_clumps_land_on_lower_exposed_ledge_and_deposit_mass() {
        let mut rng = SplitMix64::new(7);
        let mut engine = CascadeEngine::new();
        let pile = vec![10u8; 40]; // 400 total mass across [100, 140)
        engine.spawn_from_closed_pile(100, 100, &pile, &mut rng);
        assert!(engine.clump_count() > 0);

        let wind = WindField::new(0.0);
        let monitors = [Rect::new(0, 0, 1920, 1080)];
        let lower_owner = WindowId(42);
        let ledges = [ExposedLedge {
            owner: lower_owner,
            z_index: 1,
            x0: 0,
            x1: 500,
            y: 220,
            max_height: 18,
        }];

        let mut landed_mass: u32 = 0;
        let mut landed_hits = 0usize;
        for step_idx in 0..90 {
            let sim_time = step_idx as f32 * (1.0 / 60.0);
            engine.step(
                1.0 / 60.0,
                sim_time,
                &wind,
                &monitors,
                &ledges,
                |owner, hit_x, mass| {
                    assert_eq!(owner, lower_owner);
                    assert!((0..500).contains(&hit_x));
                    assert!(mass > 0);
                    landed_mass += u32::from(mass);
                    landed_hits += 1;
                },
            );
        }

        assert!(landed_hits > 0);
        assert_eq!(landed_mass, 400);
        assert_eq!(engine.clump_count(), 0);
    }

    #[test]
    fn closed_pile_avalanche_staggers_vertical_positions_and_velocities() {
        let mut rng = SplitMix64::new(31415);
        let mut engine = CascadeEngine::new();
        let pile = vec![12u8; 160];
        engine.spawn_from_closed_pile(200, 100, &pile, &mut rng);

        let mut frame_clumps = Vec::new();
        engine.fill_frame_clumps(&mut frame_clumps);
        assert!(frame_clumps.len() >= 8);

        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut radii = Vec::with_capacity(frame_clumps.len());
        for c in &frame_clumps {
            min_y = min_y.min(c.y);
            max_y = max_y.max(c.y);
            radii.push(c.radius);
        }
        assert!(
            max_y - min_y >= 4.0,
            "expected staggered initial avalanche vertical positions, got min_y={min_y:.2}, max_y={max_y:.2}"
        );
        let min_r = radii.iter().copied().fold(f32::INFINITY, f32::min);
        let max_r = radii.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_r - min_r >= 0.4,
            "expected varied avalanche clump sizes, got min_r={min_r:.2}, max_r={max_r:.2}"
        );
    }

    #[test]
    fn shaken_clumps_clear_own_ledge_without_self_redepositing() {
        let mut rng = SplitMix64::new(5150);
        let mut engine = CascadeEngine::new();
        let mut cells = vec![12u8; 120];
        let spawned = engine.spawn_from_shake(200, 100, &mut cells, 1.0, (200.0, -300.0), &mut rng);
        assert!(spawned > 0);

        let wind = WindField::new(0.0);
        let monitors = [Rect::new(0, 0, 1920, 1080)];
        let ledges = [ExposedLedge {
            owner: WindowId(1),
            z_index: 0,
            x0: 100,
            x1: 220,
            y: 200,
            max_height: 18,
        }];

        let mut self_hits = 0usize;
        for step_idx in 0..20 {
            let sim_time = step_idx as f32 * (1.0 / 60.0);
            engine.step(
                1.0 / 60.0,
                sim_time,
                &wind,
                &monitors,
                &ledges,
                |_, _, _| {
                    self_hits += 1;
                },
            );
        }
        assert_eq!(
            self_hits, 0,
            "shaken clumps must spawn below top_y with downward vy so they clear their own ledge"
        );
        assert_eq!(engine.clump_count(), spawned);
    }
}
