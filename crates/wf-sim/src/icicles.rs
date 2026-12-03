//! Bottom-edge occlusion solver, crystalline icicle growth, melting, and shard snapping.

use std::collections::HashMap;

use wf_core::{CursorSample, FallingShard, Icicle, Rect, Scene, SurfaceKind, WindowId};

use crate::rng::SplitMix64;

/// Maximum number of active icicles tracked globally across all windows.
pub const MAX_ICICLES: usize = 240;

/// Default maximum downward icicle length in physical pixels.
pub const DEFAULT_MAX_ICICLE_LENGTH: u16 = 44;

const MAX_SHARDS: usize = 240;
const EDGE_INSET_PX: i32 = 6;
const MIN_SPAN_WIDTH_PX: i32 = 14;
const MIN_CLEARANCE_PX: u16 = 6;
const CLUSTER_MIN_SPACING_PX: f32 = 10.4;
const CLUSTER_MAX_SPACING_PX: f32 = 16.0;
const CLUSTER_LINK_DISTANCE_PX: f32 = 21.0;
const BREATHING_GAP_MIN_PX: f32 = 22.0;
const BREATHING_GAP_MAX_PX: f32 = 38.0;
const SPAWN_RATE_PER_SEC: f32 = 18.0;
const MELT_RATE_PX_PER_SEC: f32 = 10.0;
const SHARD_GRAVITY_PX_PER_SEC2: f32 = 340.0;
const SHARD_TTL_SECS: f32 = 1.4;
const MOVE_SETTLE_COOLDOWN_SECS: f32 = 0.25;

/// Exposed horizontal span `[x0, x1)` along an application window's bottom edge `y`,
/// bounded downward by `max_length` drawable rows `[y, y + max_length)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExposedBottomEdge {
    pub owner: WindowId,
    pub z_index: usize,
    pub x0: i32,
    pub x1: i32,
    pub y: i32,
    pub max_length: u16,
    /// Per-edge DPI scale encoded in thousandths (`0` means `1.0x`).
    pub ui_scale_milli: u16,
}

impl ExposedBottomEdge {
    /// Returns the decoded DPI scale multiplier (`0.75..=2.5`) for this edge.
    pub fn ui_scale(self) -> f32 {
        if self.ui_scale_milli == 0 {
            1.0
        } else {
            (f32::from(self.ui_scale_milli) / 1000.0).clamp(0.75, 2.5)
        }
    }
}

/// Reusable scratch buffers for [`compute_exposed_bottom_edges_scaled_into`].
#[derive(Debug, Default, Clone)]
pub struct BottomEdgeScratch {
    x_cuts: Vec<i32>,
    events: Vec<(i32, i8, u16)>,
    y_spans: Vec<(i32, i32)>,
    active_caps: Vec<u16>,
}

/// Computes all unoccluded stationary `AppWindow` bottom-edge spans bounded by `max_length`,
/// clipped to physical monitors and higher-z foreground surfaces.
pub fn compute_exposed_bottom_edges(scene: &Scene, max_length: u16) -> Vec<ExposedBottomEdge> {
    compute_exposed_bottom_edges_scaled(scene, max_length, &[], 1.0)
}

/// Computes all unoccluded stationary `AppWindow` bottom-edge spans scaled per monitor DPI.
pub fn compute_exposed_bottom_edges_scaled(
    scene: &Scene,
    base_max_length: u16,
    monitor_scales: &[(Rect, f32)],
    default_scale: f32,
) -> Vec<ExposedBottomEdge> {
    let mut edges = Vec::new();
    let mut scratch = BottomEdgeScratch::default();
    compute_exposed_bottom_edges_scaled_into(
        scene,
        base_max_length,
        monitor_scales,
        default_scale,
        &mut edges,
        &mut scratch,
    );
    edges
}

/// Computes unoccluded stationary bottom-edge spans into `out`, reusing `out` and `scratch`.
pub fn compute_exposed_bottom_edges_scaled_into(
    scene: &Scene,
    base_max_length: u16,
    monitor_scales: &[(Rect, f32)],
    default_scale: f32,
    out: &mut Vec<ExposedBottomEdge>,
    scratch: &mut BottomEdgeScratch,
) {
    out.clear();
    if base_max_length == 0 {
        return;
    }

    let fallback_scale = if default_scale.is_finite() {
        default_scale.clamp(0.75, 2.5)
    } else {
        1.0
    };
    let max_scene_scale = monitor_scales
        .iter()
        .map(|&(_, s)| {
            if s.is_finite() {
                s.clamp(0.75, 2.5)
            } else {
                1.0
            }
        })
        .fold(fallback_scale, f32::max);
    let max_scene_edge_len = (f32::from(base_max_length) * max_scene_scale)
        .round()
        .clamp(1.0, 120.0) as u16;
    let x_cuts = &mut scratch.x_cuts;
    let events = &mut scratch.events;
    let y_spans = &mut scratch.y_spans;
    let active_caps = &mut scratch.active_caps;

    for (z_index, surface) in scene.surfaces.iter().enumerate() {
        if surface.kind != SurfaceKind::AppWindow || !surface.can_settle || surface.rect.is_empty()
        {
            continue;
        }

        let y = surface.rect.bottom;
        if y == i32::MAX {
            continue;
        }
        let left = surface.rect.left;
        let right = surface.rect.right;
        let max_y = i64::from(y) + i64::from(max_scene_edge_len);

        x_cuts.clear();
        x_cuts.push(left);
        x_cuts.push(right);

        for monitor in &scene.monitors {
            if monitor.is_empty()
                || i64::from(monitor.top) >= max_y
                || i64::from(monitor.bottom) <= i64::from(y)
            {
                continue;
            }
            x_cuts.push(monitor.left.clamp(left, right));
            x_cuts.push(monitor.right.clamp(left, right));
        }

        events.clear();
        for front in &scene.surfaces[..z_index] {
            if front.rect.is_empty()
                || front.rect.bottom <= y
                || i64::from(front.rect.top) >= max_y
                || front.rect.right <= left
                || front.rect.left >= right
            {
                continue;
            }
            let fx0 = front.rect.left.max(left);
            let fx1 = front.rect.right.min(right);
            if fx0 >= fx1 {
                continue;
            }
            let cap = if front.rect.top <= y {
                0u16
            } else {
                (i64::from(front.rect.top) - i64::from(y)).clamp(0, i64::from(max_scene_edge_len))
                    as u16
            };
            x_cuts.push(fx0);
            x_cuts.push(fx1);
            events.push((fx0, 1, cap));
            events.push((fx1, -1, cap));
        }

        x_cuts.sort_unstable();
        x_cuts.dedup();
        events.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));

        let mut zero_count = 0u32;
        active_caps.clear();
        let mut event_idx = 0usize;

        for pair in x_cuts.windows(2) {
            let ax = pair[0];
            let bx = pair[1];

            while event_idx < events.len() && events[event_idx].0 <= ax {
                let (_, delta, cap) = events[event_idx];
                if cap == 0 {
                    if delta > 0 {
                        zero_count += 1;
                    } else {
                        zero_count = zero_count.saturating_sub(1);
                    }
                } else if delta > 0 {
                    active_caps.push(cap);
                } else if let Some(pos) = active_caps.iter().position(|&c| c == cap) {
                    active_caps.swap_remove(pos);
                }
                event_idx += 1;
            }

            if ax >= bx || zero_count > 0 {
                continue;
            }

            let mid_x = (i64::from(ax) + i64::from(bx)) as f32 * 0.5;
            let edge_scale =
                crate::resolve_scale_for_point(monitor_scales, fallback_scale, mid_x, y as f32)
                    .clamp(0.75, 2.5);
            let ui_scale_milli = if (edge_scale - 1.0).abs() <= 1e-4 {
                0
            } else {
                (edge_scale * 1000.0).round() as u16
            };
            let edge_max_len = (f32::from(base_max_length) * edge_scale)
                .round()
                .clamp(1.0, 120.0) as u16;

            let mut clearance =
                monitor_downward_clearance(&scene.monitors, ax, y, edge_max_len, y_spans);
            if clearance == 0 {
                continue;
            }

            for &cap in active_caps.iter() {
                clearance = clearance.min(cap);
            }
            if clearance == 0 {
                continue;
            }

            if let Some(prev) = out.last_mut()
                && prev.owner == surface.id
                && prev.z_index == z_index
                && prev.y == y
                && prev.x1 == ax
                && prev.max_length == clearance
                && prev.ui_scale_milli == ui_scale_milli
            {
                prev.x1 = bx;
            } else {
                out.push(ExposedBottomEdge {
                    owner: surface.id,
                    z_index,
                    x0: ax,
                    x1: bx,
                    y,
                    max_length: clearance,
                    ui_scale_milli,
                });
            }
        }
    }
}

