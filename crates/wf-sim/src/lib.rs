//! Pure-Rust deterministic snowfall, accumulation, and detachment simulation.

pub mod cascade;
pub mod cursor;
pub mod icicles;
pub mod occlusion;
pub mod rng;
pub mod toys;
pub mod wind;

use std::collections::{HashMap, HashSet};

use wf_core::{
    AppConfig, CascadeClump, Command, CommandOutcome, CursorSample, DepthLayer, DriftSegment, Edge,
    Facing, FallingShard, Flake, Frame, Icicle, Rect, Scene, SnowmanState, SnowplowState,
    SurfaceKind, WindowId, WindowSurface,
};

use cascade::{
    CascadeEngine, CascadeStepEnv, ClumpTrailPuff, MotionKind, TrailSink, WindowMotionTracker,
};
use cursor::{BrushedParticle, CursorBrushEngine};
use icicles::IcicleEngine;
pub use occlusion::{
    DEFAULT_MAX_DRIFT_HEIGHT, ExposedLedge, compute_exposed_ledges, compute_exposed_ledges_scaled,
    compute_exposed_ledges_with_limit,
};
use rng::SplitMix64;
use toys::{TaskbarSurfaceSpan, ToySprayParticle, ToyStepSpans, ToysEngine};
use wind::{WindField, pick_depth_layer, profile_for_layer};

const MAX_GENTLE_SHED_COLS: usize = 5;

/// Tunable simulation parameters.
#[derive(Debug, Clone)]
pub struct SimConfig {
    pub max_drift_height: u8,
    pub flakes_per_megapixel: f32,
    pub min_flakes: usize,
    pub max_flakes: usize,
    pub gravity_px_per_sec: f32,
    pub detach_gravity_px_per_sec: f32,
    pub detach_ttl_secs: f32,
    pub pass_through_ratio: f32,
    pub auto_spawn: bool,
    pub enable_monitor_bottom_fallback: bool,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            max_drift_height: DEFAULT_MAX_DRIFT_HEIGHT,
            flakes_per_megapixel: 240.0,
            min_flakes: 100,
            max_flakes: 700,
            gravity_px_per_sec: 72.0,
            detach_gravity_px_per_sec: 260.0,
            detach_ttl_secs: 1.6,
            pass_through_ratio: 0.40,
            auto_spawn: true,
            enable_monitor_bottom_fallback: false,
        }
    }
}

#[derive(Debug, Clone)]
struct OwnerPile {
    kind: SurfaceKind,
    rect: Rect,
    anchor_left: i32,
    anchor_top: i32,
    moving: bool,
    cells: Vec<u8>,
    caps: Vec<u8>,
    jitter_stash: Vec<(i32, u8)>,
}

#[derive(Debug, Clone)]
struct AmbientFlake {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    sway_phase: f32,
    sway_amp: f32,
    radius: f32,
    base_radius: Option<f32>,
    sprite: u8,
    alpha: u8,
    pass_through: bool,
    depth: DepthLayer,
    rotation_rad: f32,
    rot_speed: f32,
    flutter_phase: f32,
}

#[derive(Debug, Clone)]
struct DetachedFlake {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    radius: f32,
    sprite: u8,
    alpha: u8,
    ttl: f32,
    max_ttl: f32,
}

/// Deterministic desktop snowfall simulation engine.
#[derive(Debug, Clone)]
pub struct Simulation {
    config: SimConfig,
    app_config: AppConfig,
    display_scale: f32,
    monitor_scales: Vec<(Rect, f32)>,
    runtime_density_scale: f32,
    pending_density_sync: bool,
    rng: SplitMix64,
    paused: bool,
    sim_time: f32,
    relax_accum: f32,
    melt_accum: f32,
    monitors: Vec<Rect>,
    last_effective_scene: Option<Scene>,
    exposed_ledges: Vec<ExposedLedge>,
    owners: HashMap<WindowId, OwnerPile>,
    ambient: Vec<AmbientFlake>,
    detached: Vec<DetachedFlake>,
    wind_field: WindField,
    motion_tracker: WindowMotionTracker,
    cascade: CascadeEngine,
    cursor_brush: CursorBrushEngine,
    icicles: IcicleEngine,
    toys: ToysEngine,
    last_cursor: Option<CursorSample>,
    taskbar_spans: Vec<TaskbarSurfaceSpan>,
    snowman_spans: Vec<TaskbarSurfaceSpan>,
    cached_top_spawns: Vec<(Rect, f32, i32, i32)>,
    cached_left_spawns: Vec<(Rect, f32, i32, i32)>,
    cached_right_spawns: Vec<(Rect, f32, i32, i32)>,
    scratch_owner_ids: Vec<WindowId>,
    scratch_span_masses: Vec<u32>,
    scratch_brush_spray: Vec<BrushedParticle>,
    scratch_toy_spray: Vec<ToySprayParticle>,
    scratch_clump_trails: Vec<ClumpTrailPuff>,
    scratch_gentle_dragged: Vec<WindowId>,
    scratch_shaken: Vec<(WindowId, f32, f32, f32)>,
    scratch_closed_vel: Vec<(WindowId, f32, f32)>,
    scratch_hits: Vec<(WindowId, i32)>,
    scratch_respawns: Vec<usize>,
    scratch_removals: Vec<usize>,
    scratch_owner_order: Vec<(usize, WindowId)>,
    scratch_active_ids: HashSet<WindowId>,
    scratch_vanished_ids: Vec<WindowId>,
    scratch_landed_hits: Vec<(WindowId, i32, u32)>,
    frame_flakes: Vec<Flake>,
    frame_drifts: Vec<DriftSegment>,
    frame_drift_contour: Vec<u8>,
    frame_drift_overhangs: Vec<u8>,
    frame_clumps: Vec<CascadeClump>,
    frame_icicles: Vec<Icicle>,
    frame_shards: Vec<FallingShard>,
    frame_snowplows: Vec<SnowplowState>,
    frame_snowmen: Vec<SnowmanState>,
}

impl Simulation {
    /// Creates a new simulation with default configuration and the given seed.
    pub fn new(seed: u64) -> Self {
        Self::with_config(seed, SimConfig::default())
    }

    /// Creates a new simulation with an explicit configuration.
    pub fn with_config(seed: u64, config: SimConfig) -> Self {
        let app_config = AppConfig::default();
        let mut icicles = IcicleEngine::new();
        icicles.set_melt_speed(app_config.melt_speed);
        let mut wind_field = WindField::new(app_config.wind);
        wind_field.set_mode(app_config.wind_mode);
        Self {
            wind_field,
            config,
            app_config,
            display_scale: 1.0,
            monitor_scales: Vec::new(),
            runtime_density_scale: 1.0,
            pending_density_sync: false,
            rng: SplitMix64::new(seed),
            paused: false,
            sim_time: 0.0,
            relax_accum: 0.0,
            melt_accum: 0.0,
            monitors: Vec::new(),
            last_effective_scene: None,
            exposed_ledges: Vec::new(),
            owners: HashMap::new(),
            ambient: Vec::new(),
            detached: Vec::new(),
            motion_tracker: WindowMotionTracker::new(),
            cascade: CascadeEngine::new(),
            cursor_brush: CursorBrushEngine::new(),
            icicles,
            toys: ToysEngine::new(),
            last_cursor: None,
            taskbar_spans: Vec::new(),
            snowman_spans: Vec::new(),
            cached_top_spawns: Vec::new(),
            cached_left_spawns: Vec::new(),
            cached_right_spawns: Vec::new(),
            scratch_owner_ids: Vec::new(),
            scratch_span_masses: Vec::new(),
            scratch_brush_spray: Vec::new(),
            scratch_toy_spray: Vec::new(),
            scratch_clump_trails: Vec::new(),
            scratch_gentle_dragged: Vec::new(),
            scratch_shaken: Vec::new(),
            scratch_closed_vel: Vec::new(),
            scratch_hits: Vec::new(),
            scratch_respawns: Vec::new(),
            scratch_removals: Vec::new(),
            scratch_owner_order: Vec::new(),
            scratch_active_ids: HashSet::new(),
            scratch_vanished_ids: Vec::new(),
            scratch_landed_hits: Vec::new(),
            frame_flakes: Vec::new(),
            frame_drifts: Vec::new(),
            frame_drift_contour: Vec::new(),
            frame_drift_overhangs: Vec::new(),
            frame_clumps: Vec::new(),
            frame_icicles: Vec::new(),
            frame_shards: Vec::new(),
            frame_snowplows: Vec::new(),
            frame_snowmen: Vec::new(),
        }
    }

    /// Returns the active user configuration state.
    pub fn config(&self) -> AppConfig {
        self.app_config
    }

    /// Returns the active display scale multiplier (`0.75..=2.5`).
    pub fn display_scale(&self) -> f32 {
        self.display_scale
    }

    /// Sets the display scale multiplier (clamped to `0.75..=2.5`, ignoring non-finite values).
    pub fn set_display_scale(&mut self, scale: f32) {
        if !scale.is_finite() {
            return;
        }
        let clamped = scale.clamp(0.75, 2.5);
        self.display_scale = clamped;
        self.toys.set_ui_scale(clamped);

        let prev_max_drift = self.config.max_drift_height;
        self.config.max_drift_height =
            (f32::from(DEFAULT_MAX_DRIFT_HEIGHT) * self.app_config.snow_depth * self.display_scale)
                .round()
                .clamp(6.0, 44.0) as u8;
        if self.config.max_drift_height != prev_max_drift {
            self.refresh_ledges_and_caps();
        }
        self.rebuild_snowman_spans();
        self.rebuild_monitor_spawn_cache();
        self.rescale_ambient_radii();
        if !self.paused && self.config.auto_spawn && !self.monitors.is_empty() {
            self.sync_ambient_population();
        } else {
            self.pending_density_sync = true;
        }
        self.rebuild_frame();
    }

    /// Sets per-monitor display scale overrides for mixed-DPI desktop setups.
    pub fn set_monitor_scales(&mut self, scales: Vec<(Rect, f32)>) {
        self.monitor_scales = scales
            .into_iter()
            .filter(|(rect, _)| !rect.is_empty())
            .map(|(rect, scale)| {
                let sanitized = if scale.is_finite() && scale > 0.0 {
                    scale.clamp(0.75, 2.5)
                } else {
                    self.display_scale
                };
                (rect, sanitized)
            })
            .collect();
        self.refresh_ledges_and_caps();
        self.rebuild_snowman_spans();
        self.rebuild_monitor_spawn_cache();
        self.rescale_ambient_radii();
        if !self.paused && self.config.auto_spawn && !self.monitors.is_empty() {
            self.sync_ambient_population();
        } else if !self.monitors.is_empty() {
            self.pending_density_sync = true;
        }
        self.rebuild_frame();
    }

    fn scale_for_point(&self, x: f32, y: f32) -> f32 {
        resolve_scale_for_point(&self.monitor_scales, self.display_scale, x, y)
    }

    fn monitor_scale(&self, monitor: Rect) -> f32 {
        if monitor.is_empty() {
            return self.display_scale;
        }
        let cx = monitor.left as f32 + (monitor.width() as f32) * 0.5;
        let cy = monitor.top as f32 + (monitor.height() as f32) * 0.5;
        self.scale_for_point(cx, cy)
    }

    /// Enables or disables synthesized monitor-bottom snow ledges when no taskbar is present.
    pub fn set_monitor_bottom_fallback(&mut self, enabled: bool) {
        self.config.enable_monitor_bottom_fallback = enabled;
    }

    /// Sets a runtime ambient flake density multiplier in `0.0..=1.0` without altering user intensity.
    pub fn set_runtime_density_scale(&mut self, scale: f32) {
        if !scale.is_finite() {
            return;
        }
        let clamped = scale.clamp(0.0, 1.0);
        if (clamped - self.runtime_density_scale).abs() <= f32::EPSILON {
            return;
        }
        self.runtime_density_scale = clamped;
        if !self.paused && self.config.auto_spawn && !self.monitors.is_empty() {
            self.sync_ambient_population();
            self.rebuild_frame();
        } else {
            self.pending_density_sync = true;
        }
    }

    /// Returns the number of currently active ambient snowflakes.
    pub fn ambient_flake_count(&self) -> usize {
        self.ambient.len()
    }

    /// Applies an [`AppConfig`] snapshot to simulation density, wind, and feature flags.
    pub fn apply_config(&mut self, cfg: AppConfig) {
        self.apply_config_inner(cfg, true);
    }

    fn apply_config_inner(&mut self, cfg: AppConfig, snap_wind: bool) {
        let cfg = cfg.sanitized();
        self.app_config = cfg;
        let prev_max_drift = self.config.max_drift_height;
        self.config.max_drift_height =
            (f32::from(DEFAULT_MAX_DRIFT_HEIGHT) * cfg.snow_depth * self.display_scale)
                .round()
                .clamp(6.0, 44.0) as u8;
        self.config.flakes_per_megapixel = 80.0 + cfg.intensity * 440.0;
        self.config.min_flakes = (40.0 + cfg.intensity * 180.0).round() as usize;
        self.config.max_flakes = (180.0 + cfg.intensity * 780.0).round() as usize;
        if snap_wind {
            self.wind_field.set_wind(cfg.wind);
            self.wind_field.set_mode(cfg.wind_mode);
        } else {
            self.wind_field.set_target_wind(cfg.wind);
            self.wind_field.set_target_mode(cfg.wind_mode);
        }
        self.toys.set_enabled(cfg.toys_enabled);
        self.icicles.set_enabled(cfg.icicles_enabled);
        self.icicles.set_melt_speed(cfg.melt_speed);

        if !cfg.accumulation_enabled {
            for owner in self.owners.values_mut() {
                owner.cells.fill(0);
                owner.jitter_stash.clear();
            }
            self.cascade.clear();
        }
        if !cfg.taskbar_snow_enabled {
            self.taskbar_spans.clear();
            self.snowman_spans.clear();
        }
        if self.config.max_drift_height != prev_max_drift {
            self.refresh_ledges_and_caps();
        }
        self.rebuild_snowman_spans();
        self.rescale_ambient_radii();
        if !self.paused && self.config.auto_spawn && !self.monitors.is_empty() {
            self.sync_ambient_population();
        } else {
            self.pending_density_sync = true;
        }
        self.rebuild_frame();
    }

    /// Applies a canonical [`Command`] to both configuration and live simulation state.
    pub fn apply_command(&mut self, cmd: Command) -> CommandOutcome {
        let outcome = self.app_config.apply_command(cmd);
        match cmd {
            Command::TriggerSnowplow => {
                if self.app_config.toys_enabled
                    && self.app_config.taskbar_snow_enabled
                    && let Some(span) = self
                        .taskbar_spans
                        .iter()
                        .copied()
                        .max_by_key(|&span| (self.span_drift_mass(span), span.width()))
                {
                    self.toys.trigger_snowplow_smart(span);
                    self.rebuild_frame();
                }
            }
            Command::TriggerSnowman => {
                if self.app_config.toys_enabled
                    && self.app_config.taskbar_snow_enabled
                    && let Some(&span) = self.snowman_spans.iter().max_by_key(|s| s.width())
                {
                    self.toys.trigger_snowman_now(span, &mut self.rng);
                    self.rebuild_frame();
                }
            }
            Command::ShakeAllSnow => {
                if !self.paused {
                    let mut owner_ids: Vec<WindowId> = self.owners.keys().copied().collect();
                    owner_ids.sort_unstable();
                    for owner_id in owner_ids {
                        if let Some(owner) = self.owners.get_mut(&owner_id)
                            && owner.cells.iter().any(|&h| h > 0)
                        {
                            let mon_scale = resolve_scale_for_point(
                                &self.monitor_scales,
                                self.display_scale,
                                owner.rect.left as f32,
                                owner.rect.top as f32,
                            );
                            let _ = self.cascade.spawn_from_shake_scaled(
                                (owner.rect.top, owner.rect.left),
                                &mut owner.cells,
                                1.15,
                                (0.0, 45.0),
                                mon_scale,
                                &mut self.rng,
                            );
                        }
                    }
                    self.icicles.set_paused(self.paused);
                    self.icicles.snap_all_icicles();
                    self.rebuild_frame();
                }
            }
            Command::ClearSnow => {
                for owner in self.owners.values_mut() {
                    owner.cells.fill(0);
                    owner.jitter_stash.clear();
                }
                self.detached.clear();
                self.cascade.clear();
                self.icicles.clear();
                self.toys.clear();
                self.rebuild_frame();
            }
            Command::TogglePause => {
                self.set_paused(!self.paused);
            }
            _ => {
                self.apply_config_inner(self.app_config, false);
            }
        }
        outcome
    }

    /// Returns the active attached icicle count.
    pub fn icicle_count(&self) -> usize {
        self.icicles.icicle_count()
    }

    /// Returns the active falling cascade clump count.
    pub fn clump_count(&self) -> usize {
        self.cascade.clump_count()
    }

    /// Triggers a snowplow patrol along the primary taskbar/bottom span for showcase/tests.
    pub fn trigger_snowplow_for_test(&mut self) {
        if let Some(&span) = self.taskbar_spans.first() {
            self.toys.trigger_snowplow_for_test(span, Facing::Right);
            self.rebuild_frame();
        }
    }

    /// Applies a physical cursor sample for snow brushing and snowman knock-down.
    pub fn apply_cursor(&mut self, sample: Option<CursorSample>, dt_secs: f32) {
        if self.apply_cursor_inner(sample, dt_secs) {
            self.rebuild_frame();
        }
    }

    fn apply_cursor_inner(&mut self, sample: Option<CursorSample>, dt_secs: f32) -> bool {
        let prev_cursor = self.last_cursor;
        if let Some(cur) = sample {
            let cursor_scale = resolve_scale_for_point(
                &self.monitor_scales,
                self.display_scale,
                cur.x as f32,
                cur.y as f32,
            );
            self.cursor_brush.set_ui_scale(cursor_scale);
        }
        self.cursor_brush.update_sample(sample, dt_secs);
        self.last_cursor = sample;
        if self.paused {
            return false;
        }

        let mut changed = false;

        if self.app_config.cursor_brush_enabled && self.app_config.accumulation_enabled {
            self.scratch_owner_ids.clear();
            self.scratch_owner_ids.extend(self.owners.keys().copied());
            self.scratch_owner_ids.sort_unstable();
            self.scratch_brush_spray.clear();
            for idx in 0..self.scratch_owner_ids.len() {
                let owner_id = self.scratch_owner_ids[idx];
                if let Some(owner) = self.owners.get_mut(&owner_id) {
                    if owner.moving {
                        continue;
                    }
                    let removed = self.cursor_brush.brush_drift_columns_with_caps(
                        owner.rect.left,
                        owner.rect.top,
                        &mut owner.cells,
                        Some(&owner.caps),
                        &mut self.rng,
                        &mut self.scratch_brush_spray,
                    );
                    if removed > 0 {
                        changed = true;
                    }
                }
            }
            if !self.scratch_brush_spray.is_empty() {
                changed = true;
                for p in self.scratch_brush_spray.drain(..) {
                    self.detached.push(DetachedFlake {
                        x: p.x,
                        y: p.y,
                        vx: p.vx,
                        vy: p.vy,
                        radius: p.radius,
                        sprite: p.sprite,
                        alpha: p.alpha,
                        ttl: p.ttl,
                        max_ttl: p.max_ttl,
                    });
                }
            }
        }

        if self.app_config.toys_enabled {
            self.scratch_toy_spray.clear();
            if self.toys.apply_cursor_knock_with_dt(
                sample,
                prev_cursor,
                dt_secs,
                &mut self.rng,
                &mut self.scratch_toy_spray,
            ) {
                changed = true;
            }
            if !self.scratch_toy_spray.is_empty() {
                changed = true;
                for p in self.scratch_toy_spray.drain(..) {
                    self.detached.push(DetachedFlake {
                        x: p.x,
                        y: p.y,
                        vx: p.vx,
                        vy: p.vy,
                        radius: p.radius,
                        sprite: p.sprite,
                        alpha: p.alpha,
                        ttl: p.ttl,
                        max_ttl: p.max_ttl,
                    });
                }
            }
        }

        changed
    }

