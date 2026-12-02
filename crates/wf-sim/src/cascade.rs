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
const CLOSED_CLUMP_MASS: u32 = 20;

/// Qualitative classification of tracked window movement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MotionKind {
    Stationary,
    Jitter,
    GentleDrag,
    VigorousShake,
}

/// Smoothed velocity, acceleration, and shake state for a tracked window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowMotion {
    pub vx: f32,
    pub vy: f32,
    pub ax: f32,
    pub ay: f32,
    pub shake_impulse: f32,
    pub reversal_impulse: f32,
    pub kind: MotionKind,
}

impl Default for WindowMotion {
    fn default() -> Self {
        Self {
            vx: 0.0,
            vy: 0.0,
            ax: 0.0,
            ay: 0.0,
            shake_impulse: 0.0,
            reversal_impulse: 0.0,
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
    ax: f32,
    ay: f32,
    shake_impulse: f32,
    shed_cooldown: f32,
    pending_dt: f32,
    stationary_time: f32,
    kind: MotionKind,
}

/// Short powder puff trailed by a falling shake chunk early in its descent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClumpTrailPuff {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub sprite: u8,
    pub alpha: u8,
    pub ttl: f32,
}

/// Optional sink receiving early-descent powder trail puffs emitted by [`CascadeEngine::step_with_trails`].
pub struct TrailSink<'a> {
    pub rng: &'a mut SplitMix64,
    pub puffs: &'a mut Vec<ClumpTrailPuff>,
}