fn monitor_downward_clearance(
    monitors: &[Rect],
    x: i32,
    y: i32,
    max_length: u16,
    y_spans: &mut Vec<(i32, i32)>,
) -> u16 {
    y_spans.clear();
    for monitor in monitors {
        if !monitor.is_empty() && x >= monitor.left && x < monitor.right {
            y_spans.push((monitor.top, monitor.bottom));
        }
    }
    if y_spans.is_empty() {
        return 0;
    }

    y_spans.sort_unstable_by_key(|&(top, bottom)| (top, bottom));
    let mut write = 0usize;
    for read in 1..y_spans.len() {
        let (top, bottom) = y_spans[read];
        // Merge overlapping or touching vertical monitor spans so stacked seams stay intact.
        if top <= y_spans[write].1 {
            y_spans[write].1 = y_spans[write].1.max(bottom);
        } else {
            write += 1;
            y_spans[write] = (top, bottom);
        }
    }
    y_spans.truncate(write + 1);

    for &(top, bottom) in y_spans.iter() {
        if y > top && y < bottom {
            return (i64::from(bottom) - i64::from(y)).clamp(0, i64::from(max_length)) as u16;
        }
    }
    0
}

#[derive(Debug, Clone)]
struct HostWindowState {
    rect: Rect,
    anchor_left: i32,
    anchor_top: i32,
    anchor_bottom: i32,
    moving: bool,
    settle_cooldown: f32,
}

#[derive(Debug, Clone)]
struct IcicleSlot {
    owner: WindowId,
    x: f32,
    root_y: i32,
    length: f32,
    target_length: f32,
    max_length: f32,
    root_width: f32,
    scale: f32,
    alpha: u8,
    glint_phase_rad: f32,
    growth_rate: f32,
}

#[derive(Debug, Clone)]
struct ActiveShard {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    length: f32,
    width: f32,
    scale: f32,
    angle_rad: f32,
    angular_vel: f32,
    ttl: f32,
    max_ttl: f32,
    initial_alpha: u8,
    alpha: u8,
}

/// Manages crystalline icicles along stationary exposed window bottom edges and
/// snaps affected icicles into falling shard particles on window motion, occlusion, or close.
#[derive(Debug, Clone)]
pub struct IcicleEngine {
    paused: bool,
    enabled: bool,
    melt_speed: f32,
    default_scale: f32,
    monitor_scales: Vec<(Rect, f32)>,
    hosts: HashMap<WindowId, HostWindowState>,
    exposed_edges: Vec<ExposedBottomEdge>,
    slots: Vec<IcicleSlot>,
    shards: Vec<ActiveShard>,
    spawn_accum: f32,
    scratch_bottom_edges: BottomEdgeScratch,
    scratch_active_windows: HashMap<WindowId, Rect>,
    scratch_ordered_windows: Vec<(WindowId, Rect)>,
    scratch_closed_ids: Vec<WindowId>,
    scratch_snapped_indices: Vec<usize>,
    scratch_candidates: Vec<ExposedBottomEdge>,
    scratch_owner_slots: Vec<f32>,
    scratch_span_slots: Vec<f32>,
    scratch_extendable_clusters: Vec<(f32, f32)>,
}

impl Default for IcicleEngine {
    fn default() -> Self {
        Self {
            paused: false,
            enabled: false,
            melt_speed: wf_core::config::DEFAULT_MELT_SPEED,
            default_scale: 1.0,
            monitor_scales: Vec::new(),
            hosts: HashMap::new(),
            exposed_edges: Vec::new(),
            slots: Vec::new(),
            shards: Vec::new(),
            spawn_accum: 0.0,
            scratch_bottom_edges: BottomEdgeScratch::default(),
            scratch_active_windows: HashMap::new(),
            scratch_ordered_windows: Vec::new(),
            scratch_closed_ids: Vec::new(),
            scratch_snapped_indices: Vec::new(),
            scratch_candidates: Vec::new(),
            scratch_owner_slots: Vec::new(),
            scratch_span_slots: Vec::new(),
            scratch_extendable_clusters: Vec::new(),
        }
    }
}

impl IcicleEngine {
    /// Creates an empty icicle simulation engine.
    pub fn new() -> Self {
        Self::default()
    }

    /// Updates monitor DPI scale overrides used when reconciling scene edges.
    pub fn set_scales(&mut self, monitor_scales: &[(Rect, f32)], default_scale: f32) {
        self.monitor_scales.clear();
        self.monitor_scales.extend_from_slice(monitor_scales);
        if default_scale.is_finite() {
            self.default_scale = default_scale.clamp(0.75, 2.5);
        }
    }

    /// Clears all tracked window hosts, icicles, exposed edges, and falling shards.
    pub fn clear(&mut self) {
        self.hosts.clear();
        self.exposed_edges.clear();
        self.slots.clear();
        self.shards.clear();
        self.spawn_accum = 0.0;
    }

    /// Updates the enabled flag without requiring a full scene re-apply.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Updates the melt speed multiplier (`0.0..=2.0`, ignoring non-finite values).
    pub fn set_melt_speed(&mut self, melt_speed: f32) {
        if melt_speed.is_finite() {
            self.melt_speed = melt_speed.clamp(0.0, 2.0);
        }
    }

    /// Updates the pause flag without requiring a full scene re-apply.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Converts all currently attached icicles into falling shards when `!self.paused`.
    pub fn snap_all_icicles(&mut self) {
        if self.paused {
            return;
        }
        for slot in self.slots.drain(..) {
            Self::push_shard(&mut self.shards, &slot);
        }
    }

    /// Snaps any attached icicle whose hanging body intersects `rect`, returning snapped count.
    pub fn snap_icicles_in_rect(&mut self, rect: Rect, vx: f32, vy: f32) -> usize {
        if self.paused || rect.is_empty() {
            return 0;
        }
        let mut snapped = 0usize;
        let mut idx = 0usize;
        while idx < self.slots.len() {
            let slot = &self.slots[idx];
            let half_w = slot.root_width * 0.5;
            let overlaps_x =
                (slot.x + half_w) > rect.left as f32 && (slot.x - half_w) < rect.right as f32;
            let overlaps_y = (slot.root_y as f32 + slot.length) > rect.top as f32
                && (slot.root_y as f32) < rect.bottom as f32;
            if overlaps_x && overlaps_y {
                let removed = self.slots.swap_remove(idx);
                Self::push_shard_with_velocity(&mut self.shards, &removed, vx, vy, false);
                snapped += 1;
            } else {
                idx += 1;
            }
        }
        snapped
    }

    /// Snaps any attached icicle intersected by a brisk cursor sweep into falling shards.
    pub fn snap_icicles_along_cursor(
        &mut self,
        cursor: Option<CursorSample>,
        prev_cursor: Option<CursorSample>,
        dt_secs: f32,
    ) -> usize {
        if self.paused {
            return 0;
        }
        let (Some(cur), Some(prev)) = (cursor, prev_cursor) else {
            return 0;
        };
        if !cur.active || !prev.active {
            return 0;
        }
        if !dt_secs.is_finite() || dt_secs <= 0.0 || dt_secs > 0.25 {
            return 0;
        }
        let dt = dt_secs.max(1.0 / 240.0);
        let dx = (i64::from(cur.x) - i64::from(prev.x)) as f32;
        let dy = (i64::from(cur.y) - i64::from(prev.y)) as f32;
        let dist = dx.hypot(dy);
        let ax = prev.x as f32;
        let ay = prev.y as f32;
        let bx = cur.x as f32;
        let by = cur.y as f32;

        let mut snapped = 0usize;
        let mut idx = 0usize;
        while idx < self.slots.len() {
            let slot = &self.slots[idx];
            let s = slot.scale.clamp(0.75, 2.5);
            if dist > crate::cursor::MAX_CONTINUOUS_SWEEP_PX * s
                || dist < 2.0 * s
                || (dist / dt) < 360.0 * s
            {
                idx += 1;
                continue;
            }
            let half_w = slot.root_width * 0.5 + 5.0 * s;
            let min_x = slot.x - half_w;
            let max_x = slot.x + half_w;
            let min_y = slot.root_y as f32;
            let max_y = min_y + slot.length;
            if segment_intersects_aabb((ax, ay, bx, by), (min_x, min_y, max_x, max_y)) {
                let vx = (dx / dt).clamp(-260.0 * s, 260.0 * s) * 0.35;
                let vy = (dy / dt).clamp(-120.0 * s, 140.0 * s) * 0.20 - 25.0 * s;
                let removed = self.slots.swap_remove(idx);
                Self::push_shard_with_velocity(&mut self.shards, &removed, vx, vy, false);
                snapped += 1;
            } else {
                idx += 1;
            }
        }
        snapped
    }

