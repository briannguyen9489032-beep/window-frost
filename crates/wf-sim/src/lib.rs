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
    Facing, FallingShard, Flake, Frame, Icicle, Rect, Scene, SnowballState, SnowmanState,
    SnowplowState, SurfaceKind, WindowId, WindowSurface,
};

use cascade::{
    CascadeEngine, CascadeStepEnv, ClumpTrailPuff, MotionKind, TrailSink, WindowMotionTracker,
};
use cursor::{BrushedParticle, CursorBrushEngine};
use icicles::IcicleEngine;
pub use occlusion::{
    DEFAULT_MAX_DRIFT_HEIGHT, ExposedLedge, OcclusionScratch, compute_exposed_ledges,
    compute_exposed_ledges_scaled, compute_exposed_ledges_scaled_into,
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
            flakes_per_megapixel: 380.0,
            min_flakes: 200,
            max_flakes: 960,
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
    spindrift_accum: f32,
    monitors: Vec<Rect>,
    has_effective_scene: bool,
    last_effective_scene: Scene,
    scratch_effective_scene: Scene,
    exposed_ledges: Vec<ExposedLedge>,
    occlusion_scratch: OcclusionScratch,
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
    scratch_cuts: Vec<(i32, i32)>,
    scratch_intervals: Vec<(i32, i32)>,
    scratch_intervals_next: Vec<(i32, i32)>,
    frame_flakes: Vec<Flake>,
    frame_drifts: Vec<DriftSegment>,
    frame_drift_contour: Vec<u8>,
    frame_drift_overhangs: Vec<u8>,
    frame_clumps: Vec<CascadeClump>,
    frame_icicles: Vec<Icicle>,
    frame_shards: Vec<FallingShard>,
    frame_snowplows: Vec<SnowplowState>,
    frame_snowmen: Vec<SnowmanState>,
    frame_snowballs: Vec<SnowballState>,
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
            spindrift_accum: 0.0,
            monitors: Vec::new(),
            has_effective_scene: false,
            last_effective_scene: Scene {
                monitors: Vec::new(),
                surfaces: Vec::new(),
                cursor: None,
            },
            scratch_effective_scene: Scene {
                monitors: Vec::new(),
                surfaces: Vec::new(),
                cursor: None,
            },
            exposed_ledges: Vec::new(),
            occlusion_scratch: OcclusionScratch::default(),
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
            scratch_cuts: Vec::new(),
            scratch_intervals: Vec::new(),
            scratch_intervals_next: Vec::new(),
            frame_flakes: Vec::new(),
            frame_drifts: Vec::new(),
            frame_drift_contour: Vec::new(),
            frame_drift_overhangs: Vec::new(),
            frame_clumps: Vec::new(),
            frame_icicles: Vec::new(),
            frame_shards: Vec::new(),
            frame_snowplows: Vec::new(),
            frame_snowmen: Vec::new(),
            frame_snowballs: Vec::with_capacity(12),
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
        self.config.flakes_per_megapixel = 140.0 + cfg.intensity * 600.0;
        self.config.min_flakes = (100.0 + cfg.intensity * 260.0).round() as usize;
        self.config.max_flakes = (260.0 + cfg.intensity * 740.0).round() as usize;
        if snap_wind {
            self.wind_field.set_wind(cfg.wind);
            self.wind_field.set_mode(cfg.wind_mode);
        } else {
            self.wind_field.set_target_wind(cfg.wind);
            self.wind_field.set_target_mode(cfg.wind_mode);
        }
        self.toys.set_snowman_enabled(cfg.snowman_enabled);
        self.toys.set_snowplow_enabled(cfg.snowplow_enabled);
        self.icicles.set_enabled(cfg.icicles_enabled);
        self.icicles.set_melt_speed(cfg.melt_speed);

        if !cfg.accumulation_enabled {
            for owner in self.owners.values_mut() {
                owner.cells.fill(0);
                owner.jitter_stash.clear();
            }
            self.cascade.clear();
        } else if !cfg.desktop_icons_enabled {
            for owner in self.owners.values_mut() {
                if owner.kind == SurfaceKind::DesktopIcon {
                    owner.cells.fill(0);
                    owner.caps.fill(0);
                    owner.jitter_stash.clear();
                }
            }
        }
        let mut needs_ledge_refresh = self.config.max_drift_height != prev_max_drift;
        if self.has_effective_scene {
            let desired_icon_settle = cfg.desktop_icons_enabled && cfg.accumulation_enabled;
            for surface in &mut self.last_effective_scene.surfaces {
                if surface.kind == SurfaceKind::DesktopIcon
                    && surface.can_settle != desired_icon_settle
                {
                    surface.can_settle = desired_icon_settle;
                    needs_ledge_refresh = true;
                }
            }
        }
        if !cfg.taskbar_snow_enabled {
            self.taskbar_spans.clear();
            self.snowman_spans.clear();
        }
        if needs_ledge_refresh {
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
                if self.app_config.snowplow_enabled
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
                if self.app_config.snowman_enabled
                    && self.app_config.taskbar_snow_enabled
                    && !self.snowman_spans.is_empty()
                {
                    self.toys
                        .trigger_snowman_across_spans(&self.snowman_spans, &mut self.rng);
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

        if self.app_config.icicles_enabled
            && self.app_config.cursor_brush_enabled
            && self
                .icicles
                .snap_icicles_along_cursor(sample, prev_cursor, dt_secs)
                > 0
        {
            changed = true;
        }

        if self.app_config.snowman_enabled {
            if self.toys.apply_cursor_proximity(sample, prev_cursor) {
                changed = true;
            }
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
        self.apply_scene_ref_with_dt(&scene, 1.0 / 20.0);
    }

    /// Reconciles the simulation against a new desktop scene snapshot with explicit frame delta `dt_secs`.
    pub fn apply_scene_with_dt(&mut self, scene: Scene, dt_secs: f32) {
        self.apply_scene_ref_with_dt(&scene, dt_secs);
    }

    /// Reconciles the simulation against a borrowed `scene` snapshot using warm scratch buffers
    /// so steady-state updates perform zero transient container allocations.
    pub fn apply_scene_ref_with_dt(&mut self, scene: &Scene, dt_secs: f32) {
        let dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs.clamp(0.005, 0.25)
        } else {
            1.0 / 20.0
        };
        let mut effective_scene = std::mem::take(&mut self.scratch_effective_scene);
        effective_scene.monitors.clear();
        effective_scene.monitors.extend_from_slice(&scene.monitors);
        effective_scene.surfaces.clear();
        effective_scene.surfaces.extend_from_slice(&scene.surfaces);
        effective_scene.cursor = scene.cursor;
        for surface in &mut effective_scene.surfaces {
            if !self.app_config.accumulation_enabled
                || (surface.kind == SurfaceKind::Taskbar && !self.app_config.taskbar_snow_enabled)
                || (surface.kind == SurfaceKind::DesktopIcon
                    && !self.app_config.desktop_icons_enabled)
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
                        owner.rect.top.saturating_sub(1) as f32,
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
                            && inst_speed <= 1950.0 * mon_scale
                        {
                            // Rate-independent gentle/fast drag: carry owner-local columns in place
                            // and progressively shed fluttering flakes & small snow pellets.
                            if same_size && (inst_speed / mon_scale) < 950.0 {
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
                                let norm_speed = inst_speed / mon_scale;
                                let norm_accel = motion.ax.hypot(motion.ay) / mon_scale;
                                let is_slow_smooth = norm_speed < 180.0 && norm_accel < 600.0;
                                let is_medium_drag = norm_speed < 480.0 && norm_accel < 900.0;
                                let fast_intensity = if is_slow_smooth || is_medium_drag {
                                    0.0
                                } else {
                                    (((norm_speed - 450.0) / 1450.0).max(0.0)
                                        + ((norm_accel - 850.0) / 3200.0).max(0.0))
                                    .clamp(0.15, 1.0)
                                };
                                let speed_factor = (norm_speed / 400.0).clamp(0.45, 1.35);
                                let shed_budget = if is_slow_smooth {
                                    1
                                } else if is_medium_drag {
                                    ((dt * 22.0 * speed_factor).round() as usize)
                                        .clamp(1, MAX_GENTLE_SHED_COLS)
                                } else {
                                    ((dt * (34.0 + 68.0 * fast_intensity)).round() as usize)
                                        .clamp(2, 10)
                                };
                                let shed_prob = if is_slow_smooth {
                                    (0.008 * (dt * 30.0).clamp(0.5, 2.0)).min(0.03)
                                } else if is_medium_drag {
                                    (0.020 * (dt * 30.0).clamp(0.5, 3.0)).min(0.08)
                                } else {
                                    ((0.06 + 0.14 * fast_intensity) * (dt * 30.0).clamp(0.5, 2.5))
                                        .min(0.35)
                                };
                                // Bias shedding slightly toward the trailing edge opposite window velocity.
                                let rand_start = self.rng.range_usize(cell_len);
                                let start_idx = if dx > 2 && cell_len > 8 {
                                    (rand_start / 3).min(cell_len - 1)
                                } else if dx < -2 && cell_len > 8 {
                                    ((cell_len * 2) / 3 + (rand_start % (cell_len / 3).max(1)))
                                        % cell_len
                                } else {
                                    rand_start
                                };
                                let mut shed_cols = 0usize;
                                let inertia_scale =
                                    (0.08 + (norm_accel / 4500.0).clamp(0.0, 0.14)).min(0.22);
                                let opp_vx = (-(dx as f32 / dt) * inertia_scale).clamp(-95.0, 95.0);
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
                                        let sprite = if norm_speed < 480.0 {
                                            if shed_cols.is_multiple_of(2) { 0 } else { 6 }
                                        } else {
                                            [3, 0, 6][shed_cols % 3]
                                        };
                                        shed_cols += 1;
                                        let vy = if dy > 0 {
                                            (opp_vy + self.rng.range_f32(2.0, 16.0)).max(0.5)
                                        } else {
                                            (opp_vy + self.rng.range_f32(8.0, 26.0)).max(2.0)
                                        };
                                        let radius = if norm_speed < 180.0 {
                                            self.rng.range_f32(2.2, 3.0) * mon_scale
                                        } else if norm_speed < 480.0 {
                                            self.rng.range_f32(2.2, 3.4) * mon_scale
                                        } else {
                                            self.rng.range_f32(1.4, 2.6) * mon_scale
                                        };
                                        let alpha = if is_slow_smooth {
                                            180
                                        } else if is_medium_drag {
                                            205
                                        } else {
                                            220
                                        };
                                        self.detached.push(DetachedFlake {
                                            x: surface.rect.left as f32 + idx as f32,
                                            y: surface.rect.top as f32
                                                - f32::from(h) * 0.65
                                                - self.rng.range_f32(0.0, 1.5),
                                            vx: opp_vx + self.rng.range_f32(-18.0, 18.0),
                                            vy,
                                            radius,
                                            sprite,
                                            alpha,
                                            ttl,
                                            max_ttl,
                                        });
                                    }
                                }
                                if fast_intensity > 0.0 {
                                    let _ = self.cascade.spawn_drag_particles_scaled(
                                        (surface.rect.top, surface.rect.left),
                                        &mut owner.cells,
                                        fast_intensity * (dt * 30.0).clamp(0.4, 1.5),
                                        (motion.vx, motion.vy),
                                        surf_scale,
                                        &mut self.rng,
                                    );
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
                            && inst_speed <= 2150.0 * mon_scale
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
                                        let puff_count = shed_count.clamp(4, 10);
                                        let ttl = (self.config.detach_ttl_secs * 0.85).max(0.35);
                                        for p_idx in 0..puff_count {
                                            let col = self.rng.range_usize(owner.cells.len());
                                            self.detached.push(DetachedFlake {
                                                x: surface.rect.left as f32 + col as f32,
                                                y: surface.rect.top as f32
                                                    - f32::from(owner.cells[col]) * 0.65
                                                    - self.rng.range_f32(0.0, 1.5),
                                                vx: motion.vx.clamp(-400.0, 400.0) * 0.30
                                                    + self.rng.range_f32(-28.0, 28.0),
                                                vy: self.rng.range_f32(8.0, 32.0),
                                                radius: self.rng.range_f32(1.4, 2.6) * mon_scale,
                                                sprite: [3, 0, 6][p_idx % 3],
                                                alpha: 205,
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
                    if self.config.auto_spawn
                        && !self.paused
                        && motion.reversal_impulse > 0.0
                        && !owner.cells.is_empty()
                    {
                        let mon_scale = resolve_scale_for_point(
                            &self.monitor_scales,
                            self.display_scale,
                            surface.rect.left as f32,
                            surface.rect.top as f32,
                        );
                        let shed_count = self.cascade.spawn_from_shake_scaled(
                            (surface.rect.top, surface.rect.left),
                            &mut owner.cells,
                            motion.reversal_impulse * 0.55,
                            (motion.vx, motion.vy),
                            mon_scale,
                            &mut self.rng,
                        );
                        if shed_count > 0 {
                            relax_exposed_window(
                                owner,
                                owner.cells.len() / 2,
                                0,
                                owner.cells.len(),
                                owner.cells.len(),
                                2,
                                true,
                            );
                            let puff_count = shed_count.clamp(4, 8);
                            let ttl = (self.config.detach_ttl_secs * 0.85).max(0.35);
                            let forward_vx = motion.vx.clamp(-320.0, 320.0) * 0.32;
                            for p_idx in 0..puff_count {
                                let col = self.rng.range_usize(owner.cells.len());
                                self.detached.push(DetachedFlake {
                                    x: surface.rect.left as f32 + col as f32,
                                    y: surface.rect.top as f32
                                        - f32::from(owner.cells[col]) * 0.65
                                        - self.rng.range_f32(0.0, 1.5),
                                    vx: forward_vx + self.rng.range_f32(-24.0, 24.0),
                                    vy: self.rng.range_f32(8.0, 30.0),
                                    radius: self.rng.range_f32(1.4, 2.6) * mon_scale,
                                    sprite: [3, 0, 6][p_idx % 3],
                                    alpha: 205,
                                    ttl,
                                    max_ttl: ttl,
                                });
                            }
                        }
                    }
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

        compute_exposed_ledges_scaled_into(
            &effective_scene,
            self.max_scene_drift_limit(),
            &self.monitor_scales,
            self.display_scale,
            &mut self.exposed_ledges,
            &mut self.occlusion_scratch,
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
            self.monitors.clear();
            self.monitors.extend_from_slice(&effective_scene.monitors);
            self.rebuild_monitor_spawn_cache();
        }
        let cursor = effective_scene.cursor;
        std::mem::swap(&mut self.last_effective_scene, &mut effective_scene);
        self.scratch_effective_scene = effective_scene;
        self.has_effective_scene = true;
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
                        ledge_y.saturating_sub(1) as f32,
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

        if (self.app_config.snowman_enabled || self.app_config.snowplow_enabled)
            && self.app_config.taskbar_snow_enabled
        {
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

        self.emit_wind_spindrift(dt);

        self.rebuild_frame();
    }

    fn rebuild_snowman_spans(&mut self) {
        self.snowman_spans.clear();
        if !self.app_config.taskbar_snow_enabled {
            return;
        }
        if !self.has_effective_scene {
            self.snowman_spans.extend_from_slice(&self.taskbar_spans);
            return;
        }
        let surfaces = &self.last_effective_scene.surfaces;
        let cuts = &mut self.scratch_cuts;
        let intervals = &mut self.scratch_intervals;
        let intervals_next = &mut self.scratch_intervals_next;
        for &span in &self.taskbar_spans {
            let span_scale = span.resolved_scale(self.display_scale);
            let min_clearance = (76.0 * span_scale).round() as i32;
            let pad = (22.0 * span_scale).round() as i32;
            cuts.clear();
            for s in surfaces {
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
            subtract_intervals_into((span.x0, span.x1), cuts, intervals, intervals_next);
            for &(x0, x1) in intervals.iter() {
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
            snowballs: &self.frame_snowballs,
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
                let norm_r = (flake.radius / mon_scale).clamp(1.2, 4.5);
                let terminal_vy = (65.0 + norm_r * 34.0) * mon_scale;
                let phase =
                    flake.max_ttl * 17.3 + f32::from(flake.sprite) * 2.1 + flake.radius * 5.7;
                let flutter = (sim_time * 3.8 + phase).sin() * (22.0 / norm_r) * mon_scale;
                let target_vx = wind_field.sample_vx(sim_time, flake.x, flake.y, DepthLayer::Mid)
                    * mon_scale
                    + flutter;
                flake.vx += (target_vx - flake.vx) * (1.0 - (-2.8 * dt).exp());
                flake.vy = (flake.vy + gravity * 0.65 * mon_scale * dt).min(terminal_vy);
            } else {
                flake.vy += gravity * mon_scale * dt;
            }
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
            let fade = if auto_spawn {
                (frac / 0.35).clamp(0.0, 1.0)
            } else {
                frac
            };
            flake.alpha = (230.0 * fade).round() as u8;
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
            let flutter_rate =
                1.6 + f32::from(flake.sprite) * 0.22 + (flake.sway_phase * 0.15).sin().abs() * 0.75;
            flake.flutter_phase =
                (flake.flutter_phase + dt * flutter_rate).rem_euclid(std::f32::consts::TAU);

            let mut best_hit: Option<(f32, usize, usize, i32)> = None;
            if !flake.pass_through && next_y > prev_y {
                let dy = next_y - prev_y;
                let min_x = prev_x.min(next_x);
                let max_x = prev_x.max(next_x);
                for (ledge_idx, ledge) in self.exposed_ledges.iter().enumerate() {
                    let base_y = ledge.y as f32;
                    let max_crest = if auto_spawn { ledge.max_height } else { 0 };
                    if next_y < ledge.y.saturating_sub(i32::from(max_crest)) as f32
                        || prev_y > base_y
                        || max_x < ledge.x0 as f32
                        || min_x >= ledge.x1 as f32
                    {
                        continue;
                    }
                    let owner_ref = self.owners.get(&ledge.owner);
                    if owner_ref.is_some_and(|owner| owner.moving) {
                        continue;
                    }
                    let base_t = (base_y - prev_y) / dy;
                    let hit = if let Some(owner) = owner_ref.filter(|_| max_crest > 0) {
                        swept_drift_hit(ledge, owner, (prev_x, prev_y), (next_x, next_y), base_t)
                    } else if (0.0..=1.0).contains(&base_t) {
                        let cross_x = prev_x + base_t * (next_x - prev_x);
                        (cross_x >= ledge.x0 as f32 && cross_x < ledge.x1 as f32)
                            .then_some((base_t, cross_x.floor() as i32))
                    } else {
                        None
                    };
                    if let Some((t, column)) = hit
                        && best_hit.is_none_or(|(best_t, best_z, _, _)| {
                            t < best_t || (t == best_t && ledge.z_index < best_z)
                        })
                    {
                        best_hit = Some((t, ledge.z_index, ledge_idx, column));
                    }
                }
            }

            if let Some((_, _, ledge_idx, raw_hit_x)) = best_hit {
                let ledge = self.exposed_ledges[ledge_idx];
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

        let effective_wind = self.wind_field.effective_wind();
        let wind_vx_hint = self.wind_field.representative_vx(DepthLayer::Mid);
        let emit_weather_puffs = self.ambient.len() > 20 && effective_wind.abs() >= 0.20;
        for &(owner_id, hit_x) in &hits {
            if let Some(owner) = self.owners.get_mut(&owner_id) {
                if auto_spawn {
                    let ledge_y = owner.rect.top;
                    let hit_scale = resolve_scale_for_point(
                        &self.monitor_scales,
                        self.display_scale,
                        hit_x as f32,
                        ledge_y.saturating_sub(1) as f32,
                    );
                    deposit_live_snow_pillow_scaled(
                        owner,
                        owner_id,
                        hit_x,
                        hit_scale,
                        effective_wind,
                    );
                    if emit_weather_puffs
                        && self.detached.len() < 340
                        && let Some(col_idx) =
                            usize::try_from(i64::from(hit_x) - i64::from(owner.rect.left))
                                .ok()
                                .filter(|&i| i < owner.cells.len())
                    {
                        let col_h = owner.cells[col_idx];
                        if col_h >= 3 {
                            let h = mix_u64(
                                owner_id.0
                                    ^ (hit_x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                                    ^ u64::from(self.sim_time.to_bits()),
                            );
                            if (h & 15) == 0 {
                                let ttl = 0.16 + hash_unit_f32(h ^ 4) * 0.12;
                                self.detached.push(DetachedFlake {
                                    x: hit_x as f32
                                        + (hash_unit_f32(h ^ 5) - 0.5) * 2.0 * hit_scale,
                                    y: (ledge_y - i32::from(col_h)) as f32 - 1.0,
                                    vx: wind_vx_hint * 0.35
                                        + (hash_unit_f32(h ^ 1) * 2.0 - 1.0) * 14.0 * hit_scale,
                                    vy: -(10.0 + hash_unit_f32(h ^ 2) * 14.0) * hit_scale,
                                    radius: (1.15 + hash_unit_f32(h ^ 3) * 0.55) * hit_scale,
                                    sprite: 0,
                                    alpha: 135 + ((h >> 8) & 31) as u8,
                                    ttl,
                                    max_ttl: ttl,
                                });
                            }
                        }
                    }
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
        let mut vy = self.config.gravity_px_per_sec * profile.speed_scale * speed_jitter;
        let r_u = self.rng.next_f32();
        let r_t = 0.35 * r_u + 0.65 * r_u * r_u;
        let mut base_radius = profile.sample_radius(r_t);

        let (x, y, mut radius) = if random_y {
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
                let offset = (r + self.rng.range_f32(1.0, 2.5)).min(6.5 * chosen_scale);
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
        const NEAR_SPRITES: [u8; 8] = [6, 0, 6, 0, 6, 0, 6, 5];
        const MID_SPRITES: [u8; 16] = [3, 6, 0, 3, 6, 3, 0, 6, 3, 0, 6, 3, 1, 4, 7, 3];
        const FAR_SPRITES: [u8; 4] = [3, 3, 0, 6];
        let sprite_roll = self.rng.next_u64();
        let sprite = match depth {
            DepthLayer::Near => NEAR_SPRITES[(sprite_roll & 7) as usize],
            DepthLayer::Mid => MID_SPRITES[(sprite_roll & 15) as usize],
            DepthLayer::Far => FAR_SPRITES[(sprite_roll & 3) as usize],
        };
        let raw_alpha = profile.sample_alpha(self.rng.next_f32());
        let mut alpha = match depth {
            DepthLayer::Near => ((u16::from(raw_alpha) * 82) / 100).clamp(172, 224) as u8,
            DepthLayer::Mid | DepthLayer::Far => raw_alpha,
        };
        let mut pass_through = self.rng.next_f32() < profile.pass_through_prob;
        let rotation_rad = self.rng.range_f32(0.0, std::f32::consts::TAU);
        let mut rot_speed = self.rng.range_f32(-0.9, 0.9);
        let flutter_phase = self.rng.range_f32(0.0, std::f32::consts::TAU);
        if depth == DepthLayer::Mid && matches!(sprite, 4 | 7) && ((sprite_roll >> 4) & 3) == 0 {
            let hero_scale = 3.60 + (((sprite_roll >> 7) & 7) as f32) * 0.28;
            base_radius *= hero_scale;
            radius *= hero_scale;
            if base_radius < 7.4 {
                let lift = 7.4 / base_radius;
                base_radius = 7.4;
                radius *= lift;
            }
            vy *= 0.58;
            alpha = alpha.clamp(112, 154);
            pass_through = true;
            rot_speed *= 0.45;
        }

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
        if !self.has_effective_scene {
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
        }

        let max_drift = self.max_scene_drift_limit();
        compute_exposed_ledges_scaled_into(
            &self.last_effective_scene,
            max_drift,
            &self.monitor_scales,
            self.display_scale,
            &mut self.exposed_ledges,
            &mut self.occlusion_scratch,
        );
        self.taskbar_spans.clear();
        if self.app_config.taskbar_snow_enabled {
            for ledge in &self.exposed_ledges {
                let is_taskbar_surface = self.last_effective_scene.surfaces.iter().any(|s| {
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
        let monitor_scales = &self.monitor_scales;
        let default_scale = self.display_scale;
        for owner in self.owners.values_mut() {
            let width = owner.cells.len();
            if owner.moving || width < 2 || owner.caps.len() != width {
                continue;
            }
            if owner.cells.iter().all(|&h| h == 0) {
                continue;
            }
            let s = resolve_scale_for_point(
                monitor_scales,
                default_scale,
                owner.rect.left as f32,
                owner.rect.top as f32,
            );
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
                let relax_passes = if matches!(
                    owner.kind,
                    SurfaceKind::Taskbar | SurfaceKind::MonitorBottom
                ) {
                    3
                } else {
                    2
                };
                for pass in 0..relax_passes {
                    relax_repose_pass(&mut owner.cells, &owner.caps, run_start, run_end);
                    relax_curvature_and_peaks(&mut owner.cells, &owner.caps, run_start, run_end);
                    if pass < 2 {
                        relax_repose_pass(&mut owner.cells, &owner.caps, run_start, run_end);
                    }
                }

                // Soft DPI-scaled rounded-corner edge taper at AppWindow and DesktopIcon corners.
                let edge_taper = if owner.kind == SurfaceKind::AppWindow && width >= 32 {
                    let len = (10.0 * s).round().clamp(6.0, 24.0) as usize;
                    Some((len, len as u16 + 1))
                } else if owner.kind == SurfaceKind::AppWindow && width >= 16 {
                    let len = (5.0 * s).round().clamp(4.0, 12.0) as usize;
                    Some((len, len as u16 + 1))
                } else if owner.kind == SurfaceKind::DesktopIcon && width >= 12 {
                    let len = (4.0 * s).round().clamp(3.0, 10.0) as usize;
                    Some((len, len as u16 + 1))
                } else {
                    None
                };
                if let Some((taper_len, denom)) = edge_taper
                    && taper_len * 2 < width
                {
                    for pos in run_start..run_end {
                        let dist_from_edge = pos.min(width - 1 - pos);
                        if dist_from_edge >= taper_len {
                            continue;
                        }
                        let corner_cap = ((u16::from(owner.caps[pos])
                            * (dist_from_edge as u16 + 1))
                            / denom) as u8;
                        if owner.cells[pos] > corner_cap {
                            owner.cells[pos] -= 1;
                            if pos < taper_len {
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

    fn emit_wind_spindrift(&mut self, dt: f32) {
        if !self.config.auto_spawn
            || !self.app_config.accumulation_enabled
            || self.ambient.len() <= 20
            || self.owners.is_empty()
            || self.detached.len() >= 320
        {
            return;
        }
        let w = self.wind_field.effective_wind();
        if w.abs() < 0.20 {
            return;
        }
        self.spindrift_accum += dt * (0.6 + w.abs() * 2.4);
        let mut owner_ids = std::mem::take(&mut self.scratch_owner_ids);
        owner_ids.clear();
        owner_ids.extend(self.owners.keys().copied());
        owner_ids.sort_unstable();

        let mut emitted = 0usize;
        while self.spindrift_accum >= 0.14 && emitted < 2 && self.detached.len() < 320 {
            self.spindrift_accum -= 0.14;
            emitted += 1;
            let salt = u64::from(self.sim_time.to_bits()).wrapping_add(emitted as u64);
            let h0 = mix_u64(salt ^ 0xA076_1D64_78BD_642F);
            let owner_id = owner_ids[(h0 as usize) % owner_ids.len()];
            let Some(owner) = self.owners.get(&owner_id) else {
                continue;
            };
            if owner.moving || owner.cells.is_empty() || owner.cells.len() != owner.caps.len() {
                continue;
            }
            for probe_idx in 0..6u64 {
                let h = mix_u64(h0 ^ owner_id.0 ^ probe_idx.wrapping_mul(0xE703_7ED1_A0B4_28DB));
                let col = (h as usize) % owner.cells.len();
                let h_col = owner.cells[col];
                if h_col >= 7 && owner.caps[col] >= 7 {
                    let wx = (owner.rect.left + col as i32) as f32;
                    let wy = (owner.rect.top - i32::from(h_col)) as f32 - 1.0;
                    let mon_scale =
                        resolve_scale_for_point(&self.monitor_scales, self.display_scale, wx, wy);
                    let ttl = 0.20 + hash_unit_f32(h ^ 14) * 0.16;
                    self.detached.push(DetachedFlake {
                        x: wx,
                        y: wy,
                        vx: w.signum() * (58.0 + hash_unit_f32(h ^ 11) * 68.0) * mon_scale,
                        vy: -(8.0 + hash_unit_f32(h ^ 12) * 14.0) * mon_scale,
                        radius: (1.2 + hash_unit_f32(h ^ 13) * 0.55) * mon_scale,
                        sprite: 0,
                        alpha: 135 + ((h >> 16) & 39) as u8,
                        ttl,
                        max_ttl: ttl,
                    });
                    break;
                }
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
        self.toys.fill_snowballs(&mut self.frame_snowballs);

        self.frame_drifts.clear();
        self.frame_drift_contour.clear();
        self.frame_drift_overhangs.clear();
        let scene_ref = self
            .has_effective_scene
            .then_some(&self.last_effective_scene);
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
    let mut max_drop = if owner_kind == SurfaceKind::DesktopIcon {
        2u8
    } else {
        4u8
    };
    if let Some(scene) = scene {
        let drop_limit = i64::from(max_drop);
        let drop_bottom = i64::from(y) + drop_limit;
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
                let gap = (i64::from(front.rect.top) - i64::from(y)).clamp(0, drop_limit) as u8;
                max_drop = max_drop.min(gap);
                if max_drop == 0 {
                    break;
                }
            }
        }
    }
    max_drop
}

fn subtract_intervals_into(
    base: (i32, i32),
    cuts: &[(i32, i32)],
    intervals: &mut Vec<(i32, i32)>,
    next: &mut Vec<(i32, i32)>,
) {
    intervals.clear();
    if base.1 <= base.0 {
        return;
    }
    intervals.push(base);
    for &(cut_a, cut_b) in cuts {
        if cut_b <= cut_a {
            continue;
        }
        next.clear();
        for &(a, b) in intervals.iter() {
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
        std::mem::swap(intervals, next);
        if intervals.is_empty() {
            break;
        }
    }
}

fn subtract_intervals(base: (i32, i32), cuts: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut intervals = Vec::new();
    let mut next = Vec::new();
    subtract_intervals_into(base, cuts, &mut intervals, &mut next);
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
        let edge_pad = 7.5 * ms;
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

fn swept_drift_hit(
    ledge: &ExposedLedge,
    owner: &OwnerPile,
    prev: (f32, f32),
    next: (f32, f32),
    base_t: f32,
) -> Option<(f32, i32)> {
    let dx = next.0 - prev.0;
    let dy = next.1 - prev.1;
    let left = (prev.0.min(next.0).floor() as i32).max(ledge.x0);
    let right = (prev.0.max(next.0).floor() as i32).min(ledge.x1 - 1);
    let limit = base_t.min(1.0);
    let mut previous_crest_t = f32::INFINITY;

    // Visit only the swept columns in travel order. A collision can occur either on
    // a column's top or when the flake enters a taller column below its top.
    for offset in 0..=i64::from(right) - i64::from(left) {
        let column = if dx < 0.0 {
            (i64::from(right) - offset) as i32
        } else {
            (i64::from(left) + offset) as i32
        };
        let (enter, exit) = if dx == 0.0 {
            (f32::NEG_INFINITY, f32::INFINITY)
        } else {
            let left_t = (column as f32 - prev.0) / dx;
            let right_t = ((i64::from(column) + 1) as f32 - prev.0) / dx;
            (left_t.min(right_t), left_t.max(right_t))
        };
        if enter > limit {
            break;
        }
        let Ok(idx) = usize::try_from(i64::from(column) - i64::from(owner.rect.left)) else {
            continue;
        };
        let height = visible_crest_height_at(&owner.cells, idx, ledge.max_height);
        let crest_t = (ledge.y.saturating_sub(i32::from(height)) as f32 - prev.1) / dy;
        let starts_in_column = enter < 0.0 || (enter == 0.0 && dx >= 0.0);
        let was_inside = crest_t < enter && previous_crest_t < enter;
        previous_crest_t = crest_t;
        if (crest_t < 0.0 && starts_in_column) || was_inside {
            continue;
        }

        let hit = crest_t.max(enter);
        // Cells own [column, column + 1). Leftward entry at the excluded edge
        // requires time to reach the interior before the sweep or ledge ends.
        let within_column = if dx < 0.0 {
            hit <= exit && (hit > enter || enter < limit)
        } else {
            hit < exit
        };
        if hit <= limit && within_column {
            return Some((hit, column));
        }
    }
    None
}

fn visible_crest_height_at(cells: &[u8], idx: usize, max_height: u8) -> u8 {
    let Some(&raw_cell) = cells.get(idx) else {
        return 0;
    };
    if raw_cell == 0 || max_height == 0 {
        return 0;
    }

    let mut run_start = idx;
    let mut left_steps = 0usize;
    while run_start > 0 && left_steps < 26 && cells[run_start - 1] > 0 {
        run_start -= 1;
        left_steps += 1;
    }
    let mut run_end = idx + 1;
    let mut right_steps = 0usize;
    while run_end < cells.len() && right_steps < 26 && cells[run_end] > 0 {
        run_end += 1;
        right_steps += 1;
    }

    // Evaluate the exact canonical sculpted crest contour over the local contiguous non-zero run
    // in O(1) bounded work (`sculpted_drift_crest_height` only reads +/-7 neighbors and endpoints within 24px).
    let smoothed =
        wf_core::sculpted_drift_crest_height(&cells[run_start..run_end], idx - run_start);
    smoothed.round().clamp(0.0, f32::from(max_height)) as u8
}

#[inline]
fn mix_u64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn hash_unit_f32(seed: u64) -> f32 {
    ((mix_u64(seed) >> 40) as f32) * (1.0 / 16_777_216.0)
}

fn organic_column_cap(
    owner_id: WindowId,
    kind: SurfaceKind,
    col_idx: usize,
    width: usize,
    hard_cap: u8,
    scale: f32,
    wind_bias: f32,
) -> u8 {
    if hard_cap <= 5 || width < 16 {
        return hard_cap;
    }
    let frac = (col_idx as f32) / ((width.saturating_sub(1)).max(1) as f32);
    let wind = wind_bias.clamp(-1.0, 1.0);
    if kind == SurfaceKind::DesktopIcon {
        let dome =
            0.84 + 0.16 * (std::f32::consts::PI * frac).sin() + 0.02 * wind * (2.0 * frac - 1.0);
        return (f32::from(hard_cap) * dome.clamp(0.78, 1.0))
            .round()
            .clamp(1.0, f32::from(hard_cap)) as u8;
    }
    let phase = ((owner_id.0.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as f32)
        * (std::f32::consts::TAU / 16_777_216.0);
    let u = (col_idx as f32) / scale.clamp(0.75, 2.5);
    let wave = 0.50
        + 0.28 * (u * 0.032 + phase).sin()
        + 0.14 * (u * 0.070 - phase * 1.7).cos()
        + 0.08 * (u * 0.140 + phase * 2.3).sin();
    let wind_tilt = if kind == SurfaceKind::AppWindow {
        0.025 * wind * (2.0 * frac - 1.0)
    } else {
        0.0
    };
    let env = (0.84 + 0.16 * wave + wind_tilt).clamp(0.82, 1.0);
    (f32::from(hard_cap) * env)
        .round()
        .clamp(1.0, f32::from(hard_cap)) as u8
}

fn add_column_with_overflow(
    owner: &mut OwnerPile,
    owner_id: WindowId,
    idx: usize,
    amount: u8,
    scale: f32,
    wind_bias: f32,
) -> u32 {
    let width = owner.cells.len();
    let cap = organic_column_cap(
        owner_id,
        owner.kind,
        idx,
        width,
        owner.caps[idx],
        scale,
        wind_bias,
    );
    let cur = owner.cells[idx];
    let room = cap.saturating_sub(cur);
    let add = amount.min(room);
    owner.cells[idx] = cur.saturating_add(add);
    u32::from(amount - add)
}

fn redistribute_pillow_overflow(
    owner: &mut OwnerPile,
    owner_id: WindowId,
    center: usize,
    run_bounds: (usize, usize),
    scale: f32,
    wind_bias: f32,
    mut overflow: u32,
) {
    if overflow == 0 {
        return;
    }
    let (run_start, run_end) = run_bounds;
    let width = owner.cells.len();
    let max_spread = (24.0 * scale).round().clamp(16.0, 60.0) as usize;
    for _pass in 0..3 {
        let mut progressed = false;
        for delta in 1..=max_spread {
            if overflow == 0 {
                break;
            }
            if let Some(left) = center.checked_sub(delta)
                && left >= run_start
            {
                let cap = organic_column_cap(
                    owner_id,
                    owner.kind,
                    left,
                    width,
                    owner.caps[left],
                    scale,
                    wind_bias,
                );
                if owner.cells[left] < cap {
                    owner.cells[left] += 1;
                    overflow -= 1;
                    progressed = true;
                }
            }
            if overflow == 0 {
                break;
            }
            let right = center + delta;
            if right < run_end {
                let cap = organic_column_cap(
                    owner_id,
                    owner.kind,
                    right,
                    width,
                    owner.caps[right],
                    scale,
                    wind_bias,
                );
                if owner.cells[right] < cap {
                    owner.cells[right] += 1;
                    overflow -= 1;
                    progressed = true;
                }
            }
        }
        if !progressed || overflow == 0 {
            break;
        }
    }
}

#[cfg(test)]
fn deposit_live_snow_pillow(owner: &mut OwnerPile, hit_x: i32) {
    deposit_live_snow_pillow_scaled(owner, WindowId(0), hit_x, 1.0, 0.0);
}

fn deposit_live_snow_pillow_scaled(
    owner: &mut OwnerPile,
    owner_id: WindowId,
    hit_x: i32,
    scale: f32,
    wind_bias: f32,
) {
    let s = if scale.is_finite() {
        scale.clamp(0.75, 2.5)
    } else {
        1.0
    };
    if (s - 1.0).abs() <= 0.05 {
        let Some((center, run_start, run_end)) = find_contiguous_exposed_run(owner, hit_x, 44)
        else {
            return;
        };
        let mut overflow = 0u32;
        for &(offset, amount) in &PILLOW_PUFF {
            let pos = center as isize + offset;
            if pos >= run_start as isize && pos < run_end as isize {
                overflow = overflow.saturating_add(add_column_with_overflow(
                    owner,
                    owner_id,
                    pos as usize,
                    amount,
                    s,
                    wind_bias,
                ));
            }
        }
        redistribute_pillow_overflow(
            owner,
            owner_id,
            center,
            (run_start, run_end),
            s,
            wind_bias,
            overflow,
        );
        relax_exposed_window(owner, center, run_start, run_end, 44, 11, true);
        return;
    }

    let relax_radius = (44.0 * s).round().clamp(28.0, 112.0) as usize;
    let Some((center, run_start, run_end)) =
        find_contiguous_exposed_run(owner, hit_x, relax_radius)
    else {
        return;
    };

    let half_w = (18.0 * s).round().clamp(12.0, 44.0) as isize;
    let mut overflow = 0u32;
    for offset in -half_w..=half_w {
        let pos = center as isize + offset;
        if pos >= run_start as isize && pos < run_end as isize {
            let d = (offset as f32).abs() / s;
            if d > 18.0 {
                continue;
            }
            let bell = 0.5 + 0.5 * (std::f32::consts::PI * d / 18.0).cos();
            let amount = (2.15 * bell * s).round().clamp(0.0, 12.0) as u8;
            if amount == 0 {
                continue;
            }
            overflow = overflow.saturating_add(add_column_with_overflow(
                owner,
                owner_id,
                pos as usize,
                amount,
                s,
                wind_bias,
            ));
        }
    }
    redistribute_pillow_overflow(
        owner,
        owner_id,
        center,
        (run_start, run_end),
        s,
        wind_bias,
        overflow,
    );

    relax_exposed_window(owner, center, run_start, run_end, relax_radius, 11, true);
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
    // Bidirectional 4-step gentle-slope leveling melts long staircase slopes into velvety drifts.
    if end.saturating_sub(start) >= 5 {
        for idx in start..(end - 4) {
            let far = idx + 4;
            let left_h = cells[idx];
            let mid1_h = cells[idx + 1];
            let mid2_h = cells[idx + 2];
            let mid3_h = cells[idx + 3];
            let right_h = cells[far];
            if left_h >= right_h.saturating_add(2)
                && left_h >= mid1_h
                && mid1_h >= mid2_h
                && mid2_h >= mid3_h
                && right_h < caps[far]
            {
                cells[idx] = left_h - 1;
                cells[far] = right_h + 1;
            } else if right_h >= left_h.saturating_add(2)
                && right_h >= mid3_h
                && mid3_h >= mid2_h
                && mid2_h >= mid1_h
                && left_h < caps[idx]
            {
                cells[far] = right_h - 1;
                cells[idx] = left_h + 1;
            }
        }
        for idx in (start..(end - 4)).rev() {
            let far = idx + 4;
            let left_h = cells[idx];
            let mid1_h = cells[idx + 1];
            let mid2_h = cells[idx + 2];
            let mid3_h = cells[idx + 3];
            let right_h = cells[far];
            if left_h >= right_h.saturating_add(2)
                && left_h >= mid1_h
                && mid1_h >= mid2_h
                && mid2_h >= mid3_h
                && right_h < caps[far]
            {
                cells[idx] = left_h - 1;
                cells[far] = right_h + 1;
            } else if right_h >= left_h.saturating_add(2)
                && right_h >= mid3_h
                && mid3_h >= mid2_h
                && mid2_h >= mid1_h
                && left_h < caps[idx]
            {
                cells[far] = right_h - 1;
                cells[idx] = left_h + 1;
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
mod tests;