/// Environment inputs for stepping falling snow clumps.
pub struct CascadeStepEnv<'a> {
    pub dt: f32,
    pub sim_time: f32,
    pub wind: &'a WindField,
    pub monitors: &'a [Rect],
    pub ledges: &'a [ExposedLedge],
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

    /// Updates motion state for `id` at `1.0x` display scale.
    pub fn update(&mut self, id: WindowId, rect: Rect, dt: f32) -> WindowMotion {
        self.update_scaled(id, rect, dt, 1.0)
    }

    /// Updates motion state for `id` given its latest `rect`, frame delta `dt` (seconds), and
    /// monitor display scale multiplier so shake/reversal sensitivity is DPI-independent.
    pub fn update_scaled(
        &mut self,
        id: WindowId,
        rect: Rect,
        dt: f32,
        display_scale: f32,
    ) -> WindowMotion {
        let Some(entry) = self.windows.get_mut(&id) else {
            self.windows.insert(
                id,
                TrackedWindow {
                    prev_rect: rect,
                    anchor_left: rect.left,
                    anchor_top: rect.top,
                    vx: 0.0,
                    vy: 0.0,
                    ax: 0.0,
                    ay: 0.0,
                    shake_impulse: 0.0,
                    shed_cooldown: 0.0,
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
                ax: entry.ax,
                ay: entry.ay,
                shake_impulse: entry.shake_impulse,
                reversal_impulse: 0.0,
                kind: entry.kind,
            };
        }

        entry.shed_cooldown = (entry.shed_cooldown - dt).max(0.0);
        let scale = if display_scale.is_finite() && display_scale > 0.0 {
            display_scale.clamp(0.75, 2.5)
        } else {
            1.0
        };

        if rect.left == entry.prev_rect.left && rect.top == entry.prev_rect.top {
            let prev_norm_speed = entry.vx.hypot(entry.vy) / scale;
            let stop_impulse = if entry.shake_impulse < 0.35
                && prev_norm_speed > 380.0
                && entry.shed_cooldown <= 0.0
            {
                entry.shed_cooldown = 0.24;
                ((prev_norm_speed - 380.0) / 1100.0).clamp(0.14, 0.42)
            } else {
                0.0
            };
            let decay = (-dt * 8.0).exp();
            let shake_decay = (-dt * 4.5).exp();
            entry.vx *= decay;
            entry.vy *= decay;
            entry.ax *= decay;
            entry.ay *= decay;
            entry.shake_impulse *= shake_decay;
            if entry.vx.abs() < 0.5 {
                entry.vx = 0.0;
            }
            if entry.vy.abs() < 0.5 {
                entry.vy = 0.0;
            }
            if entry.ax.abs() < 1.0 {
                entry.ax = 0.0;
            }
            if entry.ay.abs() < 1.0 {
                entry.ay = 0.0;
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
                ax: entry.ax,
                ay: entry.ay,
                shake_impulse: entry.shake_impulse,
                reversal_impulse: stop_impulse,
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
            entry.ax *= decay;
            entry.ay *= decay;
            entry.shake_impulse *= (-dt * 4.5).exp();
            if entry.vx.abs() < 0.5 {
                entry.vx = 0.0;
            }
            if entry.vy.abs() < 0.5 {
                entry.vy = 0.0;
            }
            if entry.ax.abs() < 1.0 {
                entry.ax = 0.0;
            }
            if entry.ay.abs() < 1.0 {
                entry.ay = 0.0;
            }
            if entry.shake_impulse < 0.005 {
                entry.shake_impulse = 0.0;
            }
            entry.prev_rect = rect;
            entry.kind = MotionKind::Jitter;
            return WindowMotion {
                vx: entry.vx,
                vy: entry.vy,
                ax: entry.ax,
                ay: entry.ay,
                shake_impulse: entry.shake_impulse,
                reversal_impulse: 0.0,
                kind: entry.kind,
            };
        }

        let eff_dt = (entry.pending_dt + dt).clamp(1.0 / 240.0, 0.25);
        let inst_vx = (dx_anchor as f32) / eff_dt;
        let inst_vy = (dy_anchor as f32) / eff_dt;

        let prev_vx = entry.vx;
        let prev_vy = entry.vy;
        let alpha = 1.0 - (-eff_dt * 14.0).exp();
        let inst_ax = (inst_vx - prev_vx) / eff_dt;
        let inst_ay = (inst_vy - prev_vy) / eff_dt;
        entry.vx += alpha * (inst_vx - entry.vx);
        entry.vy += alpha * (inst_vy - entry.vy);
        entry.ax += alpha * (inst_ax - entry.ax);
        entry.ay += alpha * (inst_ay - entry.ay);

        entry.shake_impulse *= (-eff_dt * 3.0).exp();
        let norm_prev_speed = prev_vx.hypot(prev_vy) / scale;
        let norm_inst_speed = inst_vx.hypot(inst_vy) / scale;
        let dot = inst_vx * prev_vx + inst_vy * prev_vy;
        let norm_dv = (inst_vx - prev_vx).hypot(inst_vy - prev_vy) / scale;
        let norm_vy = inst_vy / scale;

        let is_reversal = dot < 0.0 && norm_prev_speed > 65.0 && norm_inst_speed > 65.0;
        let is_fast_drop =
            norm_vy > 750.0 && norm_vy > (inst_vx / scale).abs() * 1.5 && norm_dv > 600.0;
        if is_reversal {
            let reversal_boost = (norm_dv / 1100.0).clamp(0.18, 0.95);
            entry.shake_impulse = (entry.shake_impulse + reversal_boost).min(2.0);
        } else {
            if norm_dv > 950.0 {
                let jerk_boost = ((norm_dv - 950.0) / 1400.0).clamp(0.0, 0.52);
                entry.shake_impulse = (entry.shake_impulse + jerk_boost).min(2.0);
            }
            if is_fast_drop {
                let drop_boost = ((norm_vy - 750.0) / 900.0).clamp(0.0, 0.48);
                entry.shake_impulse = (entry.shake_impulse + drop_boost).min(2.0);
            }
        }

        let mut reversal_impulse = 0.0_f32;
        if entry.shake_impulse >= 0.40
            && entry.shed_cooldown <= 0.0
            && (is_reversal || is_fast_drop || norm_dv > 1100.0)
        {
            reversal_impulse = (entry.shake_impulse * 0.65).clamp(0.35, 1.0);
            entry.shed_cooldown = 0.24;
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
            ax: entry.ax,
            ay: entry.ay,
            shake_impulse: entry.shake_impulse,
            reversal_impulse,
            kind: entry.kind,
        }
    }

    /// Returns the most recently computed motion state for `id`, if tracked.
    pub fn motion(&self, id: WindowId) -> Option<WindowMotion> {
        self.windows.get(&id).map(|entry| WindowMotion {
            vx: entry.vx,
            vy: entry.vy,
            ax: entry.ax,
            ay: entry.ay,
            shake_impulse: entry.shake_impulse,
            reversal_impulse: 0.0,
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

/// Maximum distance (logical pixels at 1.0x) within which full-pool cascade overflow
/// may merge into existing active clumps before culling off-locality overflow mass.
pub const MAX_OVERFLOW_MERGE_RADIUS_PX: f32 = 420.0;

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
    mass: u32,
    scale: f32,
    ttl: f32,
    trail_remaining: f32,
    trail_accum: f32,
}

/// Manages falling snow clumps shed by closed, dragged, or shaken windows.
#[derive(Debug, Clone, Default)]
pub struct CascadeEngine {
    clumps: Vec<ActiveClump>,
    culled_overflow_mass: u64,
}

impl CascadeEngine {
    /// Creates an empty cascade engine.
    pub fn new() -> Self {
        Self {
            clumps: Vec::new(),
            culled_overflow_mass: 0,
        }
    }

    /// Returns the number of active falling clumps.
    pub fn clump_count(&self) -> usize {
        self.clumps.len()
    }

    /// Returns cumulative overflow mass culled when the clump pool was saturated
    /// and no active clump fell within [`MAX_OVERFLOW_MERGE_RADIUS_PX`].
    pub const fn culled_overflow_mass(&self) -> u64 {
        self.culled_overflow_mass
    }

    /// Returns the total mass across all currently falling cascade clumps.
    pub fn total_active_mass(&self) -> u64 {
        self.clumps.iter().map(|c| u64::from(c.mass)).sum()
    }

    /// Removes all active clumps and resets overflow accounting.
    pub fn clear(&mut self) {
        self.clumps.clear();
        self.culled_overflow_mass = 0;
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
        self.spawn_from_closed_pile_scaled(top_y, left_x, cells, 1.0, rng);
    }

    /// Converts a closed window's accumulated drift `cells` into falling clumps scaled by `scale`.
    pub fn spawn_from_closed_pile_scaled(
        &mut self,
        top_y: i32,
        left_x: i32,
        cells: &[u8],
        scale: f32,
        rng: &mut SplitMix64,
    ) {
        let s = if scale.is_finite() {
            scale.clamp(0.75, 2.5)
        } else {
            1.0
        };
        let total_mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
        if total_mass == 0 {
            return;
        }
        let remaining_cap = MAX_CLUMPS.saturating_sub(self.clumps.len());
        if remaining_cap == 0 {
            if !self.clumps.is_empty() {
                let mut sum_wx = 0.0_f32;
                for (idx, &h) in cells.iter().enumerate() {
                    if h > 0 {
                        sum_wx += (idx as f32) * f32::from(h);
                    }
                }
                let pile_cx = left_x as f32 + (sum_wx / total_mass as f32) + 0.5;
                let pile_cy = top_y as f32;
                let max_radius = MAX_OVERFLOW_MERGE_RADIUS_PX * s;
                let max_dist_sq = max_radius * max_radius;

                // Distribute into up to 4 spatially nearest local clumps so overflow mass stays local
                // and never teleports onto another monitor when no local clumps exist.
                let mut nearest = [(0usize, f32::INFINITY); 4];
                let mut count = 0usize;
                for (idx, clump) in self.clumps.iter().enumerate() {
                    let dx = clump.x - pile_cx;
                    let dy = clump.y - pile_cy;
                    let dist_sq = dx * dx + dy * dy;
                    if dist_sq > max_dist_sq {
                        continue;
                    }
                    if count < nearest.len() {
                        nearest[count] = (idx, dist_sq);
                        count += 1;
                    } else if let Some((worst_pos, _)) = nearest
                        .iter()
                        .enumerate()
                        .max_by(|(_, a), (_, b)| a.1.total_cmp(&b.1))
                        && dist_sq < nearest[worst_pos].1
                    {
                        nearest[worst_pos] = (idx, dist_sq);
                    }
                }

                if count > 0 {
                    let n = count as u32;
                    let base_add = total_mass / n;
                    let extra = (total_mass % n) as usize;
                    for (pos, &(clump_idx, _)) in nearest[..count].iter().enumerate() {
                        let add = base_add + u32::from(pos < extra);
                        self.clumps[clump_idx].mass =
                            self.clumps[clump_idx].mass.saturating_add(add);
                    }
                } else {
                    self.culled_overflow_mass = self
                        .culled_overflow_mass
                        .saturating_add(u64::from(total_mass));
                }
            } else {
                self.culled_overflow_mass = self
                    .culled_overflow_mass
                    .saturating_add(u64::from(total_mass));
            }
            return;
        }

        let mass_per_clump = CLOSED_CLUMP_MASS.max(total_mass.div_ceil(remaining_cap as u32));
        let mut next_target = ((mass_per_clump as f32) * rng.range_f32(0.65, 1.45))
            .round()
            .max(1.0) as u32;
        let mut acc_mass = 0u32;
        let mut consumed_mass = 0u32;
        let mut weighted_x = 0.0_f32;

        let cells_len = cells.len();
        let flush = |engine: &mut Self, mass: &mut u32, wx: &mut f32, rng: &mut SplitMix64| {
            if *mass > 0 && engine.clumps.len() < MAX_CLUMPS {
                let center_x = left_x as f32 + (*wx / *mass as f32) + 0.5;
                let mass_factor = (*mass as f32 / CLOSED_CLUMP_MASS as f32).clamp(0.4, 2.0);
                let (spawn_x, spawn_y, vx, vy) = if cells_len >= 12 {
                    let sx = center_x + rng.range_f32(-9.0, 9.0) * s;
                    let sy = top_y as f32 + rng.range_f32(-10.0, 4.0) * s;
                    let svx = rng.range_f32(-72.0, 72.0) * s;
                    let svy = (14.0 + mass_factor * 32.0 + rng.range_f32(-18.0, 115.0))
                        .clamp(-4.0, 190.0)
                        * s;
                    (sx, sy, svx, svy)
                } else {
                    let sx = center_x + rng.range_f32(-5.0, 5.0) * s;
                    let sy = top_y as f32 + rng.range_f32(-12.0, 5.0) * s;
                    let svx = rng.range_f32(-58.0, 58.0) * s;
                    let svy = (10.0 + mass_factor * 26.0 + rng.range_f32(-16.0, 82.0))
                        .clamp(-6.0, 145.0)
                        * s;
                    (sx, sy, svx, svy)
                };
                engine.push_clump_scaled((spawn_x, spawn_y), *mass, (vx, vy), s, rng);
            }
            *mass = 0;
            *wx = 0.0;
        };

        for (idx, &height) in cells.iter().enumerate() {
            if self.clumps.len() >= MAX_CLUMPS {
                break;
            }
            if height == 0 {
                if acc_mass > 0 && self.clumps.len() + 1 < MAX_CLUMPS {
                    flush(self, &mut acc_mass, &mut weighted_x, rng);
                    next_target = ((mass_per_clump as f32) * rng.range_f32(0.65, 1.45))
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
                    next_target = ((mass_per_clump as f32) * rng.range_f32(0.65, 1.45))
                        .round()
                        .max(1.0) as u32;
                }
            }
        }

        flush(self, &mut acc_mass, &mut weighted_x, rng);
        if consumed_mass < total_mass
            && let Some(last) = self.clumps.last_mut()
        {
            last.mass = last.mass.saturating_add(total_mass - consumed_mass);
        }
    }

    /// Sheds chunks from `cells` proportional to `shake_impulse` with window `velocity = (vx, vy)`,
    /// carving smooth cosine crest scoops from the thickest regions and smoothing the remnant.
    pub fn spawn_from_shake(
        &mut self,
        top_y: i32,
        left_x: i32,
        cells: &mut [u8],
        shake_impulse: f32,
        velocity: (f32, f32),
        rng: &mut SplitMix64,
    ) -> usize {
        self.spawn_from_shake_scaled((top_y, left_x), cells, shake_impulse, velocity, 1.0, rng)
    }

    /// Sheds DPI-scaled chunks from `cells` proportional to `shake_impulse` at `origin = (top_y, left_x)`.
    pub fn spawn_from_shake_scaled(
        &mut self,
        origin: (i32, i32),
        cells: &mut [u8],
        shake_impulse: f32,
        velocity: (f32, f32),
        scale: f32,
        rng: &mut SplitMix64,
    ) -> usize {
        let (top_y, left_x) = origin;
        let s = if scale.is_finite() {
            scale.clamp(0.75, 2.5)
        } else {
            1.0
        };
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

        let is_gentle = shake_impulse <= 0.15;
        let shed_ratio = if is_gentle {
            0.025
        } else {
            (0.09 + 0.07 * shake_impulse.max(0.0)).clamp(0.10, 0.18)
        };
        let target_shed_mass = (total_mass as f32 * shed_ratio).round().max(1.0) as u32;
        if target_shed_mass == 0 {
            return 0;
        }

        let max_chunks = if is_gentle {
            1
        } else if shake_impulse >= 0.80 {
            4
        } else {
            3
        }
        .min(remaining_cap);

        let min_span = if is_gentle {
            8.min(cells.len().max(1))
        } else if cells.len() >= 140 {
            18
        } else {
            14.min(cells.len().max(1))
        };
        let span_jitter = if is_gentle {
            7
        } else if cells.len() >= 140 {
            19
        } else {
            15
        };
        let stride = (min_span / 2).max(2);

        let mut candidates: Vec<(f32, usize, usize)> = Vec::new();
        let mut pos = 0usize;
        while pos < cells.len() {
            if cells[pos] == 0 {
                pos += 1;
                continue;
            }
            let span_w = (min_span + rng.range_usize(span_jitter)).min(cells.len() - pos);
            let mut end = pos + 1;
            let mut sum_h = u32::from(cells[pos]);
            let mut peak_h = cells[pos];
            while end < pos + span_w && cells[end] > 0 {
                sum_h += u32::from(cells[end]);
                peak_h = peak_h.max(cells[end]);
                end += 1;
            }
            let len = end - pos;
            if peak_h >= 3 && len >= 2 {
                let avg_h = (sum_h as f32) / (len as f32);
                let score = avg_h * (0.80 + 0.40 * rng.next_f32());
                candidates.push((score, pos, end));
            }
            pos += stride.min(len);
        }

        candidates.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));

        let min_gap = if cells.len() >= 48 { 8 } else { 2 };
        let mut selected: Vec<(usize, usize)> = Vec::with_capacity(max_chunks);
        for &(_, start, end) in &candidates {
            if selected.len() >= max_chunks {
                break;
            }
            let overlaps = selected.iter().any(|&(s, e)| {
                let s_pad = s.saturating_sub(min_gap);
                let e_pad = e.saturating_add(min_gap);
                start < e_pad && end > s_pad
            });
            if !overlaps {
                selected.push((start, end));
            }
        }
        if selected.is_empty() && !candidates.is_empty() {
            selected.push((candidates[0].1, candidates[0].2));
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

        for (start, end) in selected {
            if shed_mass >= target_shed_mass
                || spawned >= max_chunks
                || self.clumps.len() >= MAX_CLUMPS
            {
                break;
            }
            let span_len = end.saturating_sub(start);
            if span_len == 0 {
                continue;
            }
            let bite_depth = if is_gentle {
                0.35
            } else {
                rng.range_f32(0.45, 0.66)
            };
            let mut chunk_mass = 0u32;
            let mut weighted_x = 0.0_f32;
            for (k, slot) in cells[start..end].iter_mut().enumerate() {
                if is_gentle && shed_mass + chunk_mass >= target_shed_mass {
                    break;
                }
                let h = *slot;
                if h == 0 {
                    continue;
                }
                let min_keep = if h >= 4 { 2 } else { h.min(1) };
                let avail = h.saturating_sub(min_keep);
                if avail == 0 {
                    continue;
                }
                let bell = 0.5
                    - 0.5 * (((k as f32 + 0.5) / (span_len as f32)) * std::f32::consts::TAU).cos();
                let mut cut = ((f32::from(h) * bite_depth * bell).round() as u8).min(avail);
                if is_gentle {
                    let rem_gentle = target_shed_mass.saturating_sub(shed_mass + chunk_mass);
                    cut = cut.min(rem_gentle.min(u32::from(u8::MAX)) as u8);
                }
                if cut > 0 {
                    *slot = h - cut;
                    let c_u32 = u32::from(cut);
                    chunk_mass += c_u32;
                    weighted_x += ((start + k) as f32) * (c_u32 as f32);
                }
            }
            if chunk_mass == 0 {
                continue;
            }

            let center_x = left_x as f32 + (weighted_x / chunk_mass as f32) + 0.5;
            let clump_vx = safe_vx * 0.55 + rng.range_f32(-75.0, 75.0) * s;
            let clump_vy = (safe_vy * 0.25 + rng.range_f32(12.0, 88.0) * s).max(10.0 * s);
            let spawn_y = top_y as f32 + rng.range_f32(1.0, 4.5) * s;
            self.push_clump_scaled(
                (center_x, spawn_y),
                chunk_mass,
                (clump_vx, clump_vy),
                s,
                rng,
            );
            shed_mass += chunk_mass;
            spawned += 1;
        }

        if spawned > 0 {
            smooth_nonzero_shoulders(cells, 2);
        }

        spawned
    }

    /// Peels small individual snow pellets (`mass = 2..=8`) from `cells` during fast drags
    /// without punching 0-height holes or breaking the rounded snowbank silhouette.
    pub fn spawn_drag_particles_scaled(
        &mut self,
        origin: (i32, i32),
        cells: &mut [u8],
        intensity: f32,
        velocity: (f32, f32),
        scale: f32,
        rng: &mut SplitMix64,
    ) -> usize {
        let (top_y, left_x) = origin;
        if !intensity.is_finite() || intensity <= 0.02 || cells.is_empty() {
            return 0;
        }
        let remaining_cap = MAX_CLUMPS.saturating_sub(self.clumps.len());
        if remaining_cap == 0 {
            return 0;
        }
        let s = if scale.is_finite() {
            scale.clamp(0.75, 2.5)
        } else {
            1.0
        };
        let (vx, vy) = velocity;
        let safe_vx = if vx.is_finite() {
            vx.clamp(-1200.0, 1200.0)
        } else {
            0.0
        };
        let safe_vy = if vy.is_finite() {
            vy.clamp(-800.0, 800.0)
        } else {
            0.0
        };

        let count = ((1.5 + intensity * 4.5).round() as usize)
            .clamp(1, 6)
            .min(remaining_cap);
        let len = cells.len();
        let third = (len / 3).max(1);
        let mut spawned = 0usize;

        for _ in 0..count {
            if self.clumps.len() >= MAX_CLUMPS {
                break;
            }
            let (win_start, win_end) = if safe_vx > 40.0 && len >= 6 {
                // Moving right: peel preferentially from trailing left third.
                (0, third)
            } else if safe_vx < -40.0 && len >= 6 {
                // Moving left: peel preferentially from trailing right third.
                (len - third, len)
            } else {
                (0, len)
            };

            let mut chosen: Option<usize> = None;
            for attempt in 0..10 {
                let idx = if attempt < 7 && win_end > win_start {
                    win_start + rng.range_usize(win_end - win_start)
                } else {
                    rng.range_usize(len)
                };
                if cells[idx] >= 4 {
                    chosen = Some(idx);
                    break;
                }
            }
            let Some(center_idx) = chosen else {
                continue;
            };

            let half_w = 1 + rng.range_usize(2); // 3..=5px rounded neighborhood
            let n_start = center_idx.saturating_sub(half_w);
            let n_end = (center_idx + half_w + 1).min(len);
            let mut pellet_mass = 0u32;
            let mut weighted_x = 0.0_f32;
            let target_mass = 2 + rng.range_usize(7) as u32; // 2..=8

            for (offset, slot) in cells[n_start..n_end].iter_mut().enumerate() {
                if pellet_mass >= target_mass {
                    break;
                }
                let h = *slot;
                if h < 4 {
                    continue;
                }
                let avail = h.saturating_sub(2);
                if avail == 0 {
                    continue;
                }
                let want = (1 + rng.range_usize(3) as u8).min(avail);
                let rem_need = (target_mass - pellet_mass).min(u32::from(u8::MAX)) as u8;
                let cut = want.min(rem_need);
                if cut > 0 {
                    *slot = h - cut;
                    let c_u32 = u32::from(cut);
                    pellet_mass += c_u32;
                    weighted_x += ((n_start + offset) as f32) * (c_u32 as f32);
                }
            }

            if pellet_mass == 0 {
                continue;
            }

            let center_x = left_x as f32 + (weighted_x / pellet_mass as f32) + 0.5;
            let spawn_y = top_y as f32 + rng.range_f32(1.0, 3.5) * s;
            let pellet_vx = -safe_vx * rng.range_f32(0.14, 0.28) + rng.range_f32(-38.0, 38.0) * s;
            let pellet_vy = (safe_vy * 0.12 + rng.range_f32(10.0, 56.0) * s).max(8.0 * s);
            self.push_clump_scaled(
                (center_x, spawn_y),
                pellet_mass,
                (pellet_vx, pellet_vy),
                s,
                rng,
            );
            spawned += 1;
        }

        if spawned > 0 {
            smooth_nonzero_shoulders(cells, 1);
        }

        spawned
    }

    /// Advances falling clumps by `dt` seconds without emitting trail puffs.
    pub fn step(
        &mut self,
        dt: f32,
        sim_time: f32,
        wind: &WindField,
        monitors: &[Rect],
        ledges: &[ExposedLedge],
        on_land: impl FnMut(WindowId, i32, u32),
    ) {
        self.step_with_trails(
            CascadeStepEnv {
                dt,
                sim_time,
                wind,
                monitors,
                ledges,
            },
            None,
            on_land,
        );
    }

    /// Advances falling clumps, integrating gravity, wind drag, spin/stretch, early-descent
    /// powder trail puffs into `trail_sink`, swept collision against `ledges`
    /// (invoking `on_land(owner, hit_x, mass)`), and bounds culling.
    pub fn step_with_trails(
        &mut self,
        env: CascadeStepEnv<'_>,
        mut trail_sink: Option<TrailSink<'_>>,
        mut on_land: impl FnMut(WindowId, i32, u32),
    ) {
        let CascadeStepEnv {
            dt,
            sim_time,
            wind,
            monitors,
            ledges,
        } = env;
        if !dt.is_finite() || dt <= 0.0 || self.clumps.is_empty() {
            return;
        }

        let substeps = ((dt / 0.05).ceil() as usize).clamp(1, 32);
        let sub_dt = dt / (substeps as f32);
        let drag_blend = 1.0 - (-WIND_DRAG_RATE * sub_dt).exp();
        let mut step_trails_emitted = 0usize;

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

                let s = clump.scale;
                let heaviness = ((clump.mass as f32 / 16.0).sqrt()).clamp(0.62, 1.32);
                let flutter =
                    (1.0 - heaviness).max(0.0) * (t_now * 4.2 + clump.angle_rad).sin() * 24.0 * s;
                let target_vx =
                    wind.sample_vx(t_now, clump.x, clump.y, DepthLayer::Mid) * s + flutter;
                clump.vx += (target_vx - clump.vx) * drag_blend;
                clump.vy = (clump.vy + CASCADE_GRAVITY_PX_PER_SEC2 * heaviness * s * sub_dt)
                    .min(CASCADE_MAX_FALL_SPEED * (0.52 + 0.48 * heaviness) * s);

                let prev_x = clump.x;
                let prev_y = clump.y;
                let new_x = prev_x + clump.vx * sub_dt;
                let new_y = prev_y + clump.vy * sub_dt;

                clump.x = new_x;
                clump.y = new_y;
                clump.angle_rad += clump.spin_rate * sub_dt;
                clump.stretch = 1.0 + (clump.vy.abs() / (900.0 * s)).clamp(0.0, 0.22);

                if clump.trail_remaining > 0.0 {
                    clump.trail_remaining = (clump.trail_remaining - sub_dt).max(0.0);
                    clump.trail_accum += sub_dt;
                    if clump.trail_accum >= 0.045 {
                        clump.trail_accum = (clump.trail_accum - 0.045).min(0.045);
                        if step_trails_emitted < 16
                            && let Some(sink) = trail_sink.as_mut()
                        {
                            let sprite = if step_trails_emitted.is_multiple_of(2) {
                                0
                            } else {
                                6
                            };
                            let trail_r = (clump.radius * sink.rng.range_f32(0.24, 0.36))
                                .clamp(1.1 * s, 2.0 * s);
                            sink.puffs.push(ClumpTrailPuff {
                                x: new_x - clump.vx.clamp(-200.0 * s, 200.0 * s) * 0.015
                                    + sink.rng.range_f32(-2.5, 2.5) * s,
                                y: new_y - clump.vy.clamp(0.0, 200.0 * s) * 0.015
                                    + sink.rng.range_f32(-2.0, 1.5) * s,
                                vx: clump.vx * 0.28 + sink.rng.range_f32(-18.0, 18.0) * s,
                                vy: clump.vy * 0.18 + sink.rng.range_f32(-8.0, 14.0) * s,
                                radius: trail_r,
                                sprite,
                                alpha: 190,
                                ttl: sink.rng.range_f32(0.26, 0.44),
                            });
                            step_trails_emitted += 1;
                        }
                    }
                }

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

    fn push_clump_scaled(
        &mut self,
        pos: (f32, f32),
        mass: u32,
        vel: (f32, f32),
        scale: f32,
        rng: &mut SplitMix64,
    ) {
        if self.clumps.len() >= MAX_CLUMPS || mass == 0 {
            return;
        }
        const CLUMP_SPRITES: [u8; 2] = [0, 6];
        let s = if scale.is_finite() {
            scale.clamp(0.75, 2.5)
        } else {
            1.0
        };
        let visual_mass = mass.min(u32::from(u8::MAX)) as f32;
        let base_radius = (1.8 + visual_mass.sqrt() * 0.45).clamp(1.8, 6.8);
        let radius = (base_radius * rng.range_f32(0.84, 1.14)).clamp(1.8, 7.6) * s;
        let angle_rad = rng.range_f32(0.0, std::f32::consts::TAU);
        let spin_rate = rng.range_f32(-5.5, 5.5);
        let stretch = rng.range_f32(0.92, 1.24);
        let alpha = (205.0 + rng.range_f32(0.0, 45.0)).round() as u8;
        let sprite = CLUMP_SPRITES[rng.range_usize(CLUMP_SPRITES.len())];
        let trail_remaining = if mass >= 12 { 0.48 } else { 0.0 };

        self.clumps.push(ActiveClump {
            x: pos.0,
            y: pos.1,
            vx: vel.0,
            vy: vel.1,
            radius,
            angle_rad,
            spin_rate,
            stretch,
            alpha,
            sprite,
            mass,
            scale: s,
            ttl: DEFAULT_CLUMP_TTL_SECS,
            trail_remaining,
            trail_accum: 0.0,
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

/// Smooths adjacent non-zero snow columns while leaving zero columns untouched.
fn smooth_nonzero_shoulders(cells: &mut [u8], passes: usize) {
    if cells.len() < 2 {
        return;
    }
    for _ in 0..passes {
        for idx in 0..(cells.len() - 1) {
            let a = cells[idx];
            let b = cells[idx + 1];
            if a == 0 || b == 0 {
                continue;
            }
            if a > b.saturating_add(1) {
                cells[idx] = a - 1;
                cells[idx + 1] = b + 1;
            } else if b > a.saturating_add(1) {
                cells[idx + 1] = b - 1;
                cells[idx] = a + 1;
            }
        }
        for idx in (0..(cells.len() - 1)).rev() {
            let a = cells[idx];
            let b = cells[idx + 1];
            if a == 0 || b == 0 {
                continue;
            }
            if a > b.saturating_add(1) {
                cells[idx] = a - 1;
                cells[idx + 1] = b + 1;
            } else if b > a.saturating_add(1) {
                cells[idx + 1] = b - 1;
                cells[idx] = a + 1;
            }
        }
    }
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
                    landed_mass += mass;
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

    #[test]
    fn reversal_shake_carves_few_distinct_chunks_without_comb_slits() {
        let mut rng = SplitMix64::new(1337);
        let mut engine = CascadeEngine::new();
        let mut cells = vec![14u8; 320];
        let initial_mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();

        let spawned = engine.spawn_from_shake(180, 200, &mut cells, 0.95, (420.0, 0.0), &mut rng);
        assert!(
            (2..=4).contains(&spawned),
            "expected 2..=4 distinct chunks on shake reversal, got {spawned}"
        );

        let rem_mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
        assert!(
            rem_mass > (initial_mass * 70) / 100 && rem_mass < initial_mass,
            "single reversal scoop should conserve rounded remnant: init={initial_mass}, rem={rem_mass}"
        );

        let min_rem = cells.iter().copied().min().unwrap_or(0);
        assert!(
            min_rem >= 2,
            "smooth cosine bite must not punch 0px comb slits into thick bank, min_rem={min_rem}"
        );

        let max_diff = cells
            .windows(2)
            .map(|w| w[0].abs_diff(w[1]))
            .max()
            .unwrap_or(0);
        assert!(
            max_diff <= 2,
            "remnant contour should remain rounded after shake scoop, max_diff={max_diff}"
        );

        let mut frame_clumps = Vec::new();
        engine.fill_frame_clumps(&mut frame_clumps);
        assert!(
            frame_clumps.iter().all(|c| c.radius >= 4.5),
            "cohesive shake chunks should have substantial radii: {:?}",
            frame_clumps.iter().map(|c| c.radius).collect::<Vec<_>>()
        );
    }

    #[test]
    fn falling_shake_chunks_emit_short_powder_trails() {
        let mut rng = SplitMix64::new(4242);
        let mut engine = CascadeEngine::new();
        let mut cells = vec![14u8; 240];
        let spawned = engine.spawn_from_shake(120, 100, &mut cells, 0.90, (360.0, 0.0), &mut rng);
        assert!(spawned > 0);

        let wind = WindField::new(0.0);
        let monitors = [Rect::new(0, 0, 1920, 1080)];
        let mut early_trails = 0usize;
        let mut late_trails = 0usize;
        let mut scratch = Vec::new();

        for step_idx in 0..45 {
            scratch.clear();
            let sim_time = step_idx as f32 * (1.0 / 30.0);
            engine.step_with_trails(
                CascadeStepEnv {
                    dt: 1.0 / 30.0,
                    sim_time,
                    wind: &wind,
                    monitors: &monitors,
                    ledges: &[],
                },
                Some(TrailSink {
                    rng: &mut rng,
                    puffs: &mut scratch,
                }),
                |_, _, _| {},
            );
            if step_idx < 14 {
                early_trails += scratch.len();
            } else if step_idx >= 18 {
                late_trails += scratch.len();
            }
        }
        assert!(
            early_trails >= 4,
            "expected falling shake chunks to emit short powder trails early in descent"
        );
        assert_eq!(
            late_trails, 0,
            "powder trail emission must stop after early tumble duration (~0.42s)"
        );
    }

    #[test]
    fn motion_tracker_normalizes_reversal_thresholds_at_200_percent_dpi() {
        let mut tracker = WindowMotionTracker::new();
        let dt = 1.0 / 30.0;
        let id = WindowId(77);

        // 450 logical px/s drag at 200% DPI = 900 physical px/s (30px/tick) -> stays GentleDrag, reversal_impulse = 0.
        let mut rect = Rect::new(200, 200, 800, 600);
        tracker.update_scaled(id, rect, dt, 2.0);
        for _ in 0..10 {
            rect = Rect::new(rect.left + 30, rect.top, rect.right + 30, rect.bottom);
            let m = tracker.update_scaled(id, rect, dt, 2.0);
            assert_eq!(m.kind, MotionKind::GentleDrag);
            assert_eq!(m.reversal_impulse, 0.0);
        }

        // Now reverse sharply (-90 physical px = -45 logical px in one 30Hz step) -> emits discrete reversal_impulse.
        let rev_rect = Rect::new(rect.left - 90, rect.top, rect.right - 90, rect.bottom);
        let rev = tracker.update_scaled(id, rev_rect, dt, 2.0);
        assert_eq!(rev.kind, MotionKind::VigorousShake);
        assert!(rev.reversal_impulse > 0.0);

        // Immediately following step within 240ms cooldown must suppress duplicate shed trigger.
        let follow = tracker.update_scaled(
            id,
            Rect::new(
                rev_rect.left + 90,
                rev_rect.top,
                rev_rect.right + 90,
                rev_rect.bottom,
            ),
            dt,
            2.0,
        );
        assert_eq!(follow.reversal_impulse, 0.0);
    }

    #[test]
    fn spawn_from_shake_handles_u8_max_cells_without_overflow() {
        let mut rng = SplitMix64::new(0xFA57_0255);
        let mut engine = CascadeEngine::new();
        let mut cells = vec![u8::MAX; 80];
        let spawned = engine.spawn_from_shake(120, 40, &mut cells, 1.2, (700.0, 20.0), &mut rng);
        assert!(spawned > 0);
        assert!(cells.iter().any(|&h| h < u8::MAX));
    }

    #[test]
    fn saturated_4k_window_close_preserves_total_mass_without_u8_clump_truncation() {
        let mut rng = SplitMix64::new(0x3840_0044);
        let mut engine = CascadeEngine::new();
        let cells = vec![44u8; 3840];
        let total_input_mass: u64 = cells.iter().map(|&h| u64::from(h)).sum();
        assert_eq!(total_input_mass, 168_960);

        engine.spawn_from_closed_pile_scaled(200, 0, &cells, 2.0, &mut rng);
        assert!(engine.clump_count() <= MAX_CLUMPS);
        assert_eq!(engine.total_active_mass(), total_input_mass);
    }

    #[test]
    fn closing_sparse_or_simultaneous_piles_under_pool_saturation_conserves_total_mass() {
        let mut rng = SplitMix64::new(0x51A7_0512);
        let sparse_cells: Vec<u8> = (0..1200).map(|i| if i % 2 == 0 { 8 } else { 0 }).collect();
        let sparse_mass: u64 = sparse_cells.iter().map(|&h| u64::from(h)).sum();

        // 1) Near-full pool with only 1 free slot left: fragmented sparse bank must merge & conserve all mass.
        let mut engine_one_slot = CascadeEngine::new();
        for i in 0..(MAX_CLUMPS - 1) {
            engine_one_slot.spawn_from_closed_pile(100, (i as i32) * 10, &[1], &mut rng);
        }
        assert_eq!(engine_one_slot.clump_count(), MAX_CLUMPS - 1);
        let pre_one = engine_one_slot.total_active_mass();
        engine_one_slot.spawn_from_closed_pile_scaled(220, 0, &sparse_cells, 1.5, &mut rng);
        assert_eq!(engine_one_slot.clump_count(), MAX_CLUMPS);
        assert_eq!(engine_one_slot.total_active_mass(), pre_one + sparse_mass);

        // 2) Completely full pool (0 free slots left): closing another window still preserves total active mass.
        let pre_zero = engine_one_slot.total_active_mass();
        let extra = vec![12u8; 250];
        let extra_mass: u64 = extra.iter().map(|&h| u64::from(h)).sum();
        engine_one_slot.spawn_from_closed_pile_scaled(300, 100, &extra, 1.0, &mut rng);
        assert_eq!(engine_one_slot.clump_count(), MAX_CLUMPS);
        assert_eq!(engine_one_slot.total_active_mass(), pre_zero + extra_mass);
    }

    #[test]
    fn full_pool_close_merges_mass_into_nearest_region_clumps_not_far_window() {
        let mut rng = SplitMix64::new(0x10CA_1400);
        let mut engine = CascadeEngine::new();
        for i in 0..(MAX_CLUMPS / 2) {
            engine.push_clump_scaled(
                (100.0 + (i % 10) as f32, 100.0),
                10,
                (0.0, 20.0),
                1.0,
                &mut rng,
            );
        }
        while engine.clump_count() < MAX_CLUMPS {
            engine.push_clump_scaled((2800.0, 400.0), 10, (0.0, 20.0), 1.0, &mut rng);
        }
        assert_eq!(engine.clump_count(), MAX_CLUMPS);

        let far_mass_before: u64 = engine
            .clumps
            .iter()
            .filter(|c| c.x > 2000.0)
            .map(|c| u64::from(c.mass))
            .sum();
        let near_mass_before: u64 = engine
            .clumps
            .iter()
            .filter(|c| c.x < 500.0)
            .map(|c| u64::from(c.mass))
            .sum();

        let cells = vec![10u8; 80];
        let close_mass: u64 = cells.iter().map(|&h| u64::from(h)).sum();
        engine.spawn_from_closed_pile_scaled(100, 60, &cells, 1.0, &mut rng);

        let far_mass_after: u64 = engine
            .clumps
            .iter()
            .filter(|c| c.x > 2000.0)
            .map(|c| u64::from(c.mass))
            .sum();
        let near_mass_after: u64 = engine
            .clumps
            .iter()
            .filter(|c| c.x < 500.0)
            .map(|c| u64::from(c.mass))
            .sum();

        assert_eq!(far_mass_after, far_mass_before);
        assert_eq!(near_mass_after, near_mass_before + close_mass);
    }

    #[test]
    fn full_pool_overflow_does_not_teleport_mass_across_distant_displays() {
        let mut rng = SplitMix64::new(0xFA12_D159);
        let mut engine = CascadeEngine::new();
        for i in 0..MAX_CLUMPS {
            engine.push_clump_scaled(
                (2400.0 + (i % 12) as f32, 420.0),
                12,
                (0.0, 20.0),
                1.0,
                &mut rng,
            );
        }
        assert_eq!(engine.clump_count(), MAX_CLUMPS);
        let display_b_mass_before = engine.total_active_mass();

        // Closed window on distant Display A (~2200px away) must not dump mass onto Display B.
        let cells = vec![14u8; 60];
        let closed_mass: u64 = cells.iter().map(|&h| u64::from(h)).sum();
        engine.spawn_from_closed_pile_scaled(160, 140, &cells, 1.0, &mut rng);

        assert_eq!(engine.total_active_mass(), display_b_mass_before);
        assert_eq!(engine.culled_overflow_mass(), closed_mass);
    }

    #[test]
    fn fast_downward_drag_and_sudden_stop_trigger_inertial_shed_impulse() {
        let mut tracker = WindowMotionTracker::new();
        let id = WindowId(501);
        let dt = 1.0 / 60.0;
        let _ = tracker.update(id, Rect::new(200, 120, 600, 420), dt);

        // Slow downward pull should not trigger shake/drop impulse.
        let slow = tracker.update(id, Rect::new(200, 122, 600, 422), dt);
        assert_eq!(slow.kind, MotionKind::GentleDrag);
        assert_eq!(slow.reversal_impulse, 0.0);

        // Rapid downward acceleration (>340 px/s) builds shake_impulse & reversal_impulse.
        let fast_drop = tracker.update(id, Rect::new(200, 152, 600, 452), dt);
        assert!(fast_drop.ay > 0.0);
        assert!(
            fast_drop.reversal_impulse > 0.0,
            "expected rapid downward pull to trigger inertial drop impulse, got {fast_drop:?}"
        );

        // Wait cooldown, drag briskly horizontally, then stop abruptly -> deceleration impulse.
        let mut horiz = WindowMotionTracker::new();
        let hid = WindowId(502);
        let mut rect = Rect::new(100, 200, 500, 500);
        let _ = horiz.update(hid, rect, dt);
        for _ in 0..8 {
            rect = Rect::new(rect.left + 12, rect.top, rect.right + 12, rect.bottom);
            let _ = horiz.update(hid, rect, dt);
        }
        // Let cooldown expire while maintaining brisk speed (~480 px/s).
        for _ in 0..15 {
            rect = Rect::new(rect.left + 8, rect.top, rect.right + 8, rect.bottom);
            let _ = horiz.update(hid, rect, dt);
        }
        let stopped = horiz.update(hid, rect, dt);
        assert_eq!(stopped.kind, MotionKind::Stationary);
        assert!(
            stopped.reversal_impulse > 0.0,
            "expected sudden stop from brisk horizontal drag to shed inertial snow, got {stopped:?}"
        );
    }

    #[test]
    fn lighter_clumps_fall_slower_than_heavy_clumps_under_same_gravity() {
        let mut rng_light = SplitMix64::new(0xA117_0001);
        let mut rng_heavy = SplitMix64::new(0xA117_0002);
        let mut light_engine = CascadeEngine::new();
        let mut heavy_engine = CascadeEngine::new();
        light_engine.push_clump_scaled((200.0, 100.0), 6, (0.0, 0.0), 1.0, &mut rng_light);
        heavy_engine.push_clump_scaled((200.0, 100.0), 42, (0.0, 0.0), 1.0, &mut rng_heavy);

        let wind = WindField::new(0.0);
        let monitors = [Rect::new(0, 0, 1920, 1080)];
        for step in 0..30 {
            let t = (step as f32) * (1.0 / 30.0);
            light_engine.step(1.0 / 30.0, t, &wind, &monitors, &[], |_, _, _| {});
            heavy_engine.step(1.0 / 30.0, t, &wind, &monitors, &[], |_, _, _| {});
        }
        assert_eq!(light_engine.clumps.len(), 1);
        assert_eq!(heavy_engine.clumps.len(), 1);
        assert!(
            heavy_engine.clumps[0].y > light_engine.clumps[0].y + 20.0,
            "expected heavier snow drop to fall faster than light drop: heavy_y={}, light_y={}",
            heavy_engine.clumps[0].y,
            light_engine.clumps[0].y
        );
    }
}