    /// Returns the number of active attached icicles.
    pub fn icicle_count(&self) -> usize {
        self.slots.len()
    }

    /// Returns the number of active falling ice shards.
    pub fn shard_count(&self) -> usize {
        self.shards.len()
    }

    /// Returns the latest computed exposed bottom edges.
    pub fn exposed_edges(&self) -> &[ExposedBottomEdge] {
        &self.exposed_edges
    }

    /// Clears and populates `out_icicles` and `out_shards` with the current render primitives.
    pub fn fill_frame(&self, out_icicles: &mut Vec<Icicle>, out_shards: &mut Vec<FallingShard>) {
        out_icicles.clear();
        out_icicles.reserve(self.slots.len());
        for slot in &self.slots {
            if slot.length >= 0.5 && slot.alpha > 0 {
                out_icicles.push(Icicle {
                    owner: slot.owner,
                    x: slot.x,
                    root_y: slot.root_y,
                    length: slot.length,
                    root_width: slot.root_width,
                    alpha: slot.alpha,
                    glint_phase_rad: slot.glint_phase_rad,
                });
            }
        }

        out_shards.clear();
        out_shards.reserve(self.shards.len());
        for shard in &self.shards {
            if shard.alpha > 0 {
                out_shards.push(FallingShard {
                    x: shard.x,
                    y: shard.y,
                    length: shard.length,
                    width: shard.width,
                    angle_rad: shard.angle_rad,
                    alpha: shard.alpha,
                });
            }
        }
    }

    /// Reconciles icicle hosts and attached slots against a new desktop `scene`.
    ///
    /// Moving (>1px), bottom-edge resizing (>1px), occluded, or closed host windows
    /// snap their affected icicles into falling [`FallingShard`] particles when `!paused`.
    pub fn apply_scene(&mut self, scene: &Scene, enabled: bool, paused: bool) {
        self.enabled = enabled;
        self.apply_scene_with_gentle_drags(scene, paused, &[]);
    }

    /// Reconciles icicle hosts and attached slots against a new desktop `scene`,
    /// preserving and translating icicles on windows in `gentle_dragged` when their
    /// dimensions are unchanged.
    pub fn apply_scene_with_gentle_drags(
        &mut self,
        scene: &Scene,
        paused: bool,
        gentle_dragged: &[WindowId],
    ) {
        self.apply_scene_with_motion(scene, paused, gentle_dragged, &[], &[]);
    }

    /// Reconciles icicle hosts and attached slots against a new desktop `scene`, carrying
    /// icicles on `gentle_dragged` windows regardless of polling displacement, partially
    /// snapping shaken windows (`(id, shake_impulse, vx, vy)`) with velocity-inherited
    /// multi-shard shatter, and inheriting velocity on closed host windows.
    pub fn apply_scene_with_motion(
        &mut self,
        scene: &Scene,
        paused: bool,
        gentle_dragged: &[WindowId],
        shaken: &[(WindowId, f32, f32, f32)],
        closed_velocities: &[(WindowId, f32, f32)],
    ) {
        self.paused = paused;
        let mut exposed_edges = std::mem::take(&mut self.exposed_edges);
        compute_exposed_bottom_edges_scaled_into(
            scene,
            DEFAULT_MAX_ICICLE_LENGTH,
            &self.monitor_scales,
            self.default_scale,
            &mut exposed_edges,
            &mut self.scratch_bottom_edges,
        );
        self.exposed_edges = exposed_edges;

        let mut active_windows = std::mem::take(&mut self.scratch_active_windows);
        active_windows.clear();
        let mut ordered_windows = std::mem::take(&mut self.scratch_ordered_windows);
        ordered_windows.clear();
        for surface in &scene.surfaces {
            if surface.kind == SurfaceKind::AppWindow
                && surface.can_settle
                && !surface.rect.is_empty()
            {
                active_windows.insert(surface.id, surface.rect);
                ordered_windows.push((surface.id, surface.rect));
            }
        }

        // Purge closed/vanished/non-settling hosts and shatter their icicles with inherited motion.
        let mut closed_ids = std::mem::take(&mut self.scratch_closed_ids);
        closed_ids.clear();
        closed_ids.extend(
            self.hosts
                .keys()
                .copied()
                .filter(|id| !active_windows.contains_key(id)),
        );
        closed_ids.sort_unstable();
        for &id in &closed_ids {
            self.hosts.remove(&id);
            let (vx, vy) = closed_velocities
                .iter()
                .find(|&&(cid, _, _)| cid == id)
                .map_or((0.0, 0.0), |&(_, vx, vy)| (vx, vy));
            self.shatter_slots_where(|slot| slot.owner == id, paused, vx, vy, true);
        }
        self.scratch_active_windows = active_windows;
        self.scratch_closed_ids = closed_ids;

        // Reconcile existing and newly opened windows in deterministic scene order.
        for &(id, new_rect) in &ordered_windows {
            if let Some(host) = self.hosts.get_mut(&id) {
                if new_rect != host.rect {
                    let step_dx = i64::from(new_rect.left) - i64::from(host.rect.left);
                    let step_dy = i64::from(new_rect.top) - i64::from(host.rect.top);
                    let same_size = new_rect.width() == host.rect.width()
                        && new_rect.height() == host.rect.height();

                    if gentle_dragged.contains(&id) && same_size {
                        host.rect = new_rect;
                        host.anchor_left = new_rect.left;
                        host.anchor_top = new_rect.top;
                        host.anchor_bottom = new_rect.bottom;
                        host.moving = false;
                        host.settle_cooldown = 0.0;
                        let fdx = step_dx as f32;
                        let idy = step_dy as i32;
                        for slot in &mut self.slots {
                            if slot.owner == id {
                                slot.x += fdx;
                                slot.root_y += idy;
                            }
                        }
                    } else if same_size
                        && let Some(&(_, shake_impulse, vx, vy)) =
                            shaken.iter().find(|&&(sid, _, _, _)| sid == id)
                    {
                        host.rect = new_rect;
                        host.anchor_left = new_rect.left;
                        host.anchor_top = new_rect.top;
                        host.anchor_bottom = new_rect.bottom;
                        host.moving = false;
                        host.settle_cooldown = 0.0;
                        let fdx = step_dx as f32;
                        let idy = step_dy as i32;
                        let snap_prob = (0.28 + shake_impulse.clamp(0.0, 1.5) * 0.22).min(0.60);
                        let mut idx = 0usize;
                        while idx < self.slots.len() {
                            if self.slots[idx].owner == id {
                                self.slots[idx].x += fdx;
                                self.slots[idx].root_y += idy;
                                let h = (self.slots[idx].x.to_bits()
                                    ^ (self.slots[idx].root_y as u32)
                                    ^ shake_impulse.to_bits())
                                .wrapping_mul(0x9E37_79B1);
                                let unit = ((h & 0xFFFF) as f32) / 65535.0;
                                if unit < snap_prob {
                                    let slot = self.slots.swap_remove(idx);
                                    if !paused {
                                        Self::push_shard_with_velocity(
                                            &mut self.shards,
                                            &slot,
                                            vx,
                                            vy,
                                            true,
                                        );
                                    }
                                    continue;
                                }
                            }
                            idx += 1;
                        }
                    } else {
                        let dx = (i64::from(new_rect.left) - i64::from(host.anchor_left)).abs();
                        let dy_top = (i64::from(new_rect.top) - i64::from(host.anchor_top)).abs();
                        let dy_bottom =
                            (i64::from(new_rect.bottom) - i64::from(host.anchor_bottom)).abs();

                        if dx > 1 || dy_top > 1 || dy_bottom > 1 {
                            host.rect = new_rect;
                            host.anchor_left = new_rect.left;
                            host.anchor_top = new_rect.top;
                            host.anchor_bottom = new_rect.bottom;
                            host.moving = true;
                            host.settle_cooldown = MOVE_SETTLE_COOLDOWN_SECS;
                            self.snap_slots_where(|slot| slot.owner == id, paused);
                        } else {
                            let shift_x = (new_rect.left - host.rect.left) as f32;
                            host.rect = new_rect;
                            host.moving = false;
                            host.settle_cooldown = 0.0;
                            self.reconcile_jitter_and_width(id, shift_x, new_rect, paused);
                        }
                    }
                } else {
                    if host.moving || !self.slots.iter().any(|slot| slot.owner == id) {
                        host.anchor_left = host.rect.left;
                        host.anchor_top = host.rect.top;
                        host.anchor_bottom = host.rect.bottom;
                    }
                    host.moving = false;
                    host.settle_cooldown = 0.0;
                }
            } else {
                self.hosts.insert(
                    id,
                    HostWindowState {
                        rect: new_rect,
                        anchor_left: new_rect.left,
                        anchor_top: new_rect.top,
                        anchor_bottom: new_rect.bottom,
                        moving: false,
                        settle_cooldown: 0.0,
                    },
                );
            }
        }

        self.scratch_ordered_windows = ordered_windows;

        // Snap any icicles whose span became occluded or lost monitor clearance.
        let exposed = &self.exposed_edges;
        let mut snapped_indices = std::mem::take(&mut self.scratch_snapped_indices);
        snapped_indices.clear();
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            let found = exposed.iter().find(|edge| {
                edge.owner == slot.owner
                    && edge.y == slot.root_y
                    && slot.x >= edge.x0 as f32
                    && slot.x < edge.x1 as f32
            });
            match found {
                Some(edge) if edge.max_length >= MIN_CLEARANCE_PX => {
                    let cap = f32::from(edge.max_length);
                    slot.scale = edge.ui_scale();
                    slot.max_length = cap;
                    slot.target_length = slot.target_length.min(cap);
                    if slot.length > cap {
                        slot.length = cap;
                    }
                }
                _ => {
                    snapped_indices.push(idx);
                }
            }
        }