    /// Pauses or resumes the simulation.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.icicles.set_paused(paused);
        if !paused
            && self.pending_density_sync
            && self.config.auto_spawn
            && !self.monitors.is_empty()
        {
            self.sync_ambient_population();
            self.rebuild_frame();
        }
    }

    /// Returns whether the simulation is currently paused.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Returns the PRNG state for deterministic test assertions.
    pub fn rng_state(&self) -> u64 {
        self.rng.state()
    }

    /// Returns the latest computed exposed ledges.
    pub fn exposed_ledges(&self) -> &[ExposedLedge] {
        &self.exposed_ledges
    }

    /// Returns the total accumulated cell mass owned by `id`.
    pub fn owner_drift_mass(&self, id: WindowId) -> u32 {
        self.owners
            .get(&id)
            .map(|pile| pile.cells.iter().map(|&h| u32::from(h)).sum())
            .unwrap_or(0)
    }

    /// Returns the number of currently falling detached snow particles.
    pub fn detached_count(&self) -> usize {
        self.detached.len()
    }

    /// Spawns a specific ambient flake (primarily for deterministic simulation tests).
    pub fn spawn_ambient_flake(&mut self, flake: Flake, vx: f32, vy: f32) {
        if !flake.x.is_finite()
            || !flake.y.is_finite()
            || !flake.radius.is_finite()
            || !vx.is_finite()
            || !vy.is_finite()
        {
            return;
        }
        self.ambient.push(AmbientFlake {
            x: flake.x,
            y: flake.y,
            vx,
            vy,
            sway_phase: 0.0,
            sway_amp: 0.0,
            radius: flake.radius,
            base_radius: None,
            sprite: flake.sprite,
            alpha: flake.alpha,
            pass_through: false,
            depth: flake.depth,
            rotation_rad: flake.rotation_rad,
            rot_speed: 0.0,
            flutter_phase: flake.flutter_phase_rad,
        });
        self.rebuild_frame();
    }

    /// Reconciles the simulation against a new desktop scene snapshot using a default 50ms delta.
    pub fn apply_scene(&mut self, scene: Scene) {
        self.apply_scene_with_dt(scene, 1.0 / 20.0);
    }

    /// Reconciles the simulation against a new desktop scene snapshot with explicit frame delta `dt_secs`.
    pub fn apply_scene_with_dt(&mut self, scene: Scene, dt_secs: f32) {
        let dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs.clamp(0.005, 0.25)
        } else {
            1.0 / 20.0
        };
        let mut effective_scene = scene;
        for surface in &mut effective_scene.surfaces {
            if !self.app_config.accumulation_enabled
                || (surface.kind == SurfaceKind::Taskbar && !self.app_config.taskbar_snow_enabled)
            {
                surface.can_settle = false;
            }
        }

        if self.config.enable_monitor_bottom_fallback
            && self.app_config.accumulation_enabled
            && self.app_config.taskbar_snow_enabled
        {
            for (idx, &monitor) in effective_scene.monitors.iter().enumerate() {
                if monitor.is_empty() {
                    continue;
                }
                let has_bottom_taskbar = effective_scene.surfaces.iter().any(|s| {
                    s.kind == SurfaceKind::Taskbar
                        && s.can_settle
                        && s.rect.intersect(monitor).is_some()
                        && s.rect.bottom >= monitor.bottom - 120
                        && s.rect.top >= monitor.top + monitor.height() / 2
                });
                if !has_bottom_taskbar {
                    effective_scene.surfaces.push(WindowSurface {
                        id: WindowId(0xFFFF_0000_0000_0000 | idx as u64),
                        rect: Rect::new(
                            monitor.left,
                            monitor.bottom - 1,
                            monitor.right,
                            monitor.bottom,
                        ),
                        kind: SurfaceKind::MonitorBottom,
                        settle_edge: Edge::Top,
                        can_settle: true,
                    });
                }
            }
        }

        let mut active_ids = std::mem::take(&mut self.scratch_active_ids);
        active_ids.clear();
        for s in &effective_scene.surfaces {
            if s.can_settle && !s.rect.is_empty() {
                active_ids.insert(s.id);
            }
        }

        if !self.paused && self.app_config.accumulation_enabled {
            let mut vanished = std::mem::take(&mut self.scratch_vanished_ids);
            vanished.clear();
            vanished.extend(
                self.owners
                    .keys()
                    .copied()
                    .filter(|id| !active_ids.contains(id)),
            );
            vanished.sort_unstable();
            for &id in &vanished {
                if let Some(owner) = self.owners.get(&id)
                    && owner.cells.iter().any(|&h| h > 0)
                {
                    let mon_scale = resolve_scale_for_point(
                        &self.monitor_scales,
                        self.display_scale,
                        owner.rect.left as f32,
                        owner.rect.top as f32,
                    );
                    self.cascade.spawn_from_closed_pile_scaled(
                        owner.rect.top,
                        owner.rect.left,
                        &owner.cells,
                        mon_scale,
                        &mut self.rng,
                    );
                }
            }
            self.scratch_vanished_ids = vanished;
        }

        // Record final tracked velocity of vanishing windows before purging motion_tracker,
        // and purge vanished, minimized, or cloaked window owners immediately.
        self.scratch_closed_vel.clear();
        for &id in self.owners.keys() {
            if !active_ids.contains(&id)
                && let Some(m) = self.motion_tracker.motion(id)
            {
                self.scratch_closed_vel.push((id, m.vx, m.vy));
            }
        }
        self.owners.retain(|id, _| active_ids.contains(id));
        self.motion_tracker.retain(|id| active_ids.contains(id));
        self.scratch_active_ids = active_ids;
        self.scratch_gentle_dragged.clear();
        self.scratch_shaken.clear();

        for surface in &effective_scene.surfaces {
            if !surface.can_settle || surface.rect.is_empty() {
                continue;
            }
            let surf_scale = resolve_scale_for_point(
                &self.monitor_scales,
                self.display_scale,
                surface.rect.left as f32,
                surface.rect.top as f32,
            );
            let motion =
                self.motion_tracker
                    .update_scaled(surface.id, surface.rect, dt, surf_scale);
            let width = surface.rect.width() as usize;
            if let Some(owner) = self.owners.get_mut(&surface.id) {
                owner.kind = surface.kind;
                if surface.rect != owner.rect {
                    if self.paused {
                        if surface.rect.left == owner.rect.left
                            && surface.rect.top == owner.rect.top
                        {
                            // Preserve top-edge snow and jitter stash across paused bottom/right-only resize.
                            let old_width = owner.cells.len();
                            let _ = reconcile_jitter_stash_on_resize(
                                &mut owner.cells,
                                &mut owner.jitter_stash,
                                owner.rect.left,
                                old_width,
                                width,
                            );
                            owner.caps.resize(width, 0);
                            owner.rect = surface.rect;
                        } else {
                            // Do not spawn stale detached bursts for top/left moves while paused.
                            owner.cells.clear();
                            owner.cells.resize(width, 0);
                            owner.caps.clear();
                            owner.caps.resize(width, 0);
                            owner.jitter_stash.clear();
                            owner.rect = surface.rect;
                            owner.anchor_left = surface.rect.left;
                            owner.anchor_top = surface.rect.top;
                        }
                        owner.moving = false;
                    } else if owner.moving {
                        owner.cells.clear();
                        owner.cells.resize(width, 0);
                        owner.caps.clear();
                        owner.caps.resize(width, 0);
                        owner.jitter_stash.clear();
                        owner.rect = surface.rect;
                        owner.anchor_left = surface.rect.left;
                        owner.anchor_top = surface.rect.top;
                    } else if surface.rect.left == owner.rect.left
                        && surface.rect.top == owner.rect.top
                    {
                        let old_width = owner.cells.len();
                        let mut trimmed = if width < old_width {
                            collect_non_zero_slice(
                                owner.rect.left + width as i32,
                                &owner.cells[width..],
                            )
                        } else {
                            Vec::new()
                        };
                        let pruned_stash = reconcile_jitter_stash_on_resize(
                            &mut owner.cells,
                            &mut owner.jitter_stash,
                            owner.rect.left,
                            old_width,
                            width,
                        );
                        merge_columns(&mut trimmed, pruned_stash);
                        if !trimmed.is_empty() {
                            trimmed.sort_unstable_by_key(|&(x, _)| x);
                            Self::detach_columns(
                                owner.rect.top,
                                &trimmed,
                                &mut self.detached,
                                &mut self.rng,
                                self.config.detach_ttl_secs,
                                self.paused,
                            );
                        }
                        owner.caps.resize(width, 0);
                        owner.rect = surface.rect;
                    } else {
                        let dx = i64::from(surface.rect.left) - i64::from(owner.anchor_left);
                        let dy = i64::from(surface.rect.top) - i64::from(owner.anchor_top);
                        let dist = (dx as f32).hypot(dy as f32);
                        let inst_speed = dist / dt.max(0.005);
                        let mon_scale = resolve_scale_for_point(
                            &self.monitor_scales,
                            self.display_scale,
                            surface.rect.left as f32,
                            surface.rect.top as f32,
                        );
                        let same_size = surface.rect.width() == owner.rect.width()
                            && surface.rect.height() == owner.rect.height();

                        if dx.abs() <= 1 && dy.abs() <= 1 {
                            // Debounce 1px DWM jitter while preserving edge columns across round trips
                            // and detaching any columns trimmed by a simultaneous shrink.
                            let shifted_result = shift_cells_for_jitter(
                                &owner.cells,
                                &owner.jitter_stash,
                                owner.rect.left,
                                surface.rect.left,
                                width,
                            );
                            if !shifted_result.trimmed.is_empty() {
                                Self::detach_columns(
                                    owner.rect.top,
                                    &shifted_result.trimmed,
                                    &mut self.detached,
                                    &mut self.rng,
                                    self.config.detach_ttl_secs,
                                    self.paused,
                                );
                            }
                            owner.cells = shifted_result.cells;
                            owner.jitter_stash = shifted_result.stash;
                            owner.caps.resize(width, 0);
                            owner.rect = surface.rect;
                        } else if self.config.auto_spawn
                            && motion.kind == MotionKind::GentleDrag
                            && dist <= 180.0 * mon_scale
                            && inst_speed <= 850.0 * mon_scale
                        {
                            // Rate-independent gentle drag: carry owner-local columns in place and
                            // shed a time-budgeted amount of soft edge powder puffs.
                            if same_size {
                                self.scratch_gentle_dragged.push(surface.id);
                            }
                            let old_width = owner.cells.len();
                            if width < old_width {
                                let trimmed = collect_non_zero_slice(
                                    owner.rect.left + width as i32,
                                    &owner.cells[width..],
                                );
                                if !trimmed.is_empty() {
                                    Self::detach_columns(
                                        owner.rect.top,
                                        &trimmed,
                                        &mut self.detached,
                                        &mut self.rng,
                                        self.config.detach_ttl_secs,
                                        self.paused,
                                    );
                                }
                            }
                            owner.cells.resize(width, 0);
                            owner.jitter_stash.clear();

                            let cell_len = owner.cells.len();
                            if cell_len > 0 && !self.paused {
                                let shed_budget =
                                    ((dt * 18.0
                                        * (inst_speed / (400.0 * mon_scale)).clamp(0.4, 2.0))
                                    .round() as usize)
                                        .clamp(1, MAX_GENTLE_SHED_COLS);
                                let shed_prob = (0.018 * (dt * 30.0).clamp(0.5, 3.0)).min(0.08);
                                let start_idx = self.rng.range_usize(cell_len);
                                let mut shed_cols = 0usize;
                                let opp_vx = (-(dx as f32 / dt) * 0.08).clamp(-45.0, 45.0);
                                let opp_vy = (-(dy as f32 / dt) * 0.05).clamp(-30.0, 30.0);
                                let ttl = self.config.detach_ttl_secs;
                                let max_ttl = ttl.max(0.05);
                                for offset in 0..cell_len {
                                    if shed_cols >= shed_budget {
                                        break;
                                    }
                                    let idx = (start_idx + offset) % cell_len;
                                    let h = owner.cells[idx];
                                    if h >= 4 && self.rng.next_f32() < shed_prob {
                                        owner.cells[idx] = h - 1;
                                        let sprite =
                                            if shed_cols.is_multiple_of(2) { 0 } else { 6 };
                                        shed_cols += 1;
                                        self.detached.push(DetachedFlake {
                                            x: surface.rect.left as f32 + idx as f32,
                                            y: surface.rect.top as f32
                                                - self.rng.range_f32(0.0, 2.5),
                                            vx: opp_vx + self.rng.range_f32(-14.0, 14.0),
                                            vy: (opp_vy + self.rng.range_f32(8.0, 26.0)).max(2.0),
                                            radius: self.rng.range_f32(2.2, 3.6) * mon_scale,
                                            sprite,
                                            alpha: 215,
                                            ttl,
                                            max_ttl,
                                        });
                                    }
                                }
                            }

                            owner.caps.resize(width, 0);
                            owner.rect = surface.rect;
                            owner.anchor_left = surface.rect.left;
                            owner.anchor_top = surface.rect.top;
                            owner.moving = false;
                        } else if self.config.auto_spawn
                            && motion.kind == MotionKind::VigorousShake
                            && dist <= 200.0 * mon_scale
                            && inst_speed <= 1850.0 * mon_scale
                        {
                            // Reversal-gated vigorous shake: shed 2..=4 cohesive chunks only on
                            // cooldown-gated reversals while carrying and rounding the remnant.
                            let old_width = owner.cells.len();
                            if width < old_width {
                                let trimmed = collect_non_zero_slice(
                                    owner.rect.left + width as i32,
                                    &owner.cells[width..],
                                );
                                if !trimmed.is_empty() {
                                    Self::detach_columns(
                                        owner.rect.top,
                                        &trimmed,
                                        &mut self.detached,
                                        &mut self.rng,
                                        self.config.detach_ttl_secs,
                                        self.paused,
                                    );
                                }
                            }
                            owner.cells.resize(width, 0);
                            owner.caps.resize(width, 0);
                            owner.jitter_stash.clear();

                            if motion.reversal_impulse > 0.0 {
                                if same_size {
                                    self.scratch_shaken.push((
                                        surface.id,
                                        motion.reversal_impulse,
                                        motion.vx,
                                        motion.vy,
                                    ));
                                }
                                let shed_count = self.cascade.spawn_from_shake_scaled(
                                    (surface.rect.top, surface.rect.left),
                                    &mut owner.cells,
                                    motion.reversal_impulse,
                                    (motion.vx, motion.vy),
                                    surf_scale,
                                    &mut self.rng,
                                );
                                if shed_count > 0 && !owner.cells.is_empty() {
                                    // Round newly carved snowbank edges right away within caps.
                                    let mut run_i = 0usize;
                                    while run_i < owner.cells.len() {
                                        if owner.caps[run_i] == 0 {
                                            run_i += 1;
                                            continue;
                                        }
                                        let r_start = run_i;
                                        while run_i < owner.cells.len() && owner.caps[run_i] > 0 {
                                            run_i += 1;
                                        }
                                        if run_i - r_start >= 2 {
                                            relax_repose_pass(
                                                &mut owner.cells,
                                                &owner.caps,
                                                r_start,
                                                run_i,
                                            );
                                            relax_curvature_and_peaks(
                                                &mut owner.cells,
                                                &owner.caps,
                                                r_start,
                                                run_i,
                                            );
                                        }
                                    }
                                    if !self.paused {
                                        let puff_count = shed_count.min(6);
                                        let ttl = (self.config.detach_ttl_secs * 0.65).max(0.28);
                                        for p_idx in 0..puff_count {
                                            let col = self.rng.range_usize(owner.cells.len());
                                            self.detached.push(DetachedFlake {
                                                x: surface.rect.left as f32 + col as f32,
                                                y: surface.rect.top as f32
                                                    + self.rng.range_f32(-3.0, 2.0),
                                                vx: motion.vx.clamp(-400.0, 400.0) * 0.30
                                                    + self.rng.range_f32(-28.0, 28.0),
                                                vy: self.rng.range_f32(8.0, 32.0),
                                                radius: self.rng.range_f32(2.0, 3.6) * mon_scale,
                                                sprite: if p_idx.is_multiple_of(2) { 0 } else { 6 },
                                                alpha: 195,
                                                ttl,
                                                max_ttl: ttl,
                                            });
                                        }
                                    }
                                }
                            } else if same_size {
                                // Carry surviving icicles cleanly between shake reversals.
                                self.scratch_gentle_dragged.push(surface.id);
                            }

                            owner.rect = surface.rect;
                            owner.anchor_left = surface.rect.left;
                            owner.anchor_top = surface.rect.top;
                            owner.moving = false;
                        } else {
                            // Hard jump, teleport, or static-config test path: detach entire pile.
                            if motion.kind == MotionKind::VigorousShake {
                                let _ = self.cascade.spawn_from_shake_scaled(
                                    (owner.rect.top, owner.rect.left),
                                    &mut owner.cells,
                                    motion.shake_impulse,
                                    (motion.vx, motion.vy),
                                    mon_scale,
                                    &mut self.rng,
                                );
                            }
                            Self::detach_owner_pile(
                                owner,
                                &mut self.detached,
                                &mut self.rng,
                                self.config.detach_ttl_secs,
                                self.paused,
                            );
                            owner.cells.clear();
                            owner.cells.resize(width, 0);
                            owner.caps.clear();
                            owner.caps.resize(width, 0);
                            owner.jitter_stash.clear();
                            owner.rect = surface.rect;
                            owner.anchor_left = surface.rect.left;
                            owner.anchor_top = surface.rect.top;
                            owner.moving = true;
                        }
                    }
                } else {
                    if owner.moving
                        || (owner.cells.iter().all(|&h| h == 0) && owner.jitter_stash.is_empty())
                    {
                        owner.anchor_left = owner.rect.left;
                        owner.anchor_top = owner.rect.top;
                    }
                    owner.moving = false;
                }
            } else {
                self.owners.insert(
                    surface.id,
                    OwnerPile {
                        kind: surface.kind,
                        rect: surface.rect,
                        anchor_left: surface.rect.left,
                        anchor_top: surface.rect.top,
                        moving: false,
                        cells: vec![0; width],
                        caps: vec![0; width],
                        jitter_stash: Vec::new(),
                    },
                );
            }
        }

        self.exposed_ledges = compute_exposed_ledges_scaled(
            &effective_scene,
            self.max_scene_drift_limit(),
            &self.monitor_scales,
            self.display_scale,
        );

        self.taskbar_spans.clear();
        if self.app_config.taskbar_snow_enabled {
            for ledge in &self.exposed_ledges {
                let is_taskbar_surface = effective_scene.surfaces.iter().any(|s| {
                    s.id == ledge.owner
                        && matches!(s.kind, SurfaceKind::Taskbar | SurfaceKind::MonitorBottom)
                });
                if is_taskbar_surface {
                    let mid_x = (i64::from(ledge.x0) + i64::from(ledge.x1)) as f32 * 0.5;
                    let span_scale = resolve_scale_for_point(
                        &self.monitor_scales,
                        self.display_scale,
                        mid_x,
                        ledge.y.saturating_sub(1) as f32,
                    );
                    self.taskbar_spans.push(TaskbarSurfaceSpan::with_scale(
                        ledge.owner,
                        ledge.x0,
                        ledge.x1,
                        ledge.y,
                        span_scale,
                    ));
                }
            }
        }

        for owner in self.owners.values_mut() {
            owner.caps.fill(0);
        }
        for ledge in &self.exposed_ledges {
            let mid_x = (i64::from(ledge.x0) + i64::from(ledge.x1)) as f32 * 0.5;
            let ledge_scale = resolve_scale_for_point(
                &self.monitor_scales,
                self.display_scale,
                mid_x,
                ledge.y.saturating_sub(1) as f32,
            );
            let cap_limit = self.drift_cap_for_scale(ledge_scale);
            if let Some(owner) = self.owners.get_mut(&ledge.owner) {
                let start = (i64::from(ledge.x0) - i64::from(owner.rect.left))
                    .clamp(0, owner.caps.len() as i64) as usize;
                let end = (i64::from(ledge.x1) - i64::from(owner.rect.left))
                    .clamp(0, owner.caps.len() as i64) as usize;
                let cap = cap_limit.min(ledge.max_height);
                for slot in &mut owner.caps[start..end] {
                    *slot = cap;
                }
            }
        }

        // Purge any accumulated cells that are now covered, off-monitor, or taller than
        // upward clearance, releasing subtle displaced powder puffs for live windows.
        for owner in self.owners.values_mut() {
            let mut displaced_puffs = 0usize;
            let owner_left = owner.rect.left;
            let owner_top = owner.rect.top;
            for (col_idx, (cell, &cap)) in owner.cells.iter_mut().zip(owner.caps.iter()).enumerate()
            {
                if *cell > cap {
                    let diff = *cell - cap;
                    if self.config.auto_spawn
                        && !self.paused
                        && diff >= 2
                        && displaced_puffs < 6
                        && self.rng.next_f32() < 0.08
                    {
                        displaced_puffs += 1;
                        let ttl = (self.config.detach_ttl_secs * 0.65).max(0.25);
                        let puff_x = (owner_left + col_idx as i32) as f32;
                        let puff_y =
                            (owner_top - i32::from(cap)) as f32 - self.rng.range_f32(1.0, 4.0);
                        let mon_scale = resolve_scale_for_point(
                            &self.monitor_scales,
                            self.display_scale,
                            puff_x,
                            puff_y,
                        );
                        self.detached.push(DetachedFlake {
                            x: puff_x,
                            y: puff_y,
                            vx: self.rng.range_f32(-34.0, 34.0),
                            vy: self.rng.range_f32(-36.0, -8.0),
                            radius: self.rng.range_f32(2.0, 3.4) * mon_scale,
                            sprite: if displaced_puffs.is_multiple_of(2) {
                                0
                            } else {
                                6
                            },
                            alpha: 195,
                            ttl,
                            max_ttl: ttl,
                        });
                    }
                    *cell = cap;
                }
            }
        }

        self.icicles.set_enabled(self.app_config.icicles_enabled);
        self.icicles
            .set_scales(&self.monitor_scales, self.display_scale);
        self.icicles.apply_scene_with_motion(
            &effective_scene,
            self.paused,
            &self.scratch_gentle_dragged,
            &self.scratch_shaken,
            &self.scratch_closed_vel,
        );

        let monitors_changed = self.monitors != effective_scene.monitors;
        if monitors_changed {
            self.monitors = effective_scene.monitors.clone();
            self.rebuild_monitor_spawn_cache();
        }
        let cursor = effective_scene.cursor;
        self.last_effective_scene = Some(effective_scene);
        self.rebuild_snowman_spans();
        if let Some(cursor) = cursor {
            let _ = self.apply_cursor_inner(Some(cursor), dt);
        }
        if !self.paused && self.config.auto_spawn {
            self.sync_ambient_population();
        }
        self.rebuild_frame();
    }

    /// Advances the simulation by `dt_secs`. Paused ticks do nothing and consume zero RNG.
    pub fn step(&mut self, dt_secs: f32) {
        if self.paused || !dt_secs.is_finite() || dt_secs <= 0.0 {
            return;
        }

        let dt = dt_secs.min(0.1);
        self.sim_time += dt;
        self.wind_field.advance(dt);

        if self.config.auto_spawn && self.ambient.len() < self.target_flake_count() {
            self.sync_ambient_population();
        }

        self.step_detached(dt);
        self.step_ambient(dt);

        if self.config.auto_spawn && self.app_config.accumulation_enabled {
            self.relax_accum += dt;
            if self.relax_accum >= (1.0 / 6.0) {
                self.relax_accum = (self.relax_accum - (1.0 / 6.0)).min(1.0 / 6.0);
                self.relax_active_drifts();
            }
            if self.app_config.melt_speed > 0.0 {
                self.melt_accum += dt * self.app_config.melt_speed;
                if self.melt_accum >= 0.25 {
                    self.melt_accum = (self.melt_accum - 0.25).min(0.25);
                    self.melt_active_drifts();
                }
            }
        }

        if self.app_config.accumulation_enabled && self.cascade.clump_count() > 0 {
            let mut landed_hits = std::mem::take(&mut self.scratch_landed_hits);
            landed_hits.clear();
            self.scratch_clump_trails.clear();
            self.cascade.step_with_trails(
                CascadeStepEnv {
                    dt,
                    sim_time: self.sim_time,
                    wind: &self.wind_field,
                    monitors: &self.monitors,
                    ledges: &self.exposed_ledges,
                },
                Some(TrailSink {
                    rng: &mut self.rng,
                    puffs: &mut self.scratch_clump_trails,
                }),
                |owner, hit_x, mass| {
                    landed_hits.push((owner, hit_x, mass));
                },
            );
            for p in self.scratch_clump_trails.drain(..) {
                if self.detached.len() >= 420 {
                    break;
                }
                self.detached.push(DetachedFlake {
                    x: p.x,
                    y: p.y,
                    vx: p.vx,
                    vy: p.vy,
                    radius: p.radius,
                    sprite: p.sprite,
                    alpha: p.alpha,
                    ttl: p.ttl,
                    max_ttl: p.ttl.max(0.05),
                });
            }
            for &(owner_id, hit_x, mass) in &landed_hits {
                if let Some(owner) = self.owners.get_mut(&owner_id) {
                    let ledge_y = owner.rect.top;
                    let hit_scale = resolve_scale_for_point(
                        &self.monitor_scales,
                        self.display_scale,
                        hit_x as f32,
                        ledge_y as f32,
                    );
                    deposit_clump_mass_and_relax_scaled(
                        owner,
                        hit_x,
                        mass,
                        self.config.auto_spawn,
                        hit_scale,
                    );
                    if self.detached.len() < 400 {
                        let splash_count = if mass >= 10 { 3 } else { 2 };
                        for s_idx in 0..splash_count {
                            let ttl = self.rng.range_f32(0.45, 0.78);
                            let side = if s_idx % 2 == 0 { -1.0 } else { 1.0 };
                            let splash_x = hit_x as f32 + self.rng.range_f32(-6.0, 6.0);
                            let splash_y = ledge_y as f32 - self.rng.range_f32(2.0, 7.0);
                            let mon_scale = resolve_scale_for_point(
                                &self.monitor_scales,
                                self.display_scale,
                                splash_x,
                                splash_y,
                            );
                            self.detached.push(DetachedFlake {
                                x: splash_x,
                                y: splash_y,
                                vx: side * self.rng.range_f32(14.0, 42.0),
                                vy: -self.rng.range_f32(8.0, 28.0),
                                radius: self.rng.range_f32(1.8, 3.0) * mon_scale,
                                sprite: if s_idx % 2 == 0 { 0 } else { 6 },
                                alpha: 205,
                                ttl,
                                max_ttl: ttl,
                            });
                        }
                    }
                }
            }
            self.scratch_landed_hits = landed_hits;
        }

        let snowfall_active = self.config.auto_spawn || !self.ambient.is_empty();
        self.icicles.step(
            dt,
            &self.monitors,
            snowfall_active,
            self.app_config.icicles_enabled,
            &mut self.rng,
        );

        if self.app_config.toys_enabled && self.app_config.taskbar_snow_enabled {
            self.scratch_span_masses.clear();
            for span in &self.taskbar_spans {
                let mass = self
                    .owners
                    .get(&span.owner)
                    .map(|owner| {
                        let start = (i64::from(span.x0) - i64::from(owner.rect.left))
                            .clamp(0, owner.cells.len() as i64)
                            as usize;
                        let end = (i64::from(span.x1) - i64::from(owner.rect.left))
                            .clamp(0, owner.cells.len() as i64)
                            as usize;
                        owner.cells[start..end].iter().map(|&h| u32::from(h)).sum()
                    })
                    .unwrap_or(0);
                self.scratch_span_masses.push(mass);
            }
            self.scratch_toy_spray.clear();
            let owners = &mut self.owners;
            let step_spans = ToyStepSpans {
                plow_spans: &self.taskbar_spans,
                snowman_spans: &self.snowman_spans,
                span_drift_masses: &self.scratch_span_masses,
            };
            self.toys.step_toys_with_clearance(
                dt,
                step_spans,
                |owner_id, x0, x1| {
                    let Some(owner) = owners.get_mut(&owner_id) else {
                        return 0;
                    };
                    let start = (i64::from(x0) - i64::from(owner.rect.left))
                        .clamp(0, owner.cells.len() as i64)
                        as usize;
                    let end = (i64::from(x1) - i64::from(owner.rect.left))
                        .clamp(0, owner.cells.len() as i64) as usize;
                    if start >= end {
                        return 0;
                    }
                    let mut cleared = 0u32;
                    for slot in &mut owner.cells[start..end] {
                        cleared = cleared.saturating_add(u32::from(*slot));
                        *slot = 0;
                    }
                    cleared
                },
                &mut self.rng,
                &mut self.scratch_toy_spray,
            );
            for p in self.scratch_toy_spray.drain(..) {
                self.detached.push(DetachedFlake {
                    x: p.x,
                    y: p.y,
                    vx: p.vx,
                    vy: p.vy,
                    radius: p.radius,
                    sprite: p.sprite,
                    alpha: p.alpha,
                    ttl: p.ttl,
                    max_ttl: p.max_ttl,
                });
            }
            if self.app_config.icicles_enabled
                && let Some((plow_rect, facing, p_scale)) = self.toys.active_plow_hit_rect()
            {
                let dir = match facing {
                    Facing::Right => 1.0,
                    Facing::Left => -1.0,
                };
                let _ = self.icicles.snap_icicles_in_rect(
                    plow_rect,
                    dir * 55.0 * p_scale,
                    -25.0 * p_scale,
                );
            }
        }

        self.rebuild_frame();
    }

    fn rebuild_snowman_spans(&mut self) {
        self.snowman_spans.clear();
        if !self.app_config.taskbar_snow_enabled {
            return;
        }
        let Some(scene) = self.last_effective_scene.as_ref() else {
            self.snowman_spans.extend_from_slice(&self.taskbar_spans);
            return;
        };
        let mut cuts = Vec::new();
        for &span in &self.taskbar_spans {
            let span_scale = span.resolved_scale(self.display_scale);
            let min_clearance = (48.0 * span_scale).round() as i32;
            let pad = (16.0 * span_scale).round() as i32;
            cuts.clear();
            for s in &scene.surfaces {
                if s.kind == SurfaceKind::AppWindow
                    && s.rect.bottom <= span.baseline_y
                    && span.baseline_y.saturating_sub(s.rect.bottom) < min_clearance
                {
                    let ca = s.rect.left.saturating_sub(pad);
                    let cb = s.rect.right.saturating_add(pad);
                    if cb > ca {
                        cuts.push((ca, cb));
                    }
                }
            }
            for (x0, x1) in subtract_intervals((span.x0, span.x1), &cuts) {
                if x1.saturating_sub(x0) >= toys::MIN_TOY_SPAN_WIDTH {
                    self.snowman_spans.push(TaskbarSurfaceSpan {
                        owner: span.owner,
                        x0,
                        x1,
                        baseline_y: span.baseline_y,
                        ui_scale_milli: span.ui_scale_milli,
                    });
                }
            }
        }
    }

    fn span_drift_mass(&self, span: TaskbarSurfaceSpan) -> u32 {
        self.owners
            .get(&span.owner)
            .map(|owner| {
                let start = (i64::from(span.x0) - i64::from(owner.rect.left))
                    .clamp(0, owner.cells.len() as i64) as usize;
                let end = (i64::from(span.x1) - i64::from(owner.rect.left))
                    .clamp(0, owner.cells.len() as i64) as usize;
                owner.cells[start..end].iter().map(|&h| u32::from(h)).sum()
            })
            .unwrap_or(0)
    }

    fn drift_cap_for_scale(&self, scale: f32) -> u8 {
        let base_1x = f32::from(self.config.max_drift_height) / self.display_scale.clamp(0.75, 2.5);
        (base_1x * scale.clamp(0.75, 2.5)).round().clamp(6.0, 44.0) as u8
    }

    fn max_scene_drift_limit(&self) -> u8 {
        let mut limit = self.config.max_drift_height;
        for &(_, ms) in &self.monitor_scales {
            limit = limit.max(self.drift_cap_for_scale(ms));
        }
        limit
    }

    fn rebuild_monitor_spawn_cache(&mut self) {
        self.cached_top_spawns.clear();
        self.cached_left_spawns.clear();
        self.cached_right_spawns.clear();

        for &m in &self.monitors {
            if m.is_empty() {
                continue;
            }
            let ms = self.monitor_scale(m).max(0.5);
            for (x0, x1) in exposed_top_segments(m, &self.monitors) {
                if x1 > x0 {
                    self.cached_top_spawns.push((m, ms, x0, x1));
                }
            }
            for (y0, y1) in exposed_windward_side_segments(m, &self.monitors, true) {
                if y1 > y0 {
                    self.cached_left_spawns.push((m, ms, y0, y1));
                }
            }
            for (y0, y1) in exposed_windward_side_segments(m, &self.monitors, false) {
                if y1 > y0 {
                    self.cached_right_spawns.push((m, ms, y0, y1));
                }
            }
        }
    }

    /// Returns the latest frame view for rendering.
    pub fn frame(&self) -> Frame<'_> {
        Frame {
            flakes: &self.frame_flakes,
            drifts: &self.frame_drifts,
            drift_contour: &self.frame_drift_contour,
            drift_overhangs: &self.frame_drift_overhangs,
            clumps: &self.frame_clumps,
            icicles: &self.frame_icicles,
            shards: &self.frame_shards,
            snowplows: &self.frame_snowplows,
            snowmen: &self.frame_snowmen,
            theme: self.app_config.theme,
            frost_vignette: self.app_config.frost_vignette,
            ui_scale: self.display_scale,
            wind: self.wind_field.effective_wind(),
        }
    }

    fn detach_owner_pile(
        owner: &OwnerPile,
        detached: &mut Vec<DetachedFlake>,
        rng: &mut SplitMix64,
        ttl: f32,
        paused: bool,
    ) {
        let mut cols = collect_non_zero_slice(owner.rect.left, &owner.cells);
        merge_columns(&mut cols, owner.jitter_stash.iter().copied());
        if !cols.is_empty() {
            cols.sort_unstable_by_key(|&(x, _)| x);
            Self::detach_columns(owner.rect.top, &cols, detached, rng, ttl, paused);
        }
    }

    fn detach_columns(
        top_y: i32,
        cols: &[(i32, u8)],
        detached: &mut Vec<DetachedFlake>,
        rng: &mut SplitMix64,
        ttl: f32,
        paused: bool,
    ) {
        let non_zero: usize = cols.iter().filter(|&&(_, h)| h > 0).count();
        if non_zero == 0 {
            return;
        }

        let stride = (non_zero / 64).max(1);
        let mut seen_non_zero = 0usize;
        let old_y = top_y as f32;

        for &(col_x, height) in cols {
            if height == 0 {
                continue;
            }
            if seen_non_zero.is_multiple_of(stride) {
                let (vx, vy) = if paused {
                    (0.0, 24.0)
                } else {
                    (rng.range_f32(-18.0, 18.0), rng.range_f32(10.0, 45.0))
                };
                detached.push(DetachedFlake {
                    x: col_x as f32,
                    y: old_y,
                    vx,
                    vy,
                    radius: (1.6 + f32::from(height) * 0.15).min(4.2),
                    sprite: (col_x.rem_euclid(4) as u8),
                    alpha: 230,
                    ttl,
                    max_ttl: ttl.max(0.05),
                });
            }
            seen_non_zero += 1;
        }
    }

    fn step_detached(&mut self, dt: f32) {
        let gravity = self.config.detach_gravity_px_per_sec;
        let auto_spawn = self.config.auto_spawn;
        let sim_time = self.sim_time;
        let wind_field = self.wind_field;
        let monitors = &self.monitors;
        let monitor_scales = &self.monitor_scales;
        let default_scale = self.display_scale;
        self.detached.retain_mut(|flake| {
            let mon_scale =
                resolve_scale_for_point(monitor_scales, default_scale, flake.x, flake.y);
            if auto_spawn {
                let target_vx =
                    wind_field.sample_vx(sim_time, flake.x, flake.y, DepthLayer::Mid) * mon_scale;
                flake.vx += (target_vx - flake.vx) * (2.6 * dt).min(1.0);
            }
            flake.vy += gravity * mon_scale * dt;
            flake.x += flake.vx * dt;
            flake.y += flake.vy * dt;
            flake.ttl -= dt;
            if flake.ttl <= 0.0
                || !is_flake_within_monitors(
                    flake.x,
                    flake.y,
                    monitor_scales,
                    default_scale,
                    monitors,
                )
            {
                return false;
            }
            let frac = (flake.ttl / flake.max_ttl).clamp(0.0, 1.0);
            flake.alpha = (230.0 * frac).round() as u8;
            true
        });
    }

    fn step_ambient(&mut self, dt: f32) {
        let auto_spawn = self.config.auto_spawn;
        let mut hits = std::mem::take(&mut self.scratch_hits);
        let mut respawns = std::mem::take(&mut self.scratch_respawns);
        let mut removals = std::mem::take(&mut self.scratch_removals);
        hits.clear();
        respawns.clear();
        removals.clear();

        for (idx, flake) in self.ambient.iter_mut().enumerate() {
            let prev_x = flake.x;
            let prev_y = flake.y;
            let sway = if flake.sway_amp > 0.0 {
                (self.sim_time * 1.4 + flake.sway_phase).sin() * flake.sway_amp
            } else {
                0.0
            };
            let wind_vx = if self.config.auto_spawn {
                self.wind_field
                    .sample_vx(self.sim_time, prev_x, prev_y, flake.depth)
            } else {
                0.0
            };
            let (wake_vx, wake_vy) = if self.app_config.cursor_brush_enabled {
                self.cursor_brush
                    .flake_wake_impulse(prev_x, prev_y, flake.depth)
            } else {
                (0.0, 0.0)
            };
            let flutter_vx = if auto_spawn {
                (flake.flutter_phase * 0.73 + flake.sway_phase).cos() * (flake.sway_amp * 0.62)
            } else {
                0.0
            };
            let flutter_y_scale = if auto_spawn {
                1.0 + 0.22 * flake.flutter_phase.sin()
            } else {
                1.0
            };
            let wind_vy = if auto_spawn {
                self.wind_field
                    .sample_vy(self.sim_time, prev_x, prev_y, flake.depth)
            } else {
                0.0
            };
            let mon_scale = if auto_spawn {
                resolve_scale_for_point(&self.monitor_scales, self.display_scale, prev_x, prev_y)
            } else {
                1.0
            };
            let eff_vx = flake.vx + (sway + flutter_vx + wind_vx) * mon_scale + wake_vx;
            let eff_vy = (flake.vy * flutter_y_scale + wind_vy).max(flake.vy * 0.25) * mon_scale;
            let next_x = prev_x + eff_vx * dt;
            let next_y = prev_y + (eff_vy + wake_vy) * dt;
            flake.rotation_rad =
                (flake.rotation_rad + flake.rot_speed * dt).rem_euclid(std::f32::consts::TAU);
            flake.flutter_phase =
                (flake.flutter_phase + dt * 2.2).rem_euclid(std::f32::consts::TAU);

            let mut best_hit: Option<(f32, usize, usize, f32)> = None;
            if !flake.pass_through && next_y > prev_y {
                let dy = next_y - prev_y;
                for (ledge_idx, ledge) in self.exposed_ledges.iter().enumerate() {
                    let owner_ref = self.owners.get(&ledge.owner);
                    if owner_ref.is_some_and(|owner| owner.moving) {
                        continue;
                    }
                    let crest_h = if auto_spawn {
                        owner_ref.map_or(0, |owner| {
                            let approx_x = (prev_x.floor() as i32).clamp(ledge.x0, ledge.x1 - 1);
                            let idx = (i64::from(approx_x) - i64::from(owner.rect.left))
                                .clamp(0, owner.cells.len().saturating_sub(1) as i64)
                                as usize;
                            owner
                                .cells
                                .get(idx)
                                .copied()
                                .unwrap_or(0)
                                .min(ledge.max_height)
                        })
                    } else {
                        0
                    };
                    let ledge_y = (ledge.y - i32::from(crest_h)) as f32;
                    if prev_y <= ledge_y && next_y >= ledge_y {
                        let t = ((ledge_y - prev_y) / dy).clamp(0.0, 1.0);
                        let cross_x = prev_x + t * (next_x - prev_x);
                        if cross_x >= ledge.x0 as f32 && cross_x < ledge.x1 as f32 {
                            let replace = match best_hit {
                                None => true,
                                Some((best_t, best_z, _, _)) => {
                                    t < best_t || (t == best_t && ledge.z_index < best_z)
                                }
                            };
                            if replace {
                                best_hit = Some((t, ledge.z_index, ledge_idx, cross_x));
                            }
                        }
                    }
                }
            }

            if let Some((_, _, ledge_idx, cross_x)) = best_hit {
                let ledge = self.exposed_ledges[ledge_idx];
                let raw_hit_x = (cross_x.floor() as i32).clamp(ledge.x0, ledge.x1 - 1);
                let wind_bias = if auto_spawn && self.wind_field.effective_wind().abs() >= 0.35 {
                    (self.wind_field.effective_wind() * 1.8).round() as i32
                } else {
                    0
                };
                let hit_x = raw_hit_x
                    .saturating_add(wind_bias)
                    .clamp(ledge.x0, ledge.x1 - 1);
                hits.push((ledge.owner, hit_x));
                if auto_spawn {
                    respawns.push(idx);
                } else {
                    removals.push(idx);
                }
                continue;
            }

            flake.x = next_x;
            flake.y = next_y;
            if self.monitor_scales.len() > 1
                && let Some(base) = flake.base_radius
            {
                let mon_scale = resolve_scale_for_point(
                    &self.monitor_scales,
                    self.display_scale,
                    next_x,
                    next_y,
                );
                flake.radius = base * (self.app_config.flake_size * mon_scale).clamp(0.5, 3.0);
            }

            if !is_flake_within_monitors(
                flake.x,
                flake.y,
                &self.monitor_scales,
                self.display_scale,
                &self.monitors,
            ) {
                if auto_spawn {
                    respawns.push(idx);
                } else {
                    removals.push(idx);
                }
            }
        }

        for &(owner_id, hit_x) in &hits {
            if let Some(owner) = self.owners.get_mut(&owner_id) {
                if auto_spawn {
                    let hit_scale = resolve_scale_for_point(
                        &self.monitor_scales,
                        self.display_scale,
                        hit_x as f32,
                        owner.rect.top as f32,
                    );
                    deposit_live_snow_pillow_scaled(owner, hit_x, hit_scale);
                } else {
                    deposit_and_relax(owner, hit_x);
                }
            }
        }

        for &idx in &respawns {
            if let Some(new_flake) = self.spawn_random_flake(false) {
                self.ambient[idx] = new_flake;
            }
        }

        for &idx in removals.iter().rev() {
            self.ambient.swap_remove(idx);
        }

        self.scratch_hits = hits;
        self.scratch_respawns = respawns;
        self.scratch_removals = removals;
    }

    fn sync_ambient_population(&mut self) {
        self.pending_density_sync = false;
        let target = self.target_flake_count();
        if self.ambient.len() > target {
            self.ambient.truncate(target);
            return;
        }
        while self.ambient.len() < target {
            if let Some(flake) = self.spawn_random_flake(true) {
                self.ambient.push(flake);
            } else {
                break;
            }
        }
    }

    fn target_flake_count(&self) -> usize {
        let logical_area: f64 = self
            .monitors
            .iter()
            .filter(|m| !m.is_empty())
            .map(|&m| {
                let s = f64::from(self.monitor_scale(m).max(0.5));
                (f64::from(m.width()) / s) * (f64::from(m.height()) / s)
            })
            .sum();
        if logical_area <= 0.0
            || !self.config.flakes_per_megapixel.is_finite()
            || self.config.flakes_per_megapixel <= 0.0
        {
            return 0;
        }
        let lo = self.config.min_flakes.min(self.config.max_flakes);
        let hi = self.config.min_flakes.max(self.config.max_flakes);
        let raw = ((logical_area / 1_000_000.0) * f64::from(self.config.flakes_per_megapixel))
            .round()
            .clamp(0.0, hi as f64) as usize;
        let base = raw.clamp(lo, hi);
        let scale = if self.runtime_density_scale.is_finite() {
            f64::from(self.runtime_density_scale.clamp(0.0, 1.0))
        } else {
            1.0
        };
        if (scale - 1.0).abs() <= f64::EPSILON {
            base
        } else if scale <= 0.0 {
            0
        } else {
            ((base as f64) * scale).round().clamp(0.0, base as f64) as usize
        }
    }

    fn spawn_random_flake(&mut self, random_y: bool) -> Option<AmbientFlake> {
        let depth = pick_depth_layer(self.rng.next_f32());
        let profile = profile_for_layer(depth);
        let speed_jitter = self.rng.range_f32(0.85, 1.15);
        let vy = self.config.gravity_px_per_sec * profile.speed_scale * speed_jitter;
        let base_radius = profile.sample_radius(self.rng.next_f32());

        let (x, y, radius) = if random_y {
            let mut total_logical_area = 0.0f64;
            let mut weighted: Vec<(Rect, f32, f64)> = Vec::with_capacity(self.monitors.len());
            for &m in &self.monitors {
                if !m.is_empty() {
                    let ms = self.monitor_scale(m).max(0.5);
                    let area = (f64::from(m.width()) / f64::from(ms))
                        * (f64::from(m.height()) / f64::from(ms));
                    if area > 0.0 {
                        total_logical_area += area;
                        weighted.push((m, ms, total_logical_area));
                    }
                }
            }
            if total_logical_area <= 0.0 || weighted.is_empty() {
                return None;
            }
            let pick = f64::from(self.rng.next_f32()) * total_logical_area;
            let (monitor, mon_scale, _) = weighted
                .iter()
                .copied()
                .find(|&(_, _, prefix)| pick < prefix)
                .unwrap_or(weighted[0]);
            let sx = self
                .rng
                .range_f32(monitor.left as f32, monitor.right as f32);
            let sy = self
                .rng
                .range_f32(monitor.top as f32, monitor.bottom as f32);
            let r = base_radius * (self.app_config.flake_size * mon_scale).clamp(0.5, 3.0);
            (sx, sy, r)
        } else {
            let approx_vx = self.wind_field.representative_vx(depth);
            let allow_side = approx_vx.abs() >= 14.0;
            let blowing_right = approx_vx > 0.0;
            let top_rate = f64::from(vy.max(10.0));
            let side_rate = f64::from(approx_vx.abs());
            let side_spawns = if allow_side {
                if blowing_right {
                    self.cached_left_spawns.as_slice()
                } else {
                    self.cached_right_spawns.as_slice()
                }
            } else {
                &[]
            };

            let mut total_flux = 0.0f64;
            for &(_, ms, x0, x1) in &self.cached_top_spawns {
                total_flux += (f64::from(x1 - x0) / f64::from(ms)) * top_rate;
            }
            for &(_, ms, y0, y1) in side_spawns {
                total_flux += (f64::from(y1 - y0) / f64::from(ms)) * side_rate;
            }

            if total_flux <= 0.0 {
                return None;
            }
            let pick = f64::from(self.rng.next_f32()) * total_flux;
            let mut acc = 0.0f64;
            let mut picked: Option<(Rect, f32, i32, i32, bool)> = None;
            for &(monitor, ms, x0, x1) in &self.cached_top_spawns {
                acc += (f64::from(x1 - x0) / f64::from(ms)) * top_rate;
                if pick < acc {
                    picked = Some((monitor, ms, x0, x1, false));
                    break;
                }
            }
            if picked.is_none() {
                for &(monitor, ms, y0, y1) in side_spawns {
                    acc += (f64::from(y1 - y0) / f64::from(ms)) * side_rate;
                    if pick < acc {
                        picked = Some((monitor, ms, y0, y1, true));
                        break;
                    }
                }
            }
            let (chosen_monitor, chosen_scale, seg_start, seg_end, is_side) =
                picked.or_else(|| {
                    self.cached_top_spawns
                        .first()
                        .copied()
                        .map(|(m, ms, a, b)| (m, ms, a, b, false))
                        .or_else(|| {
                            side_spawns
                                .first()
                                .copied()
                                .map(|(m, ms, a, b)| (m, ms, a, b, true))
                        })
                })?;

            let r = base_radius * (self.app_config.flake_size * chosen_scale).clamp(0.5, 3.0);
            if is_side {
                let edge_pad = 14.0 * chosen_scale;
                let offset = (r + self.rng.range_f32(1.0, 2.5)).min(edge_pad - 0.5);
                let sx = if blowing_right {
                    chosen_monitor.left as f32 - offset
                } else {
                    chosen_monitor.right as f32 + offset
                };
                let sy = self.rng.range_f32(seg_start as f32, seg_end as f32);
                (sx, sy, r)
            } else {
                let sx = self.rng.range_f32(seg_start as f32, seg_end as f32);
                let sy =
                    chosen_monitor.top as f32 - (r + self.rng.range_f32(2.0, 20.0) * chosen_scale);
                (sx, sy, r)
            }
        };
        let vx = self.rng.range_f32(-10.0, 10.0);
        let sway_phase = self.rng.range_f32(0.0, std::f32::consts::TAU);
        let sway_amp = self.rng.range_f32(6.0, 18.0) * profile.wind_sensitivity;
        const NEAR_SPRITES: [u8; 8] = [0, 0, 0, 0, 6, 6, 6, 5];
        const MID_SPRITES: [u8; 8] = [1, 2, 3, 4, 5, 7, 1, 6];
        const FAR_SPRITES: [u8; 4] = [0, 3, 0, 6];
        let sprite = match depth {
            DepthLayer::Near => NEAR_SPRITES[(self.rng.next_u64() & 7) as usize],
            DepthLayer::Mid => MID_SPRITES[(self.rng.next_u64() & 7) as usize],
            DepthLayer::Far => FAR_SPRITES[(self.rng.next_u64() & 3) as usize],
        };
        let raw_alpha = profile.sample_alpha(self.rng.next_f32());
        let alpha = match depth {
            DepthLayer::Near => ((u16::from(raw_alpha) * 82) / 100).clamp(172, 224) as u8,
            DepthLayer::Mid | DepthLayer::Far => raw_alpha,
        };
        let pass_through = self.rng.next_f32() < profile.pass_through_prob;
        let rotation_rad = self.rng.range_f32(0.0, std::f32::consts::TAU);
        let rot_speed = self.rng.range_f32(-0.9, 0.9);
        let flutter_phase = self.rng.range_f32(0.0, std::f32::consts::TAU);

        Some(AmbientFlake {
            x,
            y,
            vx,
            vy,
            sway_phase,
            sway_amp,
            radius,
            base_radius: Some(base_radius),
            sprite,
            alpha,
            pass_through,
            depth,
            rotation_rad,
            rot_speed,
            flutter_phase,
        })
    }

    fn rescale_ambient_radii(&mut self) {
        let flake_size = self.app_config.flake_size;
        for flake in &mut self.ambient {
            if let Some(base) = flake.base_radius {
                let mon_scale = resolve_scale_for_point(
                    &self.monitor_scales,
                    self.display_scale,
                    flake.x,
                    flake.y,
                );
                let size_scale = (flake_size * mon_scale).clamp(0.5, 3.0);
                flake.radius = base * size_scale;
            }
        }
    }

    fn refresh_ledges_and_caps(&mut self) {
        let Some(scene) = &self.last_effective_scene else {
            let max_limit = self.config.max_drift_height;
            for owner in self.owners.values_mut() {
                for (cell, cap) in owner.cells.iter_mut().zip(owner.caps.iter_mut()) {
                    *cap = (*cap).min(max_limit);
                    if *cell > *cap {
                        *cell = *cap;
                    }
                }
            }
            return;
        };

        self.exposed_ledges = compute_exposed_ledges_scaled(
            scene,
            self.max_scene_drift_limit(),
            &self.monitor_scales,
            self.display_scale,
        );
        self.taskbar_spans.clear();
        if self.app_config.taskbar_snow_enabled {
            for ledge in &self.exposed_ledges {
                let is_taskbar_surface = scene.surfaces.iter().any(|s| {
                    s.id == ledge.owner
                        && matches!(s.kind, SurfaceKind::Taskbar | SurfaceKind::MonitorBottom)
                });
                if is_taskbar_surface {
                    let mid_x = (i64::from(ledge.x0) + i64::from(ledge.x1)) as f32 * 0.5;
                    let span_scale = resolve_scale_for_point(
                        &self.monitor_scales,
                        self.display_scale,
                        mid_x,
                        ledge.y.saturating_sub(1) as f32,
                    );
                    self.taskbar_spans.push(TaskbarSurfaceSpan::with_scale(
                        ledge.owner,
                        ledge.x0,
                        ledge.x1,
                        ledge.y,
                        span_scale,
                    ));
                }
            }
        }

        for owner in self.owners.values_mut() {
            owner.caps.fill(0);
        }
        for ledge in &self.exposed_ledges {
            let mid_x = (i64::from(ledge.x0) + i64::from(ledge.x1)) as f32 * 0.5;
            let ledge_scale = resolve_scale_for_point(
                &self.monitor_scales,
                self.display_scale,
                mid_x,
                ledge.y.saturating_sub(1) as f32,
            );
            let cap_limit = self.drift_cap_for_scale(ledge_scale);
            if let Some(owner) = self.owners.get_mut(&ledge.owner) {
                let start = (i64::from(ledge.x0) - i64::from(owner.rect.left))
                    .clamp(0, owner.caps.len() as i64) as usize;
                let end = (i64::from(ledge.x1) - i64::from(owner.rect.left))
                    .clamp(0, owner.caps.len() as i64) as usize;
                let cap = cap_limit.min(ledge.max_height);
                for slot in &mut owner.caps[start..end] {
                    *slot = cap;
                }
            }
        }
        for owner in self.owners.values_mut() {
            for (cell, &cap) in owner.cells.iter_mut().zip(owner.caps.iter()) {
                if *cell > cap {
                    *cell = cap;
                }
            }
        }
    }

    fn relax_active_drifts(&mut self) {
        for owner in self.owners.values_mut() {
            let width = owner.cells.len();
            if owner.moving || width < 2 || owner.caps.len() != width {
                continue;
            }
            if owner.cells.iter().all(|&h| h == 0) {
                continue;
            }
            let mut idx = 0usize;
            while idx < width {
                if owner.caps[idx] == 0 {
                    idx += 1;
                    continue;
                }
                let run_start = idx;
                while idx < width && owner.caps[idx] > 0 {
                    idx += 1;
                }
                let run_end = idx;
                if run_end - run_start < 2 {
                    continue;
                }
                for _ in 0..2 {
                    relax_repose_pass(&mut owner.cells, &owner.caps, run_start, run_end);
                    relax_curvature_and_peaks(&mut owner.cells, &owner.caps, run_start, run_end);
                    relax_repose_pass(&mut owner.cells, &owner.caps, run_start, run_end);
                }

                // 6px rounded-corner edge taper at AppWindow outer left/right corners.
                if owner.kind == SurfaceKind::AppWindow && width >= 16 {
                    for pos in run_start..run_end {
                        let dist_from_edge = pos.min(width - 1 - pos);
                        if dist_from_edge >= 6 {
                            continue;
                        }
                        let corner_cap =
                            ((u16::from(owner.caps[pos]) * (dist_from_edge as u16 + 1)) / 7) as u8;
                        if owner.cells[pos] > corner_cap {
                            owner.cells[pos] -= 1;
                            if pos < 6 {
                                let inward = pos + 1;
                                if inward < run_end && owner.cells[inward] < owner.caps[inward] {
                                    owner.cells[inward] += 1;
                                }
                            } else {
                                let inward = pos.saturating_sub(1);
                                if pos > run_start && owner.cells[inward] < owner.caps[inward] {
                                    owner.cells[inward] += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn melt_active_drifts(&mut self) {
        let mut owner_ids = std::mem::take(&mut self.scratch_owner_ids);
        owner_ids.clear();
        owner_ids.extend(self.owners.iter().filter_map(|(&id, owner)| {
            (!owner.moving && !owner.cells.is_empty() && owner.cells.iter().any(|&h| h > 0))
                .then_some(id)
        }));
        if owner_ids.is_empty() {
            self.scratch_owner_ids = owner_ids;
            return;
        }
        owner_ids.sort_unstable();
        for &owner_id in &owner_ids {
            let Some(owner) = self.owners.get_mut(&owner_id) else {
                continue;
            };
            let len = owner.cells.len();
            if len == 0 || owner.caps.len() != len {
                continue;
            }
            let probe = self.rng.range_usize(len);
            let lo = probe.saturating_sub(6);
            let hi = (probe + 7).min(len);
            let mut best: Option<(usize, u8)> = None;
            for (idx, (&h, &cap)) in owner.cells[lo..hi]
                .iter()
                .zip(owner.caps[lo..hi].iter())
                .enumerate()
            {
                if h > 0 && cap > 0 && best.is_none_or(|(_, bh)| h > bh) {
                    best = Some((lo + idx, h));
                }
            }
            if let Some((idx, h)) = best {
                owner.cells[idx] = h - 1;
            }
        }
        self.scratch_owner_ids = owner_ids;
    }

    fn rebuild_frame(&mut self) {
        self.frame_flakes.clear();
        self.frame_flakes
            .reserve(self.ambient.len() + self.detached.len());

        for flake in &self.ambient {
            self.frame_flakes.push(Flake {
                x: flake.x,
                y: flake.y,
                radius: flake.radius,
                sprite: flake.sprite,
                alpha: flake.alpha,
                depth: flake.depth,
                rotation_rad: flake.rotation_rad,
                flutter_phase_rad: flake.flutter_phase,
            });
        }
        for flake in &self.detached {
            self.frame_flakes.push(Flake::basic(
                flake.x,
                flake.y,
                flake.radius,
                flake.sprite,
                flake.alpha,
            ));
        }

        self.cascade.fill_frame_clumps(&mut self.frame_clumps);
        self.icicles
            .fill_frame(&mut self.frame_icicles, &mut self.frame_shards);
        self.toys
            .fill_frame(&mut self.frame_snowplows, &mut self.frame_snowmen);

        self.frame_drifts.clear();
        self.frame_drift_contour.clear();
        self.frame_drift_overhangs.clear();
        let scene_ref = self.last_effective_scene.as_ref();
        let mut owner_ids = std::mem::take(&mut self.scratch_owner_order);
        owner_ids.clear();
        owner_ids.extend(self.owners.keys().copied().map(|id| {
            let z_idx = scene_ref
                .and_then(|scene| scene.surfaces.iter().position(|s| s.id == id))
                .unwrap_or(usize::MAX);
            (z_idx, id)
        }));
        // Sort back-to-front so frontmost drifts render last.
        owner_ids.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        for &(owner_z_idx, owner_id) in &owner_ids {
            let owner = &self.owners[&owner_id];
            if owner.cells.is_empty() {
                continue;
            }
            let y = owner.rect.top;
            let left = owner.rect.left;
            let mut run_start: Option<usize> = None;

            for (i, &height) in owner.cells.iter().enumerate() {
                if height > 0 {
                    if run_start.is_none() {
                        run_start = Some(i);
                    }
                } else if let Some(start) = run_start.take() {
                    let contour_start = self.frame_drift_contour.len() as u32;
                    let contour_len = (i - start) as u32;
                    let seg_x0 = left + start as i32;
                    let seg_x1 = left + i as i32;
                    self.frame_drift_contour
                        .extend_from_slice(&owner.cells[start..i]);
                    self.frame_drifts.push(DriftSegment {
                        owner: owner_id,
                        x0: seg_x0,
                        y,
                        contour_start,
                        contour_len,
                    });
                    self.frame_drift_overhangs.push(segment_overhang_drop(
                        scene_ref,
                        owner.kind,
                        owner_z_idx,
                        seg_x0,
                        seg_x1,
                        y,
                    ));
                }
            }

            if let Some(start) = run_start {
                let contour_start = self.frame_drift_contour.len() as u32;
                let contour_len = (owner.cells.len() - start) as u32;
                let seg_x0 = left + start as i32;
                let seg_x1 = left + owner.cells.len() as i32;
                self.frame_drift_contour
                    .extend_from_slice(&owner.cells[start..]);
                self.frame_drifts.push(DriftSegment {
                    owner: owner_id,
                    x0: seg_x0,
                    y,
                    contour_start,
                    contour_len,
                });
                self.frame_drift_overhangs.push(segment_overhang_drop(
                    scene_ref,
                    owner.kind,
                    owner_z_idx,
                    seg_x0,
                    seg_x1,
                    y,
                ));
            }
        }
        self.scratch_owner_order = owner_ids;
    }
}

fn segment_overhang_drop(
    scene: Option<&Scene>,
    owner_kind: SurfaceKind,
    owner_z_idx: usize,
    seg_x0: i32,
    seg_x1: i32,
    y: i32,
) -> u8 {
    if owner_kind == SurfaceKind::MonitorBottom {
        return 0;
    }
    let mut max_drop = 4u8;
    if let Some(scene) = scene {
        let drop_bottom = i64::from(y) + 4;
        for (front_z_idx, front) in scene.surfaces.iter().enumerate() {
            if front_z_idx >= owner_z_idx {
                break;
            }
            if front.rect.is_empty() || front.rect.right <= seg_x0 || front.rect.left >= seg_x1 {
                continue;
            }
            if i64::from(front.rect.bottom) > i64::from(y)
                && i64::from(front.rect.top) < drop_bottom
            {
                let gap = (i64::from(front.rect.top) - i64::from(y)).clamp(0, 4) as u8;
                max_drop = max_drop.min(gap);
                if max_drop == 0 {
                    break;
                }
            }
        }
    }
    max_drop
}

fn subtract_intervals(base: (i32, i32), cuts: &[(i32, i32)]) -> Vec<(i32, i32)> {
    if base.1 <= base.0 {
        return Vec::new();
    }
    let mut intervals = vec![base];
    for &(cut_a, cut_b) in cuts {
        if cut_b <= cut_a {
            continue;
        }
        let mut next = Vec::with_capacity(intervals.len() + 1);
        for (a, b) in intervals {
            if cut_b <= a || cut_a >= b {
                next.push((a, b));
            } else {
                if cut_a > a {
                    next.push((a, cut_a));
                }
                if cut_b < b {
                    next.push((cut_b, b));
                }
            }
        }
        intervals = next;
        if intervals.is_empty() {
            break;
        }
    }
    intervals
}

fn exposed_top_segments(monitor: Rect, monitors: &[Rect]) -> Vec<(i32, i32)> {
    let mut cuts = Vec::new();
    for &other in monitors {
        if other.is_empty() || other == monitor {
            continue;
        }
        if other.top < monitor.top && other.bottom >= monitor.top - 4 && other.top < monitor.bottom
        {
            let ca = other.left.max(monitor.left);
            let cb = other.right.min(monitor.right);
            if cb > ca {
                cuts.push((ca, cb));
            }
        }
    }
    subtract_intervals((monitor.left, monitor.right), &cuts)
}

fn exposed_windward_side_segments(
    monitor: Rect,
    monitors: &[Rect],
    blowing_right: bool,
) -> Vec<(i32, i32)> {
    let mut cuts = Vec::new();
    for &other in monitors {
        if other.is_empty() || other == monitor {
            continue;
        }
        let adjacent = if blowing_right {
            other.left < monitor.left
                && other.right >= monitor.left - 4
                && other.left < monitor.right
        } else {
            other.right > monitor.right
                && other.left <= monitor.right + 4
                && other.right > monitor.left
        };
        if adjacent {
            let ca = other.top.max(monitor.top);
            let cb = other.bottom.min(monitor.bottom);
            if cb > ca {
                cuts.push((ca, cb));
            }
        }
    }
    subtract_intervals((monitor.top, monitor.bottom), &cuts)
}

fn is_flake_within_monitors(
    x: f32,
    y: f32,
    monitor_scales: &[(Rect, f32)],
    default_scale: f32,
    monitors: &[Rect],
) -> bool {
    let mut has_non_empty = false;
    let mut column_limit: Option<f32> = None;
    let mut near_edge_limit: Option<f32> = None;

    for &m in monitors {
        if m.is_empty() {
            continue;
        }
        has_non_empty = true;
        let cx = m.left as f32 + (m.width() as f32) * 0.5;
        let cy = m.top as f32 + (m.height() as f32) * 0.5;
        let ms = resolve_scale_for_point(monitor_scales, default_scale, cx, cy).max(1.0);
        let edge_pad = 14.0 * ms;
        let bottom_limit = m.bottom as f32 + 12.0 * ms;
        if x >= m.left as f32 && x < m.right as f32 {
            column_limit = Some(column_limit.map_or(bottom_limit, |b| b.max(bottom_limit)));
        } else if x >= m.left as f32 - edge_pad && x < m.right as f32 + edge_pad {
            near_edge_limit = Some(near_edge_limit.map_or(bottom_limit, |b| b.max(bottom_limit)));
        }
    }

    if !has_non_empty {
        return true;
    }
    if let Some(limit) = column_limit.or(near_edge_limit) {
        y <= limit
    } else {
        // Outside all monitor columns and edge margins (e.g. horizontal monitor gap).
        false
    }
}

fn collect_non_zero_slice(start_x: i32, cells: &[u8]) -> Vec<(i32, u8)> {
    cells
        .iter()
        .enumerate()
        .filter_map(|(i, &h)| (h > 0).then_some((start_x + i as i32, h)))
        .collect()
}

fn merge_columns(dst: &mut Vec<(i32, u8)>, cols: impl IntoIterator<Item = (i32, u8)>) {
    for (sx, h) in cols {
        if h == 0 {
            continue;
        }
        if let Some(existing) = dst.iter_mut().find(|(x, _)| *x == sx) {
            existing.1 = existing.1.max(h);
        } else {
            dst.push((sx, h));
        }
    }
}

struct JitterShiftResult {
    cells: Vec<u8>,
    stash: Vec<(i32, u8)>,
    trimmed: Vec<(i32, u8)>,
}

fn shift_cells_for_jitter(
    cells: &[u8],
    stash: &[(i32, u8)],
    old_left: i32,
    new_left: i32,
    new_width: usize,
) -> JitterShiftResult {
    let mut shifted = vec![0u8; new_width];
    let mut new_stash: Vec<(i32, u8)> = Vec::new();
    let mut trimmed: Vec<(i32, u8)> = Vec::new();
    let new_left_64 = i64::from(new_left);
    let new_right_64 = new_left_64 + new_width as i64;
    let allow_right_stash = new_width >= cells.len();

    let mut push_cell = |sx_64: i64, h: u8| {
        if h == 0 {
            return;
        }
        let rel = sx_64 - new_left_64;
        if rel >= 0 && rel < new_width as i64 {
            let idx = rel as usize;
            shifted[idx] = shifted[idx].max(h);
        } else if (sx_64 == new_left_64 - 1 || (sx_64 == new_right_64 && allow_right_stash))
            && let Ok(sx) = i32::try_from(sx_64)
        {
            if let Some(existing) = new_stash.iter_mut().find(|(x, _)| *x == sx) {
                existing.1 = existing.1.max(h);
            } else {
                new_stash.push((sx, h));
            }
        } else if let Ok(sx) = i32::try_from(sx_64) {
            if let Some(existing) = trimmed.iter_mut().find(|(x, _)| *x == sx) {
                existing.1 = existing.1.max(h);
            } else {
                trimmed.push((sx, h));
            }
        }
    };

    for (old_idx, &h) in cells.iter().enumerate() {
        push_cell(i64::from(old_left) + old_idx as i64, h);
    }
    for &(sx, h) in stash {
        push_cell(i64::from(sx), h);
    }

    trimmed.sort_unstable_by_key(|&(x, _)| x);
    JitterShiftResult {
        cells: shifted,
        stash: new_stash,
        trimmed,
    }
}

fn reconcile_jitter_stash_on_resize(
    cells: &mut Vec<u8>,
    stash: &mut Vec<(i32, u8)>,
    left: i32,
    old_width: usize,
    new_width: usize,
) -> Vec<(i32, u8)> {
    cells.resize(new_width, 0);
    if new_width == old_width {
        return Vec::new();
    }
    let left_64 = i64::from(left);
    let new_right_64 = left_64 + new_width as i64;
    let mut pruned = Vec::new();
    if new_width > old_width {
        stash.retain(|&(sx, h)| {
            let rel = i64::from(sx) - left_64;
            if rel >= 0 && rel < new_width as i64 {
                let idx = rel as usize;
                cells[idx] = cells[idx].max(h);
                false
            } else {
                true
            }
        });
    } else {
        let mut kept = Vec::with_capacity(stash.len());
        for &(sx, h) in stash.iter() {
            if i64::from(sx) < new_right_64 {
                kept.push((sx, h));
            } else if h > 0 {
                pruned.push((sx, h));
            }
        }
        *stash = kept;
    }
    pruned
}

const STATIC_PUFF: [(isize, u8); 5] = [(0, 3), (-1, 2), (1, 2), (-2, 1), (2, 1)];
const PILLOW_PUFF: [(isize, u8); 23] = [
    (0, 3),
    (-1, 3),
    (1, 3),
    (-2, 3),
    (2, 3),
    (-3, 2),
    (3, 2),
    (-4, 2),
    (4, 2),
    (-5, 2),
    (5, 2),
    (-6, 1),
    (6, 1),
    (-7, 1),
    (7, 1),
    (-8, 1),
    (8, 1),
    (-9, 1),
    (9, 1),
    (-10, 1),
    (10, 1),
    (-11, 1),
    (11, 1),
];

fn deposit_and_relax(owner: &mut OwnerPile, hit_x: i32) {
    deposit_profile_and_relax(owner, hit_x, &STATIC_PUFF, 10, 3, false);
}

#[cfg(test)]
fn deposit_live_snow_pillow(owner: &mut OwnerPile, hit_x: i32) {
    deposit_live_snow_pillow_scaled(owner, hit_x, 1.0);
}

fn deposit_live_snow_pillow_scaled(owner: &mut OwnerPile, hit_x: i32, scale: f32) {
    let s = if scale.is_finite() {
        scale.clamp(0.75, 2.5)
    } else {
        1.0
    };
    if (s - 1.0).abs() <= 0.05 {
        deposit_profile_and_relax(owner, hit_x, &PILLOW_PUFF, 34, 8, true);
        return;
    }

    let relax_radius = (34.0 * s).round().clamp(24.0, 96.0) as usize;
    let Some((center, run_start, run_end)) =
        find_contiguous_exposed_run(owner, hit_x, relax_radius)
    else {
        return;
    };

    let half_w = (11.0 * s).round().clamp(8.0, 28.0) as isize;
    for offset in -half_w..=half_w {
        let pos = center as isize + offset;
        if pos >= run_start as isize && pos < run_end as isize {
            let d = (offset as f32).abs() / s;
            let base = if d <= 2.2 {
                3.0
            } else if d <= 5.2 {
                2.0
            } else if d <= 11.2 {
                1.0
            } else {
                0.0
            };
            if base <= 0.0 {
                continue;
            }
            let amount = (base * s).round().max(1.0).clamp(1.0, 12.0) as u8;
            let idx = pos as usize;
            let cap = owner.caps[idx];
            owner.cells[idx] = owner.cells[idx].saturating_add(amount).min(cap);
        }
    }

    relax_exposed_window(owner, center, run_start, run_end, relax_radius, 8, true);
}

fn find_contiguous_exposed_run(
    owner: &OwnerPile,
    hit_x: i32,
    relax_radius: usize,
) -> Option<(usize, usize, usize)> {
    if owner.cells.is_empty() || owner.cells.len() != owner.caps.len() {
        return None;
    }
    let hit_rel = i64::from(hit_x) - i64::from(owner.rect.left);
    if hit_rel < 0 || hit_rel >= owner.cells.len() as i64 {
        return None;
    }
    let center = hit_rel as usize;
    if owner.caps[center] == 0 {
        return None;
    }

    let min_scan = center.saturating_sub(relax_radius);
    let max_scan = (center + relax_radius + 1).min(owner.caps.len());
    let mut run_start = center;
    while run_start > min_scan && owner.caps[run_start - 1] > 0 {
        run_start -= 1;
    }
    let mut run_end = center + 1;
    while run_end < max_scan && owner.caps[run_end] > 0 {
        run_end += 1;
    }
    Some((center, run_start, run_end))
}

fn relax_exposed_window(
    owner: &mut OwnerPile,
    center: usize,
    run_start: usize,
    run_end: usize,
    relax_radius: usize,
    relax_passes: usize,
    smooth_curvature: bool,
) {
    let relax_start = center.saturating_sub(relax_radius).max(run_start);
    let relax_end = (center + relax_radius + 1).min(run_end);
    if relax_end.saturating_sub(relax_start) < 2 {
        return;
    }

    for _ in 0..relax_passes {
        relax_repose_pass(&mut owner.cells, &owner.caps, relax_start, relax_end);
        if smooth_curvature {
            relax_curvature_and_peaks(&mut owner.cells, &owner.caps, relax_start, relax_end);
            relax_repose_pass(&mut owner.cells, &owner.caps, relax_start, relax_end);
        }
    }
}

fn deposit_clump_mass_and_relax_scaled(
    owner: &mut OwnerPile,
    hit_x: i32,
    mass: u32,
    smooth_curvature: bool,
    scale: f32,
) {
    if mass == 0 {
        return;
    }
    let s = if scale.is_finite() {
        scale.clamp(0.75, 2.5)
    } else {
        1.0
    };
    let (profile, base_radius, relax_passes): (&[(isize, u8)], usize, usize) = if smooth_curvature {
        (&PILLOW_PUFF, 28, 5)
    } else {
        (&STATIC_PUFF, 10, 3)
    };
    let relax_radius = if smooth_curvature && (s - 1.0).abs() > 0.05 {
        ((base_radius as f32) * s).round().clamp(20.0, 80.0) as usize
    } else {
        base_radius
    };
    let Some((center, run_start, run_end)) =
        find_contiguous_exposed_run(owner, hit_x, relax_radius)
    else {
        return;
    };

    let mut remaining = mass;
    while remaining > 0 {
        let mut added_any = false;
        for &(offset, step_weight) in profile {
            if remaining == 0 {
                break;
            }
            let pos = center as isize + offset;
            if pos >= run_start as isize && pos < run_end as isize {
                let idx = pos as usize;
                let cap = owner.caps[idx];
                let room = cap.saturating_sub(owner.cells[idx]);
                if room > 0 {
                    let want = u32::from(step_weight).min(remaining).min(u32::from(room)) as u8;
                    if want > 0 {
                        owner.cells[idx] += want;
                        remaining -= u32::from(want);
                        added_any = true;
                    }
                }
            }
        }
        if !added_any {
            break;
        }
    }

    relax_exposed_window(
        owner,
        center,
        run_start,
        run_end,
        relax_radius,
        relax_passes,
        smooth_curvature,
    );
}

fn deposit_profile_and_relax(
    owner: &mut OwnerPile,
    hit_x: i32,
    profile: &[(isize, u8)],
    relax_radius: usize,
    relax_passes: usize,
    smooth_curvature: bool,
) {
    let Some((center, run_start, run_end)) =
        find_contiguous_exposed_run(owner, hit_x, relax_radius)
    else {
        return;
    };

    for &(offset, amount) in profile {
        let pos = center as isize + offset;
        if pos >= run_start as isize && pos < run_end as isize {
            let idx = pos as usize;
            let cap = owner.caps[idx];
            owner.cells[idx] = owner.cells[idx].saturating_add(amount).min(cap);
        }
    }

    relax_exposed_window(
        owner,
        center,
        run_start,
        run_end,
        relax_radius,
        relax_passes,
        smooth_curvature,
    );
}

fn relax_repose_pass(cells: &mut [u8], caps: &[u8], start: usize, end: usize) {
    if end.saturating_sub(start) < 2 {
        return;
    }
    for idx in start..(end - 1) {
        let next_idx = idx + 1;
        let left_h = cells[idx];
        let right_h = cells[next_idx];
        let left_cap = caps[idx];
        let right_cap = caps[next_idx];
        if left_h >= right_h.saturating_add(2) && right_h < right_cap {
            cells[idx] = left_h - 1;
            cells[next_idx] = right_h + 1;
        } else if right_h >= left_h.saturating_add(2) && left_h < left_cap {
            cells[next_idx] = right_h - 1;
            cells[idx] = left_h + 1;
        }
    }
}

fn relax_curvature_and_peaks(cells: &mut [u8], caps: &[u8], start: usize, end: usize) {
    if end.saturating_sub(start) < 3 {
        return;
    }
    // Bidirectional 2-step curvature leveling softens 45-degree slopes into gentle mounds.
    for idx in start..(end - 2) {
        let far = idx + 2;
        let left_h = cells[idx];
        let mid_h = cells[idx + 1];
        let right_h = cells[far];
        if left_h >= right_h.saturating_add(2) && left_h > mid_h && right_h < caps[far] {
            cells[idx] = left_h - 1;
            cells[far] = right_h + 1;
        } else if right_h >= left_h.saturating_add(2) && right_h > mid_h && left_h < caps[idx] {
            cells[far] = right_h - 1;
            cells[idx] = left_h + 1;
        }
    }
    for idx in (start..(end - 2)).rev() {
        let far = idx + 2;
        let left_h = cells[idx];
        let mid_h = cells[idx + 1];
        let right_h = cells[far];
        if left_h >= right_h.saturating_add(2) && left_h > mid_h && right_h < caps[far] {
            cells[idx] = left_h - 1;
            cells[far] = right_h + 1;
        } else if right_h >= left_h.saturating_add(2) && right_h > mid_h && left_h < caps[idx] {
            cells[far] = right_h - 1;
            cells[idx] = left_h + 1;
        }
    }
    // Peak-rounding pass softens isolated 1px spike tips.
    for idx in (start + 1)..(end - 1) {
        let h = cells[idx];
        let left_h = cells[idx - 1];
        let right_h = cells[idx + 1];
        if h > left_h && h > right_h {
            let left_ok = left_h < caps[idx - 1];
            let right_ok = right_h < caps[idx + 1];
            if left_ok && (!right_ok || left_h <= right_h) {
                cells[idx] = h - 1;
                cells[idx - 1] = left_h + 1;
            } else if right_ok {
                cells[idx] = h - 1;
                cells[idx + 1] = right_h + 1;
            }
        }
    }
    // Bidirectional 3-step gentle-slope leveling broadens domes smoothly.
    if end.saturating_sub(start) >= 4 {
        for idx in start..(end - 3) {
            let far = idx + 3;
            let left_h = cells[idx];
            let mid1_h = cells[idx + 1];
            let mid2_h = cells[idx + 2];
            let right_h = cells[far];
            if left_h >= right_h.saturating_add(2)
                && left_h >= mid1_h
                && mid1_h >= mid2_h
                && right_h < caps[far]
            {
                cells[idx] = left_h - 1;
                cells[far] = right_h + 1;
            } else if right_h >= left_h.saturating_add(2)
                && right_h >= mid2_h
                && mid2_h >= mid1_h
                && left_h < caps[idx]
            {
                cells[far] = right_h - 1;
                cells[idx] = left_h + 1;
            }
        }
        for idx in (start..(end - 3)).rev() {
            let far = idx + 3;
            let left_h = cells[idx];
            let mid1_h = cells[idx + 1];
            let mid2_h = cells[idx + 2];
            let right_h = cells[far];
            if left_h >= right_h.saturating_add(2)
                && left_h >= mid1_h
                && mid1_h >= mid2_h
                && right_h < caps[far]
            {
                cells[idx] = left_h - 1;
                cells[far] = right_h + 1;
            } else if right_h >= left_h.saturating_add(2)
                && right_h >= mid2_h
                && mid2_h >= mid1_h
                && left_h < caps[idx]
            {
                cells[far] = right_h - 1;
                cells[idx] = left_h + 1;
            }
        }
        // 2-px narrow-crown softening pass turns needle crowns into pillow tops.
        for idx in (start + 1)..(end - 2) {
            let h = cells[idx];
            let next_h = cells[idx + 1];
            let left_h = cells[idx - 1];
            let right_h = cells[idx + 2];
            if h == next_h && h > left_h && h > right_h {
                let left_ok = left_h < caps[idx - 1];
                let right_ok = right_h < caps[idx + 2];
                if left_ok && (!right_ok || left_h <= right_h) {
                    cells[idx] = h - 1;
                    cells[idx - 1] = left_h + 1;
                } else if right_ok {
                    cells[idx + 1] = next_h - 1;
                    cells[idx + 2] = right_h + 1;
                }
            }
        }
    }
}

pub(crate) fn resolve_scale_for_point(
    monitor_scales: &[(Rect, f32)],
    fallback: f32,
    x: f32,
    y: f32,
) -> f32 {
    if monitor_scales.is_empty() || !x.is_finite() || !y.is_finite() {
        return fallback;
    }
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    for &(rect, scale) in monitor_scales {
        if rect.contains(ix, iy) {
            return scale;
        }
    }
    let mut best_scale = fallback;
    let mut best_dist_sq = f32::INFINITY;
    for &(rect, scale) in monitor_scales {
        let cx = x.clamp(rect.left as f32, rect.right as f32);
        let cy = y.clamp(rect.top as f32, rect.bottom as f32);
        let dist_sq = (x - cx) * (x - cx) + (y - cy) * (y - cy);
        if dist_sq < best_dist_sq {
            best_dist_sq = dist_sq;
            best_scale = scale;
        }
    }
    best_scale
}

#[cfg(test)]
mod tests {
    use super::*;
    use wf_core::WindowSurface;

    fn static_sim_config() -> SimConfig {
        SimConfig {
            auto_spawn: false,
            ..SimConfig::default()
        }
    }

    fn monitor_1080p() -> Rect {
        Rect::new(0, 0, 1920, 1080)
    }

    #[test]
    fn occlusion_partial_cover() {
        let front = WindowSurface {
            id: WindowId(1),
            rect: Rect::new(30, 10, 70, 80),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        let back = WindowSurface {
            id: WindowId(2),
            rect: Rect::new(0, 40, 100, 200),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        let scene = Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![front, back],
            cursor: None,
        };
        let ledges = compute_exposed_ledges(&scene);
        assert_eq!(
            ledges,
            vec![
                ExposedLedge {
                    owner: WindowId(1),
                    z_index: 0,
                    x0: 30,
                    x1: 70,
                    y: 10,
                    max_height: 10,
                },
                ExposedLedge {
                    owner: WindowId(2),
                    z_index: 1,
                    x0: 0,
                    x1: 30,
                    y: 40,
                    max_height: DEFAULT_MAX_DRIFT_HEIGHT,
                },
                ExposedLedge {
                    owner: WindowId(2),
                    z_index: 1,
                    x0: 70,
                    x1: 100,
                    y: 40,
                    max_height: DEFAULT_MAX_DRIFT_HEIGHT,
                },
            ]
        );
    }

    #[test]
    fn occlusion_full_cover_and_swapped_order() {
        let cover = WindowSurface {
            id: WindowId(1),
            rect: Rect::new(0, 10, 100, 100),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        let back = WindowSurface {
            id: WindowId(2),
            rect: Rect::new(10, 40, 90, 90),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };

        let covered_scene = Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![cover, back],
            cursor: None,
        };
        let ledges = compute_exposed_ledges(&covered_scene);
        assert_eq!(
            ledges,
            vec![ExposedLedge {
                owner: WindowId(1),
                z_index: 0,
                x0: 0,
                x1: 100,
                y: 10,
                max_height: 10,
            }]
        );

        let swapped_scene = Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![back, cover],
            cursor: None,
        };
        let swapped_ledges = compute_exposed_ledges(&swapped_scene);
        assert_eq!(
            swapped_ledges,
            vec![
                ExposedLedge {
                    owner: WindowId(2),
                    z_index: 0,
                    x0: 10,
                    x1: 90,
                    y: 40,
                    max_height: DEFAULT_MAX_DRIFT_HEIGHT,
                },
                ExposedLedge {
                    owner: WindowId(1),
                    z_index: 1,
                    x0: 0,
                    x1: 100,
                    y: 10,
                    max_height: 10,
                },
            ]
        );
    }

    #[test]
    fn occlusion_occluder_only_blocks_without_settling() {
        let occluder = WindowSurface {
            id: WindowId(10),
            rect: Rect::new(20, 0, 60, 100),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: false,
        };
        let target = WindowSurface {
            id: WindowId(11),
            rect: Rect::new(0, 40, 100, 200),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        let scene = Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![occluder, target],
            cursor: None,
        };
        let ledges = compute_exposed_ledges(&scene);
        assert_eq!(
            ledges,
            vec![
                ExposedLedge {
                    owner: WindowId(11),
                    z_index: 1,
                    x0: 0,
                    x1: 20,
                    y: 40,
                    max_height: DEFAULT_MAX_DRIFT_HEIGHT,
                },
                ExposedLedge {
                    owner: WindowId(11),
                    z_index: 1,
                    x0: 60,
                    x1: 100,
                    y: 40,
                    max_height: DEFAULT_MAX_DRIFT_HEIGHT,
                },
            ]
        );
    }

    #[test]
    fn occlusion_monitor_gap_and_negative_x() {
        let left = Rect::new(-1920, 0, 0, 1080);
        let right = Rect::new(200, 0, 2120, 1080);
        let wide = WindowSurface {
            id: WindowId(5),
            rect: Rect::new(-100, 50, 300, 400),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        let scene = Scene {
            monitors: vec![left, right],
            surfaces: vec![wide],
            cursor: None,
        };
        let ledges = compute_exposed_ledges(&scene);
        assert_eq!(
            ledges,
            vec![
                ExposedLedge {
                    owner: WindowId(5),
                    z_index: 0,
                    x0: -100,
                    x1: 0,
                    y: 50,
                    max_height: DEFAULT_MAX_DRIFT_HEIGHT,
                },
                ExposedLedge {
                    owner: WindowId(5),
                    z_index: 0,
                    x0: 200,
                    x1: 300,
                    y: 50,
                    max_height: DEFAULT_MAX_DRIFT_HEIGHT,
                },
            ]
        );
    }

    fn test_flake(x: f32, y: f32) -> Flake {
        Flake::basic(x, y, 2.5, 0, 255)
    }

    #[test]
    fn swept_flake_hits_once_right_endpoint_misses_and_frontmost_tiebreak() {
        let mut sim = Simulation::with_config(42, static_sim_config());
        let front = WindowSurface {
            id: WindowId(1),
            rect: Rect::new(10, 100, 60, 200),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        let back = WindowSurface {
            id: WindowId(2),
            rect: Rect::new(50, 100, 120, 200),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![front, back],
            cursor: None,
        });

        // Flake sweeps directly across y=100 at x=55 (covered by front [10,60) at same y).
        sim.spawn_ambient_flake(test_flake(55.0, 95.0), 0.0, 120.0);
        sim.step(0.1);
        assert!(sim.owner_drift_mass(WindowId(1)) > 0);
        assert_eq!(sim.owner_drift_mass(WindowId(2)), 0);

        let mass_after_hit = sim.owner_drift_mass(WindowId(1));
        sim.step(0.1);
        assert_eq!(sim.owner_drift_mass(WindowId(1)), mass_after_hit);

        // Flake at exact right endpoint x=120 must miss back [60, 120).
        sim.spawn_ambient_flake(test_flake(120.0, 95.0), 0.0, 120.0);
        sim.step(0.1);
        assert_eq!(sim.owner_drift_mass(WindowId(2)), 0);
    }

    #[test]
    fn move_and_resize_detach_once_at_old_coords_suspend_until_equal_and_age_out() {
        let mut sim = Simulation::with_config(7, static_sim_config());
        let win_id = WindowId(100);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id: win_id,
                rect: Rect::new(100, 100, 200, 300),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });

        sim.spawn_ambient_flake(test_flake(150.0, 95.0), 0.0, 120.0);
        sim.step(0.1);
        assert!(sim.owner_drift_mass(win_id) > 0);

        // Move window -> detaches once at old coords (y=100) and suspends settling.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id: win_id,
                rect: Rect::new(140, 120, 240, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(win_id), 0);
        assert!(sim.detached_count() > 0);
        assert!(
            sim.frame()
                .flakes
                .iter()
                .all(|f| (f.y - 100.0).abs() < 0.01 && f.x >= 148.0 && f.x <= 152.0)
        );

        // Flake cannot settle while window is marked moving.
        sim.spawn_ambient_flake(test_flake(190.0, 115.0), 0.0, 120.0);
        sim.step(0.1);
        assert_eq!(sim.owner_drift_mass(win_id), 0);

        // Another resize while moving does not duplicate detached snow.
        let detached_before_resize = sim.detached_count();
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id: win_id,
                rect: Rect::new(140, 120, 260, 340),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.detached_count(), detached_before_resize);

        // Age out detached flakes.
        for _ in 0..25 {
            sim.step(0.1);
        }
        assert_eq!(sim.detached_count(), 0);

        // Next equal snapshot re-enables settling.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id: win_id,
                rect: Rect::new(140, 120, 260, 340),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim.spawn_ambient_flake(test_flake(190.0, 115.0), 0.0, 120.0);
        sim.step(0.1);
        assert!(sim.owner_drift_mass(win_id) > 0);
    }

    #[test]
    fn vanished_owner_purges_and_fresh_id_starts_empty() {
        let mut sim = Simulation::with_config(9, static_sim_config());
        let rect = Rect::new(200, 150, 320, 400);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id: WindowId(1),
                rect,
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim.spawn_ambient_flake(test_flake(250.0, 145.0), 0.0, 120.0);
        sim.step(0.1);
        assert!(sim.owner_drift_mass(WindowId(1)) > 0);

        // Window disappears (closed/minimized/cloaked).
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(WindowId(1)), 0);
        assert!(sim.frame().drifts.is_empty());

        // New WindowId at exact same coordinates starts empty.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id: WindowId(2),
                rect,
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(WindowId(2)), 0);
    }

    #[test]
    fn newly_covered_cells_are_purged() {
        let mut sim = Simulation::with_config(11, static_sim_config());
        let back = WindowSurface {
            id: WindowId(1),
            rect: Rect::new(100, 200, 300, 400),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![back],
            cursor: None,
        });
        sim.spawn_ambient_flake(test_flake(150.0, 195.0), 0.0, 120.0);
        sim.spawn_ambient_flake(test_flake(250.0, 195.0), 0.0, 120.0);
        sim.step(0.1);
        assert!(sim.frame().drifts.iter().any(|d| d.x0 < 200));
        assert!(sim.frame().drifts.iter().any(|d| d.x0 >= 248));

        // Cover left half [100, 200) with a front window.
        let front = WindowSurface {
            id: WindowId(2),
            rect: Rect::new(100, 100, 200, 300),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: false,
        };
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![front, back],
            cursor: None,
        });
        assert!(!sim.frame().drifts.is_empty());
        assert!(sim.frame().drifts.iter().all(|d| d.x0 >= 248));
    }

    #[test]
    fn paused_ticks_consume_zero_rng_and_resume_reconciles_snapshot() {
        let mut sim = Simulation::with_config(
            1234,
            SimConfig {
                min_flakes: 20,
                max_flakes: 40,
                ..SimConfig::default()
            },
        );
        let win = WindowSurface {
            id: WindowId(77),
            rect: Rect::new(100, 150, 300, 350),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![win],
            cursor: None,
        });
        sim.spawn_ambient_flake(test_flake(200.0, 145.0), 0.0, 120.0);
        sim.step(0.1);
        assert!(sim.owner_drift_mass(WindowId(77)) > 0);

        sim.set_paused(true);
        let rng_before = sim.rng_state();
        let flakes_before: Vec<Flake> = sim.frame().flakes.to_vec();

        for _ in 0..10 {
            sim.step(1.0 / 60.0);
        }
        assert_eq!(sim.rng_state(), rng_before);
        assert_eq!(sim.frame().flakes, flakes_before.as_slice());

        // Reconcile fresh snapshot without old window while paused, then resume.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![],
            cursor: None,
        });
        assert_eq!(sim.rng_state(), rng_before);
        assert!(sim.frame().drifts.is_empty());

        sim.set_paused(false);
        sim.step(1.0 / 60.0);
        assert!(sim.frame().drifts.is_empty());
    }

    #[test]
    fn occlusion_clips_upward_drift_against_higher_z_windows() {
        let mut sim = Simulation::with_config(33, static_sim_config());
        let back = WindowSurface {
            id: WindowId(1),
            rect: Rect::new(0, 60, 120, 200),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![back],
            cursor: None,
        });

        // Build height >= 12 around x=20, x=55, x=90.
        for _ in 0..6 {
            sim.spawn_ambient_flake(test_flake(20.0, 55.0), 0.0, 120.0);
            sim.spawn_ambient_flake(test_flake(55.0, 55.0), 0.0, 120.0);
            sim.spawn_ambient_flake(test_flake(90.0, 55.0), 0.0, 120.0);
        }
        sim.step(0.1);
        assert!(sim.owner_drift_mass(WindowId(1)) >= 36);

        // Place higher-z foreground windows ending at bottom=60, 59, and 50.
        let fg_60 = WindowSurface {
            id: WindowId(2),
            rect: Rect::new(0, 0, 40, 60),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: false,
        };
        let fg_59 = WindowSurface {
            id: WindowId(3),
            rect: Rect::new(40, 0, 80, 59),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: false,
        };
        let fg_50 = WindowSurface {
            id: WindowId(4),
            rect: Rect::new(80, 0, 120, 50),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: false,
        };
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![fg_60, fg_59, fg_50, back],
            cursor: None,
        });

        let frame = sim.frame();
        for seg in frame.drifts {
            let heights = frame.drift_heights(seg).expect("valid drift contour");
            for (offset, &h) in heights.iter().enumerate() {
                let x = seg.x0 + offset as i32;
                if x < 40 {
                    panic!("expected zero drift under bottom=60 foreground, got x={x}, h={h}");
                } else if x < 80 {
                    assert!(
                        h <= 1,
                        "expected height <= 1 under bottom=59, got x={x}, h={h}"
                    );
                } else {
                    assert!(
                        h <= 10,
                        "expected height <= 10 under bottom=50, got x={x}, h={h}"
                    );
                }
            }
        }

        // Additional flakes cannot exceed the clamped clearance caps.
        for _ in 0..8 {
            sim.spawn_ambient_flake(test_flake(55.0, 55.0), 0.0, 120.0);
            sim.spawn_ambient_flake(test_flake(90.0, 55.0), 0.0, 120.0);
        }
        sim.step(0.1);
        let frame = sim.frame();
        for seg in frame.drifts {
            let heights = frame.drift_heights(seg).expect("valid drift contour");
            for (offset, &h) in heights.iter().enumerate() {
                let x = seg.x0 + offset as i32;
                assert!(x >= 40);
                if x < 80 {
                    assert!(h <= 1);
                } else {
                    assert!(h <= 10);
                }
            }
        }
    }

    #[test]
    fn occlusion_rejects_monitor_top_without_upper_monitor_and_preserves_vertical_seam() {
        let single_monitor = vec![monitor_1080p()];
        let at_top = WindowSurface {
            id: WindowId(1),
            rect: Rect::new(100, 0, 300, 200),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        let scene_top = Scene {
            monitors: single_monitor.clone(),
            surfaces: vec![at_top],
            cursor: None,
        };
        assert!(compute_exposed_ledges(&scene_top).is_empty());

        let mut sim = Simulation::with_config(44, static_sim_config());
        sim.apply_scene(scene_top);
        sim.spawn_ambient_flake(test_flake(200.0, -5.0), 0.0, 120.0);
        sim.step(0.1);
        assert_eq!(sim.owner_drift_mass(WindowId(1)), 0);

        // Window 4 px below monitor top gets clamped clearance of 4.
        let near_top = WindowSurface {
            id: WindowId(2),
            rect: Rect::new(100, 4, 300, 200),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        assert_eq!(
            compute_exposed_ledges(&Scene {
                monitors: single_monitor,
                surfaces: vec![near_top],
                cursor: None,
            }),
            vec![ExposedLedge {
                owner: WindowId(2),
                z_index: 0,
                x0: 100,
                x1: 300,
                y: 4,
                max_height: 4,
            }]
        );

        // Stacked monitors sharing y=0 seam preserve full vertical clearance across the seam.
        let stacked = vec![Rect::new(0, -1080, 1920, 0), monitor_1080p()];
        let scene_seam = Scene {
            monitors: stacked,
            surfaces: vec![at_top],
            cursor: None,
        };
        assert_eq!(
            compute_exposed_ledges(&scene_seam),
            vec![ExposedLedge {
                owner: WindowId(1),
                z_index: 0,
                x0: 100,
                x1: 300,
                y: 0,
                max_height: DEFAULT_MAX_DRIFT_HEIGHT,
            }]
        );
        sim.apply_scene(scene_seam);
        sim.spawn_ambient_flake(test_flake(200.0, -5.0), 0.0, 120.0);
        sim.step(0.1);
        assert!(sim.owner_drift_mass(WindowId(1)) > 0);
    }

    #[test]
    fn occlusion_staggered_monitor_seam_requires_both_y_and_y_minus_1() {
        let upper = Rect::new(-100, -100, 100, 0);
        let lower = Rect::new(0, 0, 100, 100);
        let window = WindowSurface {
            id: WindowId(1),
            rect: Rect::new(-50, 0, 50, 50),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        let scene = Scene {
            monitors: vec![upper, lower],
            surfaces: vec![window],
            cursor: None,
        };
        assert_eq!(
            compute_exposed_ledges(&scene),
            vec![ExposedLedge {
                owner: WindowId(1),
                z_index: 0,
                x0: 0,
                x1: 50,
                y: 0,
                max_height: DEFAULT_MAX_DRIFT_HEIGHT,
            }]
        );
    }

    #[test]
    fn occlusion_extreme_negative_foreground_bottom_does_not_overflow() {
        let monitor = Rect::new(0, 0, 1000, 1000);
        let foreground = WindowSurface {
            id: WindowId(1),
            rect: Rect::new(0, i32::MIN, 200, i32::MIN + 1),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: false,
        };
        let rear = WindowSurface {
            id: WindowId(2),
            rect: Rect::new(0, 257, 200, 500),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        let scene = Scene {
            monitors: vec![monitor],
            surfaces: vec![foreground, rear],
            cursor: None,
        };
        assert_eq!(
            compute_exposed_ledges(&scene),
            vec![ExposedLedge {
                owner: WindowId(2),
                z_index: 1,
                x0: 0,
                x1: 200,
                y: 257,
                max_height: DEFAULT_MAX_DRIFT_HEIGHT,
            }]
        );
    }

    #[test]
    fn paused_window_move_purges_without_spawning_stale_detached_flakes() {
        let mut sim = Simulation::with_config(55, static_sim_config());
        let id = WindowId(1);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 150, 300, 350),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim.spawn_ambient_flake(test_flake(200.0, 145.0), 0.0, 120.0);
        sim.step(0.1);
        assert!(sim.owner_drift_mass(id) > 0);

        sim.set_paused(true);
        let rng_before = sim.rng_state();
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(400, 260, 600, 460),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.detached_count(), 0);
        assert_eq!(sim.owner_drift_mass(id), 0);
        assert_eq!(sim.rng_state(), rng_before);
    }

    #[test]
    fn bottom_edge_resize_preserves_top_edge_snow() {
        let mut sim = Simulation::with_config(66, static_sim_config());
        let id = WindowId(2);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 150, 300, 350),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim.spawn_ambient_flake(test_flake(200.0, 145.0), 0.0, 120.0);
        sim.step(0.1);
        let mass_before = sim.owner_drift_mass(id);
        assert!(mass_before > 0);

        // Resize only the bottom edge; top edge snow stays intact without detaching.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 150, 300, 500),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), mass_before);
        assert_eq!(sim.detached_count(), 0);
    }

    #[test]
    fn mixed_resolution_monitors_weight_spawn_by_area_and_cull_per_column() {
        let small = Rect::new(0, 0, 1280, 720);
        let large_4k = Rect::new(1280, 0, 5120, 2160);
        let mut sim = Simulation::new(0xBEEF);
        sim.apply_scene(Scene {
            monitors: vec![small, large_4k],
            surfaces: vec![],
            cursor: None,
        });

        let mut on_small = 0usize;
        let mut on_large = 0usize;
        for f in sim.frame().flakes {
            if f.x < 1280.0 {
                on_small += 1;
            } else {
                on_large += 1;
            }
        }
        assert!(
            on_large > on_small * 4,
            "expected area-weighted 4K spawn > 4x 720p, got 4k={on_large}, 720p={on_small}"
        );

        for _ in 0..1500 {
            sim.step(1.0 / 60.0);
        }
        let invisible_below_short = sim
            .frame()
            .flakes
            .iter()
            .filter(|f| f.x >= 0.0 && f.x < 1280.0 && f.y > 740.0)
            .count();
        assert_eq!(invisible_below_short, 0);
    }

    #[test]
    fn lateral_relaxation_smooths_pile_without_exceeding_clearance_cap() {
        let mut sim = Simulation::with_config(77, static_sim_config());
        let id = WindowId(3);
        let front = WindowSurface {
            id: WindowId(99),
            rect: Rect::new(100, 0, 300, 142), // leaves 8 px clearance above y=150
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: false,
        };
        let back = WindowSurface {
            id,
            rect: Rect::new(100, 150, 300, 400),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![front, back],
            cursor: None,
        });

        for _ in 0..12 {
            sim.spawn_ambient_flake(test_flake(200.0, 145.0), 0.0, 120.0);
        }
        sim.step(0.1);

        let frame = sim.frame();
        let segments = frame.drifts;
        assert!(!segments.is_empty());
        let total_cols: u32 = segments.iter().map(|s| s.contour_len).sum();
        assert!(total_cols >= 3);
        assert!(
            segments
                .iter()
                .flat_map(|s| frame.drift_heights(s).expect("valid contour"))
                .all(|&h| h <= 8)
        );
        // Relaxation spreads mass beyond the immediate hit column.
        let min_x = segments.iter().map(|s| s.x0).min().unwrap();
        let max_x = segments.iter().map(|s| s.x1()).max().unwrap();
        assert!(max_x - min_x > 6);
    }

    #[test]
    fn pass_through_cohort_reaches_below_foreground_ledge() {
        let mut sim = Simulation::new(0x1234);
        let front = WindowSurface {
            id: WindowId(1),
            rect: Rect::new(100, 120, 900, 600),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![front],
            cursor: None,
        });
        for _ in 0..600 {
            sim.step(1.0 / 60.0);
        }
        let body_flakes = sim
            .frame()
            .flakes
            .iter()
            .filter(|f| f.x >= 120.0 && f.x <= 880.0 && f.y >= 150.0 && f.y <= 580.0)
            .count();
        assert!(
            body_flakes > 0,
            "expected pass-through flakes to drift across window body"
        );
    }

    #[test]
    fn horizontal_monitor_gap_recycles_drifted_flakes() {
        let small = Rect::new(0, 0, 1280, 720);
        let large_4k = Rect::new(1400, 0, 5240, 2160);
        let mut sim = Simulation::new(0xBEEF);
        sim.apply_scene(Scene {
            monitors: vec![small, large_4k],
            surfaces: vec![],
            cursor: None,
        });

        for _ in 0..1500 {
            sim.step(1.0 / 60.0);
        }
        let gap_or_hidden = sim
            .frame()
            .flakes
            .iter()
            .filter(|f| {
                let in_dead_gap = f.x >= 1288.0 && f.x < 1392.0;
                let below_short = f.x >= 0.0 && f.x < 1280.0 && f.y > 740.0;
                in_dead_gap || below_short
            })
            .count();
        assert_eq!(gap_or_hidden, 0);
    }

    #[test]
    fn occlusion_and_step_scale_cleanly_at_10_and_100_windows() {
        for count in [10usize, 100usize] {
            let mut sim = Simulation::new(42);
            let surfaces: Vec<WindowSurface> = (0..count)
                .map(|i| WindowSurface {
                    id: WindowId((i + 1) as u64),
                    rect: Rect::new(
                        50 + (i as i32 * 7) % 900,
                        80 + (i as i32 * 5) % 500,
                        450 + (i as i32 * 7) % 900,
                        400 + (i as i32 * 5) % 500,
                    ),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                })
                .collect();
            sim.apply_scene(Scene {
                monitors: vec![monitor_1080p()],
                surfaces,
                cursor: None,
            });
            assert!(sim.exposed_ledges().len() <= count * (count + 1) / 2);
            sim.step(1.0 / 60.0);
        }

        // Adversarial fragmented 100-window scene: 50 vertical occluders slicing 50 non-overlapping rear rows.
        let mut fragmented = Simulation::new(99);
        let mut surfaces = Vec::with_capacity(100);
        for i in 0..50i32 {
            surfaces.push(WindowSurface {
                id: WindowId((i + 1) as u64),
                rect: Rect::new(100 + i * 30, 50, 115 + i * 30, 950),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: false,
            });
        }
        for i in 0..50i32 {
            let top = 100 + i * 16;
            surfaces.push(WindowSurface {
                id: WindowId((i + 51) as u64),
                rect: Rect::new(80, top, 1700, top + 12),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            });
        }
        fragmented.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces,
            cursor: None,
        });
        let ledges = fragmented.exposed_ledges();
        assert_eq!(ledges.len(), 2550);
        assert!(ledges.len() <= 100 * 101 / 2);
        let distinct_owners: HashSet<WindowId> = ledges.iter().map(|l| l.owner).collect();
        assert_eq!(distinct_owners.len(), 50);
        // No two ledges for the same owner overlap horizontally.
        for (i, a) in ledges.iter().enumerate() {
            for b in &ledges[(i + 1)..] {
                if a.owner == b.owner {
                    assert!(a.x1 <= b.x0 || b.x1 <= a.x0);
                }
            }
        }
        fragmented.step(1.0 / 60.0);
    }

    #[test]
    fn sweep_line_occlusion_matches_bruteforce_and_meets_200_window_budget() {
        use std::time::Instant;

        // Complex multi-monitor scene with vertical seam, overhang caps, and zero-clearance covers.
        let complex = Scene {
            monitors: vec![
                Rect::new(-1920, 0, 0, 1080),
                Rect::new(0, 0, 2560, 1440),
                Rect::new(0, 1440, 2560, 2520),
            ],
            surfaces: vec![
                WindowSurface {
                    id: WindowId(1),
                    rect: Rect::new(-100, 100, 150, 200),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: false,
                },
                WindowSurface {
                    id: WindowId(2),
                    rect: Rect::new(80, 120, 320, 194),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                },
                WindowSurface {
                    id: WindowId(3),
                    rect: Rect::new(260, 140, 520, 198),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: false,
                },
                WindowSurface {
                    id: WindowId(4),
                    rect: Rect::new(-200, 200, 700, 600),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                },
                WindowSurface {
                    id: WindowId(5),
                    rect: Rect::new(100, 1440, 600, 1800),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                },
            ],
            cursor: None,
        };
        let ledges = compute_exposed_ledges(&complex);

        // Brute-force per-column oracle for target WindowId(4) at y=200 across [-200, 700).
        for x in -200..700i32 {
            let mut oracle: u8 = if complex
                .monitors
                .iter()
                .any(|m| x >= m.left && x < m.right && 199 >= m.top && 200 < m.bottom)
            {
                let top = complex
                    .monitors
                    .iter()
                    .filter(|m| x >= m.left && x < m.right && 199 >= m.top && 200 < m.bottom)
                    .map(|m| m.top)
                    .min()
                    .unwrap_or(200);
                (200 - top).clamp(0, i32::from(DEFAULT_MAX_DRIFT_HEIGHT)) as u8
            } else {
                0
            };
            for front in &complex.surfaces[..3] {
                if x >= front.rect.left && x < front.rect.right {
                    if front.rect.top <= 200 && front.rect.bottom >= 200 {
                        oracle = 0;
                    } else if front.rect.bottom < 200 {
                        oracle = oracle.min((200 - front.rect.bottom) as u8);
                    }
                }
            }
            let got = ledges
                .iter()
                .find(|l| l.owner == WindowId(4) && x >= l.x0 && x < l.x1)
                .map_or(0, |l| l.max_height);
            assert_eq!(got, oracle, "mismatch at x={x}");
        }

        // 200 overlapping windows scale cleanly within step-time budget.
        let mut sim = Simulation::new(77);
        let surfaces: Vec<WindowSurface> = (0..200)
            .map(|i| WindowSurface {
                id: WindowId((i + 1) as u64),
                rect: Rect::new(
                    20 + (i * 9) % 1000,
                    40 + (i * 6) % 700,
                    600 + (i * 9) % 1000,
                    500 + (i * 6) % 700,
                ),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            })
            .collect();
        let scene = Scene {
            monitors: vec![Rect::new(0, 0, 2560, 1440)],
            surfaces,
            cursor: None,
        };
        let start = Instant::now();
        sim.apply_scene(scene);
        sim.step(1.0 / 60.0);
        let elapsed = start.elapsed();
        let budget_ms = if cfg!(debug_assertions) { 500 } else { 50 };
        assert!(
            elapsed.as_millis() <= budget_ms,
            "200-window apply+step exceeded {budget_ms}ms budget: {elapsed:?}"
        );
    }

    #[test]
    fn one_pixel_jitter_preserves_snow_while_two_pixel_drag_detaches() {
        let mut sim = Simulation::with_config(19, static_sim_config());
        let id = WindowId(55);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 100, 200, 300),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim.spawn_ambient_flake(test_flake(150.0, 95.0), 0.0, 120.0);
        sim.step(0.1);
        let mass = sim.owner_drift_mass(id);
        assert!(mass > 0);

        // 1px jitter from anchor (100, 100) -> (101, 101) keeps snow with zero detached flakes.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(101, 101, 201, 301),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), mass);
        assert_eq!(sim.detached_count(), 0);

        // Jittering back to (100, 100) keeps snow.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 100, 200, 300),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), mass);
        assert_eq!(sim.detached_count(), 0);

        // Two consecutive 1px steps reaching (102, 100) (2px from anchor) trigger real detach!
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(101, 100, 201, 300),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), mass);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(102, 100, 202, 300),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), 0);
        assert!(sim.detached_count() > 0);
    }

    #[test]
    fn relaxation_crosses_cap_transition_without_leaking_across_occluded_gap() {
        let mut sim = Simulation::with_config(23, static_sim_config());
        // Target spans [100, 200) at y=200.
        // Overhang front window covers [130, 160) with bottom=196 -> clearance cap=4 on [130, 160).
        // Solid blocker covers [160, 175) with bottom=220 -> occluded gap cap=0 on [160, 175).
        let overhang = WindowSurface {
            id: WindowId(1),
            rect: Rect::new(130, 50, 160, 196),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: false,
        };
        let blocker = WindowSurface {
            id: WindowId(2),
            rect: Rect::new(160, 50, 175, 220),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: false,
        };
        let target = WindowSurface {
            id: WindowId(3),
            rect: Rect::new(100, 200, 200, 400),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        };
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![overhang, blocker, target],
            cursor: None,
        });

        // Build a tall mound just left of the cap=18 -> cap=4 boundary (x=129) AND hit right next to the gap (x=159).
        for _ in 0..8 {
            sim.spawn_ambient_flake(test_flake(129.0, 195.0), 0.0, 120.0);
            sim.step(0.1);
        }
        // Columns in [130, 160) should receive relaxed snow across the cap transition without exceeding 4.
        let frame = sim.frame();
        let mut low_cap_mass: u32 = 0;
        for d in frame.drifts.iter().filter(|d| d.owner == WindowId(3)) {
            let heights = frame.drift_heights(d).expect("valid contour");
            for (offset, &h) in heights.iter().enumerate() {
                let x = d.x0 + offset as i32;
                if (130..160).contains(&x) {
                    assert!(h <= 4, "drift at x={x} exceeded cap=4: h={h}");
                    low_cap_mass += u32::from(h);
                }
                // Occluded gap [160, 175) and isolated right span [175, 200) must stay completely empty.
                assert!(
                    x < 160,
                    "snow leaked into occluded gap or across to [175, 200): x={x}, h={h}"
                );
            }
        }
        assert!(
            low_cap_mass > 0,
            "snow should relax seamlessly across cap=18..cap=4 boundary"
        );
    }

    #[test]
    fn non_finite_dt_and_reversed_flake_limits_do_not_poison_or_panic() {
        let mut sim = Simulation::with_config(
            5,
            SimConfig {
                min_flakes: 300,
                max_flakes: 100,
                ..SimConfig::default()
            },
        );
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![],
            cursor: None,
        });
        assert!(sim.frame().flakes.len() <= 300);

        let before = sim.rng_state();
        sim.step(f32::NAN);
        sim.step(f32::INFINITY);
        sim.step(-0.5);
        assert_eq!(sim.rng_state(), before);

        sim.spawn_ambient_flake(Flake::basic(f32::NAN, 10.0, 2.0, 0, 200), 0.0, 50.0);
        assert!(
            sim.frame()
                .flakes
                .iter()
                .all(|f| f.x.is_finite() && f.y.is_finite() && f.radius.is_finite())
        );

        let mut nan_density = Simulation::with_config(
            6,
            SimConfig {
                flakes_per_megapixel: f32::NAN,
                ..SimConfig::default()
            },
        );
        nan_density.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![],
            cursor: None,
        });
        assert!(nan_density.frame().flakes.is_empty());
    }

    #[test]
    fn jitter_round_trip_preserves_columns_and_duplicate_snapshots_still_detach() {
        let mut sim = Simulation::with_config(29, static_sim_config());
        let id = WindowId(88);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 100, 200, 300),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim.spawn_ambient_flake(test_flake(150.0, 95.0), 0.0, 120.0);
        sim.step(0.1);
        let drifts_before = sim.frame().drifts.to_vec();
        assert!(!drifts_before.is_empty());

        // Jitter +1px in X, repeat a duplicate snapshot at 101, then return to 100.
        for rect in [
            Rect::new(101, 100, 201, 300),
            Rect::new(101, 100, 201, 300),
            Rect::new(100, 100, 200, 300),
        ] {
            sim.apply_scene(Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface {
                    id,
                    rect,
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                }],
                cursor: None,
            });
            assert_eq!(sim.frame().drifts, drifts_before.as_slice());
            assert_eq!(sim.detached_count(), 0);
        }

        // Duplicate snapshots at 101 must NOT re-anchor: next 1px step to 102 still detaches!
        for rect in [Rect::new(101, 100, 201, 300), Rect::new(101, 100, 201, 300)] {
            sim.apply_scene(Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface {
                    id,
                    rect,
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                }],
                cursor: None,
            });
            assert_eq!(sim.frame().drifts, drifts_before.as_slice());
        }
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(102, 100, 202, 300),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), 0);
        assert!(sim.detached_count() > 0);
    }

    #[test]
    fn paused_bottom_resize_preserves_visible_snow_without_detaching() {
        let mut sim = Simulation::with_config(31, static_sim_config());
        let id = WindowId(77);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 120, 240, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim.spawn_ambient_flake(test_flake(170.0, 115.0), 0.0, 120.0);
        sim.step(0.1);
        let mass_before = sim.owner_drift_mass(id);
        assert!(mass_before > 0);

        sim.set_paused(true);
        // Bottom-edge-only resize while paused preserves accumulated top-edge snow cleanly.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 120, 240, 500),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), mass_before);
        assert_eq!(sim.detached_count(), 0);

        // Top/left move while paused still purges without spawning detached snow.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(120, 140, 260, 520),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), 0);
        assert_eq!(sim.detached_count(), 0);
    }

    #[test]
    fn large_monitor_area_sum_does_not_overflow_in_debug() {
        let mut sim = Simulation::new(44);
        let huge = Rect::new(0, 0, i32::MAX, i32::MAX);
        sim.apply_scene(Scene {
            monitors: vec![huge; 5],
            surfaces: vec![],
            cursor: None,
        });
        assert_eq!(sim.frame().flakes.len(), SimConfig::default().max_flakes);
        sim.step(1.0 / 60.0);
    }

    #[test]
    fn edge_snow_survives_left_and_right_one_pixel_jitter_round_trips() {
        let mut sim = Simulation::with_config(37, static_sim_config());
        let id = WindowId(91);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 120, 200, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });

        // Hit directly onto the extreme left (x=100) and right (x=199) edge columns.
        sim.spawn_ambient_flake(test_flake(100.0, 115.0), 0.0, 120.0);
        sim.spawn_ambient_flake(test_flake(199.0, 115.0), 0.0, 120.0);
        sim.step(0.1);
        let mass_before = sim.owner_drift_mass(id);
        let drifts_before = sim.frame().drifts.to_vec();
        assert!(mass_before > 0);

        // Right-then-back 1px jitter preserves left edge column completely.
        for rect in [Rect::new(101, 120, 201, 320), Rect::new(100, 120, 200, 320)] {
            sim.apply_scene(Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface {
                    id,
                    rect,
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                }],
                cursor: None,
            });
        }
        assert_eq!(sim.owner_drift_mass(id), mass_before);
        assert_eq!(sim.frame().drifts, drifts_before.as_slice());

        // Left-then-back 1px jitter preserves right edge column completely.
        for rect in [Rect::new(99, 120, 199, 320), Rect::new(100, 120, 200, 320)] {
            sim.apply_scene(Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface {
                    id,
                    rect,
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                }],
                cursor: None,
            });
        }
        assert_eq!(sim.owner_drift_mass(id), mass_before);
        assert_eq!(sim.frame().drifts, drifts_before.as_slice());
    }

    #[test]
    fn wide_monitor_area_samples_all_six_huge_monitors() {
        let mut sim = Simulation::new(45);
        let m_pos = Rect::new(0, 0, i32::MAX, i32::MAX);
        let m_neg = Rect::new(-i32::MAX, 0, 0, i32::MAX);
        sim.apply_scene(Scene {
            monitors: vec![m_pos, m_pos, m_pos, m_pos, m_pos, m_neg],
            surfaces: vec![],
            cursor: None,
        });
        assert_eq!(sim.frame().flakes.len(), SimConfig::default().max_flakes);
        let on_sixth = sim.frame().flakes.iter().filter(|f| f.x < 0.0).count();
        // Sixth monitor owns 1/6 of total >u64::MAX scene area (~75 of 450 expected).
        assert!(
            on_sixth > 20,
            "expected fair area-weighted sampling on 6th huge monitor, got {on_sixth}/450"
        );
    }

    #[test]
    fn jitter_stash_survives_bottom_resize_restores_on_growth_and_prunes_on_shrink() {
        let mut sim = Simulation::with_config(41, static_sim_config());
        let id = WindowId(92);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 120, 200, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim.spawn_ambient_flake(test_flake(199.0, 115.0), 0.0, 120.0);
        sim.step(0.1);
        let mass_before = sim.owner_drift_mass(id);
        let drifts_before = sim.frame().drifts.to_vec();
        assert!(mass_before > 0);

        // 1) Stash rightmost column by jittering left [100, 200) -> [99, 199), then resize bottom while running & paused.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 199, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 199, 360),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim.set_paused(true);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 199, 420),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim.set_paused(false);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 120, 200, 420),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), mass_before);
        assert_eq!(sim.frame().drifts, drifts_before.as_slice());

        // 2) Right-edge growth while jittered brings stashed column back into visible bounds immediately.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 199, 420),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert!(sim.owner_drift_mass(id) < mass_before);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 205, 420),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), mass_before);
        assert_eq!(sim.frame().drifts, drifts_before.as_slice());

        // 3) Actual right-edge shrink past the stashed column prunes it so subsequent regrowth stays trimmed.
        let mut sim_shrink = Simulation::with_config(41, static_sim_config());
        sim_shrink.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 120, 200, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim_shrink.spawn_ambient_flake(test_flake(199.0, 115.0), 0.0, 120.0);
        sim_shrink.step(0.1);
        let mass_shrink_init = sim_shrink.owner_drift_mass(id);
        assert!(mass_shrink_init > 0);
        sim_shrink.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 199, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim_shrink.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 199, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim_shrink.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 180, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim_shrink.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 205, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim_shrink.owner_drift_mass(id), 0);
    }

    #[test]
    fn stashed_edge_snow_detaches_on_drag_shrink_and_combined_jitter_shrink() {
        let mut sim = Simulation::with_config(47, static_sim_config());
        let id = WindowId(95);
        let occluder_id = WindowId(96);

        // 1) Drag after jitter: settle ONLY on left edge x=100 (occluding [101, 200)), stash x=100 via +1px jitter,
        //    then drag +1px more to x=102 -> stashed x=100 must detach at x=100!
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![
                WindowSurface {
                    id: occluder_id,
                    rect: Rect::new(101, 80, 200, 200),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: false,
                },
                WindowSurface {
                    id,
                    rect: Rect::new(100, 120, 200, 320),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                },
            ],
            cursor: None,
        });
        sim.spawn_ambient_flake(test_flake(100.0, 115.0), 0.0, 120.0);
        sim.step(0.1);
        assert!(sim.owner_drift_mass(id) > 0);

        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![
                WindowSurface {
                    id: occluder_id,
                    rect: Rect::new(102, 80, 201, 200),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: false,
                },
                WindowSurface {
                    id,
                    rect: Rect::new(101, 120, 201, 320),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                },
            ],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), 0);
        assert_eq!(sim.detached_count(), 0);

        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(102, 120, 202, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.detached_count(), 1);
        assert!((sim.frame().flakes[0].x - 100.0).abs() < 0.01);

        // 2) Running shrink after jitter: settle ONLY on right edge x=199, jitter left [99, 199) to stash x=199,
        //    then shrink right edge [99, 180) -> stashed x=199 must detach!
        let mut sim_shrink = Simulation::with_config(48, static_sim_config());
        sim_shrink.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![
                WindowSurface {
                    id: occluder_id,
                    rect: Rect::new(100, 80, 199, 200),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: false,
                },
                WindowSurface {
                    id,
                    rect: Rect::new(100, 120, 200, 320),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                },
            ],
            cursor: None,
        });
        sim_shrink.spawn_ambient_flake(test_flake(199.0, 115.0), 0.0, 120.0);
        sim_shrink.step(0.1);
        assert!(sim_shrink.owner_drift_mass(id) > 0);

        sim_shrink.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![
                WindowSurface {
                    id: occluder_id,
                    rect: Rect::new(99, 80, 198, 200),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: false,
                },
                WindowSurface {
                    id,
                    rect: Rect::new(99, 120, 199, 320),
                    kind: wf_core::SurfaceKind::AppWindow,
                    settle_edge: wf_core::Edge::Top,
                    can_settle: true,
                },
            ],
            cursor: None,
        });
        assert_eq!(sim_shrink.owner_drift_mass(id), 0);
        assert_eq!(sim_shrink.detached_count(), 0);

        sim_shrink.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 180, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim_shrink.detached_count(), 1);
        assert!((sim_shrink.frame().flakes[0].x - 199.0).abs() < 0.01);

        // 3) Simultaneous 1px jitter + right-edge shrink: [100, 200) -> [99, 180) in one snapshot
        //    must detach columns >= 180 (both x=180 and x=195) and never resurrect on regrowth.
        let mut sim_combo = Simulation::with_config(49, static_sim_config());
        sim_combo.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(100, 120, 200, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        sim_combo.spawn_ambient_flake(test_flake(180.0, 115.0), 0.0, 120.0);
        sim_combo.spawn_ambient_flake(test_flake(195.0, 115.0), 0.0, 120.0);
        sim_combo.step(0.1);
        assert!(sim_combo.owner_drift_mass(id) > 0);

        sim_combo.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 180, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert!(sim_combo.detached_count() >= 2);
        assert!(
            sim_combo
                .frame()
                .flakes
                .iter()
                .any(|f| (f.x - 180.0).abs() < 0.01)
        );
        assert!(
            sim_combo
                .frame()
                .flakes
                .iter()
                .any(|f| (f.x - 195.0).abs() < 0.01)
        );

        sim_combo.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect: Rect::new(99, 120, 205, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert!(
            sim_combo
                .frame()
                .drifts
                .iter()
                .all(|d| d.owner != id || d.x1() <= 180),
            "shrunk columns >= 180 must not resurrect on regrowth: {:?}",
            sim_combo.frame().drifts
        );
    }

    #[test]
    fn command_clear_snow_and_presets_update_simulation_state() {
        let mut sim = Simulation::new(101);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                WindowId(1),
                Rect::new(200, 200, 600, 500),
                true,
            )],
            cursor: None,
        });
        for _ in 0..300 {
            sim.step(1.0 / 60.0);
        }
        assert!(sim.owner_drift_mass(WindowId(1)) > 0);

        let before_blizzard = sim.frame().flakes.len();
        sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::Blizzard));
        let after_blizzard = sim.frame().flakes.len();
        assert!(after_blizzard >= before_blizzard);

        sim.apply_command(Command::ClearSnow);
        assert_eq!(sim.owner_drift_mass(WindowId(1)), 0);
        assert_eq!(sim.icicle_count(), 0);
        assert_eq!(sim.clump_count(), 0);
    }

    #[test]
    fn closing_upper_window_cascades_snow_onto_lower_window() {
        let mut sim = Simulation::with_config(202, static_sim_config());
        let upper = WindowSurface::app(WindowId(1), Rect::new(200, 120, 400, 220), true);
        let lower = WindowSurface::app(WindowId(2), Rect::new(150, 260, 450, 500), true);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![upper, lower],
            cursor: None,
        });

        for _ in 0..10 {
            sim.spawn_ambient_flake(test_flake(300.0, 115.0), 0.0, 120.0);
        }
        sim.step(0.1);
        assert!(sim.owner_drift_mass(WindowId(1)) > 0);
        let lower_before = sim.owner_drift_mass(WindowId(2));

        // Close upper window -> spawns cascade clumps that fall onto lower window.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![lower],
            cursor: None,
        });
        assert!(sim.clump_count() > 0);

        for _ in 0..90 {
            sim.step(1.0 / 60.0);
        }
        assert!(
            sim.owner_drift_mass(WindowId(2)) > lower_before,
            "expected cascade from closed upper window to land on lower window"
        );
    }

    #[test]
    fn cursor_sweep_brushes_window_drift_and_emits_spray() {
        let mut sim = Simulation::with_config(303, static_sim_config());
        let win = WindowSurface::app(WindowId(1), Rect::new(200, 200, 400, 400), true);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![win],
            cursor: None,
        });
        for _ in 0..8 {
            sim.spawn_ambient_flake(test_flake(300.0, 195.0), 0.0, 120.0);
        }
        sim.step(0.1);
        let mass_before = sim.owner_drift_mass(WindowId(1));
        assert!(mass_before > 0);

        sim.apply_cursor(
            Some(CursorSample {
                x: 260,
                y: 196,
                active: true,
            }),
            1.0 / 60.0,
        );
        sim.apply_cursor(
            Some(CursorSample {
                x: 340,
                y: 196,
                active: true,
            }),
            1.0 / 60.0,
        );

        assert!(sim.owner_drift_mass(WindowId(1)) < mass_before);
        assert!(sim.detached_count() > 0);
    }

    #[test]
    fn stationary_window_grows_icicles_and_move_snaps_to_shards() {
        let mut sim = Simulation::new(404);
        let win = WindowSurface::app(WindowId(1), Rect::new(200, 160, 600, 360), true);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![win],
            cursor: None,
        });
        for _ in 0..360 {
            sim.step(1.0 / 60.0);
        }
        assert!(sim.icicle_count() > 0);

        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                WindowId(1),
                Rect::new(240, 190, 640, 390),
                true,
            )],
            cursor: None,
        });
        assert_eq!(sim.icicle_count(), 0);
        assert!(!sim.frame().shards.is_empty());
    }

    #[test]
    fn runtime_density_scale_throttles_and_restores_ambient_flakes_without_mutating_intensity() {
        let mut sim = Simulation::new(505);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![],
            cursor: None,
        });

        let baseline_intensity = sim.config().intensity;
        let baseline_flakes = sim.ambient_flake_count();
        assert!(baseline_flakes > 0);
        assert_eq!(sim.frame().flakes.len(), baseline_flakes);

        // Non-finite values are ignored cleanly.
        sim.set_runtime_density_scale(f32::NAN);
        sim.set_runtime_density_scale(f32::INFINITY);
        assert_eq!(sim.ambient_flake_count(), baseline_flakes);

        // 0.75 scale trims ambient flakes proportionally without altering config intensity.
        sim.set_runtime_density_scale(0.75);
        let scaled_75 = sim.ambient_flake_count();
        assert!(scaled_75 < baseline_flakes);
        assert_eq!(
            scaled_75,
            ((baseline_flakes as f64) * 0.75).round() as usize
        );
        assert_eq!(sim.frame().flakes.len(), scaled_75);
        assert!((sim.config().intensity - baseline_intensity).abs() <= f32::EPSILON);

        // 0.50 scale trims further.
        sim.set_runtime_density_scale(0.50);
        let scaled_50 = sim.ambient_flake_count();
        assert!(scaled_50 < scaled_75);
        assert_eq!(
            scaled_50,
            ((baseline_flakes as f64) * 0.50).round() as usize
        );
        assert_eq!(sim.frame().flakes.len(), scaled_50);
        assert!((sim.config().intensity - baseline_intensity).abs() <= f32::EPSILON);

        // 0.0 scale reduces target to zero; negative values clamp to 0.0.
        sim.set_runtime_density_scale(-0.5);
        assert_eq!(sim.ambient_flake_count(), 0);
        assert_eq!(sim.frame().flakes.len(), 0);
        assert!((sim.config().intensity - baseline_intensity).abs() <= f32::EPSILON);

        // Restoring to 1.0 (or >1.0 clamped) restores baseline flake count.
        sim.set_runtime_density_scale(1.5);
        assert_eq!(sim.ambient_flake_count(), baseline_flakes);
        assert_eq!(sim.frame().flakes.len(), baseline_flakes);
        assert!((sim.config().intensity - baseline_intensity).abs() <= f32::EPSILON);

        // Paused scale changes take effect on resume without touching paused RNG.
        sim.set_paused(true);
        let rng_paused = sim.rng_state();
        sim.set_runtime_density_scale(0.50);
        assert_eq!(sim.rng_state(), rng_paused);
        assert_eq!(sim.ambient_flake_count(), baseline_flakes);
        sim.set_paused(false);
        sim.step(1.0 / 60.0);
        assert_eq!(sim.ambient_flake_count(), scaled_50);
    }

    #[test]
    fn display_scale_updates_ui_scale_max_drift_height_and_ambient_flake_radii() {
        let mut sim = Simulation::new(601);
        let win = WindowSurface::app(WindowId(1), Rect::new(100, 120, 500, 420), true);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![win],
            cursor: None,
        });

        assert_eq!(sim.display_scale(), 1.0);
        assert_eq!(sim.frame().ui_scale, 1.0);
        let avg_radius_1x: f32 = sim.frame().flakes.iter().map(|f| f.radius).sum::<f32>()
            / sim.frame().flakes.len().max(1) as f32;

        // Non-finite values are ignored; out-of-range finite values clamp to 0.75..=2.5.
        sim.set_display_scale(f32::NAN);
        sim.set_display_scale(f32::INFINITY);
        assert_eq!(sim.display_scale(), 1.0);

        sim.set_display_scale(0.2);
        assert_eq!(sim.display_scale(), 0.75);
        assert_eq!(sim.frame().ui_scale, 0.75);

        sim.set_display_scale(2.0);
        assert_eq!(sim.display_scale(), 2.0);
        assert_eq!(sim.frame().ui_scale, 2.0);

        let expected_cap = (f32::from(DEFAULT_MAX_DRIFT_HEIGHT) * sim.config().snow_depth * 2.0)
            .round()
            .clamp(6.0, 44.0) as u8;
        assert_eq!(sim.exposed_ledges()[0].max_height, expected_cap);

        let avg_radius_2x: f32 = sim.frame().flakes.iter().map(|f| f.radius).sum::<f32>()
            / sim.frame().flakes.len().max(1) as f32;
        assert!(
            avg_radius_2x > avg_radius_1x * 1.3,
            "expected larger flake radii at 2x scale: 1x={avg_radius_1x}, 2x={avg_radius_2x}"
        );

        // Theme, flake size, snow depth, melt speed, and frost vignette commands update live state.
        sim.apply_command(Command::SetTheme(wf_core::WinterTheme::ArcticAurora));
        sim.apply_command(Command::SetFrostVignette(0.72));
        sim.apply_command(Command::SetSnowDepth(0.5));
        sim.apply_command(Command::SetMeltSpeed(1.2));
        sim.apply_command(Command::SetFlakeSize(1.5));
        let frame = sim.frame();
        assert_eq!(frame.theme, wf_core::WinterTheme::ArcticAurora);
        assert!((frame.frost_vignette - 0.72).abs() < 1e-4);
        let depth_cap = (f32::from(DEFAULT_MAX_DRIFT_HEIGHT) * 0.5 * 2.0)
            .round()
            .clamp(6.0, 44.0) as u8;
        assert_eq!(sim.exposed_ledges()[0].max_height, depth_cap);
    }

    #[test]
    fn gentle_drag_inertia_retains_majority_mass_while_vigorous_shake_sheds_clumps() {
        let mut sim = Simulation::new(602);
        let id = WindowId(12);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, Rect::new(200, 200, 600, 500), true)],
            cursor: None,
        });

        // Build deep, visible drift on the window using direct test flakes with auto_spawn enabled.
        for x in (240..560).step_by(4) {
            for _ in 0..3 {
                sim.spawn_ambient_flake(test_flake(x as f32, 195.0), 0.0, 120.0);
            }
        }
        sim.step(0.1);
        let mass_before = sim.owner_drift_mass(id);
        assert!(mass_before > 100);
        let detached_before = sim.detached_count();

        // Gentle drag <= 12px retains ~85% of mass and spawns trailing detached flakes.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, Rect::new(208, 202, 608, 502), true)],
            cursor: None,
        });
        let mass_after_gentle = sim.owner_drift_mass(id);
        assert!(
            mass_after_gentle > (mass_before * 70) / 100 && mass_after_gentle < mass_before,
            "expected ~85% mass retained after gentle drag: before={mass_before}, after={mass_after_gentle}"
        );
        assert!(sim.detached_count() > detached_before);

        // Vigorous back-and-forth shake triggers VigorousShake and sheds cascade clumps.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, Rect::new(310, 202, 710, 502), true)],
            cursor: None,
        });
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, Rect::new(190, 202, 590, 502), true)],
            cursor: None,
        });
        assert_eq!(sim.owner_drift_mass(id), 0);
        assert!(sim.detached_count() > 0);

        // Fresh drift subjected to a direct vigorous reversal sheds cascade clumps.
        let mut shake_sim = Simulation::new(603);
        let shake_id = WindowId(13);
        shake_sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                shake_id,
                Rect::new(200, 200, 600, 500),
                true,
            )],
            cursor: None,
        });
        for x in (240..560).step_by(4) {
            for _ in 0..3 {
                shake_sim.spawn_ambient_flake(test_flake(x as f32, 195.0), 0.0, 120.0);
            }
        }
        shake_sim.step(0.1);
        // Prime velocity rightward, then slam leftward across >12px so MotionTracker classifies VigorousShake.
        shake_sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                shake_id,
                Rect::new(320, 200, 720, 500),
                true,
            )],
            cursor: None,
        });
        // Refill on new location, wait one stationary step? No: test rapid reversal while pile is intact.
        let mut sim_rev = Simulation::new(604);
        let rev_id = WindowId(14);
        sim_rev.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                rev_id,
                Rect::new(200, 200, 600, 500),
                true,
            )],
            cursor: None,
        });
        // 1px jitter doesn't shed; rapid 10px right then 120px left reverses velocity while retaining snow on first gentle step.
        for x in (240..560).step_by(4) {
            for _ in 0..3 {
                sim_rev.spawn_ambient_flake(test_flake(x as f32, 195.0), 0.0, 120.0);
            }
        }
        sim_rev.step(0.1);
        sim_rev.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                rev_id,
                Rect::new(210, 200, 610, 500),
                true,
            )],
            cursor: None,
        });
        assert!(sim_rev.owner_drift_mass(rev_id) > 0);
        sim_rev.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                rev_id,
                Rect::new(100, 200, 500, 500),
                true,
            )],
            cursor: None,
        });
        assert!(sim_rev.clump_count() > 0);
        assert_eq!(sim_rev.owner_drift_mass(rev_id), 0);
    }

    #[test]
    fn interactive_toy_and_shake_commands_mutate_frame_primitives_immediately() {
        let mut sim = Simulation::new(605);
        let win = WindowSurface::app(WindowId(1), Rect::new(200, 180, 650, 460), true);
        let taskbar = WindowSurface::taskbar(
            WindowId(2),
            Rect::new(0, 1030, 1920, 1080),
            wf_core::Edge::Top,
            true,
        );
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![win, taskbar],
            cursor: None,
        });

        assert!(sim.frame().snowplows.is_empty());
        assert!(sim.frame().snowmen.is_empty());

        sim.apply_command(Command::TriggerSnowplow);
        assert_eq!(sim.frame().snowplows.len(), 1);

        sim.apply_command(Command::TriggerSnowman);
        assert_eq!(sim.frame().snowmen.len(), 1);

        // Build drift and icicles, then shake all loose immediately.
        for x in (240..600).step_by(5) {
            for _ in 0..3 {
                sim.spawn_ambient_flake(test_flake(x as f32, 175.0), 0.0, 120.0);
            }
        }
        for _ in 0..180 {
            sim.step(1.0 / 60.0);
        }
        assert!(sim.owner_drift_mass(WindowId(1)) > 0);
        assert!(sim.icicle_count() > 0);

        sim.apply_command(Command::ShakeAllSnow);
        assert!(sim.clump_count() > 0);
        assert_eq!(sim.icicle_count(), 0);
        assert!(!sim.frame().shards.is_empty());
    }

    #[test]
    fn clustered_icicles_vary_spacing_and_snap_all_icicles_converts_to_shards() {
        let scene = Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                WindowId(1),
                Rect::new(100, 120, 900, 360),
                true,
            )],
            cursor: None,
        };
        let mut engine = icicles::IcicleEngine::new();
        let mut rng = rng::SplitMix64::new(777);
        engine.apply_scene(&scene, true, false);
        for _ in 0..240 {
            engine.step(1.0 / 30.0, &scene.monitors, true, true, &mut rng);
        }

        let mut icicles_out = Vec::new();
        let mut shards_out = Vec::new();
        engine.fill_frame(&mut icicles_out, &mut shards_out);
        assert!(icicles_out.len() >= 4);

        // Verify organic varied spacing (not all uniform intervals) and valid root widths/lengths.
        icicles_out.sort_by(|a, b| a.x.total_cmp(&b.x));
        let gaps: Vec<f32> = icicles_out.windows(2).map(|w| w[1].x - w[0].x).collect();
        let min_gap = gaps.iter().copied().fold(f32::MAX, f32::min);
        let max_gap = gaps.iter().copied().fold(0.0_f32, f32::max);
        assert!(min_gap >= 10.0 - 1e-3, "min gap too tight: {min_gap}");
        assert!(
            max_gap - min_gap > 5.0,
            "expected varied organic gaps, got min={min_gap}, max={max_gap}"
        );
        assert!(icicles_out.iter().all(|ic| ic.root_width <= 8.6));

        // Paused snap_all_icicles is a no-op; unpaused converts all attached slots into shards.
        let count_before = engine.icicle_count();
        engine.set_paused(true);
        engine.snap_all_icicles();
        assert_eq!(engine.icicle_count(), count_before);
        assert_eq!(engine.shard_count(), 0);

        engine.set_paused(false);
        engine.snap_all_icicles();
        assert_eq!(engine.icicle_count(), 0);
        assert_eq!(engine.shard_count(), count_before);
    }

    #[test]
    fn gentle_drag_30_diagonal_moves_retains_at_least_40_percent_and_trails_flakes() {
        let mut sim = Simulation::new(606);
        assert!(sim.config().snow_depth > 1.0);
        let id = WindowId(15);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, Rect::new(200, 200, 600, 500), true)],
            cursor: None,
        });

        for x in (230..570).step_by(4) {
            for _ in 0..4 {
                sim.spawn_ambient_flake(test_flake(x as f32, 195.0), 0.0, 120.0);
            }
        }
        sim.step(0.1);
        let initial_mass = sim.owner_drift_mass(id);
        assert!(initial_mass > 200);
        assert_eq!(sim.detached_count(), 0);

        for step in 1..=30 {
            let left = 200 + step * 2;
            let top = 200 + step;
            sim.apply_scene(Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(
                    id,
                    Rect::new(left, top, left + 400, top + 300),
                    true,
                )],
                cursor: None,
            });
        }

        let final_mass = sim.owner_drift_mass(id);
        assert!(
            final_mass * 100 >= initial_mass * 40,
            "expected at least 40% mass retained after 30 gentle diagonal moves: initial={initial_mass}, final={final_mass}"
        );
        assert!(
            sim.detached_count() > 0,
            "expected trailing detached flakes to be emitted across gentle drags"
        );
    }

    #[test]
    fn live_snow_pillow_deposits_wider_puff_than_static_and_accumulates_under_gentle_melt() {
        let mut static_sim = Simulation::with_config(701, static_sim_config());
        let mut live_sim = Simulation::new(702);
        live_sim.set_runtime_density_scale(0.0);
        let win = WindowSurface::app(WindowId(1), Rect::new(200, 200, 500, 450), true);
        let scene = Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![win],
            cursor: None,
        };
        static_sim.apply_scene(scene.clone());
        live_sim.apply_scene(scene);

        static_sim.spawn_ambient_flake(test_flake(350.0, 195.0), 0.0, 120.0);
        live_sim.spawn_ambient_flake(test_flake(350.0, 195.0), 0.0, 120.0);
        static_sim.step(0.1);
        live_sim.step(0.1);

        // Static mode keeps the exact 5-column spread; live auto_spawn mode deposits the 23-column dome pillow.
        assert_eq!(static_sim.owner_drift_mass(WindowId(1)), 9);
        assert_eq!(live_sim.owner_drift_mass(WindowId(1)), 39);
        let static_cols = static_sim.owners[&WindowId(1)]
            .cells
            .iter()
            .filter(|&&h| h > 0)
            .count();
        let live_cols = live_sim.owners[&WindowId(1)]
            .cells
            .iter()
            .filter(|&&h| h > 0)
            .count();
        assert_eq!(static_cols, 5);
        assert!(
            live_cols >= 15,
            "expected relaxed pillow width >= 15, got {live_cols}"
        );

        // With default melt_speed (0.12), both GentleSnow and WinterStorm accumulate steady drifts.
        for preset in [
            wf_core::WeatherPreset::GentleSnow,
            wf_core::WeatherPreset::WinterStorm,
        ] {
            let mut weather_sim = Simulation::new(703);
            let mut cfg = AppConfig::default();
            cfg.apply_command(Command::SetPreset(preset));
            weather_sim.apply_config(cfg);
            weather_sim.apply_scene(Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(
                    WindowId(1),
                    Rect::new(200, 240, 800, 640),
                    true,
                )],
                cursor: None,
            });
            for _ in 0..300 {
                weather_sim.step(1.0 / 30.0);
            }
            let mass_10s = weather_sim.owner_drift_mass(WindowId(1));
            for _ in 0..300 {
                weather_sim.step(1.0 / 30.0);
            }
            let mass_20s = weather_sim.owner_drift_mass(WindowId(1));
            assert!(
                mass_10s > 500 && mass_20s > mass_10s,
                "expected steady growth under {preset:?} with default melt: 10s={mass_10s}, 20s={mass_20s}"
            );
        }
    }

    #[test]
    fn gentle_drag_40_moves_translates_snow_and_icicles_caps_shed_and_snaps_on_shake() {
        let mut sim = Simulation::new(801);
        sim.set_runtime_density_scale(0.0);
        let id = WindowId(81);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, Rect::new(200, 200, 600, 480), true)],
            cursor: None,
        });

        // Grow icicles first, then deposit a localized snowbank in owner-local [140..280] (screen [340..480]).
        for _ in 0..180 {
            sim.step(1.0 / 30.0);
        }
        for x in (348..472).step_by(4) {
            for _ in 0..4 {
                sim.spawn_ambient_flake(test_flake(x as f32, 195.0), 0.0, 120.0);
            }
        }
        sim.step(0.1);

        let initial_mass = sim.owner_drift_mass(id);
        assert!(initial_mass > 300);
        let initial_icicles = sim.icicle_count();
        assert!(initial_icicles > 0);
        let initial_icicle_snapshot: Vec<Icicle> = sim.frame().icicles.to_vec();

        // Owner-local left margin [0..80] starts empty.
        assert!(
            sim.owners[&id].cells[0..80].iter().all(|&h| h == 0),
            "expected left edge margin to start empty"
        );

        for step in 1..=40 {
            let detached_before = sim.detached_count();
            let left = 200 + step * 2;
            let top = 200 + step;
            sim.apply_scene_with_dt(
                Scene {
                    monitors: vec![monitor_1080p()],
                    surfaces: vec![WindowSurface::app(
                        id,
                        Rect::new(left, top, left + 400, top + 280),
                        true,
                    )],
                    cursor: None,
                },
                1.0 / 30.0,
            );
            let shed_delta = sim.detached_count().saturating_sub(detached_before);
            assert!(
                shed_delta <= MAX_GENTLE_SHED_COLS,
                "shed count {shed_delta} exceeded MAX_GENTLE_SHED_COLS on step {step}"
            );
        }

        // Snow translated in owner-local coordinates: left margin stays empty, interior carries snow.
        assert!(
            sim.owners[&id].cells[0..80].iter().all(|&h| h == 0),
            "snow shifted backward in owner-local coordinates instead of moving with window"
        );
        assert!(
            sim.owners[&id].cells[140..280].iter().any(|&h| h >= 3),
            "expected carried snowbank to remain in owner-local interior"
        );

        let final_mass = sim.owner_drift_mass(id);
        assert!(
            final_mass * 100 >= initial_mass * 85,
            "expected >= 85% mass retained across 40 gentle moves: initial={initial_mass}, final={final_mass}"
        );

        // Emitted powder-puff detached flakes use soft sprites 0 or 6 and larger radii.
        assert!(!sim.detached.is_empty());
        assert!(
            sim.detached
                .iter()
                .all(|f| (f.sprite == 0 || f.sprite == 6) && f.radius >= 2.2)
        );

        // Icicles remained attached and translated by total (80, 40) across all 40 gentle drags.
        assert_eq!(sim.icicle_count(), initial_icicles);
        assert!(sim.frame().shards.is_empty());
        for (before, after) in initial_icicle_snapshot
            .iter()
            .zip(sim.frame().icicles.iter())
        {
            assert!((after.x - (before.x + 80.0)).abs() < 1e-3);
            assert_eq!(after.root_y, before.root_y + 40);
        }

        // Vigorous shake snaps icicles into shards and sheds the snowbank.
        sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(id, Rect::new(420, 240, 820, 520), true)],
                cursor: None,
            },
            1.0 / 60.0,
        );
        sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(id, Rect::new(220, 240, 620, 520), true)],
                cursor: None,
            },
            1.0 / 60.0,
        );
        assert_eq!(sim.icicle_count(), 0);
        assert!(!sim.frame().shards.is_empty());
        assert_eq!(sim.owner_drift_mass(id), 0);
    }

    #[test]
    fn apply_scene_with_dt_scales_window_velocity_and_clamps_invalid_dt() {
        let id = WindowId(82);
        let start_rect = Rect::new(200, 200, 500, 450);
        let moved_rect = Rect::new(210, 204, 510, 454);

        let mut fast_sim = Simulation::new(802);
        let mut slow_sim = Simulation::new(802);
        fast_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(id, start_rect, true)],
                cursor: None,
            },
            0.01,
        );
        slow_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(id, start_rect, true)],
                cursor: None,
            },
            0.10,
        );

        fast_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(id, moved_rect, true)],
                cursor: None,
            },
            0.01,
        );
        slow_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(id, moved_rect, true)],
                cursor: None,
            },
            0.10,
        );

        let fast_motion = fast_sim.motion_tracker.motion(id).expect("fast motion");
        let slow_motion = slow_sim.motion_tracker.motion(id).expect("slow motion");
        assert!(fast_motion.vx.is_finite() && fast_motion.vy.is_finite());
        assert!(slow_motion.vx.is_finite() && slow_motion.vy.is_finite());
        assert!(fast_motion.vx > slow_motion.vx * 1.5);
        assert!(fast_motion.vy > slow_motion.vy * 1.5);

        // Non-finite or non-positive dt falls back cleanly without NaN poisoning.
        fast_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(id, Rect::new(214, 206, 514, 456), true)],
                cursor: None,
            },
            f32::NAN,
        );
        let fallback_motion = fast_sim.motion_tracker.motion(id).expect("fallback motion");
        assert!(fallback_motion.vx.is_finite() && fallback_motion.vy.is_finite());
    }

    #[test]
    fn live_pillow_deposition_and_relaxation_avoids_45_deg_slopes_and_spike_tips() {
        let mut sim = Simulation::new(803);
        sim.set_runtime_density_scale(0.0);
        let id = WindowId(83);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, Rect::new(100, 200, 500, 500), true)],
            cursor: None,
        });

        // Drop a heavy cluster of flakes to build a tall snowbank mound.
        for offset in -6..=6 {
            for _ in 0..4 {
                sim.spawn_ambient_flake(test_flake((300 + offset) as f32, 195.0), 0.0, 120.0);
            }
        }
        for _ in 0..60 {
            sim.step(1.0 / 30.0);
        }

        let owner = &sim.owners[&id];
        let max_h = owner.cells.iter().copied().max().unwrap_or(0);
        assert!(max_h >= 8, "expected substantial mound, got max_h={max_h}");

        // Across the exposed interior run, verify gentle curvature (no 1px spike tips or 45-deg slopes).
        for idx in 1..(owner.cells.len() - 1) {
            let h = owner.cells[idx];
            if h >= 3 {
                assert!(
                    !(h > owner.cells[idx - 1] && h > owner.cells[idx + 1]),
                    "isolated 1px spike tip at idx={idx}: {:?}",
                    &owner.cells[idx - 1..=idx + 1]
                );
            }
        }
        for idx in 0..(owner.cells.len() - 2) {
            let h0 = owner.cells[idx];
            let h2 = owner.cells[idx + 2];
            assert!(
                h0.abs_diff(h2) <= 1 || (h0 < 3 && h2 < 3),
                "steep 45-degree 2-step slope at idx={idx}: {:?}",
                &owner.cells[idx..=idx + 2]
            );
        }
    }

    #[test]
    fn melt_speed_command_visibly_melts_icicles_in_simulation() {
        let mut slow_sim = Simulation::new(804);
        let mut fast_sim = Simulation::new(804);
        let scene = Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                WindowId(84),
                Rect::new(200, 150, 700, 400),
                true,
            )],
            cursor: None,
        };
        slow_sim.apply_scene(scene.clone());
        fast_sim.apply_scene(scene);

        for _ in 0..180 {
            slow_sim.step(1.0 / 30.0);
            fast_sim.step(1.0 / 30.0);
        }
        assert!(slow_sim.icicle_count() > 0);
        assert_eq!(slow_sim.icicle_count(), fast_sim.icicle_count());

        // Turn off snowfall and set high melt_speed on fast_sim while keeping icicles enabled.
        slow_sim.config.auto_spawn = false;
        fast_sim.config.auto_spawn = false;
        slow_sim.ambient.clear();
        fast_sim.ambient.clear();
        slow_sim.apply_command(Command::SetMeltSpeed(0.12));
        fast_sim.apply_command(Command::SetMeltSpeed(1.9));

        for _ in 0..180 {
            slow_sim.step(1.0 / 30.0);
            fast_sim.step(1.0 / 30.0);
        }

        let slow_total: f32 = slow_sim.frame().icicles.iter().map(|i| i.length).sum();
        let fast_total: f32 = fast_sim.frame().icicles.iter().map(|i| i.length).sum();
        assert!(
            fast_total < slow_total * 0.5,
            "expected SetMeltSpeed(1.9) to visibly melt icicles: slow={slow_total}, fast={fast_total}"
        );
    }

    #[test]
    fn gentle_drag_is_rate_independent_across_30hz_and_10hz_while_teleports_detach() {
        let win_id = WindowId(90);
        let base_rect = Rect::new(120, 140, 620, 420);

        let setup_sim = || {
            let mut s = Simulation::new(901);
            s.set_runtime_density_scale(0.0);
            s.apply_scene(Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(win_id, base_rect, true)],
                cursor: None,
            });
            for x in (160..580).step_by(5) {
                for _ in 0..2 {
                    s.spawn_ambient_flake(test_flake(x as f32, 134.0), 0.0, 120.0);
                }
            }
            for _ in 0..240 {
                s.step(1.0 / 60.0);
            }
            s
        };

        // Steady 400 px/s drag over 3.0s at 30 Hz (13.3 px/step) and 10 Hz (40 px/step).
        let mut sim_30hz = setup_sim();
        let mut sim_10hz = setup_sim();
        let init_30 = sim_30hz.owner_drift_mass(win_id);
        let init_10 = sim_10hz.owner_drift_mass(win_id);
        let icicles_30 = sim_30hz.icicle_count();
        let icicles_10 = sim_10hz.icicle_count();
        assert!(init_30 > 200 && icicles_30 > 0);
        assert_eq!(init_30, init_10);
        assert_eq!(icicles_30, icicles_10);

        for frame in 1..=180usize {
            let left = base_rect.left + ((frame as f32) * (400.0 / 60.0)).round() as i32;
            let top = base_rect.top + ((frame as f32) * (90.0 / 60.0)).round() as i32;
            let rect = Rect::new(
                left,
                top,
                left + base_rect.width(),
                top + base_rect.height(),
            );
            if frame % 2 == 0 {
                sim_30hz.apply_scene_with_dt(
                    Scene {
                        monitors: vec![monitor_1080p()],
                        surfaces: vec![WindowSurface::app(win_id, rect, true)],
                        cursor: None,
                    },
                    2.0 / 60.0,
                );
            }
            if frame % 6 == 0 {
                sim_10hz.apply_scene_with_dt(
                    Scene {
                        monitors: vec![monitor_1080p()],
                        surfaces: vec![WindowSurface::app(win_id, rect, true)],
                        cursor: None,
                    },
                    6.0 / 60.0,
                );
            }
            sim_30hz.step(1.0 / 60.0);
            sim_10hz.step(1.0 / 60.0);
        }

        let rem_30 = sim_30hz.owner_drift_mass(win_id);
        let rem_10 = sim_10hz.owner_drift_mass(win_id);
        assert!(
            rem_30 * 100 >= init_30 * 75,
            "30 Hz gentle drag should retain >= 75% mass: init={init_30}, rem={rem_30}"
        );
        assert!(
            rem_10 * 100 >= init_10 * 75,
            "10 Hz gentle drag should retain >= 75% mass: init={init_10}, rem={rem_10}"
        );
        assert!(sim_30hz.icicle_count() > 0 && sim_10hz.icicle_count() > 0);

        // A true >180px teleport still detaches snow and snaps icicles cleanly.
        sim_30hz.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(
                    win_id,
                    Rect::new(20, 20, 20 + base_rect.width(), 20 + base_rect.height()),
                    true,
                )],
                cursor: None,
            },
            1.0 / 30.0,
        );
        assert_eq!(sim_30hz.owner_drift_mass(win_id), 0);
        assert_eq!(sim_30hz.icicle_count(), 0);
    }

    #[test]
    fn vigorous_shake_sheds_progressively_keeping_remnant_and_shattering_icicles() {
        let front = WindowId(91);
        let back = WindowId(92);
        let mut sim = Simulation::new(902);
        sim.set_runtime_density_scale(0.0);

        let base_front = Rect::new(200, 120, 700, 380);
        let back_rect = Rect::new(100, 500, 900, 760);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![
                WindowSurface::app(front, base_front, true),
                WindowSurface::app(back, back_rect, true),
            ],
            cursor: None,
        });
        for x in (240..660).step_by(5) {
            for _ in 0..3 {
                sim.spawn_ambient_flake(test_flake(x as f32, 114.0), 0.0, 120.0);
            }
        }
        for _ in 0..360 {
            sim.step(1.0 / 30.0);
        }

        let initial_front_mass = sim.owner_drift_mass(front);
        let initial_icicles = sim.icicle_count();
        assert!(initial_front_mass > 300 && initial_icicles > 0);

        // Apply back-and-forth shake reversals and verify partial clump shedding with intact remnant.
        for &(offset_x, dt) in &[(40, 0.05), (-42, 0.05), (42, 0.05)] {
            let rect = Rect::new(
                base_front.left + offset_x,
                base_front.top,
                base_front.right + offset_x,
                base_front.bottom,
            );
            sim.apply_scene_with_dt(
                Scene {
                    monitors: vec![monitor_1080p()],
                    surfaces: vec![
                        WindowSurface::app(front, rect, true),
                        WindowSurface::app(back, back_rect, true),
                    ],
                    cursor: None,
                },
                dt,
            );
            sim.step(dt);
        }

        let remnant_mass = sim.owner_drift_mass(front);
        assert!(
            remnant_mass > 0 && remnant_mass < initial_front_mass,
            "shake should shed mass while preserving an active remnant: init={initial_front_mass}, rem={remnant_mass}"
        );
        assert!(sim.clump_count() > 0);
        assert!(!sim.frame().shards.is_empty());

        // Let shed clumps settle onto the lower window and verify splash + lower-ledge mass gain.
        for _ in 0..90 {
            sim.step(1.0 / 30.0);
        }
        assert!(sim.owner_drift_mass(back) > 0);
    }

    #[test]
    fn occlusion_cover_and_clump_landing_emit_powder_puffs() {
        let mut sim = Simulation::new(903);
        sim.set_runtime_density_scale(0.0);
        let back = WindowId(93);
        let front = WindowId(94);
        let back_rect = Rect::new(100, 220, 600, 500);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(back, back_rect, true)],
            cursor: None,
        });
        for x in (140..360).step_by(6) {
            for _ in 0..3 {
                sim.spawn_ambient_flake(test_flake(x as f32, 214.0), 0.0, 120.0);
            }
        }
        for _ in 0..40 {
            sim.step(1.0 / 30.0);
        }
        assert!(sim.owner_drift_mass(back) > 100);

        // Cover back's snowbank with a newly opened front window -> emits displaced puffs.
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![
                WindowSurface::app(front, Rect::new(100, 140, 420, 320), true),
                WindowSurface::app(back, back_rect, true),
            ],
            cursor: None,
        });
        assert!(
            !sim.detached.is_empty(),
            "covering an active snowbank should emit displaced powder puffs"
        );
    }

    #[test]
    fn depth_aware_spawning_uses_soft_bokeh_for_near_and_crystals_for_mid() {
        let mut sim = Simulation::new(2026);
        let win = WindowId(1);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(win, Rect::new(100, 120, 600, 420), true)],
            cursor: None,
        });

        let frame = sim.frame();
        assert!(!frame.flakes.is_empty());

        let mut near_count = 0usize;
        let mut far_count = 0usize;
        let mut mid_crisp_crystals = 0usize;
        for flake in frame.flakes {
            match flake.depth {
                DepthLayer::Near => {
                    near_count += 1;
                    assert!(
                        [0, 5, 6].contains(&flake.sprite),
                        "expected soft bokeh/puff sprite for Near depth, got {}",
                        flake.sprite
                    );
                    assert!(
                        (172..=224).contains(&flake.alpha),
                        "expected translucent foreground bokeh alpha, got {}",
                        flake.alpha
                    );
                }
                DepthLayer::Far => {
                    far_count += 1;
                    assert!(
                        [0, 3, 6].contains(&flake.sprite),
                        "expected delicate distant sprite for Far depth, got {}",
                        flake.sprite
                    );
                }
                DepthLayer::Mid => {
                    if [1, 2, 4, 7].contains(&flake.sprite) {
                        mid_crisp_crystals += 1;
                    }
                }
            }
        }
        assert!(near_count > 0 && far_count > 0);
        assert!(
            mid_crisp_crystals > 0,
            "expected varied crisp crystals across Mid depth layer"
        );
    }

    #[test]
    fn live_flakes_land_at_visible_drift_crest_height() {
        let mut sim = Simulation::new(777);
        sim.set_runtime_density_scale(0.0);
        let win = WindowId(55);
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(win, Rect::new(100, 220, 500, 500), true)],
            cursor: None,
        });
        if let Some(owner) = sim.owners.get_mut(&win) {
            owner.cells.fill(14);
        }
        let initial_mass = sim.owner_drift_mass(win);
        assert_eq!(initial_mass, 400 * 14);

        // Spawn at y=204 moving +4 px in 1 step -> crosses visible crest (220 - 14 = 206) without reaching y=220.
        sim.spawn_ambient_flake(test_flake(250.0, 204.0), 0.0, 120.0);
        sim.step(1.0 / 30.0);

        assert!(
            sim.owner_drift_mass(win) > initial_mass,
            "expected live flake to settle on visible crest at y=206"
        );
        assert!(
            sim.frame().flakes.iter().all(|f| f.y < 0.0),
            "expected landed live flake to respawn above monitor top before reaching bare ledge y=220"
        );
    }

    #[test]
    fn mixed_dpi_monitors_size_flakes_per_monitor_and_rescale_across_seam() {
        let mut sim = Simulation::new(404);
        let left = Rect::new(-1920, 0, 0, 1080);
        let right = Rect::new(0, 0, 3840, 2160);
        sim.apply_scene(Scene {
            monitors: vec![left, right],
            surfaces: vec![],
            cursor: None,
        });
        sim.set_monitor_scales(vec![(left, 1.0), (right, 2.0)]);

        let flakes = sim.frame().flakes;
        let left_radii: Vec<f32> = flakes
            .iter()
            .filter(|f| f.x < 0.0)
            .map(|f| f.radius)
            .collect();
        let right_radii: Vec<f32> = flakes
            .iter()
            .filter(|f| f.x >= 0.0)
            .map(|f| f.radius)
            .collect();
        assert!(!left_radii.is_empty() && !right_radii.is_empty());
        let left_avg = left_radii.iter().sum::<f32>() / left_radii.len() as f32;
        let right_avg = right_radii.iter().sum::<f32>() / right_radii.len() as f32;
        assert!(
            right_avg > left_avg * 1.6,
            "expected 200% monitor flakes to average >1.6x larger than 100% monitor: left={left_avg:.2}, right={right_avg:.2}"
        );

        // Track a specific ambient flake crossing the x=0 seam from 1.0 -> 2.0.
        sim.ambient.clear();
        sim.set_runtime_density_scale(0.0);
        sim.ambient.push(AmbientFlake {
            x: -2.0,
            y: 200.0,
            vx: 120.0,
            vy: 0.0,
            sway_phase: 0.0,
            sway_amp: 0.0,
            radius: 3.0,
            base_radius: Some(3.0),
            sprite: 0,
            alpha: 200,
            pass_through: true,
            depth: DepthLayer::Mid,
            rotation_rad: 0.0,
            rot_speed: 0.0,
            flutter_phase: 0.0,
        });
        sim.step(0.05);
        assert!(
            sim.ambient[0].x > 0.0,
            "flake should cross seam into 2.0 monitor"
        );
        assert!(
            sim.ambient[0].radius >= 5.5,
            "expected crossing flake to rescale cleanly to 2.0x (~6.0), got {}",
            sim.ambient[0].radius
        );
    }

    #[test]
    fn bezel_overhang_clamps_against_foreground_windows_and_monitor_bottom() {
        let mut sim = Simulation::new(606);
        sim.set_monitor_bottom_fallback(true);
        let front = WindowId(1);
        let back = WindowId(2);
        sim.apply_scene(Scene {
            monitors: vec![Rect::new(0, 0, 1920, 1080)],
            surfaces: vec![
                WindowSurface::app(front, Rect::new(260, 202, 520, 480), true),
                WindowSurface::app(back, Rect::new(100, 200, 600, 500), true),
            ],
            cursor: None,
        });
        if let Some(pile) = sim.owners.get_mut(&back) {
            pile.cells.fill(12);
        }
        for owner in sim.owners.values_mut() {
            if owner.kind == SurfaceKind::MonitorBottom {
                owner.cells.fill(12);
            }
        }
        sim.refresh_ledges_and_caps();
        sim.rebuild_frame();

        let frame = sim.frame();
        assert_eq!(frame.drifts.len(), frame.drift_overhangs.len());
        let back_idx = frame
            .drifts
            .iter()
            .position(|d| d.owner == back)
            .expect("back drift missing");
        assert!(
            frame.drift_overhang(back_idx, 4) <= 2,
            "expected foreground window 2px below back ledge to clamp overhang to <= 2px, got {}",
            frame.drift_overhang(back_idx, 4)
        );
        let bottom_idx = frame
            .drifts
            .iter()
            .position(|d| d.owner.0 >= 0xFFFF_0000_0000_0000)
            .expect("monitor bottom drift missing");
        assert_eq!(
            frame.drift_overhang(bottom_idx, 4),
            0,
            "MonitorBottom fallback surface must suppress bezel overhang"
        );
    }

    #[test]
    fn hidpi_200_percent_drag_and_shake_stay_progressive() {
        let mut sim = Simulation::new(808);
        sim.set_runtime_density_scale(0.0);
        let mon_4k = Rect::new(0, 0, 3840, 2160);
        let win = WindowId(77);
        sim.set_display_scale(2.0);
        sim.set_monitor_scales(vec![(mon_4k, 2.0)]);

        let mut rect = Rect::new(400, 300, 1200, 900);
        sim.apply_scene_with_dt(
            Scene {
                monitors: vec![mon_4k],
                surfaces: vec![WindowSurface::app(win, rect, true)],
                cursor: None,
            },
            1.0 / 30.0,
        );
        if let Some(owner) = sim.owners.get_mut(&win) {
            owner.cells.fill(12);
        }
        let initial_mass = sim.owner_drift_mass(win);

        // 960 physical px/s (480 logical px/s at 200% DPI): exceeds unscaled 850 but <= 850 * 2.0!
        for _ in 0..10 {
            rect = Rect::new(rect.left + 32, rect.top, rect.right + 32, rect.bottom);
            sim.apply_scene_with_dt(
                Scene {
                    monitors: vec![mon_4k],
                    surfaces: vec![WindowSurface::app(win, rect, true)],
                    cursor: None,
                },
                1.0 / 30.0,
            );
        }
        let after_drag_mass = sim.owner_drift_mass(win);
        assert!(
            after_drag_mass >= (initial_mass * 85) / 100,
            "200% HiDPI gentle drag should retain >= 85% mass: initial={initial_mass}, after={after_drag_mass}"
        );

        // Vigorous HiDPI shake (+-36 physical px reversals at 30Hz -> ~2160 physical px/s): sheds clumps progressively while keeping a remnant.
        let mut max_clumps = 0usize;
        for step in 0..8 {
            let offset = if step % 2 == 0 { 36 } else { -36 };
            let srect = Rect::new(
                rect.left + offset,
                rect.top,
                rect.right + offset,
                rect.bottom,
            );
            sim.apply_scene_with_dt(
                Scene {
                    monitors: vec![mon_4k],
                    surfaces: vec![WindowSurface::app(win, srect, true)],
                    cursor: None,
                },
                1.0 / 30.0,
            );
            max_clumps = max_clumps.max(sim.frame().clumps.len());
        }
        let after_shake_mass = sim.owner_drift_mass(win);
        assert!(max_clumps > 0, "HiDPI shake must shed cascade clumps");
        assert!(
            after_shake_mass > 0 && after_shake_mass < after_drag_mass,
            "HiDPI shake should shed progressively while preserving a snow remnant: after_drag={after_drag_mass}, after_shake={after_shake_mass}"
        );
    }

    #[test]
    fn centered_shake_retains_rounded_remnant_across_60_30_10hz_and_two_speeds() {
        for &snapshot_every in &[1usize, 2, 6] {
            for &shake_hz in &[1.8_f32, 3.0] {
                let mut sim = Simulation::new(0x0057_4631);
                sim.set_runtime_density_scale(0.0);
                let screen = monitor_1080p();
                let front_id = WindowId(1);
                let back_id = WindowId(2);
                let mut front_rect = Rect::new(260, 150, 740, 350);
                let back_rect = Rect::new(200, 440, 1080, 650);
                let snapshot_dt = snapshot_every as f32 / 60.0;

                sim.apply_scene_with_dt(
                    Scene {
                        monitors: vec![screen],
                        surfaces: vec![
                            WindowSurface::app(front_id, front_rect, true),
                            WindowSurface::app(back_id, back_rect, true),
                        ],
                        cursor: None,
                    },
                    snapshot_dt,
                );
                if let Some(owner) = sim.owners.get_mut(&front_id) {
                    owner.cells.fill(14);
                }
                let pre_shake_mass = sim.owner_drift_mass(front_id);
                assert!(pre_shake_mass > 1000);

                // Centered drag away from screen edges and still above back_rect.
                let mut front_fx = front_rect.left as f32;
                let mut front_fy = front_rect.top as f32;
                for drag_frame in 0..90 {
                    front_fx += 160.0 / 90.0;
                    front_fy += 45.0 / 90.0;
                    front_rect = Rect::new(
                        front_fx.round() as i32,
                        front_fy.round() as i32,
                        front_fx.round() as i32 + 480,
                        front_fy.round() as i32 + 200,
                    );
                    if drag_frame % snapshot_every == 0 {
                        sim.apply_scene_with_dt(
                            Scene {
                                monitors: vec![screen],
                                surfaces: vec![
                                    WindowSurface::app(front_id, front_rect, true),
                                    WindowSurface::app(back_id, back_rect, true),
                                ],
                                cursor: None,
                            },
                            snapshot_dt,
                        );
                    }
                    sim.step(1.0 / 60.0);
                }
                let shake_origin = front_rect;

                let mut peak_chunks = 0usize;
                let mut max_detached = 0usize;
                for frame_i in 0..150 {
                    let t = frame_i as f32 / 60.0;
                    let dx = (45.0 * (t * std::f32::consts::TAU * shake_hz).sin()).round() as i32;
                    front_rect = Rect::new(
                        shake_origin.left + dx,
                        shake_origin.top,
                        shake_origin.right + dx,
                        shake_origin.bottom,
                    );
                    if frame_i % snapshot_every == 0 {
                        sim.apply_scene_with_dt(
                            Scene {
                                monitors: vec![screen],
                                surfaces: vec![
                                    WindowSurface::app(front_id, front_rect, true),
                                    WindowSurface::app(back_id, back_rect, true),
                                ],
                                cursor: None,
                            },
                            snapshot_dt,
                        );
                    }
                    sim.step(1.0 / 60.0);
                    peak_chunks = peak_chunks.max(sim.clump_count());
                    max_detached = max_detached.max(sim.detached_count());
                }

                let post_shake_mass = sim.owner_drift_mass(front_id);
                let pct = (post_shake_mass as f32 * 100.0) / pre_shake_mass as f32;
                assert!(
                    (20.0..=85.0).contains(&pct),
                    "expected 20%..=85% rounded remnant for snap_every={snapshot_every} shake_hz={shake_hz}: init={pre_shake_mass}, post={post_shake_mass} ({pct:.1}%)"
                );
                assert!(
                    peak_chunks > 0 && max_detached > 0,
                    "expected visible falling chunks and powder trails for snap_every={snapshot_every} shake_hz={shake_hz}"
                );

                // Count comb slits inside front drift contour.
                let front_segs: Vec<_> = sim
                    .frame()
                    .drifts
                    .iter()
                    .filter(|d| d.owner == front_id)
                    .copied()
                    .collect();
                let mut comb_slits = 0usize;
                for pair in front_segs.windows(2) {
                    if pair[1].x0 - pair[0].x1() <= 3 {
                        comb_slits += 1;
                    }
                }
                assert_eq!(
                    comb_slits, 0,
                    "expected zero 1..=3px comb slits in shaken remnant (snap_every={snapshot_every}, shake_hz={shake_hz})"
                );

                // Close front directly above back -> surviving remnant deposits cleanly onto back.
                let back_before = sim.owner_drift_mass(back_id);
                sim.apply_scene_with_dt(
                    Scene {
                        monitors: vec![screen],
                        surfaces: vec![WindowSurface::app(back_id, back_rect, true)],
                        cursor: None,
                    },
                    snapshot_dt,
                );
                for _ in 0..90 {
                    sim.step(1.0 / 60.0);
                }
                let back_after = sim.owner_drift_mass(back_id);
                assert!(
                    back_after > back_before + 100,
                    "closing upper remnant above lower ledge must increase back drift mass: before={back_before}, after={back_after}"
                );
            }
        }
    }

    #[test]
    fn settled_bank_forms_broad_gentle_domes_without_sharp_triangular_peaks() {
        let mut single_owner = OwnerPile {
            kind: SurfaceKind::AppWindow,
            rect: Rect::new(0, 100, 240, 260),
            anchor_left: 0,
            anchor_top: 100,
            moving: false,
            cells: vec![0u8; 240],
            caps: vec![18u8; 240],
            jitter_stash: Vec::new(),
        };
        deposit_live_snow_pillow(&mut single_owner, 120);
        let single_footprint = single_owner.cells.iter().filter(|&&h| h > 0).count();
        assert!(
            single_footprint >= 23,
            "expected >= 23 non-zero columns from a single center pillow landing, got {single_footprint}"
        );

        let mut owner = OwnerPile {
            kind: SurfaceKind::AppWindow,
            rect: Rect::new(0, 100, 240, 260),
            anchor_left: 0,
            anchor_top: 100,
            moving: false,
            cells: vec![0u8; 240],
            caps: vec![18u8; 240],
            jitter_stash: Vec::new(),
        };
        for step in 0..48usize {
            let hit_x = 40 + ((step * 37) % 160) as i32;
            deposit_live_snow_pillow(&mut owner, hit_x);
        }
        let multi_footprint = owner.cells.iter().filter(|&&h| h > 0).count();
        assert!(
            multi_footprint >= 180,
            "expected broad continuous coverage from multi-point landings, got {multi_footprint}"
        );
        for idx in 1..(owner.cells.len() - 1) {
            let h = owner.cells[idx];
            assert!(
                !(h > owner.cells[idx - 1] && h > owner.cells[idx + 1]),
                "unexpected isolated 1px spike tip at idx={idx}: {:?}",
                &owner.cells[idx - 1..=idx + 1]
            );
        }
        for idx in 3..(owner.cells.len() - 6) {
            let diff = owner.cells[idx].abs_diff(owner.cells[idx + 3]);
            assert!(
                diff <= 2,
                "expected gentle 3-step slope <= 2px at idx={idx}, got diff={diff} ({:?})",
                &owner.cells[idx..=idx + 3]
            );
        }
    }

    #[test]
    fn strong_wind_and_wind_mode_changes_maintain_full_screen_and_upwind_snow_coverage() {
        let mut sim = Simulation::new(0x5749_4E44);
        let screen = Rect::new(0, 0, 1280, 720);
        let taskbar_id = WindowId(10);
        let win_id = WindowId(11);
        sim.apply_scene(Scene {
            monitors: vec![screen],
            surfaces: vec![
                WindowSurface::taskbar(taskbar_id, Rect::new(0, 672, 1280, 720), Edge::Top, true),
                WindowSurface::app(win_id, Rect::new(80, 260, 1200, 560), true),
            ],
            cursor: None,
        });

        let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::Blizzard));
        let _ = sim.apply_command(Command::SetWind(0.9));
        let _ = sim.apply_command(Command::SetWindMode(wf_core::WindMode::Swirling));

        for _ in 0..480 {
            sim.step(1.0 / 30.0);
        }

        let left_flakes = sim.ambient.iter().filter(|f| f.x < 426.0).count();
        let right_flakes = sim.ambient.iter().filter(|f| f.x >= 853.0).count();
        assert!(
            left_flakes >= 12 && right_flakes >= 12,
            "expected full-screen ambient coverage under +0.9 swirling wind: left={left_flakes}, right={right_flakes}"
        );

        let win_cells = &sim.owners[&win_id].cells;
        let left_mass: u32 = win_cells[..win_cells.len() / 3]
            .iter()
            .map(|&h| u32::from(h))
            .sum();
        let right_mass: u32 = win_cells[(win_cells.len() * 2) / 3..]
            .iter()
            .map(|&h| u32::from(h))
            .sum();
        assert!(
            left_mass > 200 && right_mass > 200,
            "upwind/downwind ledge thirds must both accumulate under strong right wind: left={left_mass}, right={right_mass}"
        );

        // Switch wind direction & mode via live commands and clear snow so accumulation must rebuild across thirds.
        let _ = sim.apply_command(Command::ClearSnow);
        let _ = sim.apply_command(Command::SetWind(-0.9));
        let _ = sim.apply_command(Command::SetWindMode(wf_core::WindMode::Gusty));

        // Detached spray particle must also be carried downwind under live auto_spawn wind.
        sim.detached.push(DetachedFlake {
            x: 640.0,
            y: 120.0,
            vx: 0.0,
            vy: 20.0,
            radius: 3.0,
            sprite: 0,
            alpha: 220,
            ttl: 2.0,
            max_ttl: 2.0,
        });

        for _ in 0..480 {
            sim.step(1.0 / 30.0);
        }

        assert!(
            sim.wind_field.effective_wind() < -0.85,
            "wind should finish smoothing to -0.9, got {}",
            sim.wind_field.effective_wind()
        );
        let rev_left_flakes = sim.ambient.iter().filter(|f| f.x < 426.0).count();
        let rev_right_flakes = sim.ambient.iter().filter(|f| f.x >= 853.0).count();
        assert!(
            rev_left_flakes >= 12 && rev_right_flakes >= 12,
            "expected full-screen ambient coverage after switching to -0.9 gusty wind: left={rev_left_flakes}, right={rev_right_flakes}"
        );

        let rev_win_cells = &sim.owners[&win_id].cells;
        let rev_left_mass: u32 = rev_win_cells[..rev_win_cells.len() / 3]
            .iter()
            .map(|&h| u32::from(h))
            .sum();
        let rev_right_mass: u32 = rev_win_cells[(rev_win_cells.len() * 2) / 3..]
            .iter()
            .map(|&h| u32::from(h))
            .sum();
        assert!(
            rev_left_mass > 200 && rev_right_mass > 200,
            "upwind right side and downwind left side must both rebuild after wind reversal: left={rev_left_mass}, right={rev_right_mass}"
        );

        // Verify a newly spawned detached particle accelerates in the negative wind direction.
        sim.detached.push(DetachedFlake {
            x: 640.0,
            y: 120.0,
            vx: 0.0,
            vy: 20.0,
            radius: 3.0,
            sprite: 0,
            alpha: 220,
            ttl: 1.5,
            max_ttl: 1.5,
        });
        for _ in 0..15 {
            sim.step(1.0 / 30.0);
        }
        assert!(
            sim.detached
                .last()
                .is_some_and(|d| d.x < 625.0 && d.vx < -25.0),
            "expected detached snow to drift strongly with -0.9 wind"
        );
    }

    #[test]
    fn closed_pile_cascade_landing_conserves_released_mass_without_amplification() {
        let cfg = AppConfig {
            accumulation_enabled: true,
            melt_speed: 0.0,
            wind: 0.0,
            snow_depth: 2.0,
            ..AppConfig::default()
        };

        let mut sim = Simulation::with_config(
            0xCA5C_ADEC,
            SimConfig {
                auto_spawn: false,
                ..SimConfig::default()
            },
        );
        sim.apply_config(cfg);

        let upper = WindowId(101);
        let lower = WindowId(102);
        let scene_both = Scene {
            monitors: vec![Rect::new(0, 0, 1280, 720)],
            surfaces: vec![
                WindowSurface::app(upper, Rect::new(360, 180, 760, 320), true),
                WindowSurface::app(lower, Rect::new(160, 480, 1120, 660), true),
            ],
            cursor: None,
        };
        sim.apply_scene_with_dt(scene_both, 1.0 / 30.0);

        let upper_owner = sim.owners.get_mut(&upper).expect("upper owner present");
        let released_mass: u32 = 400 * 10;
        upper_owner.cells.fill(10);
        assert_eq!(
            upper_owner.cells.iter().map(|&h| u32::from(h)).sum::<u32>(),
            released_mass
        );

        let scene_closed = Scene {
            monitors: vec![Rect::new(0, 0, 1280, 720)],
            surfaces: vec![WindowSurface::app(
                lower,
                Rect::new(160, 480, 1120, 660),
                true,
            )],
            cursor: None,
        };
        sim.apply_scene_with_dt(scene_closed, 1.0 / 30.0);
        assert!(sim.clump_count() >= 4);

        let mut landings_observed = Vec::new();
        for tick in 0..180 {
            let prev_mass: u32 = sim.owners[&lower].cells.iter().map(|&h| u32::from(h)).sum();
            sim.step(1.0 / 30.0);
            let next_mass: u32 = sim.owners[&lower].cells.iter().map(|&h| u32::from(h)).sum();
            if next_mass > prev_mass {
                landings_observed.push(tick);
            }
            if sim.clump_count() == 0 {
                break;
            }
        }
        assert_eq!(sim.clump_count(), 0, "all clumps should finish falling");

        let landed_mass: u32 = sim.owners[&lower].cells.iter().map(|&h| u32::from(h)).sum();
        assert!(
            landed_mass > 0 && landed_mass <= released_mass,
            "expected conserved mass (0 < landed <= {released_mass}), got landed={landed_mass}"
        );
        assert!(
            landings_observed.len() >= 2,
            "expected staggered clump impact ticks onto lower ledge, got {landings_observed:?}"
        );
    }

    #[test]
    fn dual_monitor_windward_spawning_balances_monitors_with_zero_interior_seam_spawns() {
        let mut sim = Simulation::new(0xD0A1_1080);
        let m1 = Rect::new(0, 0, 1920, 1080);
        let m2 = Rect::new(1920, 0, 3840, 1080);
        let monitors = [m1, m2];

        // Interior seam edges must never be exposed side-spawn candidates.
        assert!(!exposed_windward_side_segments(m1, &monitors, true).is_empty());
        assert!(exposed_windward_side_segments(m2, &monitors, true).is_empty());
        assert!(exposed_windward_side_segments(m1, &monitors, false).is_empty());
        assert!(!exposed_windward_side_segments(m2, &monitors, false).is_empty());

        sim.apply_scene(Scene {
            monitors: monitors.to_vec(),
            surfaces: vec![],
            cursor: None,
        });
        let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::Blizzard));
        let _ = sim.apply_command(Command::SetWind(0.8));
        let _ = sim.apply_command(Command::SetWindMode(wf_core::WindMode::Swirling));
        // Advance past wind/mode transition before checking steady-state balance.
        for _ in 0..90 {
            sim.step(1.0 / 30.0);
        }

        // Verify 500 live respawns never inject side-edge flakes at the interior monitor seam.
        for _ in 0..500 {
            let f = sim
                .spawn_random_flake(false)
                .expect("spawn_random_flake must succeed");
            if f.y >= 0.0 {
                assert!(
                    f.x < 0.0,
                    "right-blowing side spawn must occur strictly outside outer left monitor edge, got x={}, y={}",
                    f.x,
                    f.y
                );
            }
        }

        for _ in 0..600 {
            sim.step(1.0 / 30.0);
        }

        let m1_count = sim.ambient.iter().filter(|f| f.x < 1920.0).count();
        let m2_count = sim.ambient.iter().filter(|f| f.x >= 1920.0).count();
        assert!(
            m1_count > 50 && m2_count > 50,
            "expected substantial flake population on both monitors: m1={m1_count}, m2={m2_count}"
        );
        let ratio = (m1_count as f32) / (m2_count as f32);
        assert!(
            (0.80..=1.25).contains(&ratio),
            "expected Monitor 1 and Monitor 2 flake counts within 80%..=125%, got m1={m1_count}, m2={m2_count} (ratio={ratio:.2})"
        );

        // Reverse wind and cycle through all 4 WindModes without ClearSnow; ensure zero instant jumps.
        let _ = sim.apply_command(Command::SetWind(-0.8));
        for mode in [
            wf_core::WindMode::Steady,
            wf_core::WindMode::Calm,
            wf_core::WindMode::Gusty,
            wf_core::WindMode::Swirling,
        ] {
            let _ = sim.apply_command(Command::SetWindMode(mode));
            for _ in 0..120 {
                let prev_xs: Vec<f32> = sim.ambient.iter().map(|f| f.x).collect();
                sim.step(1.0 / 60.0);
                // Live respawns spawn at y < 0 (top) or x outside [0, 3840] (outer windward side);
                // any flake inside the monitor interior after step moved continuously in-flight.
                for (prev_x, cur) in prev_xs.iter().zip(sim.ambient.iter()) {
                    if cur.y >= 0.0 && (0.0..=3840.0).contains(&cur.x) {
                        let dx = (cur.x - *prev_x).abs();
                        assert!(
                            dx < 20.0,
                            "unexpected large single-tick x jump ({dx:.2}) in mode {mode:?}"
                        );
                    }
                }
            }
        }

        // After settling under -0.8 Swirling wind, check upwind outer third vs center third density.
        let total = sim.ambient.len().max(1);
        let center_count = sim
            .ambient
            .iter()
            .filter(|f| f.x >= 1280.0 && f.x < 2560.0)
            .count();
        let upwind_right_count = sim.ambient.iter().filter(|f| f.x >= 2560.0).count();
        assert!(
            upwind_right_count * 2 >= center_count && upwind_right_count > total / 6,
            "expected upwind edge third >= 50% of center density: upwind={upwind_right_count}, center={center_count}, total={total}"
        );
    }

    #[test]
    fn hidpi_200_percent_accumulates_proportional_logical_drift_height() {
        let run_at_scale = |scale: f32| -> (f32, u8) {
            let mut sim = Simulation::new(0x4849_4450);
            let w = (1280.0 * scale).round() as i32;
            let h = (720.0 * scale).round() as i32;
            let screen = Rect::new(0, 0, w, h);
            let win_id = WindowId(1);
            let win_rect = Rect::new(
                (200.0 * scale).round() as i32,
                (300.0 * scale).round() as i32,
                (700.0 * scale).round() as i32,
                (500.0 * scale).round() as i32,
            );
            sim.set_display_scale(scale);
            sim.apply_scene(Scene {
                monitors: vec![screen],
                surfaces: vec![WindowSurface::app(win_id, win_rect, true)],
                cursor: None,
            });
            let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::WinterStorm));
            let _ = sim.apply_command(Command::SetWind(0.0));
            let _ = sim.apply_command(Command::SetMeltSpeed(0.0));

            for _ in 0..600 {
                sim.step(1.0 / 60.0);
            }

            let cells = &sim.owners[&win_id].cells;
            let sum: u64 = cells.iter().map(|&c| u64::from(c)).sum();
            let avg_phys = (sum as f32) / (cells.len().max(1) as f32);
            let peak_phys = cells.iter().copied().max().unwrap_or(0);
            (avg_phys, peak_phys)
        };

        let (avg_1x, peak_1x) = run_at_scale(1.0);
        let (avg_2x, peak_2x) = run_at_scale(2.0);
        let logical_1x = avg_1x;
        let logical_2x = avg_2x / 2.0;

        assert!(
            peak_1x >= 6 && peak_2x >= 10,
            "expected substantive physical drifts (and >= 10px at 200% DPI): peak_1x={peak_1x}, peak_2x={peak_2x}"
        );
        let ratio = logical_2x / logical_1x.max(0.01);
        assert!(
            (0.70..=1.30).contains(&ratio),
            "expected 200% DPI mean logical drift height within +/-30% of 100% DPI: logical_1x={logical_1x:.2}, logical_2x={logical_2x:.2} (ratio={ratio:.2})"
        );
    }

    #[test]
    fn snowman_avoids_low_clearance_windows_on_hidpi_taskbar() {
        let mut sim = Simulation::new(0x5A0_C1EA);
        sim.set_display_scale(2.0);
        let screen = Rect::new(0, 0, 2560, 1440);
        // Taskbar baseline at y=1344; low app window bottom at y=1300 leaves only 44px (< 96px @ 200% DPI)
        // across x=[900, 2560), while [0, 868) has full sky clearance.
        let taskbar =
            WindowSurface::taskbar(WindowId(1), Rect::new(0, 1344, 2560, 1440), Edge::Top, true);
        let low_win = WindowSurface::app(WindowId(2), Rect::new(900, 600, 2560, 1300), true);
        sim.apply_scene(Scene {
            monitors: vec![screen],
            surfaces: vec![taskbar, low_win],
            cursor: None,
        });

        let _ = sim.apply_command(Command::TriggerSnowman);
        let frame = sim.frame();
        assert_eq!(frame.snowmen.len(), 1);
        let snowman_x = frame.snowmen[0].x;
        assert!(
            snowman_x < 900.0 - 16.0,
            "expected HiDPI snowman to spawn in clear span outside low window overhang, got x={snowman_x}"
        );
    }

    #[test]
    fn mixed_dpi_100_primary_200_secondary_gives_secondary_2x_snowbank_cap_and_icicles() {
        let mut sim = Simulation::new(0x100_200);
        let primary = Rect::new(0, 0, 1920, 1080);
        let secondary = Rect::new(-3840, 0, 0, 2160);
        sim.set_display_scale(1.0);
        sim.set_monitor_scales(vec![(primary, 1.0), (secondary, 2.0)]);
        let pri_win = WindowSurface::app(WindowId(1), Rect::new(200, 180, 900, 420), true);
        let sec_win = WindowSurface::app(WindowId(2), Rect::new(-3000, 240, -1600, 620), true);
        sim.apply_scene(Scene {
            monitors: vec![primary, secondary],
            surfaces: vec![pri_win, sec_win],
            cursor: None,
        });

        let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::Blizzard));
        let _ = sim.apply_command(Command::SetSnowDepth(1.0));
        let _ = sim.apply_command(Command::SetIntensity(1.0));
        for _ in 0..720 {
            sim.step(1.0 / 30.0);
        }

        let frame = sim.frame();
        let pri_peak = frame
            .drifts
            .iter()
            .filter(|d| d.owner == WindowId(1))
            .filter_map(|d| frame.drift_heights(d))
            .flat_map(|hs| hs.iter().copied())
            .max()
            .unwrap_or(0);
        let sec_peak = frame
            .drifts
            .iter()
            .filter(|d| d.owner == WindowId(2))
            .filter_map(|d| frame.drift_heights(d))
            .flat_map(|hs| hs.iter().copied())
            .max()
            .unwrap_or(0);
        assert!(
            sec_peak > DEFAULT_MAX_DRIFT_HEIGHT && sec_peak > pri_peak,
            "expected 2.0x secondary snowbank taller than 1.0x cap ({DEFAULT_MAX_DRIFT_HEIGHT}) and primary ({pri_peak}), got sec_peak={sec_peak}"
        );

        let sec_ic_max_len = frame
            .icicles
            .iter()
            .filter(|ic| ic.owner == WindowId(2))
            .map(|ic| ic.length)
            .fold(0.0_f32, f32::max);
        assert!(
            sec_ic_max_len > 44.0,
            "expected 2.0x secondary icicles taller than 44px 1.0x cap, got {sec_ic_max_len}"
        );
    }

    #[test]
    fn manual_trigger_snowman_rejects_fully_blocked_taskbar_without_ghost_frame() {
        let mut sim = Simulation::new(0xB10C_ACED);
        let screen = Rect::new(0, 0, 1280, 720);
        let taskbar =
            WindowSurface::taskbar(WindowId(1), Rect::new(0, 672, 1280, 720), Edge::Top, true);
        // Full-width low app window blocks 100% of taskbar vertical headroom.
        let blocker = WindowSurface::app(WindowId(2), Rect::new(0, 100, 1280, 650), true);
        sim.apply_scene(Scene {
            monitors: vec![screen],
            surfaces: vec![taskbar, blocker],
            cursor: None,
        });

        let _ = sim.apply_command(Command::TriggerSnowman);
        assert!(
            sim.frame().snowmen.is_empty(),
            "expected TriggerSnowman on fully blocked taskbar to produce zero ghost frame"
        );
    }

    #[test]
    fn snowplow_snaps_low_hanging_icicles_into_falling_shards() {
        let mut sim = Simulation::new(0x5A99_1C1C);
        let screen = Rect::new(0, 0, 1280, 720);
        let taskbar =
            WindowSurface::taskbar(WindowId(1), Rect::new(0, 672, 1280, 720), Edge::Top, true);
        // Low window hangs 24px above taskbar (y=648), inside snowplow cab/blade sweep.
        let low_win = WindowSurface::app(WindowId(2), Rect::new(220, 420, 460, 648), true);
        // High window far above the taskbar whose icicles must remain untouched.
        let high_win = WindowSurface::app(WindowId(3), Rect::new(720, 120, 960, 320), true);
        sim.apply_scene(Scene {
            monitors: vec![screen],
            surfaces: vec![taskbar, low_win, high_win],
            cursor: None,
        });

        let _ = sim.apply_command(Command::SetToysEnabled(false));
        for _ in 0..320 {
            sim.step(1.0 / 30.0);
        }
        let low_before = sim
            .frame()
            .icicles
            .iter()
            .filter(|ic| ic.owner == WindowId(2))
            .count();
        let high_before = sim
            .frame()
            .icicles
            .iter()
            .filter(|ic| ic.owner == WindowId(3))
            .count();
        assert!(
            low_before > 0 && high_before > 0,
            "expected icicles on both low ({low_before}) and high ({high_before}) windows"
        );

        let _ = sim.apply_command(Command::SetToysEnabled(true));
        sim.trigger_snowplow_for_test();
        let mut saw_shards = false;
        let mut min_low_after = low_before;
        for _ in 0..240 {
            sim.step(1.0 / 30.0);
            if !sim.frame().shards.is_empty() {
                saw_shards = true;
            }
            let cur_low = sim
                .frame()
                .icicles
                .iter()
                .filter(|ic| ic.owner == WindowId(2))
                .count();
            min_low_after = min_low_after.min(cur_low);
        }
        let high_after = sim
            .frame()
            .icicles
            .iter()
            .filter(|ic| ic.owner == WindowId(3))
            .count();
        assert!(
            min_low_after < low_before && saw_shards,
            "expected snowplow to snap low-hanging icicles into shards: before={low_before} min_after={min_low_after} saw_shards={saw_shards}"
        );
        assert_eq!(
            high_after, high_before,
            "high window icicles must remain untouched by taskbar snowplow"
        );
    }

    #[test]
    fn window_straddling_100_and_200_dpi_seam_gets_independent_drift_caps_and_icicle_scales() {
        let mut sim = Simulation::new(0x100_200_5E4);
        let mon_1x = Rect::new(0, 0, 1000, 1000);
        let mon_2x = Rect::new(1000, 0, 2000, 1000);
        sim.set_display_scale(1.0);
        sim.set_monitor_scales(vec![(mon_1x, 1.0), (mon_2x, 2.0)]);

        // Single window straddles [600, 1400) evenly across the 1000px DPI seam.
        let straddler = WindowSurface::app(WindowId(1), Rect::new(600, 200, 1400, 450), true);
        sim.apply_scene(Scene {
            monitors: vec![mon_1x, mon_2x],
            surfaces: vec![straddler],
            cursor: None,
        });

        let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::Blizzard));
        let _ = sim.apply_command(Command::SetSnowDepth(1.0));
        let _ = sim.apply_command(Command::SetIntensity(1.0));
        for _ in 0..720 {
            sim.step(1.0 / 30.0);
        }

        let ledges = sim.exposed_ledges();
        assert!(
            ledges.iter().any(|l| l.x1 <= 1000) && ledges.iter().any(|l| l.x0 >= 1000),
            "expected straddling window top ledge to split at 1000px DPI seam, got {ledges:?}"
        );

        let owner = sim.owners.get(&WindowId(1)).expect("straddler owner pile");
        let left_cap = *owner.caps[..400].iter().max().unwrap_or(&0);
        let right_cap = *owner.caps[400..].iter().max().unwrap_or(&0);
        assert!(
            right_cap >= left_cap * 2 - 2 && right_cap > left_cap,
            "expected right 2.0x half cap ({right_cap}) ~2x left 1.0x half cap ({left_cap})"
        );

        let frame = sim.frame();
        let left_ic_max = frame
            .icicles
            .iter()
            .filter(|ic| ic.owner == WindowId(1) && ic.x < 1000.0)
            .map(|ic| ic.length)
            .fold(0.0_f32, f32::max);
        let right_ic_max = frame
            .icicles
            .iter()
            .filter(|ic| ic.owner == WindowId(1) && ic.x >= 1000.0)
            .map(|ic| ic.length)
            .fold(0.0_f32, f32::max);
        assert!(
            left_ic_max > 0.0 && right_ic_max > 44.0 && right_ic_max > left_ic_max,
            "expected right 2.0x icicles ({right_ic_max}) taller than left 1.0x icicles ({left_ic_max})"
        );
    }

    #[test]
    fn cascade_trail_powder_scales_once_not_squared_at_200_dpi() {
        let mut sim = Simulation::with_config(
            0x200_74A1,
            SimConfig {
                auto_spawn: false,
                ..SimConfig::default()
            },
        );
        let monitor = Rect::new(0, 0, 1920, 1080);
        sim.set_display_scale(2.0);
        sim.set_monitor_scales(vec![(monitor, 2.0)]);

        let id = WindowId(5);
        let top_w = 520;
        sim.apply_scene(Scene {
            monitors: vec![monitor],
            surfaces: vec![WindowSurface::app(
                id,
                Rect::new(400, 200, 400 + top_w, 400),
                true,
            )],
            cursor: None,
        });
        {
            let owner = sim.owners.get_mut(&id).expect("owner pile");
            owner.cells.fill(24);
        }

        // Shake the 2.0x window vigorously so shake chunks fall and emit powder trail flakes.
        for i in 1..=6 {
            let x = if i % 2 == 1 { 560 } else { 400 };
            sim.apply_scene_with_dt(
                Scene {
                    monitors: vec![monitor],
                    surfaces: vec![WindowSurface::app(
                        id,
                        Rect::new(x, 200, x + top_w, 400),
                        true,
                    )],
                    cursor: None,
                },
                1.0 / 30.0,
            );
        }

        let mut observed_radii = Vec::new();
        for _ in 0..20 {
            sim.step(1.0 / 30.0);
            for d in &sim.detached {
                observed_radii.push(d.radius);
            }
        }
        assert!(
            !observed_radii.is_empty(),
            "expected shake chunks to emit detached powder trails"
        );
        let max_r = observed_radii.iter().copied().fold(0.0_f32, f32::max);
        assert!(
            max_r <= 4.5,
            "2.0x trail powder radius must scale 2x (<= 4.5), not 4x (up to 8.8): max_r={max_r}"
        );
    }

    #[test]
    fn vertically_stacked_mixed_dpi_monitors_use_upper_monitor_scale_at_exact_seam() {
        let top_1x = Rect::new(0, 0, 1920, 1080);
        let bottom_2x = Rect::new(0, 1080, 3840, 3240);
        let mut sim = Simulation::new(0x57AC_0108);
        sim.set_display_scale(1.0);
        sim.set_monitor_scales(vec![(top_1x, 1.0), (bottom_2x, 2.0)]);

        // Window snapped to bottom monitor top edge (y = 1080): its snowbank grows upward into y < 1080 (top_1x).
        let id = WindowId(77);
        sim.apply_scene(Scene {
            monitors: vec![top_1x, bottom_2x],
            surfaces: vec![WindowSurface::app(
                id,
                Rect::new(200, 1080, 700, 1480),
                true,
            )],
            cursor: None,
        });
        let cap_at_seam = sim.owners[&id].caps[250];
        let cap_1x = sim.drift_cap_for_scale(1.0);
        let cap_2x = sim.drift_cap_for_scale(2.0);
        assert_eq!(cap_at_seam, cap_1x);
        assert!(cap_1x < cap_2x);
    }

    #[test]
    fn long_run_10000_step_deterministic_stability_with_toys_icicles_and_closes() {
        fn run_soak(seed: u64) -> (Vec<DriftSegment>, Vec<Icicle>, usize, usize) {
            let m_left = Rect::new(0, 0, 1920, 1080);
            let m_right = Rect::new(1920, 0, 5760, 2160);
            let mut sim = Simulation::new(seed);
            sim.set_display_scale(1.0);
            sim.set_monitor_scales(vec![(m_left, 1.0), (m_right, 2.0)]);
            let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::WinterStorm));
            let _ = sim.apply_command(Command::SetToysEnabled(true));
            let _ = sim.apply_command(Command::SetIciclesEnabled(true));

            let mut win1_closed = false;
            for tick in 0..10_000usize {
                if tick == 4_000 {
                    win1_closed = true;
                } else if tick == 6_000 {
                    win1_closed = false;
                }
                let x_shift = ((tick / 60) % 10) as i32 * 4;
                let mut surfaces = vec![
                    WindowSurface::taskbar(
                        WindowId(1),
                        Rect::new(0, 1032, 1920, 1080),
                        Edge::Top,
                        true,
                    ),
                    WindowSurface::taskbar(
                        WindowId(2),
                        Rect::new(1920, 2064, 5760, 2160),
                        Edge::Top,
                        true,
                    ),
                    WindowSurface::app(
                        WindowId(20),
                        Rect::new(1600 + x_shift, 300, 2400 + x_shift, 700),
                        true,
                    ),
                ];
                if !win1_closed {
                    surfaces.push(WindowSurface::app(
                        WindowId(10),
                        Rect::new(220, 180, 760, 500),
                        true,
                    ));
                }
                sim.apply_scene_with_dt(
                    Scene {
                        monitors: vec![m_left, m_right],
                        surfaces,
                        cursor: None,
                    },
                    1.0 / 60.0,
                );
                if tick % 300 == 120 {
                    let _ = sim.apply_command(Command::TriggerSnowman);
                } else if tick % 300 == 240 {
                    let _ = sim.apply_command(Command::TriggerSnowplow);
                }
                if tick % 400 == 50 {
                    sim.apply_cursor(
                        Some(CursorSample {
                            x: 300 + ((tick % 50) as i32) * 8,
                            y: 180,
                            active: true,
                        }),
                        1.0 / 60.0,
                    );
                }
                sim.step(1.0 / 60.0);
                let frame = sim.frame();
                assert!(
                    frame
                        .flakes
                        .iter()
                        .all(|f| f.x.is_finite() && f.y.is_finite() && f.radius.is_finite())
                );
                assert!(frame.clumps.len() <= cascade::MAX_CLUMPS);
                assert!(
                    frame
                        .icicles
                        .iter()
                        .all(|ic| ic.x.is_finite() && ic.length.is_finite())
                );
                assert!(
                    frame
                        .snowplows
                        .iter()
                        .all(|p| p.x.is_finite() && p.baseline_y.is_finite())
                );
                assert!(
                    frame
                        .snowmen
                        .iter()
                        .all(|m| m.x.is_finite() && m.baseline_y.is_finite())
                );
            }
            let frame = sim.frame();
            (
                frame.drifts.to_vec(),
                frame.icicles.to_vec(),
                frame.flakes.len(),
                frame.clumps.len(),
            )
        }

        let run_a = run_soak(0xA10_10000);
        let run_b = run_soak(0xA10_10000);
        assert_eq!(
            run_a, run_b,
            "10,000-step soak must remain bit-deterministic"
        );
    }

    #[test]
    fn fifty_window_icicle_stress_respects_bounds_and_caps() {
        let screen = Rect::new(0, 0, 3840, 2160);
        let mut sim = Simulation::new(0x50_1C1C);
        sim.set_display_scale(2.0);
        sim.set_monitor_scales(vec![(screen, 2.0)]);
        let _ = sim.apply_command(Command::SetIciclesEnabled(true));

        let surfaces: Vec<WindowSurface> = (0..50usize)
            .map(|i| {
                let col = (i % 10) as i32;
                let row = (i / 10) as i32;
                let l = 40 + col * 360;
                let t = 40 + row * 380;
                WindowSurface::app(
                    WindowId(100 + i as u64),
                    Rect::new(l, t, l + 320, t + 300),
                    true,
                )
            })
            .collect();
        sim.apply_scene(Scene {
            monitors: vec![screen],
            surfaces: surfaces.clone(),
            cursor: None,
        });
        for _ in 0..400 {
            sim.step(1.0 / 30.0);
        }
        assert!(!sim.frame().icicles.is_empty());
        assert!(sim.frame().icicles.iter().all(|ic| {
            ic.length.is_finite()
                && ic.length > 0.0
                && screen.contains(ic.x.round() as i32, ic.root_y)
        }));

        // Drop half the windows cleanly -> snapped icicles convert to finite shards without panic.
        sim.apply_scene(Scene {
            monitors: vec![screen],
            surfaces: surfaces.into_iter().step_by(2).collect(),
            cursor: None,
        });
        sim.step(1.0 / 30.0);
        assert!(
            sim.frame()
                .shards
                .iter()
                .all(|s| s.x.is_finite() && s.y.is_finite() && s.length.is_finite())
        );
    }

    #[test]
    fn thousand_flake_blizzard_budget_maintains_bounds_and_invariants() {
        let m4k = Rect::new(0, 0, 3840, 2160);
        let mut sim = Simulation::with_config(
            0xB112_1000,
            SimConfig {
                flakes_per_megapixel: 480.0,
                min_flakes: 220,
                max_flakes: 1000,
                ..SimConfig::default()
            },
        );
        sim.apply_scene(Scene {
            monitors: vec![m4k],
            surfaces: vec![WindowSurface::app(
                WindowId(1),
                Rect::new(300, 300, 1200, 900),
                true,
            )],
            cursor: None,
        });
        for _ in 0..300 {
            sim.step(1.0 / 60.0);
        }
        let ambient_count = sim.ambient_flake_count();
        assert!(
            (500..=1000).contains(&ambient_count),
            "expected ~1000 ambient flakes on 4K blizzard budget, got {ambient_count}"
        );
        assert!(
            sim.frame().flakes.iter().all(|f| f.x.is_finite()
                && f.y.is_finite()
                && f.radius > 0.0
                && f.radius.is_finite())
        );
    }
}