        for &idx in snapped_indices.iter().rev() {
            let slot = self.slots.swap_remove(idx);
            if !paused {
                Self::push_shard(&mut self.shards, &slot);
            }
        }
        self.scratch_snapped_indices = snapped_indices;
    }

    /// Advances icicle growth, melting, and falling shard motion by `dt` seconds.
    pub fn step(
        &mut self,
        dt: f32,
        monitors: &[Rect],
        snowfall_active: bool,
        enabled: bool,
        rng: &mut SplitMix64,
    ) {
        self.enabled = enabled;
        if self.paused || !dt.is_finite() || dt <= 0.0 {
            return;
        }

        let dt = dt.min(0.1);
        for host in self.hosts.values_mut() {
            if host.moving {
                host.settle_cooldown -= dt;
                if host.settle_cooldown <= 0.0 {
                    host.moving = false;
                    host.settle_cooldown = 0.0;
                }
            }
        }
        self.step_shards(dt, monitors);

        if enabled {
            if snowfall_active {
                for slot in &mut self.slots {
                    let cap = slot.target_length.min(slot.max_length);
                    slot.length = (slot.length + slot.growth_rate * dt).min(cap);
                    slot.glint_phase_rad =
                        (slot.glint_phase_rad + dt * 1.1).rem_euclid(std::f32::consts::TAU);
                    let frac = (slot.length / cap.max(1.0)).clamp(0.0, 1.0);
                    slot.alpha = (165.0 + 75.0 * frac).round() as u8;
                }
                self.seed_new_icicles(dt, rng);
            } else {
                for slot in &mut self.slots {
                    slot.glint_phase_rad =
                        (slot.glint_phase_rad + dt * 0.6).rem_euclid(std::f32::consts::TAU);
                }
            }
            if self.melt_speed > 0.6 {
                let taper = (self.melt_speed - 0.6) * 2.4 * dt;
                self.slots.retain_mut(|slot| {
                    slot.length -= taper * slot.scale;
                    if slot.length <= 0.5 {
                        return false;
                    }
                    if slot.length < 6.0 * slot.scale {
                        let frac = (slot.length / (6.0 * slot.scale)).clamp(0.0, 1.0);
                        slot.alpha = (220.0 * frac).round() as u8;
                    }
                    true
                });
            }
        } else {
            let melt_scale = (0.5 + self.melt_speed).clamp(0.5, 2.5);
            self.slots.retain_mut(|slot| {
                slot.length -= MELT_RATE_PX_PER_SEC * slot.scale * melt_scale * dt;
                if slot.length <= 0.5 {
                    return false;
                }
                if slot.length < 6.0 * slot.scale {
                    let frac = (slot.length / (6.0 * slot.scale)).clamp(0.0, 1.0);
                    slot.alpha = (220.0 * frac).round() as u8;
                }
                true
            });
        }
    }

    fn reconcile_jitter_and_width(
        &mut self,
        owner: WindowId,
        shift_x: f32,
        new_rect: Rect,
        paused: bool,
    ) {
        let mut idx = 0usize;
        while idx < self.slots.len() {
            if self.slots[idx].owner == owner {
                let slot = &mut self.slots[idx];
                slot.x += shift_x;
                slot.root_y = new_rect.bottom;
                if slot.x < new_rect.left as f32 || slot.x >= new_rect.right as f32 {
                    let removed = self.slots.swap_remove(idx);
                    if !paused {
                        Self::push_shard(&mut self.shards, &removed);
                    }
                    continue;
                }
            }
            idx += 1;
        }
    }

    fn snap_slots_where<F>(&mut self, predicate: F, paused: bool)
    where
        F: FnMut(&IcicleSlot) -> bool,
    {
        self.shatter_slots_where(predicate, paused, 0.0, 0.0, false);
    }

    fn shatter_slots_where<F>(
        &mut self,
        mut predicate: F,
        paused: bool,
        vx_inherit: f32,
        vy_inherit: f32,
        split_long: bool,
    ) where
        F: FnMut(&IcicleSlot) -> bool,
    {
        let mut idx = 0usize;
        while idx < self.slots.len() {
            if predicate(&self.slots[idx]) {
                let slot = self.slots.swap_remove(idx);
                if !paused {
                    Self::push_shard_with_velocity(
                        &mut self.shards,
                        &slot,
                        vx_inherit,
                        vy_inherit,
                        split_long,
                    );
                }
            } else {
                idx += 1;
            }
        }
    }

    fn push_shard(shards: &mut Vec<ActiveShard>, slot: &IcicleSlot) {
        Self::push_shard_with_velocity(shards, slot, 0.0, 0.0, false);
    }

    fn push_shard_with_velocity(
        shards: &mut Vec<ActiveShard>,
        slot: &IcicleSlot,
        vx_inherit: f32,
        vy_inherit: f32,
        split_long: bool,
    ) {
        if shards.len() >= MAX_SHARDS || slot.length < 1.0 {
            return;
        }
        // Deterministic minor scatter derived from slot coordinates without needing extra RNG here.
        let hash = (slot.x.to_bits() ^ (slot.root_y as u32)).wrapping_mul(0x9E37_79B1);
        let signed_unit = (((hash & 0xFFFF) as f32) / 32767.5) - 1.0;
        let unit_b = (((hash >> 16) & 0xFFFF) as f32) / 65535.0;
        let base_vx = if vx_inherit.is_finite() {
            vx_inherit.clamp(-500.0, 500.0) * 0.45
        } else {
            0.0
        };
        let base_vy = if vy_inherit.is_finite() {
            vy_inherit.clamp(-250.0, 350.0) * 0.30
        } else {
            0.0
        };

        let s = slot.scale.clamp(0.75, 2.5);
        if split_long && slot.length >= 16.0 * s && shards.len() + 2 <= MAX_SHARDS {
            let upper_len =
                (slot.length * (0.42 + 0.14 * unit_b)).clamp(5.0 * s, slot.length - 4.0 * s);
            let lower_len = (slot.length - upper_len).clamp(4.0 * s, slot.length);
            shards.push(ActiveShard {
                x: slot.x + signed_unit * 1.5 * s,
                y: slot.root_y as f32 + upper_len * 0.35,
                vx: base_vx + signed_unit * 34.0 * s,
                vy: (base_vy + (16.0 + unit_b * 28.0) * s).max(6.0 * s),
                length: upper_len,
                width: slot.root_width.max(1.8 * s),
                scale: s,
                angle_rad: signed_unit * 0.18,
                angular_vel: signed_unit * 3.2,
                ttl: SHARD_TTL_SECS,
                max_ttl: SHARD_TTL_SECS,
                initial_alpha: slot.alpha.max(185),
                alpha: slot.alpha.max(185),
            });
            shards.push(ActiveShard {
                x: slot.x - signed_unit * 1.5 * s,
                y: slot.root_y as f32 + upper_len + lower_len * 0.3,
                vx: base_vx - signed_unit * 42.0 * s,
                vy: (base_vy + (32.0 + (1.0 - unit_b) * 44.0) * s).max(12.0 * s),
                length: lower_len,
                width: (slot.root_width * 0.65).max(1.3 * s),
                scale: s,
                angle_rad: -signed_unit * 0.28,
                angular_vel: -signed_unit * 4.6,
                ttl: SHARD_TTL_SECS * 0.92,
                max_ttl: SHARD_TTL_SECS * 0.92,
                initial_alpha: slot.alpha.max(180),
                alpha: slot.alpha.max(180),
            });
            return;
        }

        shards.push(ActiveShard {
            x: slot.x,
            y: slot.root_y as f32,
            vx: base_vx + signed_unit * 22.0 * s,
            vy: (base_vy + (18.0 + unit_b * 36.0) * s).max(6.0 * s),
            length: slot.length.max(3.0 * s),
            width: slot.root_width,
            scale: s,
            angle_rad: signed_unit * 0.14,
            angular_vel: signed_unit * 2.4,
            ttl: SHARD_TTL_SECS,
            max_ttl: SHARD_TTL_SECS,
            initial_alpha: slot.alpha.max(180),
            alpha: slot.alpha.max(180),
        });
    }

    fn step_shards(&mut self, dt: f32, monitors: &[Rect]) {
        self.shards.retain_mut(|shard| {
            shard.vy += SHARD_GRAVITY_PX_PER_SEC2 * shard.scale * dt;
            shard.x += shard.vx * dt;
            shard.y += shard.vy * dt;
            shard.angle_rad += shard.angular_vel * dt;
            shard.ttl -= dt;
            if shard.ttl <= 0.0 || !is_shard_within_monitors(shard.x, shard.y, monitors) {
                return false;
            }
            let frac = (shard.ttl / shard.max_ttl).clamp(0.0, 1.0);
            shard.alpha = (f32::from(shard.initial_alpha) * frac).round() as u8;
            true
        });
    }

    fn owner_icicle_cap(&self, owner: WindowId) -> usize {
        let mut exposed_width = 0.0_f32;
        for edge in self.exposed_edges.iter().filter(|edge| edge.owner == owner) {
            let w = (edge.x1 - edge.x0).max(0) as f32;
            exposed_width += w / edge.ui_scale();
        }
        ((exposed_width / 18.0) as usize).clamp(2, 28)
    }

    fn seed_new_icicles(&mut self, dt: f32, rng: &mut SplitMix64) {
        if self.slots.len() >= MAX_ICICLES || self.exposed_edges.is_empty() {
            return;
        }

        self.spawn_accum = (self.spawn_accum + dt * SPAWN_RATE_PER_SEC).min(4.0);
        let budget = self.spawn_accum.floor() as usize;
        if budget == 0 {
            return;
        }

        let mut candidates = std::mem::take(&mut self.scratch_candidates);
        candidates.clear();
        for &edge in &self.exposed_edges {
            let s = edge.ui_scale();
            let min_clearance = (f32::from(MIN_CLEARANCE_PX) * s).round() as u16;
            let min_span_w = (MIN_SPAN_WIDTH_PX as f32 * s).round() as i32;
            if edge.max_length >= min_clearance
                && (edge.x1 - edge.x0) >= min_span_w
                && self.hosts.get(&edge.owner).is_some_and(|h| !h.moving)
                && self.slots.iter().filter(|s| s.owner == edge.owner).count()
                    < self.owner_icicle_cap(edge.owner)
            {
                candidates.push(edge);
            }
        }

        if candidates.is_empty() {
            self.scratch_candidates = candidates;
            return;
        }

        let mut owner_slots = std::mem::take(&mut self.scratch_owner_slots);
        let mut span_slots = std::mem::take(&mut self.scratch_span_slots);
        let mut extendable_clusters = std::mem::take(&mut self.scratch_extendable_clusters);
        let mut spawned = 0usize;
        let attempts = budget * 6;
        for _ in 0..attempts {
            if spawned >= budget || self.slots.len() >= MAX_ICICLES {
                break;
            }
            let edge = candidates[rng.range_usize(candidates.len())];
            let owner_count = self.slots.iter().filter(|s| s.owner == edge.owner).count();
            if owner_count >= self.owner_icicle_cap(edge.owner) {
                continue;
            }
            let s = edge.ui_scale();
            let inset = (EDGE_INSET_PX as f32 * s).round() as i32;
            let lo = (edge.x0 + inset) as f32;
            let hi = (edge.x1 - inset) as f32;
            if hi <= lo {
                continue;
            }

            owner_slots.clear();
            owner_slots.extend(
                self.slots
                    .iter()
                    .filter(|slot| slot.owner == edge.owner && slot.root_y == edge.y)
                    .map(|slot| slot.x),
            );
            owner_slots.sort_by(f32::total_cmp);

            span_slots.clear();
            span_slots.extend(
                owner_slots
                    .iter()
                    .copied()
                    .filter(|&sx| sx >= lo && sx <= hi),
            );

            // Group contiguous span slots into clusters of 2-3 icicles.
            let cluster_link_dist = CLUSTER_LINK_DISTANCE_PX * s;
            let min_cluster_spacing = CLUSTER_MIN_SPACING_PX * s;
            let max_cluster_spacing = CLUSTER_MAX_SPACING_PX * s;
            let breathing_min = BREATHING_GAP_MIN_PX * s;
            let breathing_max = BREATHING_GAP_MAX_PX * s;

            extendable_clusters.clear();
            let mut idx = 0usize;
            while idx < span_slots.len() {
                let c_min = span_slots[idx];
                let mut c_max = c_min;
                let mut count = 1usize;
                idx += 1;
                while idx < span_slots.len() && span_slots[idx] - c_max <= cluster_link_dist {
                    c_max = span_slots[idx];
                    count += 1;
                    idx += 1;
                }
                let bits = c_min.to_bits();
                let target_size =
                    3 + (((bits ^ (bits >> 16)).wrapping_mul(0x9E37_79B1) >> 24) & 3) as usize;
                if count < target_size {
                    extendable_clusters.push((c_min, c_max));
                }
            }

            let span_width = hi - lo;
            let prefer_extend = !extendable_clusters.is_empty()
                && (span_width < breathing_min * 1.5 || rng.next_f32() < 0.78);

            let x = if prefer_extend {
                let (c_min, c_max) =
                    extendable_clusters[rng.range_usize(extendable_clusters.len())];
                let offset = rng.range_f32(min_cluster_spacing, max_cluster_spacing);
                let try_left_first = rng.next_u64() & 1 == 0;
                let left_x = c_min - offset;
                let right_x = c_max + offset;
                let candidate_x = if try_left_first {
                    if left_x >= lo && left_x <= hi {
                        left_x
                    } else {
                        right_x
                    }
                } else if right_x >= lo && right_x <= hi {
                    right_x
                } else {
                    left_x
                };
                if candidate_x < lo || candidate_x > hi {
                    continue;
                }
                let crowded = owner_slots.iter().any(|&ox| {
                    let min_dist = if ox >= c_min - 0.5 && ox <= c_max + 0.5 {
                        min_cluster_spacing
                    } else {
                        breathing_min
                    };
                    (ox - candidate_x).abs() < min_dist
                });
                if crowded {
                    continue;
                }
                candidate_x
            } else {
                let edge_band = (span_width * 0.22).min(80.0 * s);
                let candidate_x = if edge_band > 2.0 * s && rng.next_f32() < 0.35 {
                    if rng.next_u64() & 1 == 0 {
                        rng.range_f32(lo, lo + edge_band)
                    } else {
                        rng.range_f32(hi - edge_band, hi)
                    }
                } else {
                    rng.range_f32(lo, hi)
                };
                let breathing_gap = rng.range_f32(breathing_min, breathing_max);
                let crowded = owner_slots
                    .iter()
                    .any(|&ox| (ox - candidate_x).abs() < breathing_gap);
                if crowded {
                    continue;
                }
                candidate_x
            };

            let max_len = f32::from(edge.max_length);
            let min_target = (3.5 * s).min(max_len);
            let max_target = (42.0 * s).min(max_len).max(min_target);
            let len_u = rng.next_f32();
            let (raw_len, width_lo, width_hi) = if len_u < 0.55 {
                (rng.range_f32(3.5, 11.0) * s, 1.6 * s, 3.2 * s)
            } else if len_u < 0.87 {
                (rng.range_f32(11.0, 23.0) * s, 2.2 * s, 4.8 * s)
            } else {
                (rng.range_f32(23.0, 42.0) * s, 3.0 * s, 6.8 * s)
            };
            let target_length = raw_len.clamp(min_target, max_target);
            let root_width = rng
                .range_f32(width_lo, width_hi)
                .min(8.0 * s)
                .min((max_len * 0.45).max(3.5 * s));

            self.slots.push(IcicleSlot {
                owner: edge.owner,
                x,
                root_y: edge.y,
                length: 1.5 * s,
                target_length,
                max_length: max_len,
                root_width,
                scale: s,
                alpha: 170,
                glint_phase_rad: rng.range_f32(0.0, std::f32::consts::TAU),
                growth_rate: rng.range_f32(4.0, 8.0) * s,
            });
            spawned += 1;
        }

        self.scratch_candidates = candidates;
        self.scratch_owner_slots = owner_slots;
        self.scratch_span_slots = span_slots;
        self.scratch_extendable_clusters = extendable_clusters;
        self.spawn_accum = (self.spawn_accum - spawned as f32).max(0.0);
    }
}

fn is_shard_within_monitors(x: f32, y: f32, monitors: &[Rect]) -> bool {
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
        y <= bottom as f32 + 24.0
    } else {
        false
    }
}

fn segment_intersects_aabb(
    (ax, ay, bx, by): (f32, f32, f32, f32),
    (min_x, min_y, max_x, max_y): (f32, f32, f32, f32),
) -> bool {
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    let dx = bx - ax;
    let dy = by - ay;
    for (p, q) in [
        (-dx, ax - min_x),
        (dx, max_x - ax),
        (-dy, ay - min_y),
        (dy, max_y - ay),
    ] {
        if p.abs() <= f32::EPSILON {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return false;
                }
                t1 = t1.min(r);
            }
        }
    }
    t0 <= t1
}

#[cfg(test)]
mod tests {
    use wf_core::{CursorSample, Edge, FallingShard, Icicle, Rect, Scene, WindowId, WindowSurface};

    use super::{
        DEFAULT_MAX_ICICLE_LENGTH, ExposedBottomEdge, IcicleEngine, MAX_ICICLES,
        compute_exposed_bottom_edges,
    };
    use crate::rng::SplitMix64;

    fn make_scene(surfaces: Vec<WindowSurface>) -> Scene {
        Scene {
            monitors: vec![Rect::new(0, 0, 1920, 1080)],
            surfaces,
            cursor: None,
        }
    }

    #[test]
    fn occluded_bottom_edge_spans_produce_zero_icicles_and_clip_partially_covered() {
        let front = WindowSurface::app(WindowId(1), Rect::new(200, 380, 400, 600), true);
        let back = WindowSurface::app(WindowId(2), Rect::new(100, 100, 500, 400), true);
        let taskbar =
            WindowSurface::taskbar(WindowId(3), Rect::new(0, 1030, 1920, 1080), Edge::Top, true);

        let scene = make_scene(vec![front, back, taskbar]);
        let edges = compute_exposed_bottom_edges(&scene, 40);

        // Taskbar is not an AppWindow, so only front (1) and back (2) emit bottom edges.
        // Back window bottom edge [100, 500) at y=400 is occluded in [200, 400) by front [380, 600).
        let back_edges: Vec<ExposedBottomEdge> = edges
            .iter()
            .copied()
            .filter(|e| e.owner == WindowId(2))
            .collect();
        assert_eq!(
            back_edges,
            vec![
                ExposedBottomEdge {
                    owner: WindowId(2),
                    z_index: 1,
                    x0: 100,
                    x1: 200,
                    y: 400,
                    max_length: 40,
                    ui_scale_milli: 0,
                },
                ExposedBottomEdge {
                    owner: WindowId(2),
                    z_index: 1,
                    x0: 400,
                    x1: 500,
                    y: 400,
                    max_length: 40,
                    ui_scale_milli: 0,
                },
            ]
        );

        // Fully occluded window produces zero exposed bottom edges and zero icicles.
        let full_cover = WindowSurface::app(WindowId(10), Rect::new(50, 350, 550, 500), true);
        let hidden_back = WindowSurface::app(WindowId(11), Rect::new(100, 100, 500, 400), true);
        let occluded_scene = make_scene(vec![full_cover, hidden_back]);

        let hidden_edges: Vec<ExposedBottomEdge> =
            compute_exposed_bottom_edges(&occluded_scene, 40)
                .into_iter()
                .filter(|e| e.owner == WindowId(11))
                .collect();
        assert!(hidden_edges.is_empty());

        let mut engine = IcicleEngine::new();
        let mut rng = SplitMix64::new(5);
        engine.apply_scene(&occluded_scene, true, false);
        for _ in 0..120 {
            engine.step(1.0 / 30.0, &occluded_scene.monitors, true, true, &mut rng);
        }
        let mut icicles = Vec::new();
        let mut shards = Vec::new();
        engine.fill_frame(&mut icicles, &mut shards);
        assert!(icicles.iter().all(|ic| ic.owner != WindowId(11)));
    }

    #[test]
    fn higher_z_window_and_monitor_bottom_clamp_max_length() {
        let lower_blocker = WindowSurface::app(WindowId(1), Rect::new(200, 420, 350, 600), true);
        let upper_window = WindowSurface::app(WindowId(2), Rect::new(100, 100, 400, 400), true);
        let near_bottom = WindowSurface::app(WindowId(3), Rect::new(600, 800, 900, 1068), true);

        let scene = make_scene(vec![lower_blocker, upper_window, near_bottom]);
        let edges = compute_exposed_bottom_edges(&scene, DEFAULT_MAX_ICICLE_LENGTH);

        let upper_edges: Vec<ExposedBottomEdge> = edges
            .iter()
            .copied()
            .filter(|e| e.owner == WindowId(2))
            .collect();
        assert_eq!(
            upper_edges,
            vec![
                ExposedBottomEdge {
                    owner: WindowId(2),
                    z_index: 1,
                    x0: 100,
                    x1: 200,
                    y: 400,
                    max_length: DEFAULT_MAX_ICICLE_LENGTH,
                    ui_scale_milli: 0,
                },
                ExposedBottomEdge {
                    owner: WindowId(2),
                    z_index: 1,
                    x0: 200,
                    x1: 350,
                    y: 400,
                    max_length: 20,
                    ui_scale_milli: 0,
                },
                ExposedBottomEdge {
                    owner: WindowId(2),
                    z_index: 1,
                    x0: 350,
                    x1: 400,
                    y: 400,
                    max_length: DEFAULT_MAX_ICICLE_LENGTH,
                    ui_scale_milli: 0,
                },
            ]
        );

        let near_bottom_edges: Vec<ExposedBottomEdge> = edges
            .iter()
            .copied()
            .filter(|e| e.owner == WindowId(3))
            .collect();
        assert_eq!(
            near_bottom_edges,
            vec![ExposedBottomEdge {
                owner: WindowId(3),
                z_index: 2,
                x0: 600,
                x1: 900,
                y: 1068,
                max_length: 12,
                ui_scale_milli: 0,
            }]
        );
    }

    #[test]
    fn unoccluded_stationary_window_grows_icicles_over_time_and_melts_when_disabled() {
        let scene = make_scene(vec![WindowSurface::app(
            WindowId(1),
            Rect::new(100, 100, 600, 350),
            true,
        )]);
        let mut engine = IcicleEngine::new();
        let mut rng = SplitMix64::new(99);
        let mut icicles: Vec<Icicle> = Vec::new();
        let mut shards: Vec<FallingShard> = Vec::new();

        engine.apply_scene(&scene, true, false);
        assert_eq!(engine.icicle_count(), 0);

        for _ in 0..30 {
            engine.step(1.0 / 30.0, &scene.monitors, true, true, &mut rng);
        }
        let count_early = engine.icicle_count();
        assert!(count_early > 0);
        engine.fill_frame(&mut icicles, &mut shards);
        let total_len_early: f32 = icicles.iter().map(|i| i.length).sum();

        for _ in 0..90 {
            engine.step(1.0 / 30.0, &scene.monitors, true, true, &mut rng);
        }
        engine.fill_frame(&mut icicles, &mut shards);
        let total_len_later: f32 = icicles.iter().map(|i| i.length).sum();
        assert!(total_len_later > total_len_early);
        assert!(engine.icicle_count() <= MAX_ICICLES);

        // Disabling melts icicles away gently.
        for _ in 0..180 {
            engine.step(1.0 / 30.0, &scene.monitors, true, false, &mut rng);
        }
        assert_eq!(engine.icicle_count(), 0);
    }

    #[test]
    fn moving_or_closing_host_window_snaps_icicles_into_falling_shards() {
        let win = WindowSurface::app(WindowId(7), Rect::new(200, 150, 700, 420), true);
        let scene = make_scene(vec![win]);

        let mut engine = IcicleEngine::new();
        let mut rng = SplitMix64::new(123);
        engine.apply_scene(&scene, true, false);
        for _ in 0..90 {
            engine.step(1.0 / 30.0, &scene.monitors, true, true, &mut rng);
        }
        let before_count = engine.icicle_count();
        assert!(before_count > 0);
        assert_eq!(engine.shard_count(), 0);

        // Move host window by >1px: icicles must snap into shards and leave 0 stale icicles.
        let moved_scene = make_scene(vec![WindowSurface::app(
            WindowId(7),
            Rect::new(240, 180, 740, 450),
            true,
        )]);
        engine.apply_scene(&moved_scene, true, false);
        assert_eq!(engine.icicle_count(), 0);
        assert_eq!(engine.shard_count(), before_count);

        let mut icicles = Vec::new();
        let mut shards = Vec::new();
        engine.fill_frame(&mut icicles, &mut shards);
        assert!(icicles.is_empty());
        assert_eq!(shards.len(), before_count);

        // Re-grow on moved window, then close it completely.
        for _ in 0..90 {
            engine.step(1.0 / 30.0, &moved_scene.monitors, true, true, &mut rng);
        }
        let regrown = engine.icicle_count();
        assert!(regrown > 0);

        let empty_scene = make_scene(Vec::new());
        engine.apply_scene(&empty_scene, true, false);
        assert_eq!(engine.icicle_count(), 0);
        assert!(engine.shard_count() >= regrown);
    }

    #[test]
    fn bottom_resize_and_occlusion_snap_affected_icicles() {
        let win = WindowSurface::app(WindowId(21), Rect::new(100, 100, 600, 400), true);
        let scene = make_scene(vec![win]);
        let mut engine = IcicleEngine::new();
        let mut rng = SplitMix64::new(321);

        engine.apply_scene(&scene, true, false);
        for _ in 0..90 {
            engine.step(1.0 / 30.0, &scene.monitors, true, true, &mut rng);
        }
        let initial = engine.icicle_count();
        assert!(initial > 0);

        // Cover the entire bottom edge with a foreground window: snaps all covered icicles.
        let covered_scene = make_scene(vec![
            WindowSurface::app(WindowId(22), Rect::new(80, 380, 620, 500), true),
            win,
        ]);
        engine.apply_scene(&covered_scene, true, false);
        let mut icicles = Vec::new();
        let mut shards = Vec::new();
        engine.fill_frame(&mut icicles, &mut shards);
        assert!(icicles.iter().all(|i| i.owner != WindowId(21)));
        assert_eq!(shards.len(), initial);

        // Clear shards & re-grow on WindowId(22), then resize bottom edge of WindowId(22).
        engine.clear();
        let single = make_scene(vec![WindowSurface::app(
            WindowId(22),
            Rect::new(80, 380, 620, 500),
            true,
        )]);
        engine.apply_scene(&single, true, false);
        for _ in 0..90 {
            engine.step(1.0 / 30.0, &single.monitors, true, true, &mut rng);
        }
        let before_resize = engine.icicle_count();
        assert!(before_resize > 0);

        let resized = make_scene(vec![WindowSurface::app(
            WindowId(22),
            Rect::new(80, 380, 620, 540),
            true,
        )]);
        engine.apply_scene(&resized, true, false);
        assert_eq!(engine.icicle_count(), 0);
        assert_eq!(engine.shard_count(), before_resize);
    }

    #[test]
    fn icicles_respect_owner_cap_form_clusters_with_breathing_gaps_and_grow_on_narrow_spans() {
        use super::{
            BREATHING_GAP_MIN_PX, CLUSTER_LINK_DISTANCE_PX, CLUSTER_MAX_SPACING_PX,
            CLUSTER_MIN_SPACING_PX,
        };
        // Wide 1000px window: capped at (1000 / 18).clamp(2, 28) = 28 icicles in organic fringe clusters.
        let wide_scene = make_scene(vec![WindowSurface::app(
            WindowId(30),
            Rect::new(100, 100, 1100, 380),
            true,
        )]);
        let mut engine = IcicleEngine::new();
        let mut rng = SplitMix64::new(888);
        engine.apply_scene(&wide_scene, true, false);
        for _ in 0..300 {
            engine.step(1.0 / 30.0, &wide_scene.monitors, true, true, &mut rng);
        }

        let mut icicles = Vec::new();
        let mut shards = Vec::new();
        engine.fill_frame(&mut icicles, &mut shards);
        assert!(
            icicles.len() >= 10 && icicles.len() <= 28,
            "expected 10..=28 icicles on 1000px window, got {}",
            icicles.len()
        );

        icicles.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut cluster_sizes = Vec::new();
        let mut current_cluster = 1usize;
        let mut breathing_gaps = Vec::new();
        for pair in icicles.windows(2) {
            let gap = pair[1].x - pair[0].x;
            assert!(
                gap >= CLUSTER_MIN_SPACING_PX - 1e-3,
                "within-cluster gap too tight: {gap}"
            );
            if gap <= CLUSTER_LINK_DISTANCE_PX {
                assert!(
                    gap <= CLUSTER_MAX_SPACING_PX + 1e-3,
                    "cluster spacing exceeded {CLUSTER_MAX_SPACING_PX}px without forming a breathing gap: {gap}"
                );
                current_cluster += 1;
            } else {
                cluster_sizes.push(current_cluster);
                current_cluster = 1;
                breathing_gaps.push(gap);
            }
        }
        cluster_sizes.push(current_cluster);

        assert!(
            cluster_sizes.iter().all(|&sz| sz <= 6),
            "cluster exceeded max 6 icicles: {cluster_sizes:?}"
        );
        assert!(
            breathing_gaps
                .iter()
                .all(|&g| g >= BREATHING_GAP_MIN_PX - 1e-3),
            "breathing gap smaller than {BREATHING_GAP_MIN_PX}px: {breathing_gaps:?}"
        );
        assert!(
            !breathing_gaps.is_empty(),
            "expected breathing gaps separating clusters: {icicles:?}"
        );
        assert!(
            icicles.iter().any(|ic| ic.length <= 12.0) && icicles.iter().any(|ic| ic.length > 12.0),
            "expected varied roof-eave mix of short stubs and longer icicles: {:?}",
            icicles.iter().map(|ic| ic.length).collect::<Vec<_>>()
        );

        // Narrow 36px span still allows 1..=2 icicles.
        let narrow_scene = make_scene(vec![WindowSurface::app(
            WindowId(31),
            Rect::new(200, 120, 236, 300),
            true,
        )]);
        let mut narrow_engine = IcicleEngine::new();
        let mut narrow_rng = SplitMix64::new(889);
        narrow_engine.apply_scene(&narrow_scene, true, false);
        for _ in 0..180 {
            narrow_engine.step(
                1.0 / 30.0,
                &narrow_scene.monitors,
                true,
                true,
                &mut narrow_rng,
            );
        }
        let narrow_count = narrow_engine.icicle_count();
        assert!(
            (1..=2).contains(&narrow_count),
            "expected 1..=2 icicles on 36px narrow span, got {narrow_count}"
        );
    }

    #[test]
    fn gentle_drag_translates_icicles_without_snapping_and_melt_speed_scales_melting() {
        let base_rect = Rect::new(150, 120, 650, 360);
        let win_id = WindowId(41);
        let scene = make_scene(vec![WindowSurface::app(win_id, base_rect, true)]);

        let mut engine = IcicleEngine::new();
        let mut rng = SplitMix64::new(5150);
        engine.apply_scene(&scene, true, false);
        for _ in 0..120 {
            engine.step(1.0 / 30.0, &scene.monitors, true, true, &mut rng);
        }

        let mut before_icicles = Vec::new();
        let mut shards = Vec::new();
        engine.fill_frame(&mut before_icicles, &mut shards);
        let count_before = before_icicles.len();
        assert!(count_before >= 2);
        before_icicles.sort_by(|a, b| a.x.total_cmp(&b.x));

        // Gentle drag translates all icicle slots cleanly with zero shards.
        let dragged_rect = Rect::new(162, 128, 662, 368);
        let dragged_scene = make_scene(vec![WindowSurface::app(win_id, dragged_rect, true)]);
        engine.apply_scene_with_gentle_drags(&dragged_scene, false, &[win_id]);
        assert_eq!(engine.icicle_count(), count_before);
        assert_eq!(engine.shard_count(), 0);

        let mut after_icicles = Vec::new();
        engine.fill_frame(&mut after_icicles, &mut shards);
        after_icicles.sort_by(|a, b| a.x.total_cmp(&b.x));
        for (before, after) in before_icicles.iter().zip(after_icicles.iter()) {
            assert!((after.x - (before.x + 12.0)).abs() < 1e-4);
            assert_eq!(after.root_y, before.root_y + 8);
        }

        // Resizing while listed in gentle_dragged still snaps icicles into shards.
        let mut resize_engine = engine.clone();
        let resized_scene = make_scene(vec![WindowSurface::app(
            win_id,
            Rect::new(164, 130, 684, 370),
            true,
        )]);
        resize_engine.apply_scene_with_gentle_drags(&resized_scene, false, &[win_id]);
        assert_eq!(resize_engine.icicle_count(), 0);
        assert_eq!(resize_engine.shard_count(), count_before);

        // High melt_speed accelerates disabled melting and tapers enabled icicles when snow stops.
        let mut slow_disabled = engine.clone();
        let mut fast_disabled = engine.clone();
        slow_disabled.set_melt_speed(0.0);
        fast_disabled.set_melt_speed(2.0);
        let mut rng_a = SplitMix64::new(11);
        let mut rng_b = SplitMix64::new(11);
        for _ in 0..18 {
            slow_disabled.step(
                1.0 / 30.0,
                &dragged_scene.monitors,
                false,
                false,
                &mut rng_a,
            );
            fast_disabled.step(
                1.0 / 30.0,
                &dragged_scene.monitors,
                false,
                false,
                &mut rng_b,
            );
        }
        let mut slow_out = Vec::new();
        let mut fast_out = Vec::new();
        slow_disabled.fill_frame(&mut slow_out, &mut shards);
        fast_disabled.fill_frame(&mut fast_out, &mut shards);
        let slow_len: f32 = slow_out.iter().map(|i| i.length).sum();
        let fast_len: f32 = fast_out.iter().map(|i| i.length).sum();
        assert!(
            fast_len < slow_len,
            "expected melt_speed=2.0 to melt faster than 0.0: fast={fast_len}, slow={slow_len}"
        );

        let mut taper_engine = engine;
        taper_engine.set_melt_speed(1.8);
        let len_before_taper: f32 = after_icicles.iter().map(|i| i.length).sum();
        for _ in 0..90 {
            taper_engine.step(1.0 / 30.0, &dragged_scene.monitors, false, true, &mut rng);
        }
        let mut tapered = Vec::new();
        taper_engine.fill_frame(&mut tapered, &mut shards);
        let len_after_taper: f32 = tapered.iter().map(|i| i.length).sum();
        assert!(
            len_after_taper < len_before_taper * 0.6,
            "expected enabled melt_speed=1.8 to taper icicles: before={len_before_taper}, after={len_after_taper}"
        );
    }

    #[test]
    fn hidpi_200_percent_scales_icicle_length_width_and_shard_gravity() {
        let mut engine = IcicleEngine::new();
        let primary = Rect::new(0, 0, 1920, 1080);
        let secondary = Rect::new(-3840, 0, 0, 2160);
        let scene = Scene {
            monitors: vec![primary, secondary],
            surfaces: vec![
                WindowSurface::app(WindowId(1), Rect::new(100, 100, 700, 300), true),
                WindowSurface::app(WindowId(2), Rect::new(-3000, 200, -1800, 500), true),
            ],
            cursor: None,
        };
        engine.set_scales(&[(primary, 1.0), (secondary, 2.0)], 1.0);
        engine.apply_scene(&scene, true, false);
        let mut rng = SplitMix64::new(0x01C1_C200);
        for _ in 0..180 {
            engine.step(1.0 / 30.0, &scene.monitors, true, true, &mut rng);
        }
        let mut icicles = Vec::new();
        let mut shards = Vec::new();
        engine.fill_frame(&mut icicles, &mut shards);

        let pri_max_len = icicles
            .iter()
            .filter(|i| i.owner == WindowId(1))
            .map(|i| i.length)
            .fold(0.0_f32, f32::max);
        let sec_max_len = icicles
            .iter()
            .filter(|i| i.owner == WindowId(2))
            .map(|i| i.length)
            .fold(0.0_f32, f32::max);
        let pri_max_w = icicles
            .iter()
            .filter(|i| i.owner == WindowId(1))
            .map(|i| i.root_width)
            .fold(0.0_f32, f32::max);
        let sec_max_w = icicles
            .iter()
            .filter(|i| i.owner == WindowId(2))
            .map(|i| i.root_width)
            .fold(0.0_f32, f32::max);

        assert!(
            sec_max_len > pri_max_len * 1.25 && sec_max_len > f32::from(DEFAULT_MAX_ICICLE_LENGTH),
            "expected 2.0x secondary icicles longer than 1.0x cap (pri={pri_max_len}, sec={sec_max_len})"
        );
        assert!(
            sec_max_w > pri_max_w * 1.25,
            "expected 2.0x secondary icicles wider than 1.0x (pri={pri_max_w}, sec={sec_max_w})"
        );
    }

    #[test]
    fn brisk_cursor_swipe_snaps_intersected_icicles_while_slow_hover_leaves_intact() {
        let mut engine = IcicleEngine::new();
        let scene = make_scene(vec![WindowSurface::app(
            WindowId(55),
            Rect::new(100, 100, 900, 300),
            true,
        )]);
        engine.apply_scene(&scene, true, false);
        let mut rng = SplitMix64::new(0x1C1C_54AF);
        for _ in 0..180 {
            engine.step(1.0 / 30.0, &scene.monitors, true, true, &mut rng);
        }
        let mut icicles = Vec::new();
        let mut shards = Vec::new();
        engine.fill_frame(&mut icicles, &mut shards);
        assert!(icicles.len() >= 4, "expected multiple grown icicles");
        icicles.sort_by(|a, b| a.x.total_cmp(&b.x));
        let target = icicles[0];
        let far = icicles[icicles.len() - 1];
        assert!(
            far.x - target.x > 60.0,
            "expected a distant icicle outside swipe range"
        );
        let initial_count = engine.icicle_count();
        let hit_y = target.root_y + (target.length * 0.5).round() as i32;
        let tx = target.x.round() as i32;

        // Slow hover (< 360 px/s) leaves all icicles intact.
        let slow = engine.snap_icicles_along_cursor(
            Some(CursorSample {
                x: tx + 2,
                y: hit_y,
                active: true,
            }),
            Some(CursorSample {
                x: tx - 2,
                y: hit_y,
                active: true,
            }),
            1.0 / 30.0,
        );
        assert_eq!(slow, 0);
        assert_eq!(engine.icicle_count(), initial_count);

        // Large jump (> MAX_CONTINUOUS_SWEEP_PX) is a teleport and snaps 0.
        let teleport = engine.snap_icicles_along_cursor(
            Some(CursorSample {
                x: tx + 300,
                y: hit_y,
                active: true,
            }),
            Some(CursorSample {
                x: tx - 300,
                y: hit_y,
                active: true,
            }),
            1.0 / 60.0,
        );
        assert_eq!(teleport, 0);
        assert_eq!(engine.icicle_count(), initial_count);

        // Brisk swipe right through `target` snaps it into falling shards while leaving `far` intact.
        let snapped = engine.snap_icicles_along_cursor(
            Some(CursorSample {
                x: tx + 16,
                y: hit_y,
                active: true,
            }),
            Some(CursorSample {
                x: tx - 16,
                y: hit_y,
                active: true,
            }),
            1.0 / 60.0,
        );
        assert!(snapped >= 1);
        assert_eq!(engine.icicle_count(), initial_count - snapped);
        engine.fill_frame(&mut icicles, &mut shards);
        assert!(!shards.is_empty());
        assert!(icicles.iter().any(|ic| (ic.x - far.x).abs() < 0.5));
    }
}
