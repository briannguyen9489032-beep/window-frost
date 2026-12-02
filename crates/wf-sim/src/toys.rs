//! Autonomous winter desktop toys: taskbar mini snowplow and interactive miniature snowman.

use std::f32::consts::TAU;

use wf_core::{
    CursorSample, Facing, Rect, SnowballState, SnowmanPose, SnowmanState, SnowplowPose,
    SnowplowState, WindowId,
};

use crate::rng::SplitMix64;

/// Minimum horizontal span width in physical pixels required for toys to operate.
pub const MIN_TOY_SPAN_WIDTH: i32 = 48;

/// Accumulated taskbar drift mass required to dispatch the snowplow automatically.
pub const PLOW_DRIFT_MASS_THRESHOLD: u32 = 120;

/// Cooldown in seconds between completed/retired snowplow patrols.
pub const PLOW_COOLDOWN_SECS: f32 = 30.0;

/// Shorter cooldown in seconds before dispatching an opposite-side follow-up plow when drift remains after a snowman turnaround.
pub const PLOW_FOLLOWUP_COOLDOWN_SECS: f32 = 8.0;

/// Cooldown in seconds between retired/melted snowmen.
pub const SNOWMAN_COOLDOWN_SECS: f32 = 24.0;

/// Base radii in physical pixels for `[base, torso, head]` snowman tiers.
pub const BASE_TIER_RADII: [f32; 3] = [17.5, 13.0, 9.0];

/// Maximum number of simultaneous desktop snowmen on screen.
pub const MAX_SNOWMEN: usize = 4;

/// Minimum horizontal center-to-center spacing (logical px) between simultaneous snowmen.
pub const SNOWMAN_MIN_SEPARATION_PX: f32 = 88.0;

const PLOW_OFFSCREEN_MARGIN: f32 = 38.0;
const PLOW_SPEED_PX_PER_SEC: f32 = 72.0;
const PLOW_BLADE_OFFSET_PX: f32 = 17.6;
const PLOW_TURNAROUND_PAUSE_SECS: f32 = 0.45;
const PLOW_TREAD_RAD_PER_PX: f32 = 0.28;
const PLOW_BEACON_RAD_PER_SEC: f32 = 5.2;
const PLOW_SNOWMAN_BUFFER_PX: f32 = 40.0;
const PLOW_SNOWMAN_Y_TOLERANCE_PX: f32 = 2.0;
const SNOWMAN_KNOCK_COOLDOWN_SECS: f32 = 0.28;

const SNOWMAN_EDGE_MARGIN: f32 = 32.0;
const SNOWMAN_ROLL_DISTANCE_PX: f32 = 16.0;
const SNOWMAN_ROLLING_SECS: f32 = 1.2;
const SNOWMAN_STACKING_SECS: f32 = 2.0;
const SNOWMAN_IDLE_SECS: f32 = 16.0;
const SNOWMAN_MELTING_SECS: f32 = 10.0;
const SNOWMAN_SWAY_RAD_PER_SEC: f32 = 2.1;
const SCARF_COLOR_COUNT: u64 = 6;
const HAT_STYLE_COUNT: u64 = 3;

const MAX_LOOSE_SNOWBALLS: usize = 12;
const SNOWBALL_GRAVITY_PX_PER_SEC2: f32 = 520.0;
const TIER_DROP_GRAVITY_LOGICAL: f32 = 620.0;
const SNOWMAN_TOSS_COOLDOWN_SECS: f32 = 2.6;
const SNOWMAN_TOSS_INTERVAL_SECS: f32 = 6.2;
const SNOWMAN_TOSS_WINDUP_SECS: f32 = 0.45;
const SNOWMAN_PROXIMITY_RADIUS_PX: f32 = 115.0;

const MIN_KNOCK_SPEED_PX_PER_SEC: f32 = 420.0;
const MIN_KNOCK_DIST_FLOOR_PX: f32 = 2.0;
const CURSOR_KNOCK_PADDING_PX: f32 = 4.0;

/// Upward-tossed snow spray or snowball puff particle emitted by winter toys.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToySprayParticle {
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

/// Borrowed taskbar span inputs for [`ToysEngine::step_toys_with_clearance`].
#[derive(Debug, Clone, Copy)]
pub struct ToyStepSpans<'a> {
    pub plow_spans: &'a [TaskbarSurfaceSpan],
    pub snowman_spans: &'a [TaskbarSurfaceSpan],
    pub span_drift_masses: &'a [u32],
}

/// Active horizontal taskbar or monitor-bottom ledge `[x0, x1)` along `baseline_y` where toys operate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskbarSurfaceSpan {
    pub owner: WindowId,
    pub x0: i32,
    pub x1: i32,
    pub baseline_y: i32,
    /// Per-span display scale encoded in thousandths (`0` inherits `ToysEngine::ui_scale`).
    pub ui_scale_milli: u16,
}

impl TaskbarSurfaceSpan {
    /// Creates a taskbar surface span tagged with an explicit monitor DPI scale.
    pub fn with_scale(owner: WindowId, x0: i32, x1: i32, baseline_y: i32, ui_scale: f32) -> Self {
        let clamped = if ui_scale.is_finite() {
            ui_scale.clamp(0.75, 2.5)
        } else {
            1.0
        };
        Self {
            owner,
            x0,
            x1,
            baseline_y,
            ui_scale_milli: (clamped * 1000.0).round() as u16,
        }
    }

    /// Returns this span's effective DPI scale, falling back to `fallback` when untagged (`0`).
    pub fn resolved_scale(self, fallback: f32) -> f32 {
        let raw = if self.ui_scale_milli == 0 {
            fallback
        } else {
            f32::from(self.ui_scale_milli) / 1000.0
        };
        if raw.is_finite() {
            raw.clamp(0.75, 2.5)
        } else {
            1.0
        }
    }

    /// Returns the non-negative horizontal width in physical pixels.
    pub const fn width(self) -> i32 {
        let w = self.x1 as i64 - self.x0 as i64;
        if w <= 0 {
            0
        } else if w > i32::MAX as i64 {
            i32::MAX
        } else {
            w as i32
        }
    }

    /// Returns `true` when the span covers zero horizontal pixels.
    pub const fn is_empty(self) -> bool {
        self.x1 <= self.x0
    }
}

#[derive(Debug, Clone)]
struct SnowplowAgent {
    span: TaskbarSurfaceSpan,
    x: f32,
    ui_scale: f32,
    facing: Facing,
    pose: SnowplowPose,
    tread_phase: f32,
    beacon_phase: f32,
    cleared_cursor_x: i32,
    turnaround_remaining: f32,
    turned_around_for_snowman: bool,
}

impl SnowplowAgent {
    fn new(span: TaskbarSurfaceSpan, facing: Facing, engine_scale: f32) -> Self {
        let ui_scale = span.resolved_scale(engine_scale);
        let margin = PLOW_OFFSCREEN_MARGIN * ui_scale;
        let (x, cleared_cursor_x) = match facing {
            Facing::Right => (span.x0 as f32 - margin, span.x0),
            Facing::Left => (span.x1 as f32 + margin, span.x1),
        };
        Self {
            span,
            x,
            ui_scale,
            facing,
            pose: SnowplowPose::Entering,
            tread_phase: 0.0,
            beacon_phase: 0.0,
            cleared_cursor_x,
            turnaround_remaining: 0.0,
            turned_around_for_snowman: false,
        }
    }

    fn to_state(&self) -> SnowplowState {
        SnowplowState {
            x: self.x,
            baseline_y: self.span.baseline_y as f32,
            facing: self.facing,
            pose: self.pose,
            tread_phase: self.tread_phase,
            beacon_phase: self.beacon_phase,
            clip_x0: self.span.x0,
            clip_x1: self.span.x1,
            ui_scale: self.ui_scale,
        }
    }
}

#[derive(Debug, Clone)]
struct SnowballAgent {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    radius: f32,
    baseline_y: f32,
    clip_x0: i32,
    clip_x1: i32,
    ui_scale: f32,
    spin_rad: f32,
    spin_vel: f32,
    squash: f32,
    squash_vel: f32,
    ttl: f32,
}

impl SnowballAgent {
    fn to_state(&self) -> SnowballState {
        let fade = if self.ttl < 0.85 {
            (self.ttl / 0.85).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let alpha = (248.0 * fade).round().clamp(0.0, 255.0) as u8;
        SnowballState {
            x: self.x,
            y: self.y,
            radius: self.radius,
            baseline_y: self.baseline_y,
            alpha,
            spin_rad: self.spin_rad,
            squash: self.squash,
            clip_x0: self.clip_x0,
            clip_x1: self.clip_x1,
            ui_scale: self.ui_scale,
        }
    }
}

#[derive(Debug, Clone)]
struct SnowmanAgent {
    owner: WindowId,
    span_x0: i32,
    span_x1: i32,
    x: f32,
    roll_origin_x: f32,
    target_x: f32,
    baseline_y: f32,
    ui_scale: f32,
    facing: Facing,
    pose: SnowmanPose,
    visible_tiers: u8,
    tier_radii: [f32; 3],
    melt: f32,
    sway_phase: f32,
    scarf_color: u8,
    hat_style: u8,
    stage_elapsed: f32,
    knocked: bool,
    knock_cooldown: f32,
    scooped_build_snow: bool,
    stacked_head_hop: bool,
    lean_rad: f32,
    lean_vel: f32,
    squash: f32,
    squash_vel: f32,
    tier_offsets_y: [f32; 3],
    tier_vel_y: [f32; 3],
    wave_phase: f32,
    wave_strength: f32,
    wave_timer: f32,
    look_x: f32,
    target_look_x: f32,
    toss_cooldown: f32,
    toss_windup: f32,
}

impl SnowmanAgent {
    fn spawn(span: TaskbarSurfaceSpan, engine_scale: f32, rng: &mut SplitMix64) -> Self {
        let ui_scale = span.resolved_scale(engine_scale);
        let (min_x, max_x) = snowman_x_bounds(span, ui_scale);
        let target_x = if (max_x - min_x).abs() <= f32::EPSILON {
            min_x
        } else {
            rng.range_f32(min_x, max_x)
        };
        Self::spawn_at(span, target_x, engine_scale, rng)
    }

    fn spawn_at(
        span: TaskbarSurfaceSpan,
        target_x: f32,
        engine_scale: f32,
        rng: &mut SplitMix64,
    ) -> Self {
        let ui_scale = span.resolved_scale(engine_scale);
        let (min_x, max_x) = snowman_x_bounds(span, ui_scale);
        let target_x = target_x.clamp(min_x, max_x);
        let facing = if rng.next_u64() & 1 == 0 {
            Facing::Right
        } else {
            Facing::Left
        };
        let roll_back = match facing {
            Facing::Right => -1.0,
            Facing::Left => 1.0,
        };
        let roll_origin_x =
            (target_x + roll_back * SNOWMAN_ROLL_DISTANCE_PX * ui_scale).clamp(min_x, max_x);
        let scarf_color = (rng.next_u64() % SCARF_COLOR_COUNT) as u8;
        let hat_style = (rng.next_u64() % HAT_STYLE_COUNT) as u8;

        Self {
            owner: span.owner,
            span_x0: span.x0,
            span_x1: span.x1,
            x: roll_origin_x,
            roll_origin_x,
            target_x,
            baseline_y: span.baseline_y as f32,
            ui_scale,
            facing,
            pose: SnowmanPose::Rolling,
            visible_tiers: 1,
            tier_radii: [
                BASE_TIER_RADII[0] * 0.35,
                BASE_TIER_RADII[1] * 0.35,
                BASE_TIER_RADII[2] * 0.35,
            ],
            melt: 0.0,
            sway_phase: 0.0,
            scarf_color,
            hat_style,
            stage_elapsed: 0.0,
            knocked: false,
            knock_cooldown: 0.0,
            scooped_build_snow: false,
            stacked_head_hop: false,
            lean_rad: 0.0,
            lean_vel: 0.0,
            squash: 0.0,
            squash_vel: 0.0,
            tier_offsets_y: [0.0; 3],
            tier_vel_y: [0.0; 3],
            wave_phase: 0.0,
            wave_strength: 0.0,
            wave_timer: 0.0,
            look_x: 0.0,
            target_look_x: 0.0,
            toss_cooldown: SNOWMAN_TOSS_COOLDOWN_SECS,
            toss_windup: 0.0,
        }
    }

    fn to_state(&self) -> SnowmanState {
        SnowmanState {
            x: self.x,
            baseline_y: self.baseline_y,
            facing: self.facing,
            pose: self.pose,
            visible_tiers: self.visible_tiers,
            tier_radii: self.tier_radii,
            melt: self.melt,
            sway_phase: self.sway_phase,
            scarf_color: self.scarf_color,
            hat_style: self.hat_style,
            ui_scale: self.ui_scale,
            lean_rad: self.lean_rad,
            squash: self.squash,
            wave_phase: self.wave_phase,
            wave_strength: self.wave_strength,
            look_x: self.look_x,
            tier_offsets_y: self.tier_offsets_y,
        }
    }

    fn scaled_tier_center(&self, tier_index: usize) -> (f32, f32) {
        let scale = self.ui_scale;
        let r0 = self.tier_radii[0];
        let r1 = self.tier_radii[1];
        let r2 = self.tier_radii[2];
        let off = self.tier_offsets_y[tier_index.min(2)].max(0.0);
        let logical_height = match tier_index {
            0 => r0 + off,
            1 => 1.78 * r0 + 0.78 * r1 + off,
            _ => 1.78 * r0 + 1.56 * r1 + 0.78 * r2 + off,
        };
        let scaled_h = logical_height * scale;
        let lean_sin = self.lean_rad.clamp(-0.65, 0.65).sin();
        let lean_x = match tier_index {
            0 => lean_sin * r0 * scale * 0.25,
            1 => lean_sin * scaled_h * 0.52,
            _ => lean_sin * scaled_h * 0.58,
        };
        (self.x + lean_x, self.baseline_y - scaled_h)
    }
}

/// Deterministic coordinator for autonomous taskbar winter toys.
#[derive(Debug, Clone)]
pub struct ToysEngine {
    enabled: bool,
    snowman_enabled: bool,
    snowplow_enabled: bool,
    ui_scale: f32,
    snowplow: Option<SnowplowAgent>,
    snowmen: Vec<SnowmanAgent>,
    snowballs: Vec<SnowballAgent>,
    snowplow_cooldown: f32,
    snowman_cooldown: f32,
    followup_target: Option<(TaskbarSurfaceSpan, Facing)>,
    last_clear_span: Option<(WindowId, i32, i32)>,
}

impl Default for ToysEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ToysEngine {
    /// Creates an enabled toys engine ready to spawn companions when eligible spans appear.
    pub fn new() -> Self {
        Self {
            enabled: true,
            snowman_enabled: true,
            snowplow_enabled: true,
            ui_scale: 1.0,
            snowplow: None,
            snowmen: Vec::with_capacity(MAX_SNOWMEN),
            snowballs: Vec::with_capacity(MAX_LOOSE_SNOWBALLS),
            snowplow_cooldown: 0.0,
            snowman_cooldown: 0.0,
            followup_target: None,
            last_clear_span: None,
        }
    }

    /// Updates the display scale used for cursor hit-testing against rendered toys.
    pub fn set_ui_scale(&mut self, scale: f32) {
        if scale.is_finite() {
            self.ui_scale = scale.clamp(0.75, 2.5);
        }
    }

    /// Returns whether autonomous winter toys are enabled.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enables or disables winter toys; disabling retires all active toys immediately.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.snowman_enabled = enabled;
        self.snowplow_enabled = enabled;
        if !enabled {
            self.clear();
        }
    }

    /// Enables or disables the interactive taskbar snowman independently.
    pub fn set_snowman_enabled(&mut self, enabled: bool) {
        self.snowman_enabled = enabled;
        self.enabled = self.snowman_enabled || self.snowplow_enabled;
        if !enabled {
            self.snowmen.clear();
            self.snowballs.clear();
        }
    }

    /// Enables or disables the taskbar snowplow independently.
    pub fn set_snowplow_enabled(&mut self, enabled: bool) {
        self.snowplow_enabled = enabled;
        self.enabled = self.snowman_enabled || self.snowplow_enabled;
        if !enabled {
            self.snowplow = None;
            self.followup_target = None;
            self.last_clear_span = None;
        }
    }

    /// Retires all active toys and clears any pending plow sweep record.
    pub fn clear(&mut self) {
        self.snowplow = None;
        self.snowmen.clear();
        self.snowballs.clear();
        self.followup_target = None;
        self.last_clear_span = None;
    }

    /// Immediately dispatches a snowplow along `span` with the given `facing`.
    pub fn trigger_snowplow_now(&mut self, span: TaskbarSurfaceSpan, facing: Facing) {
        if !self.snowplow_enabled || span.width() < MIN_TOY_SPAN_WIDTH {
            return;
        }
        self.snowplow = Some(SnowplowAgent::new(span, facing, self.ui_scale));
        self.snowplow_cooldown = 0.0;
        self.followup_target = None;
        self.last_clear_span = None;
    }

    /// Immediately dispatches a snowplow entering from the wider side of active snowmen on `span`.
    pub fn trigger_snowplow_smart(&mut self, span: TaskbarSurfaceSpan) {
        let facing = pick_plow_facing(span, &self.snowmen, None);
        self.trigger_snowplow_now(span, facing);
    }

    /// Immediately spawns (or replaces) a single snowman along `span`.
    pub fn trigger_snowman_now(&mut self, span: TaskbarSurfaceSpan, rng: &mut SplitMix64) {
        if !self.snowman_enabled || span.width() < MIN_TOY_SPAN_WIDTH {
            return;
        }
        self.snowmen.clear();
        self.snowmen
            .push(SnowmanAgent::spawn(span, self.ui_scale, rng));
        self.snowman_cooldown = 0.0;
    }

    /// Builds an additional snowman across eligible spans without overlapping existing companions,
    /// gracefully replacing the oldest snowman once [`MAX_SNOWMEN`] is reached.
    pub fn trigger_snowman_across_spans(
        &mut self,
        spans: &[TaskbarSurfaceSpan],
        rng: &mut SplitMix64,
    ) {
        if !self.snowman_enabled {
            return;
        }
        let has_eligible = spans.iter().any(|s| s.width() >= MIN_TOY_SPAN_WIDTH);
        if !has_eligible {
            return;
        }
        if self.snowmen.len() >= MAX_SNOWMEN {
            self.snowmen.remove(0);
        }
        let chosen =
            pick_open_snowman_spot(spans, &self.snowmen, self.ui_scale, rng).or_else(|| {
                if !self.snowmen.is_empty() {
                    self.snowmen.remove(0);
                    pick_open_snowman_spot(spans, &self.snowmen, self.ui_scale, rng)
                } else {
                    None
                }
            });
        if let Some((span, target_x)) = chosen {
            let spawned = SnowmanAgent::spawn_at(span, target_x, self.ui_scale, rng);
            self.snowmen.push(spawned);
            self.snowman_cooldown = 0.0;
        }
    }

    /// Immediately dispatches a snowplow along `span` with the given `facing` for deterministic tests.
    pub fn trigger_snowplow_for_test(&mut self, span: TaskbarSurfaceSpan, facing: Facing) {
        self.trigger_snowplow_now(span, facing);
    }

    /// Returns the half-open column span `(owner, x0, x1)` swept by the snowplow on its latest step.
    pub fn plow_clear_span(&self) -> Option<(WindowId, i32, i32)> {
        self.last_clear_span
    }

    /// Returns the physical bounding rectangle `(rect, facing, ui_scale)` of the active snowplow
    /// while overlapping its taskbar span, used to snap low-hanging icicles in its path.
    pub fn active_plow_hit_rect(&self) -> Option<(Rect, Facing, f32)> {
        if !self.snowplow_enabled {
            return None;
        }
        let plow = self.snowplow.as_ref()?;
        if plow.pose == SnowplowPose::Entering {
            return None;
        }
        let s = plow.ui_scale.clamp(0.75, 2.5);
        let dir = match plow.facing {
            Facing::Right => 1.0,
            Facing::Left => -1.0,
        };
        let rear_x = plow.x - dir * 16.0 * s;
        let front_x = plow.x + dir * 18.0 * s;
        let raw_x0 = rear_x.min(front_x).floor() as i32;
        let raw_x1 = rear_x.max(front_x).ceil() as i32;
        let x0 = raw_x0.max(plow.span.x0);
        let x1 = raw_x1.min(plow.span.x1);
        let y0 = (plow.span.baseline_y as f32 - 23.0 * s).floor() as i32;
        let y1 = plow.span.baseline_y;
        if x0 < x1 && y0 < y1 {
            Some((Rect::new(x0, y0, x1, y1), plow.facing, s))
        } else {
            None
        }
    }

    /// Advances active toys, spawns eligible companions, clears swept drift columns, and emits spray.
    pub fn step_toys<C>(
        &mut self,
        dt_secs: f32,
        spans: &[TaskbarSurfaceSpan],
        span_drift_masses: &[u32],
        clear_columns: C,
        rng: &mut SplitMix64,
        out_spray: &mut Vec<ToySprayParticle>,
    ) where
        C: FnMut(WindowId, i32, i32) -> u32,
    {
        self.step_toys_with_clearance(
            dt_secs,
            ToyStepSpans {
                plow_spans: spans,
                snowman_spans: spans,
                span_drift_masses,
            },
            clear_columns,
            rng,
            out_spray,
        );
    }

    /// Advances active toys using separate plow spans and headroom-filtered snowman spans.
    pub fn step_toys_with_clearance<C>(
        &mut self,
        dt_secs: f32,
        step_spans: ToyStepSpans<'_>,
        mut clear_columns: C,
        rng: &mut SplitMix64,
        out_spray: &mut Vec<ToySprayParticle>,
    ) where
        C: FnMut(WindowId, i32, i32) -> u32,
    {
        self.last_clear_span = None;
        if !(self.snowman_enabled || self.snowplow_enabled)
            || !dt_secs.is_finite()
            || dt_secs <= 0.0
        {
            return;
        }
        let dt = dt_secs.min(0.1);

        if self.snowplow_enabled {
            self.step_snowplow(
                dt,
                step_spans.plow_spans,
                step_spans.span_drift_masses,
                &mut clear_columns,
                rng,
                out_spray,
            );
        }
        if self.snowman_enabled {
            self.step_snowman(dt, step_spans.snowman_spans, &mut clear_columns, rng);
            self.step_snowballs(dt, out_spray);
        }
    }

    /// Tests whether a brisk cursor sweep hits the active snowman at 60Hz, knocking down one tier and emitting puff spray.
    pub fn apply_cursor_knock(
        &mut self,
        cursor: Option<CursorSample>,
        prev_cursor: Option<CursorSample>,
        rng: &mut SplitMix64,
        out_spray: &mut Vec<ToySprayParticle>,
    ) -> bool {
        self.apply_cursor_knock_with_dt(cursor, prev_cursor, 1.0 / 60.0, rng, out_spray)
    }

    /// Applies gentle cursor proximity gaze, waving, and soft touch tilt without knocking tiers or consuming RNG.
    pub fn apply_cursor_proximity(
        &mut self,
        cursor: Option<CursorSample>,
        prev_cursor: Option<CursorSample>,
    ) -> bool {
        if !self.snowman_enabled {
            return false;
        }
        let Some(cur) = cursor.filter(|c| c.active) else {
            return false;
        };
        let mut reacted = false;
        for snowman in &mut self.snowmen {
            if snowman.visible_tiers == 0 {
                continue;
            }
            let scale = snowman.ui_scale;
            let dx = cur.x as f32 - snowman.x;
            let dy = cur.y as f32 - (snowman.baseline_y - 32.0 * scale);
            let prox_r = SNOWMAN_PROXIMITY_RADIUS_PX * scale;
            if dx * dx + dy * dy > prox_r * prox_r {
                continue;
            }

            snowman.target_look_x = (dx / (60.0 * scale)).clamp(-1.0, 1.0);
            snowman.wave_timer = snowman.wave_timer.max(0.55);

            if let Some(prev) = prev_cursor.filter(|p| p.active) {
                let ax = prev.x as f32;
                let ay = prev.y as f32;
                let bx = cur.x as f32;
                let by = cur.y as f32;
                let visible_count = usize::from(snowman.visible_tiers).min(3);
                let touched = (0..visible_count).any(|idx| {
                    let (cx, cy) = snowman.scaled_tier_center(idx);
                    let hit_r = (snowman.tier_radii[idx] + CURSOR_KNOCK_PADDING_PX) * scale;
                    segment_intersects_circle(ax, ay, bx, by, cx, cy, hit_r)
                });
                let move_dist = ((cur.x - prev.x) as f32).hypot((cur.y - prev.y) as f32);
                if touched && move_dist >= 1.0 {
                    let nudge = ((cur.x - prev.x) as f32 / (22.0 * scale)).clamp(-0.9, 0.9);
                    snowman.lean_vel = (snowman.lean_vel + nudge).clamp(-8.0, 8.0);
                    if snowman.squash.abs() < 0.06 && snowman.squash_vel.abs() < 0.45 {
                        let tap = (0.45 * (move_dist / (6.0 * scale)).clamp(0.75, 1.25)).min(0.65);
                        snowman.squash_vel = (snowman.squash_vel + tap).clamp(-2.0, 2.0);
                    }
                    snowman.wave_timer = snowman.wave_timer.max(1.1);
                }
            }
            reacted = true;
        }
        reacted
    }

    /// Tests whether a brisk cursor sweep over `dt_secs` hits any active snowman or loose snowball,
    /// knocking down the struck tier or batting loose snowballs across the taskbar with puff spray.
    pub fn apply_cursor_knock_with_dt(
        &mut self,
        cursor: Option<CursorSample>,
        prev_cursor: Option<CursorSample>,
        dt_secs: f32,
        rng: &mut SplitMix64,
        out_spray: &mut Vec<ToySprayParticle>,
    ) -> bool {
        if !self.snowman_enabled || (self.snowmen.is_empty() && self.snowballs.is_empty()) {
            return false;
        }
        let (Some(cur), Some(prev)) = (cursor, prev_cursor) else {
            return false;
        };
        if !cur.active || !prev.active {
            return false;
        }
        if !dt_secs.is_finite() || dt_secs <= 0.0 || dt_secs > 0.25 {
            return false;
        }
        let dt = dt_secs.max(1.0 / 240.0);
        let dx = (i64::from(cur.x) - i64::from(prev.x)) as f32;
        let dy = (i64::from(cur.y) - i64::from(prev.y)) as f32;
        let dist_sq = dx * dx + dy * dy;
        let dist = dist_sq.sqrt();
        let ax = prev.x as f32;
        let ay = prev.y as f32;
        let bx = cur.x as f32;
        let by = cur.y as f32;
        let dist_safe = dist.max(1.0);
        let ux = dx / dist_safe;
        let uy = dy / dist_safe;
        let raw_speed = dist_safe / dt;

        let mut knocked_snowman = false;
        let mut batted_snowball = false;
        let mut launched_buf: [Option<SnowballAgent>; MAX_SNOWMEN] = [const { None }; MAX_SNOWMEN];
        let mut launched_len = 0usize;

        for snowman in &mut self.snowmen {
            let scale = snowman.ui_scale;
            if dist > crate::cursor::MAX_CONTINUOUS_SWEEP_PX * scale
                || dist < MIN_KNOCK_DIST_FLOOR_PX * scale
                || raw_speed < MIN_KNOCK_SPEED_PX_PER_SEC * scale
                || snowman.knock_cooldown > 0.0
                || snowman.visible_tiers == 0
            {
                continue;
            }

            let visible_count = usize::from(snowman.visible_tiers).min(3);
            let mut best_hit: Option<(usize, f32, f32, f32)> = None;
            for idx in 0..visible_count {
                let (cx, cy) = snowman.scaled_tier_center(idx);
                let hit_r = (snowman.tier_radii[idx] + CURSOR_KNOCK_PADDING_PX) * scale;
                let d2 = segment_distance_sq_to_point(ax, ay, bx, by, cx, cy);
                if d2 <= hit_r * hit_r && best_hit.is_none_or(|(_, best_d2, _, _)| d2 < best_d2) {
                    best_hit = Some((idx, d2, cx, cy));
                }
            }
            let Some((hit_idx, _, puff_x, puff_y)) = best_hit else {
                continue;
            };

            let tier_r_logical = snowman.tier_radii[hit_idx];
            let puff_radius = tier_r_logical * scale;
            let baseline_y = snowman.baseline_y;
            let clip_x0 = snowman.span_x0;
            let clip_x1 = snowman.span_x1;

            snowman.visible_tiers = snowman.visible_tiers.saturating_sub(1);
            snowman.knocked = true;
            snowman.knock_cooldown = SNOWMAN_KNOCK_COOLDOWN_SECS;

            let speed = raw_speed.min(1800.0 * scale);
            spawn_snowman_puff_spray(puff_x, puff_y, puff_radius, ux, uy, rng, out_spray);

            if snowman.visible_tiers > 0 {
                if hit_idx < visible_count - 1 {
                    let drop_y = (1.45 * tier_r_logical).min(24.0);
                    let remaining = usize::from(snowman.visible_tiers).min(3);
                    for off in &mut snowman.tier_offsets_y[hit_idx..remaining] {
                        *off += drop_y;
                    }
                }
                snowman.lean_vel = (snowman.lean_vel + ux * 6.2).clamp(-9.0, 9.0);
                snowman.squash_vel = (snowman.squash_vel + 2.2).clamp(-4.0, 4.0);
            }

            if launched_len < MAX_SNOWMEN {
                launched_buf[launched_len] = Some(SnowballAgent {
                    x: puff_x,
                    y: puff_y,
                    vx: ux * (speed * 0.28).clamp(110.0 * scale, 340.0 * scale),
                    vy: (uy * 80.0 - 150.0 * scale).clamp(-260.0 * scale, -75.0 * scale),
                    radius: tier_r_logical.max(2.5),
                    baseline_y,
                    clip_x0,
                    clip_x1,
                    ui_scale: scale,
                    spin_rad: 0.0,
                    spin_vel: ux * 7.5,
                    squash: 0.0,
                    squash_vel: 0.0,
                    ttl: 3.6,
                });
                launched_len += 1;
            }
            knocked_snowman = true;
        }

        for ball in &mut self.snowballs {
            let scale = ball.ui_scale.clamp(0.75, 2.5);
            if dist > crate::cursor::MAX_CONTINUOUS_SWEEP_PX * scale
                || dist < MIN_KNOCK_DIST_FLOOR_PX * scale
                || raw_speed < 220.0 * scale
            {
                continue;
            }
            let hit_r = (ball.radius + CURSOR_KNOCK_PADDING_PX + 2.0) * scale;
            if segment_distance_sq_to_point(ax, ay, bx, by, ball.x, ball.y) > hit_r * hit_r {
                continue;
            }
            let speed = raw_speed.min(1800.0 * scale);
            if (ball.vx * ux + ball.vy * uy) >= speed * 0.45 {
                continue;
            }
            ball.vx = ux * (speed * 0.34).clamp(115.0 * scale, 380.0 * scale);
            ball.vy = (uy * 95.0 - 165.0 * scale).clamp(-290.0 * scale, -85.0 * scale);
            ball.spin_vel = ux * 9.5;
            ball.squash_vel = (ball.squash_vel + 2.2).clamp(-3.5, 3.5);
            ball.ttl = ball.ttl.max(3.2);
            spawn_snowball_kick_puffs(ball.x, ball.y, ball.radius * scale, ux, uy, rng, out_spray);
            batted_snowball = true;
        }

        self.snowmen.retain(|m| m.visible_tiers > 0);
        if self.snowmen.is_empty() && knocked_snowman {
            self.snowman_cooldown = SNOWMAN_COOLDOWN_SECS;
        }
        for slot in &mut launched_buf[..launched_len] {
            if let Some(ball) = slot.take() {
                self.push_snowball(ball);
            }
        }
        knocked_snowman || batted_snowball
    }

    /// Writes currently active toys into caller-provided frame buffers.
    pub fn fill_frame(
        &self,
        out_plows: &mut Vec<SnowplowState>,
        out_snowmen: &mut Vec<SnowmanState>,
    ) {
        out_plows.clear();
        out_snowmen.clear();
        if self.snowplow_enabled
            && let Some(plow) = &self.snowplow
        {
            out_plows.push(plow.to_state());
        }
        if self.snowman_enabled {
            for snowman in &self.snowmen {
                if snowman.visible_tiers > 0 {
                    out_snowmen.push(snowman.to_state());
                }
            }
        }
    }

    /// Writes currently active loose physical snowballs into `out_snowballs`.
    pub fn fill_snowballs(&self, out_snowballs: &mut Vec<SnowballState>) {
        out_snowballs.clear();
        if !self.snowman_enabled {
            return;
        }
        for ball in &self.snowballs {
            out_snowballs.push(ball.to_state());
        }
    }

    fn push_snowball(&mut self, ball: SnowballAgent) {
        if self.snowballs.len() >= MAX_LOOSE_SNOWBALLS {
            self.snowballs.remove(0);
        }
        self.snowballs.push(ball);
    }

    fn step_snowballs(&mut self, dt: f32, out_spray: &mut Vec<ToySprayParticle>) {
        let air_drag = (-1.2 * dt).exp();
        let ground_drag = (-2.6 * dt).exp();
        let snowmen = &mut self.snowmen;
        self.snowballs.retain_mut(|b| {
            let scale = b.ui_scale.clamp(0.75, 2.5);
            b.vx *= air_drag;
            b.vy += SNOWBALL_GRAVITY_PX_PER_SEC2 * scale * dt;
            b.x += b.vx * dt;
            b.y += b.vy * dt;
            b.spin_rad = (b.spin_rad + b.spin_vel * dt).rem_euclid(TAU);

            let ground_y = b.baseline_y - b.radius * scale;
            if b.y >= ground_y && b.vy > 0.0 {
                b.y = ground_y;
                if b.vy > 48.0 * scale {
                    b.squash_vel += (b.vy.abs() / (180.0 * scale)).min(2.8);
                    b.vy = -b.vy * 0.42;
                    b.vx *= 0.86;
                    b.spin_vel = b.vx / (b.radius * scale).max(2.0);
                } else {
                    b.vy = 0.0;
                    b.vx *= ground_drag;
                    b.spin_vel = b.vx / (b.radius * scale).max(2.0);
                }
            } else if (b.y - ground_y).abs() <= 0.5 && b.vy.abs() <= 1.0 {
                b.y = ground_y;
                b.vy = 0.0;
                b.vx *= ground_drag;
                b.spin_vel = b.vx / (b.radius * scale).max(2.0);
            }

            if b.vx.abs() > 28.0 * scale && b.ttl < 3.35 {
                for m in snowmen.iter_mut() {
                    if m.visible_tiers == 0
                        || (b.baseline_y - m.baseline_y).abs() > PLOW_SNOWMAN_Y_TOLERANCE_PX
                        || (m.x - b.x) * b.vx <= 0.0
                    {
                        continue;
                    }
                    let m_scale = m.ui_scale;
                    let tiers = usize::from(m.visible_tiers).min(3);
                    let mut hit_tier = false;
                    for idx in 0..tiers {
                        let (cx, cy) = m.scaled_tier_center(idx);
                        let sum_r = m.tier_radii[idx] * m_scale + b.radius * scale + 1.0 * scale;
                        let dx = b.x - cx;
                        let dy = b.y - cy;
                        if dx * dx + dy * dy <= sum_r * sum_r {
                            hit_tier = true;
                            break;
                        }
                    }
                    if hit_tier {
                        let hit_dir = b.vx.signum();
                        b.vx = -b.vx * 0.48;
                        b.vy = b.vy.min(-95.0 * scale);
                        b.squash_vel = (b.squash_vel + 2.2).clamp(-3.5, 3.5);
                        b.spin_vel = -b.spin_vel * 0.7;
                        m.lean_vel = (m.lean_vel + hit_dir * 4.2).clamp(-9.0, 9.0);
                        m.squash_vel = (m.squash_vel - 2.4).clamp(-4.0, 4.0);
                        m.wave_timer = m.wave_timer.max(1.4);
                        m.target_look_x = -hit_dir;
                        for &(ang_sin, ang_cos, spd) in &[
                            (-0.85_f32, -0.52_f32, 65.0_f32),
                            (-0.95, 0.30, 82.0),
                            (-0.62, -0.78, 54.0),
                            (-0.68, 0.73, 72.0),
                        ] {
                            out_spray.push(ToySprayParticle {
                                x: b.x,
                                y: b.y,
                                vx: (ang_cos * spd - hit_dir * 18.0) * scale,
                                vy: ang_sin * spd * scale,
                                radius: (2.0 * scale).clamp(1.2, 4.0),
                                sprite: 0,
                                alpha: 210,
                                ttl: 0.42,
                                max_ttl: 0.42,
                            });
                        }
                        break;
                    }
                }
            }

            let sq_acc = -65.0 * b.squash - 9.0 * b.squash_vel;
            b.squash_vel += sq_acc * dt;
            b.squash = (b.squash + b.squash_vel * dt).clamp(-0.20, 0.35);

            b.ttl -= dt;
            b.ttl > 0.0
                && b.x >= b.clip_x0 as f32 - 80.0 * scale
                && b.x <= b.clip_x1 as f32 + 80.0 * scale
        });
    }

    fn step_snowplow<C>(
        &mut self,
        dt: f32,
        spans: &[TaskbarSurfaceSpan],
        span_drift_masses: &[u32],
        clear_columns: &mut C,
        rng: &mut SplitMix64,
        out_spray: &mut Vec<ToySprayParticle>,
    ) where
        C: FnMut(WindowId, i32, i32) -> u32,
    {
        if self.snowplow.is_none() {
            self.snowplow_cooldown = (self.snowplow_cooldown - dt).max(0.0);
            if self.snowplow_cooldown <= 0.0 {
                let target_hint = self.followup_target.take();
                let chosen = if let Some((target_span, target_facing)) = target_hint {
                    let is_eligible = |idx: usize, span: TaskbarSurfaceSpan| {
                        span.width() >= MIN_TOY_SPAN_WIDTH
                            && span_drift_masses.get(idx).copied().unwrap_or(0)
                                >= PLOW_DRIFT_MASS_THRESHOLD
                    };
                    let matched = find_matching_span(spans, target_span).and_then(|matched_span| {
                        spans
                            .iter()
                            .position(|s| *s == matched_span)
                            .and_then(|idx| is_eligible(idx, matched_span).then_some(matched_span))
                    });
                    matched
                        .or_else(|| {
                            spans.iter().enumerate().find_map(|(idx, &span)| {
                                (span.owner == target_span.owner && is_eligible(idx, span))
                                    .then_some(span)
                            })
                        })
                        .map(|span| (span, target_facing))
                } else {
                    pick_plow_span(spans, span_drift_masses).map(|span| {
                        let facing = pick_plow_facing(span, &self.snowmen, Some(rng));
                        (span, facing)
                    })
                };
                if let Some((span, facing)) = chosen {
                    self.snowplow = Some(SnowplowAgent::new(span, facing, self.ui_scale));
                }
            }
        }

        let Some(plow) = self.snowplow.as_mut() else {
            return;
        };

        let Some(updated_span) = find_matching_span(spans, plow.span) else {
            self.snowplow = None;
            self.snowplow_cooldown = PLOW_COOLDOWN_SECS;
            return;
        };

        plow.span = updated_span;
        plow.ui_scale = updated_span.resolved_scale(self.ui_scale);
        let plow_scale = plow.ui_scale;
        plow.cleared_cursor_x = plow
            .cleared_cursor_x
            .clamp(updated_span.x0, updated_span.x1);
        plow.beacon_phase = (plow.beacon_phase + dt * PLOW_BEACON_RAD_PER_SEC).rem_euclid(TAU);

        if plow.turnaround_remaining > 0.0 {
            plow.turnaround_remaining = (plow.turnaround_remaining - dt).max(0.0);
            if plow.turnaround_remaining <= 0.0 {
                plow.facing = match plow.facing {
                    Facing::Right => Facing::Left,
                    Facing::Left => Facing::Right,
                };
                plow.pose = SnowplowPose::Exiting;
            }
            return;
        }

        let prev_x = plow.x;
        let buffer = PLOW_SNOWMAN_BUFFER_PX * plow_scale;
        let mut speed_factor = 1.0f32;
        if plow.pose != SnowplowPose::Exiting {
            let brake_zone = 44.0 * plow_scale;
            for snowman in &self.snowmen {
                if snowman.visible_tiers == 0
                    || (updated_span.baseline_y as f32 - snowman.baseline_y).abs()
                        > PLOW_SNOWMAN_Y_TOLERANCE_PX
                {
                    continue;
                }
                let dist_to_buffer = match plow.facing {
                    Facing::Right => (snowman.x - buffer) - plow.x,
                    Facing::Left => plow.x - (snowman.x + buffer),
                };
                if dist_to_buffer >= 0.0 && dist_to_buffer < brake_zone {
                    let frac = (dist_to_buffer / brake_zone).clamp(0.0, 1.0);
                    speed_factor = speed_factor.min(0.32 + 0.68 * frac);
                }
            }
        }
        let step_px = PLOW_SPEED_PX_PER_SEC * speed_factor * plow_scale * dt;
        plow.tread_phase = (plow.tread_phase + step_px * PLOW_TREAD_RAD_PER_PX).rem_euclid(TAU);

        match plow.facing {
            Facing::Right => plow.x += step_px,
            Facing::Left => plow.x -= step_px,
        }

        let blade_offset = PLOW_BLADE_OFFSET_PX * plow_scale;
        let mut greeted: Option<(usize, f32)> = None;
        if plow.pose != SnowplowPose::Exiting {
            let mut hit_idx: Option<usize> = None;
            let mut hit_x = 0.0f32;
            for (idx, snowman) in self.snowmen.iter().enumerate() {
                if snowman.visible_tiers == 0
                    || (updated_span.baseline_y as f32 - snowman.baseline_y).abs()
                        > PLOW_SNOWMAN_Y_TOLERANCE_PX
                {
                    continue;
                }
                match plow.facing {
                    Facing::Right
                        if prev_x <= snowman.x
                            && plow.x >= snowman.x - buffer
                            && (hit_idx.is_none() || snowman.x < hit_x) =>
                    {
                        hit_idx = Some(idx);
                        hit_x = snowman.x;
                    }
                    Facing::Left
                        if prev_x >= snowman.x
                            && plow.x <= snowman.x + buffer
                            && (hit_idx.is_none() || snowman.x > hit_x) =>
                    {
                        hit_idx = Some(idx);
                        hit_x = snowman.x;
                    }
                    _ => {}
                }
            }

            if let Some(idx) = hit_idx {
                match plow.facing {
                    Facing::Right => {
                        plow.x = hit_x - buffer;
                        if plow.pose == SnowplowPose::Plowing {
                            let reach = ((plow.x + blade_offset).floor() as i32 + 1)
                                .min(hit_x.floor() as i32)
                                .clamp(updated_span.x0, updated_span.x1);
                            if reach > plow.cleared_cursor_x {
                                let cleared_mass =
                                    clear_columns(updated_span.owner, plow.cleared_cursor_x, reach);
                                self.last_clear_span =
                                    Some((updated_span.owner, plow.cleared_cursor_x, reach));
                                plow.cleared_cursor_x = reach;
                                if cleared_mass > 0 {
                                    spawn_plow_spray(
                                        plow.x + blade_offset,
                                        updated_span.baseline_y as f32,
                                        plow.facing,
                                        cleared_mass,
                                        plow_scale,
                                        rng,
                                        out_spray,
                                    );
                                }
                            }
                        }
                        spawn_plow_turnaround_puffs(
                            plow.x + blade_offset,
                            updated_span.baseline_y as f32,
                            plow.facing,
                            plow_scale,
                            rng,
                            out_spray,
                        );
                        plow.turned_around_for_snowman = true;
                        plow.turnaround_remaining = PLOW_TURNAROUND_PAUSE_SECS;
                        greeted = Some((idx, -1.0));
                    }
                    Facing::Left => {
                        plow.x = hit_x + buffer;
                        if plow.pose == SnowplowPose::Plowing {
                            let reach = ((plow.x - blade_offset).floor() as i32)
                                .max(hit_x.ceil() as i32 + 1)
                                .clamp(updated_span.x0, updated_span.x1);
                            if reach < plow.cleared_cursor_x {
                                let cleared_mass =
                                    clear_columns(updated_span.owner, reach, plow.cleared_cursor_x);
                                self.last_clear_span =
                                    Some((updated_span.owner, reach, plow.cleared_cursor_x));
                                plow.cleared_cursor_x = reach;
                                if cleared_mass > 0 {
                                    spawn_plow_spray(
                                        plow.x - blade_offset,
                                        updated_span.baseline_y as f32,
                                        plow.facing,
                                        cleared_mass,
                                        plow_scale,
                                        rng,
                                        out_spray,
                                    );
                                }
                            }
                        }
                        spawn_plow_turnaround_puffs(
                            plow.x - blade_offset,
                            updated_span.baseline_y as f32,
                            plow.facing,
                            plow_scale,
                            rng,
                            out_spray,
                        );
                        plow.turned_around_for_snowman = true;
                        plow.turnaround_remaining = PLOW_TURNAROUND_PAUSE_SECS;
                        greeted = Some((idx, 1.0));
                    }
                }
            }
        }
        if let Some((idx, look_dir)) = greeted {
            if let Some(m) = self.snowmen.get_mut(idx) {
                m.target_look_x = look_dir;
                m.wave_timer = m.wave_timer.max(1.6);
                m.squash_vel = (m.squash_vel - 2.0).clamp(-3.5, 3.5);
            }
            return;
        }

        let blade_x = match plow.facing {
            Facing::Right => plow.x + blade_offset,
            Facing::Left => plow.x - blade_offset,
        };

        if plow.pose == SnowplowPose::Entering {
            match plow.facing {
                Facing::Right if blade_x >= updated_span.x0 as f32 => {
                    plow.pose = SnowplowPose::Plowing;
                    plow.cleared_cursor_x = updated_span.x0;
                }
                Facing::Left if blade_x <= updated_span.x1 as f32 => {
                    plow.pose = SnowplowPose::Plowing;
                    plow.cleared_cursor_x = updated_span.x1;
                }
                _ => {}
            }
        }

        if plow.pose == SnowplowPose::Plowing {
            let mut swept: Option<(i32, i32)> = None;
            match plow.facing {
                Facing::Right => {
                    let finish_plowing = blade_x >= updated_span.x1 as f32;
                    let reach = if finish_plowing {
                        updated_span.x1
                    } else {
                        (blade_x.floor() as i32 + 1).clamp(updated_span.x0, updated_span.x1)
                    };
                    if reach > plow.cleared_cursor_x {
                        swept = Some((plow.cleared_cursor_x, reach));
                        plow.cleared_cursor_x = reach;
                    }
                    if finish_plowing {
                        plow.pose = SnowplowPose::Exiting;
                    }
                }
                Facing::Left => {
                    let finish_plowing = blade_x <= updated_span.x0 as f32;
                    let reach = if finish_plowing {
                        updated_span.x0
                    } else {
                        (blade_x.floor() as i32).clamp(updated_span.x0, updated_span.x1)
                    };
                    if reach < plow.cleared_cursor_x {
                        swept = Some((reach, plow.cleared_cursor_x));
                        plow.cleared_cursor_x = reach;
                    }
                    if finish_plowing {
                        plow.pose = SnowplowPose::Exiting;
                    }
                }
            }

            if let Some((cx0, cx1)) = swept
                && cx0 < cx1
            {
                self.last_clear_span = Some((updated_span.owner, cx0, cx1));
                let cleared_mass = clear_columns(updated_span.owner, cx0, cx1);
                if cleared_mass > 0 {
                    spawn_plow_spray(
                        blade_x,
                        updated_span.baseline_y as f32,
                        plow.facing,
                        cleared_mass,
                        plow_scale,
                        rng,
                        out_spray,
                    );
                }
            }

            let dir = match plow.facing {
                Facing::Right => 1.0,
                Facing::Left => -1.0,
            };
            let scoop_r = 14.0 * plow_scale;
            for ball in &mut self.snowballs {
                if (ball.baseline_y - updated_span.baseline_y as f32).abs()
                    <= PLOW_SNOWMAN_Y_TOLERANCE_PX
                    && (ball.x - blade_x).abs() <= scoop_r
                    && ball.y >= ball.baseline_y - ball.radius * ball.ui_scale - 3.0 * plow_scale
                    && ball.vy >= -20.0 * plow_scale
                {
                    ball.vx = dir * 165.0 * plow_scale;
                    ball.vy = -190.0 * plow_scale;
                    ball.spin_vel = dir * 8.0;
                    ball.ttl = ball.ttl.max(2.0);
                    spawn_plow_turnaround_puffs(
                        blade_x,
                        updated_span.baseline_y as f32,
                        plow.facing,
                        plow_scale,
                        rng,
                        out_spray,
                    );
                }
            }
        }

        if plow.pose == SnowplowPose::Exiting {
            let exit_margin = PLOW_OFFSCREEN_MARGIN * plow_scale;
            let exited = match plow.facing {
                Facing::Right => plow.x >= updated_span.x1 as f32 + exit_margin,
                Facing::Left => plow.x <= updated_span.x0 as f32 - exit_margin,
            };
            if exited {
                let remaining_mass = spans
                    .iter()
                    .position(|s| *s == updated_span)
                    .and_then(|idx| span_drift_masses.get(idx).copied())
                    .unwrap_or(0);
                if plow.turned_around_for_snowman && remaining_mass >= PLOW_DRIFT_MASS_THRESHOLD {
                    self.snowplow_cooldown = PLOW_FOLLOWUP_COOLDOWN_SECS;
                    self.followup_target = Some((updated_span, plow.facing));
                } else {
                    self.snowplow_cooldown = PLOW_COOLDOWN_SECS;
                    self.followup_target = None;
                }
                self.snowplow = None;
            }
        }
    }

    fn step_snowman<C>(
        &mut self,
        dt: f32,
        spans: &[TaskbarSurfaceSpan],
        clear_columns: &mut C,
        rng: &mut SplitMix64,
    ) where
        C: FnMut(WindowId, i32, i32) -> u32,
    {
        if self.snowmen.is_empty() {
            self.snowman_cooldown = (self.snowman_cooldown - dt).max(0.0);
            if self.snowman_cooldown <= 0.0
                && let Some(span) = pick_snowman_span(spans, self.snowplow.as_ref(), rng)
            {
                self.snowmen
                    .push(SnowmanAgent::spawn(span, self.ui_scale, rng));
            }
        }
        if self.snowmen.is_empty() {
            return;
        }

        let engine_scale = self.ui_scale;
        let mut neighbor_aim: [Option<Facing>; MAX_SNOWMEN] = [None; MAX_SNOWMEN];
        for (i, si) in self.snowmen.iter().enumerate().take(MAX_SNOWMEN) {
            if si.visible_tiers == 0 {
                continue;
            }
            let max_dist = 360.0 * si.ui_scale.clamp(0.75, 2.5);
            let mut best_dist = f32::INFINITY;
            for (j, sj) in self.snowmen.iter().enumerate() {
                if i == j
                    || sj.visible_tiers == 0
                    || (si.baseline_y - sj.baseline_y).abs() > PLOW_SNOWMAN_Y_TOLERANCE_PX
                {
                    continue;
                }
                let dist = (sj.x - si.x).abs();
                if dist <= max_dist && dist < best_dist {
                    best_dist = dist;
                    neighbor_aim[i] = Some(if sj.x >= si.x {
                        Facing::Right
                    } else {
                        Facing::Left
                    });
                }
            }
        }
        let mut tossed_buf: [Option<SnowballAgent>; MAX_SNOWMEN] = [const { None }; MAX_SNOWMEN];
        let mut tossed_len = 0usize;
        let mut sm_idx = 0usize;

        self.snowmen.retain_mut(|snowman| {
            let cur_idx = sm_idx;
            sm_idx += 1;
            let Some(span) = find_matching_span_by_owner(spans, snowman.owner, snowman.x) else {
                return false;
            };

            snowman.ui_scale = span.resolved_scale(engine_scale);
            let snowman_scale = snowman.ui_scale;
            snowman.span_x0 = span.x0;
            snowman.span_x1 = span.x1;
            let (min_x, max_x) = snowman_x_bounds(span, snowman_scale);
            snowman.target_x = snowman.target_x.clamp(min_x, max_x);
            snowman.roll_origin_x = snowman.roll_origin_x.clamp(min_x, max_x);
            snowman.x = snowman.x.clamp(min_x, max_x);
            snowman.baseline_y = span.baseline_y as f32;
            snowman.knock_cooldown = (snowman.knock_cooldown - dt).max(0.0);
            snowman.sway_phase =
                (snowman.sway_phase + dt * SNOWMAN_SWAY_RAD_PER_SEC).rem_euclid(TAU);
            snowman.stage_elapsed += dt;

            // Spring-damped lean & squash plus vertical drop physics for remaining tiers.
            let lean_target = if snowman.pose == SnowmanPose::Idle && snowman.toss_windup > 0.0 {
                let dir = match snowman.facing {
                    Facing::Right => 1.0,
                    Facing::Left => -1.0,
                };
                let w = (snowman.toss_windup / SNOWMAN_TOSS_WINDUP_SECS).clamp(0.0, 1.0);
                -dir * 0.18 * w
            } else {
                0.0
            };
            let lean_acc = -58.0 * (snowman.lean_rad - lean_target) - 8.5 * snowman.lean_vel;
            snowman.lean_vel += lean_acc * dt;
            snowman.lean_rad = (snowman.lean_rad + snowman.lean_vel * dt).clamp(-0.65, 0.65);

            let sq_acc = -72.0 * snowman.squash - 9.5 * snowman.squash_vel;
            snowman.squash_vel += sq_acc * dt;
            snowman.squash = (snowman.squash + snowman.squash_vel * dt).clamp(-0.25, 0.35);

            for idx in 0..3 {
                if snowman.tier_offsets_y[idx] > 0.0 || snowman.tier_vel_y[idx] != 0.0 {
                    snowman.tier_vel_y[idx] -= TIER_DROP_GRAVITY_LOGICAL * dt;
                    snowman.tier_offsets_y[idx] += snowman.tier_vel_y[idx] * dt;
                    if snowman.tier_offsets_y[idx] <= 0.0 {
                        let impact = (-snowman.tier_vel_y[idx] * 0.018).clamp(0.0, 2.6);
                        snowman.tier_offsets_y[idx] = 0.0;
                        snowman.tier_vel_y[idx] = 0.0;
                        if impact > 0.05 {
                            snowman.squash_vel = (snowman.squash_vel + impact).clamp(-4.0, 4.0);
                        }
                    }
                }
            }

            // Smooth gaze return & twig-arm wave decay.
            snowman.target_look_x *= (-1.8 * dt).exp();
            snowman.look_x += (snowman.target_look_x - snowman.look_x) * (8.0 * dt).min(1.0);
            if snowman.wave_timer > 0.0 {
                snowman.wave_timer = (snowman.wave_timer - dt).max(0.0);
                snowman.wave_strength = (snowman.wave_strength + 6.0 * dt).min(1.0);
            } else {
                snowman.wave_strength = (snowman.wave_strength - 3.0 * dt).max(0.0);
            }
            snowman.wave_phase = (snowman.wave_phase + dt * 9.5).rem_euclid(TAU);

            match snowman.pose {
                SnowmanPose::Rolling => {
                    let t = (snowman.stage_elapsed / SNOWMAN_ROLLING_SECS).clamp(0.0, 1.0);
                    let smooth = t * t * (3.0 - 2.0 * t);
                    let s = 0.35 + 0.65 * smooth;
                    snowman.tier_radii[0] = BASE_TIER_RADII[0] * s;
                    snowman.x = (snowman.roll_origin_x
                        + (snowman.target_x - snowman.roll_origin_x) * smooth)
                        .clamp(min_x, max_x);
                    if t >= 0.35 && !snowman.scooped_build_snow {
                        // Gather nearby taskbar snow behind the resting side so snow directly under `target_x` stays intact.
                        let (offset_lo, offset_hi) = match snowman.facing {
                            Facing::Right => (-16.0 * snowman_scale, -10.0 * snowman_scale),
                            Facing::Left => (10.0 * snowman_scale, 16.0 * snowman_scale),
                        };
                        let sx0 = (snowman.target_x + offset_lo)
                            .floor()
                            .clamp(span.x0 as f32, span.x1 as f32)
                            as i32;
                        let sx1 = (snowman.target_x + offset_hi)
                            .ceil()
                            .clamp(span.x0 as f32, span.x1 as f32)
                            as i32;
                        if sx1 > sx0 {
                            let _ = clear_columns(span.owner, sx0, sx1);
                        }
                        snowman.scooped_build_snow = true;
                    }
                    if snowman.stage_elapsed >= SNOWMAN_ROLLING_SECS {
                        snowman.stage_elapsed -= SNOWMAN_ROLLING_SECS;
                        snowman.x = snowman.target_x;
                        snowman.tier_radii[0] = BASE_TIER_RADII[0];
                        snowman.pose = SnowmanPose::Stacking;
                        if !snowman.knocked {
                            snowman.visible_tiers = snowman.visible_tiers.max(2);
                            snowman.tier_offsets_y[1] = 6.0;
                        }
                    }
                }
                SnowmanPose::Stacking => {
                    snowman.tier_radii[0] = BASE_TIER_RADII[0];
                    let t = (snowman.stage_elapsed / SNOWMAN_STACKING_SECS).clamp(0.0, 1.0);
                    if t < 0.5 {
                        let u = (t * 2.0).clamp(0.0, 1.0);
                        let s1 = 0.35 + 0.65 * (u * u * (3.0 - 2.0 * u));
                        snowman.tier_radii[1] = BASE_TIER_RADII[1] * s1;
                    } else {
                        snowman.tier_radii[1] = BASE_TIER_RADII[1];
                        let u = ((t - 0.5) * 2.0).clamp(0.0, 1.0);
                        let s2 = 0.35 + 0.65 * (u * u * (3.0 - 2.0 * u));
                        snowman.tier_radii[2] = BASE_TIER_RADII[2] * s2;
                        if !snowman.knocked {
                            snowman.visible_tiers = snowman.visible_tiers.max(3);
                            if !snowman.stacked_head_hop {
                                snowman.stacked_head_hop = true;
                                snowman.tier_offsets_y[2] = 6.0;
                            }
                        }
                    }
                    if snowman.stage_elapsed >= SNOWMAN_STACKING_SECS {
                        snowman.stage_elapsed -= SNOWMAN_STACKING_SECS;
                        snowman.pose = SnowmanPose::Idle;
                        snowman.tier_radii = BASE_TIER_RADII;
                        if !snowman.knocked {
                            snowman.visible_tiers = 3;
                        }
                    }
                }
                SnowmanPose::Idle => {
                    if snowman.visible_tiers == 3 && !snowman.knocked {
                        snowman.toss_cooldown = (snowman.toss_cooldown - dt).max(0.0);
                        if snowman.toss_cooldown <= 0.0 {
                            snowman.toss_windup += dt;
                            snowman.wave_timer = snowman.wave_timer.max(0.25);
                            if snowman.toss_windup >= SNOWMAN_TOSS_WINDUP_SECS {
                                if let Some(aim) = neighbor_aim.get(cur_idx).copied().flatten() {
                                    snowman.facing = aim;
                                }
                                let dir = match snowman.facing {
                                    Facing::Right => 1.0,
                                    Facing::Left => -1.0,
                                };
                                let (hx, hy) = snowman.scaled_tier_center(1);
                                let scale = snowman.ui_scale;
                                if tossed_len < MAX_SNOWMEN {
                                    tossed_buf[tossed_len] = Some(SnowballAgent {
                                        x: hx + dir * snowman.tier_radii[1] * 1.4 * scale,
                                        y: hy - snowman.tier_radii[1] * 0.5 * scale,
                                        vx: dir * 135.0 * scale,
                                        vy: -175.0 * scale,
                                        radius: 4.6,
                                        baseline_y: snowman.baseline_y,
                                        clip_x0: snowman.span_x0,
                                        clip_x1: snowman.span_x1,
                                        ui_scale: scale,
                                        spin_rad: 0.0,
                                        spin_vel: dir * 6.0,
                                        squash: 0.0,
                                        squash_vel: 0.0,
                                        ttl: 3.4,
                                    });
                                    tossed_len += 1;
                                }
                                snowman.lean_vel = (snowman.lean_vel + dir * 3.0).clamp(-9.0, 9.0);
                                snowman.squash_vel = (snowman.squash_vel + 0.9).clamp(-4.0, 4.0);
                                snowman.toss_windup = 0.0;
                                snowman.toss_cooldown = SNOWMAN_TOSS_INTERVAL_SECS;
                            }
                        }
                    } else {
                        snowman.toss_windup = 0.0;
                    }

                    if snowman.stage_elapsed >= SNOWMAN_IDLE_SECS {
                        snowman.stage_elapsed -= SNOWMAN_IDLE_SECS;
                        snowman.pose = SnowmanPose::Melting;
                        snowman.toss_windup = 0.0;
                    }
                }
                SnowmanPose::Melting => {
                    snowman.toss_windup = 0.0;
                    snowman.melt = (snowman.stage_elapsed / SNOWMAN_MELTING_SECS).clamp(0.0, 1.0);
                    let scale = (1.0 - snowman.melt).max(0.0);
                    snowman.tier_radii = [
                        BASE_TIER_RADII[0] * scale,
                        BASE_TIER_RADII[1] * scale,
                        BASE_TIER_RADII[2] * scale,
                    ];
                    if snowman.melt >= 1.0 {
                        return false;
                    }
                }
            }
            true
        });

        if self.snowmen.is_empty() {
            self.snowman_cooldown = SNOWMAN_COOLDOWN_SECS;
        }
        for slot in &mut tossed_buf[..tossed_len] {
            if let Some(ball) = slot.take() {
                self.push_snowball(ball);
            }
        }
    }
}

fn pick_plow_facing(
    span: TaskbarSurfaceSpan,
    snowmen: &[SnowmanAgent],
    rng: Option<&mut SplitMix64>,
) -> Facing {
    let mut left_x: Option<f32> = None;
    let mut right_x: Option<f32> = None;
    for m in snowmen {
        if m.visible_tiers > 0
            && (span.baseline_y as f32 - m.baseline_y).abs() <= PLOW_SNOWMAN_Y_TOLERANCE_PX
            && m.x >= span.x0 as f32
            && m.x < span.x1 as f32
        {
            left_x = Some(left_x.map_or(m.x, |lx| lx.min(m.x)));
            right_x = Some(right_x.map_or(m.x, |rx| rx.max(m.x)));
        }
    }
    if let (Some(lx), Some(rx)) = (left_x, right_x) {
        let left_room = (lx - span.x0 as f32).max(0.0);
        let right_room = (span.x1 as f32 - rx).max(0.0);
        return if right_room > left_room {
            Facing::Left
        } else {
            Facing::Right
        };
    }
    if let Some(rng) = rng {
        if rng.next_u64() & 1 == 0 {
            Facing::Right
        } else {
            Facing::Left
        }
    } else {
        Facing::Right
    }
}

struct SnowmanSpotCandidate {
    count_on_span: usize,
    total_len: f32,
    span: TaskbarSurfaceSpan,
    free: [(f32, f32); MAX_SNOWMEN + 1],
    free_len: usize,
}

fn pick_open_snowman_spot(
    spans: &[TaskbarSurfaceSpan],
    existing: &[SnowmanAgent],
    engine_scale: f32,
    rng: &mut SplitMix64,
) -> Option<(TaskbarSurfaceSpan, f32)> {
    let mut best: Option<SnowmanSpotCandidate> = None;

    for &span in spans {
        if span.width() < MIN_TOY_SPAN_WIDTH {
            continue;
        }
        let ui_scale = span.resolved_scale(engine_scale);
        let (min_x, max_x) = snowman_x_bounds(span, ui_scale);
        let min_sep = SNOWMAN_MIN_SEPARATION_PX * ui_scale;

        let mut blocked: [(f32, f32); MAX_SNOWMEN] = [(0.0, 0.0); MAX_SNOWMEN];
        let mut blocked_len = 0usize;
        let mut count_on_span = 0usize;
        for m in existing {
            if (span.baseline_y as f32 - m.baseline_y).abs() <= PLOW_SNOWMAN_Y_TOLERANCE_PX {
                if m.x >= span.x0 as f32 && m.x <= span.x1 as f32 {
                    count_on_span += 1;
                }
                if blocked_len < MAX_SNOWMEN {
                    blocked[blocked_len] = (m.x - min_sep, m.x + min_sep);
                    blocked_len += 1;
                }
            }
        }
        blocked[..blocked_len].sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut free: [(f32, f32); MAX_SNOWMEN + 1] = [(0.0, 0.0); MAX_SNOWMEN + 1];
        let mut free_len = 0usize;
        let mut cur = min_x;
        let mut occluded_end = false;
        for &(ba, bb) in &blocked[..blocked_len] {
            if bb <= cur {
                continue;
            }
            if ba > cur && free_len < free.len() {
                let end = ba.min(max_x);
                if end >= cur {
                    free[free_len] = (cur, end);
                    free_len += 1;
                }
            }
            if bb >= max_x {
                occluded_end = true;
            }
            cur = cur.max(bb);
            if cur >= max_x {
                break;
            }
        }
        if !occluded_end && cur <= max_x && free_len < free.len() {
            free[free_len] = (cur, max_x);
            free_len += 1;
        }
        if free_len == 0 {
            continue;
        }

        let total_len: f32 = free[..free_len]
            .iter()
            .map(|&(a, b)| (b - a).max(0.0))
            .sum();
        if total_len <= 0.0 && count_on_span > 0 {
            continue;
        }

        let is_better = match &best {
            None => true,
            Some(prev) => {
                count_on_span < prev.count_on_span
                    || (count_on_span == prev.count_on_span && total_len > prev.total_len)
            }
        };
        if is_better {
            best = Some(SnowmanSpotCandidate {
                count_on_span,
                total_len,
                span,
                free,
                free_len,
            });
        }
    }

    let chosen = best?;
    let total_len = chosen.total_len;
    let span = chosen.span;
    let free = chosen.free;
    let free_len = chosen.free_len;
    let target_x = if total_len <= f32::EPSILON {
        free[0].0
    } else if free_len == 1 {
        rng.range_f32(free[0].0, free[0].1)
    } else {
        let mut pick = rng.range_f32(0.0, total_len);
        let mut chosen_x = free[free_len - 1].1;
        for &(a, b) in &free[..free_len] {
            let len = (b - a).max(0.0);
            if pick <= len || len == 0.0 {
                chosen_x = (a + pick).clamp(a, b);
                break;
            }
            pick -= len;
        }
        chosen_x
    };
    Some((span, target_x))
}

fn pick_plow_span(
    spans: &[TaskbarSurfaceSpan],
    span_drift_masses: &[u32],
) -> Option<TaskbarSurfaceSpan> {
    let mut best: Option<(u32, TaskbarSurfaceSpan)> = None;
    for (idx, &span) in spans.iter().enumerate() {
        if span.width() < MIN_TOY_SPAN_WIDTH {
            continue;
        }
        let mass = span_drift_masses.get(idx).copied().unwrap_or(0);
        if mass < PLOW_DRIFT_MASS_THRESHOLD {
            continue;
        }
        match best {
            None => best = Some((mass, span)),
            Some((best_mass, _)) if mass > best_mass => best = Some((mass, span)),
            _ => {}
        }
    }
    best.map(|(_, span)| span)
}

fn is_span_ahead_of_plow(span: TaskbarSurfaceSpan, plow: &SnowplowAgent) -> bool {
    if (span.baseline_y as f32 - plow.span.baseline_y as f32).abs() > PLOW_SNOWMAN_Y_TOLERANCE_PX {
        return false;
    }
    match plow.facing {
        Facing::Right => span.x1 as f32 > plow.x,
        Facing::Left => (span.x0 as f32) < plow.x,
    }
}

fn pick_snowman_span(
    spans: &[TaskbarSurfaceSpan],
    active_plow: Option<&SnowplowAgent>,
    rng: &mut SplitMix64,
) -> Option<TaskbarSurfaceSpan> {
    let mut total_clear = 0u64;
    let mut clear_count = 0usize;
    let mut single_clear = None;
    let mut total_all = 0u64;
    let mut all_count = 0usize;
    let mut single_all = None;
    for &span in spans {
        let w = span.width();
        if w < MIN_TOY_SPAN_WIDTH {
            continue;
        }
        let weight = u64::from((w - MIN_TOY_SPAN_WIDTH + 1) as u32);
        total_all += weight;
        all_count += 1;
        single_all = Some(span);
        if active_plow.is_none_or(|plow| !is_span_ahead_of_plow(span, plow)) {
            total_clear += weight;
            clear_count += 1;
            single_clear = Some(span);
        }
    }
    let (use_clear_only, total_weight) = if clear_count == 1 {
        return single_clear;
    } else if total_clear > 0 {
        (true, total_clear)
    } else if all_count == 1 {
        return single_all;
    } else if total_all > 0 {
        (false, total_all)
    } else {
        return None;
    };

    let mut pick = (f64::from(rng.next_f32()) * (total_weight as f64)).floor() as u64;
    let mut fallback = None;
    for &span in spans {
        let w = span.width();
        if w < MIN_TOY_SPAN_WIDTH {
            continue;
        }
        if use_clear_only && active_plow.is_some_and(|plow| is_span_ahead_of_plow(span, plow)) {
            continue;
        }
        fallback = Some(span);
        let weight = u64::from((w - MIN_TOY_SPAN_WIDTH + 1) as u32);
        if pick < weight {
            return Some(span);
        }
        pick -= weight;
    }
    fallback
}

fn find_matching_span(
    spans: &[TaskbarSurfaceSpan],
    prev: TaskbarSurfaceSpan,
) -> Option<TaskbarSurfaceSpan> {
    let mut best: Option<(i64, TaskbarSurfaceSpan)> = None;
    for &span in spans {
        if span.owner != prev.owner || span.width() < MIN_TOY_SPAN_WIDTH {
            continue;
        }
        let overlap = (i64::from(span.x1.min(prev.x1)) - i64::from(span.x0.max(prev.x0))).max(0);
        let y_penalty = (i64::from(span.baseline_y) - i64::from(prev.baseline_y)).abs();
        let score = overlap * 1024 - y_penalty;
        match best {
            None => best = Some((score, span)),
            Some((best_score, _)) if score > best_score => best = Some((score, span)),
            _ => {}
        }
    }
    best.map(|(_, span)| span)
}

fn find_matching_span_by_owner(
    spans: &[TaskbarSurfaceSpan],
    owner: WindowId,
    x: f32,
) -> Option<TaskbarSurfaceSpan> {
    let mut best: Option<(f32, TaskbarSurfaceSpan)> = None;
    for &span in spans {
        if span.owner != owner || span.width() < MIN_TOY_SPAN_WIDTH {
            continue;
        }
        let dist = if x < span.x0 as f32 {
            span.x0 as f32 - x
        } else if x > span.x1 as f32 {
            x - span.x1 as f32
        } else {
            0.0
        };
        match best {
            None => best = Some((dist, span)),
            Some((best_dist, _)) if dist < best_dist => best = Some((dist, span)),
            _ => {}
        }
    }
    best.map(|(_, span)| span)
}

fn snowman_x_bounds(span: TaskbarSurfaceSpan, ui_scale: f32) -> (f32, f32) {
    let margin = (SNOWMAN_EDGE_MARGIN * ui_scale.clamp(0.75, 2.5)).min(span.width() as f32 * 0.25);
    let min_x = span.x0 as f32 + margin;
    let max_x = span.x1 as f32 - margin;
    if min_x >= max_x {
        let mid = (span.x0 as f32 + span.x1 as f32) * 0.5;
        (mid, mid)
    } else {
        (min_x, max_x)
    }
}

fn segment_distance_sq_to_point(ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = cx - ax;
    let wy = cy - ay;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq <= f32::EPSILON {
        0.0
    } else {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    };
    let px = ax + t * vx;
    let py = ay + t * vy;
    let dx = cx - px;
    let dy = cy - py;
    dx * dx + dy * dy
}

fn segment_intersects_circle(
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    cx: f32,
    cy: f32,
    radius: f32,
) -> bool {
    segment_distance_sq_to_point(ax, ay, bx, by, cx, cy) <= radius * radius
}

fn spawn_plow_spray(
    blade_x: f32,
    baseline_y: f32,
    facing: Facing,
    cleared_mass: u32,
    ui_scale: f32,
    rng: &mut SplitMix64,
    out_spray: &mut Vec<ToySprayParticle>,
) {
    let count = (1 + cleared_mass / 5).clamp(1, 16) as usize;
    let dir = match facing {
        Facing::Right => 1.0,
        Facing::Left => -1.0,
    };
    let s = ui_scale.clamp(0.75, 2.5);
    for _ in 0..count {
        let max_ttl = rng.range_f32(0.45, 0.90);
        out_spray.push(ToySprayParticle {
            x: blade_x + rng.range_f32(-3.0, 3.0) * s,
            y: baseline_y - rng.range_f32(2.0, 6.0) * s,
            vx: dir * rng.range_f32(18.0, 72.0) * s + rng.range_f32(-18.0, 18.0) * s,
            vy: rng.range_f32(-145.0, -68.0) * s,
            radius: rng.range_f32(1.4, 3.1) * s,
            sprite: (rng.next_u64() % 4) as u8,
            alpha: 235,
            ttl: max_ttl,
            max_ttl,
        });
    }
}

fn spawn_plow_turnaround_puffs(
    blade_x: f32,
    baseline_y: f32,
    facing: Facing,
    ui_scale: f32,
    rng: &mut SplitMix64,
    out_spray: &mut Vec<ToySprayParticle>,
) {
    let dir = match facing {
        Facing::Right => 1.0,
        Facing::Left => -1.0,
    };
    let s = ui_scale.clamp(0.75, 2.5);
    for _ in 0..3 {
        let max_ttl = rng.range_f32(0.32, 0.56);
        out_spray.push(ToySprayParticle {
            x: blade_x + rng.range_f32(-2.0, 2.0) * s,
            y: baseline_y - rng.range_f32(1.5, 4.5) * s,
            vx: dir * rng.range_f32(6.0, 22.0) * s + rng.range_f32(-8.0, 8.0) * s,
            vy: rng.range_f32(-42.0, -18.0) * s,
            radius: rng.range_f32(1.1, 2.2) * s,
            sprite: (rng.next_u64() % 4) as u8,
            alpha: 190,
            ttl: max_ttl,
            max_ttl,
        });
    }
}

fn spawn_snowball_kick_puffs(
    cx: f32,
    cy: f32,
    ball_radius: f32,
    sweep_ux: f32,
    sweep_uy: f32,
    rng: &mut SplitMix64,
    out_spray: &mut Vec<ToySprayParticle>,
) {
    let spread = ball_radius.max(2.5) * 0.7;
    for _ in 0..5 {
        let max_ttl = rng.range_f32(0.32, 0.62);
        out_spray.push(ToySprayParticle {
            x: cx + rng.range_f32(-spread, spread),
            y: cy + rng.range_f32(-spread, spread),
            vx: sweep_ux * rng.range_f32(28.0, 96.0) + rng.range_f32(-32.0, 32.0),
            vy: sweep_uy * rng.range_f32(8.0, 36.0) - rng.range_f32(36.0, 92.0),
            radius: (ball_radius * rng.range_f32(0.24, 0.44)).clamp(1.4, 3.4),
            sprite: (rng.next_u64() % 4) as u8,
            alpha: 225,
            ttl: max_ttl,
            max_ttl,
        });
    }
}

fn spawn_snowman_puff_spray(
    cx: f32,
    cy: f32,
    tier_radius: f32,
    sweep_ux: f32,
    sweep_uy: f32,
    rng: &mut SplitMix64,
    out_spray: &mut Vec<ToySprayParticle>,
) {
    let count = 14usize;
    let spread = tier_radius.max(3.0) * 0.70;
    for _ in 0..count {
        let max_ttl = rng.range_f32(0.42, 0.88);
        out_spray.push(ToySprayParticle {
            x: cx + rng.range_f32(-spread, spread),
            y: cy + rng.range_f32(-spread, spread),
            vx: sweep_ux * rng.range_f32(35.0, 120.0) + rng.range_f32(-52.0, 52.0),
            vy: sweep_uy * rng.range_f32(10.0, 48.0) - rng.range_f32(48.0, 122.0),
            radius: (tier_radius * rng.range_f32(0.18, 0.46)).clamp(1.4, 4.4),
            sprite: (rng.next_u64() % 4) as u8,
            alpha: 235,
            ttl: max_ttl,
            max_ttl,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(owner: u64, x0: i32, x1: i32, baseline_y: i32) -> TaskbarSurfaceSpan {
        TaskbarSurfaceSpan {
            owner: WindowId(owner),
            x0,
            x1,
            baseline_y,
            ui_scale_milli: 0,
        }
    }

    fn clear_cell_slice(base_x: i32, cells: &mut [u8], x0: i32, x1: i32) -> u32 {
        let start = (i64::from(x0) - i64::from(base_x)).clamp(0, cells.len() as i64) as usize;
        let end = (i64::from(x1) - i64::from(base_x)).clamp(0, cells.len() as i64) as usize;
        let mut cleared = 0u32;
        for cell in &mut cells[start..end] {
            cleared += u32::from(*cell);
            *cell = 0;
        }
        cleared
    }

    #[test]
    fn snowplow_patrols_span_clears_drift_spawns_upward_spray_and_exits_cleanly() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(42);
        let s = span(10, 100, 300, 1040);
        let mut cells = vec![4u8; s.width() as usize];
        let initial_mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
        assert!(initial_mass >= PLOW_DRIFT_MASS_THRESHOLD);

        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();
        let mut seen_poses = Vec::new();
        let mut prev_tread = None;
        let mut prev_beacon = None;
        let mut phases_advanced = false;
        let mut saw_clear_span = false;

        for _ in 0..400 {
            let mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
            engine.step_toys(
                0.05,
                &[s],
                &[mass],
                |owner, cx0, cx1| {
                    assert_eq!(owner, s.owner);
                    assert!(cx0 >= s.x0 && cx1 <= s.x1 && cx0 < cx1);
                    clear_cell_slice(s.x0, &mut cells, cx0, cx1)
                },
                &mut rng,
                &mut spray,
            );
            if engine.plow_clear_span().is_some() {
                saw_clear_span = true;
            }
            engine.fill_frame(&mut plows, &mut snowmen);
            if let Some(p) = plows.first() {
                if seen_poses.last().copied() != Some(p.pose) {
                    seen_poses.push(p.pose);
                }
                if let (Some(pt), Some(pb)) = (prev_tread, prev_beacon)
                    && (p.tread_phase != pt || p.beacon_phase != pb)
                {
                    phases_advanced = true;
                }
                prev_tread = Some(p.tread_phase);
                prev_beacon = Some(p.beacon_phase);
            } else if seen_poses.contains(&SnowplowPose::Exiting) {
                break;
            }
        }

        assert_eq!(
            seen_poses,
            vec![
                SnowplowPose::Entering,
                SnowplowPose::Plowing,
                SnowplowPose::Exiting,
            ]
        );
        assert!(phases_advanced);
        assert!(saw_clear_span);
        let remaining_mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
        assert!(remaining_mass < initial_mass);
        engine.fill_frame(&mut plows, &mut snowmen);
        if let Some(m) = snowmen.first() {
            // Snowplow stopped outside the snowman buffer and left the snowman's side intact.
            let m_idx = (m.x.round() as i32 - s.x0).clamp(0, s.width() - 1) as usize;
            assert!(cells[m_idx] > 0);
        } else {
            assert_eq!(remaining_mass, 0);
        }
        assert!(!spray.is_empty());
        assert!(spray.iter().all(|p| p.vy < 0.0 && p.ttl > 0.0));
        assert!(plows.is_empty(), "plow must retire cleanly after exiting");
    }

    #[test]
    fn snowplow_spray_scales_with_cleared_mass_and_works_leftward() {
        let s = span(11, -400, -100, 900);

        let run_for_height = |height: u8| -> usize {
            let mut engine = ToysEngine::new();
            let mut rng = SplitMix64::new(77);
            let mut cells = vec![height; s.width() as usize];
            let initial_mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
            let mut spray = Vec::new();
            let mut plows = Vec::new();
            let mut snowmen = Vec::new();
            engine.trigger_snowplow_for_test(s, Facing::Left);
            for _ in 0..250 {
                engine.step_toys(
                    0.05,
                    &[s],
                    &[0],
                    |_, cx0, cx1| clear_cell_slice(s.x0, &mut cells, cx0, cx1),
                    &mut rng,
                    &mut spray,
                );
            }
            let remaining: u32 = cells.iter().map(|&h| u32::from(h)).sum();
            assert!(remaining < initial_mass);
            engine.fill_frame(&mut plows, &mut snowmen);
            if let Some(m) = snowmen.first() {
                let m_idx = (m.x.round() as i32 - s.x0).clamp(0, s.width() - 1) as usize;
                assert!(cells[m_idx] > 0);
                // Approach side from the right edge was cleared leftward up to the buffer.
                assert_eq!(cells[cells.len() - 1], 0);
            } else {
                assert_eq!(remaining, 0);
            }
            spray.len()
        };

        let light_spray = run_for_height(1);
        let heavy_spray = run_for_height(15);
        assert!(light_spray > 0);
        assert!(heavy_spray > light_spray);
    }

    #[test]
    fn snowman_assembles_tiers_one_to_three_sways_and_melts_over_time() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(123);
        let s = span(20, 0, 500, 1000);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        let mut tier_progression = Vec::new();
        let mut pose_progression = Vec::new();
        let mut max_melt = 0.0f32;
        let mut min_head_radius = f32::MAX;
        let mut sway_changed = false;
        let mut initial_sway: Option<f32> = None;
        let mut retired_after_melt = false;

        for _ in 0..900 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            engine.fill_frame(&mut plows, &mut snowmen);
            if let Some(m) = snowmen.first() {
                if tier_progression.last().copied() != Some(m.visible_tiers) {
                    tier_progression.push(m.visible_tiers);
                }
                if pose_progression.last().copied() != Some(m.pose) {
                    pose_progression.push(m.pose);
                }
                if let Some(prev_s) = initial_sway {
                    if (m.sway_phase - prev_s).abs() > f32::EPSILON {
                        sway_changed = true;
                    }
                } else {
                    initial_sway = Some(m.sway_phase);
                }
                max_melt = max_melt.max(m.melt);
                min_head_radius = min_head_radius.min(m.tier_radii[2]);
                if m.pose == SnowmanPose::Idle {
                    assert_eq!(m.melt, 0.0);
                    assert_eq!(m.tier_radii, BASE_TIER_RADII);
                } else if m.melt == 0.0 {
                    assert!(
                        m.tier_radii
                            .iter()
                            .enumerate()
                            .all(|(i, &r)| r >= BASE_TIER_RADII[i] * 0.34
                                && r <= BASE_TIER_RADII[i] + 1e-5)
                    );
                }
                assert!(m.x >= s.x0 as f32 && m.x <= s.x1 as f32);
                assert_eq!(m.baseline_y, s.baseline_y as f32);
            } else if pose_progression.contains(&SnowmanPose::Melting) {
                retired_after_melt = true;
                break;
            }
        }

        assert_eq!(tier_progression, vec![1, 2, 3]);
        assert_eq!(
            pose_progression,
            vec![
                SnowmanPose::Rolling,
                SnowmanPose::Stacking,
                SnowmanPose::Idle,
                SnowmanPose::Melting,
            ]
        );
        assert!(sway_changed);
        assert!(max_melt > 0.8);
        assert!(min_head_radius < BASE_TIER_RADII[2]);
        assert!(retired_after_melt);
    }

    #[test]
    fn brisk_cursor_sweep_decrements_snowman_tiers_and_emits_spray() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(999);
        let s = span(30, 0, 400, 1000);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        // Advance until snowman reaches full 3-tier Idle state.
        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen.len(), 1);
        let m = snowmen[0];
        assert_eq!(m.visible_tiers, 3);
        let mx = m.x.round() as i32;
        let base_y = m.baseline_y as i32;

        // Slow cursor movement does not knock down tiers.
        let slow_hit = engine.apply_cursor_knock(
            Some(CursorSample {
                x: mx + 2,
                y: base_y - 10,
                active: true,
            }),
            Some(CursorSample {
                x: mx - 2,
                y: base_y - 10,
                active: true,
            }),
            &mut rng,
            &mut spray,
        );
        assert!(!slow_hit);
        assert!(spray.is_empty());

        // Brisk sweeps (spaced beyond 0.28s gesture cooldown) knock down 3 -> 2 -> 1 -> 0 and emit puff spray each time.
        for expected_remaining in [2u8, 1u8] {
            for _ in 0..6 {
                engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            }
            let before_spray = spray.len();
            let hit = engine.apply_cursor_knock(
                Some(CursorSample {
                    x: mx + 24,
                    y: base_y - 10,
                    active: true,
                }),
                Some(CursorSample {
                    x: mx - 24,
                    y: base_y - 10,
                    active: true,
                }),
                &mut rng,
                &mut spray,
            );
            assert!(hit);
            assert!(spray.len() > before_spray);
            engine.fill_frame(&mut plows, &mut snowmen);
            assert_eq!(snowmen.len(), 1);
            assert_eq!(snowmen[0].visible_tiers, expected_remaining);
        }

        for _ in 0..6 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        let before_final_spray = spray.len();
        let final_hit = engine.apply_cursor_knock(
            Some(CursorSample {
                x: mx + 24,
                y: base_y - 10,
                active: true,
            }),
            Some(CursorSample {
                x: mx - 24,
                y: base_y - 10,
                active: true,
            }),
            &mut rng,
            &mut spray,
        );
        assert!(final_hit);
        assert!(spray.len() > before_final_spray);
        engine.fill_frame(&mut plows, &mut snowmen);
        assert!(snowmen.is_empty(), "snowman must retire when tiers reach 0");
    }

    #[test]
    fn surface_disappearance_and_disable_clear_both_toys_immediately() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(555);
        let s = span(40, 0, 500, 1000);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        engine.trigger_snowplow_for_test(s, Facing::Right);
        engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(plows.len(), 1);
        assert_eq!(snowmen.len(), 1);

        // Surface disappears -> both toys retire immediately.
        engine.step_toys(0.05, &[], &[], |_, _, _| 0, &mut rng, &mut spray);
        engine.fill_frame(&mut plows, &mut snowmen);
        assert!(plows.is_empty());
        assert!(snowmen.is_empty());

        // Re-spawn both on a fresh engine, then disable -> clears immediately and stays inactive.
        let mut engine = ToysEngine::new();
        engine.trigger_snowplow_for_test(s, Facing::Left);
        engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(plows.len(), 1);
        assert_eq!(snowmen.len(), 1);

        engine.set_enabled(false);
        assert!(!engine.is_enabled());
        engine.fill_frame(&mut plows, &mut snowmen);
        assert!(plows.is_empty());
        assert!(snowmen.is_empty());
        assert_eq!(engine.plow_clear_span(), None);

        // Stepping while disabled spawns nothing and consumes zero RNG.
        let rng_before = rng.state();
        engine.step_toys(0.05, &[s], &[500], |_, _, _| 0, &mut rng, &mut spray);
        assert_eq!(rng.state(), rng_before);
        engine.fill_frame(&mut plows, &mut snowmen);
        assert!(plows.is_empty());
        assert!(snowmen.is_empty());
    }

    #[test]
    fn span_shrink_regrounds_or_retires_and_respects_threshold_cooldown_and_seed() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(2026);
        let s = span(50, 0, 300, 1000);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        // Below threshold: snowplow does not activate, but snowman does.
        engine.step_toys(
            0.05,
            &[s],
            &[PLOW_DRIFT_MASS_THRESHOLD - 1],
            |_, _, _| 0,
            &mut rng,
            &mut spray,
        );
        engine.fill_frame(&mut plows, &mut snowmen);
        assert!(plows.is_empty());
        assert_eq!(snowmen.len(), 1);
        let first_snowman = snowmen[0];

        // Identical seed produces identical deterministic snowman styling and placement.
        let mut engine_b = ToysEngine::new();
        let mut rng_b = SplitMix64::new(2026);
        engine_b.step_toys(
            0.05,
            &[s],
            &[PLOW_DRIFT_MASS_THRESHOLD - 1],
            |_, _, _| 0,
            &mut rng_b,
            &mut spray,
        );
        let mut plows_b = Vec::new();
        let mut snowmen_b = Vec::new();
        engine_b.fill_frame(&mut plows_b, &mut snowmen_b);
        assert_eq!(snowmen_b[0].scarf_color, first_snowman.scarf_color);
        assert_eq!(snowmen_b[0].hat_style, first_snowman.hat_style);
        assert_eq!(snowmen_b[0].x, first_snowman.x);
        assert_eq!(snowmen_b[0].facing, first_snowman.facing);

        // Above threshold: snowplow activates.
        engine.step_toys(
            0.05,
            &[s],
            &[PLOW_DRIFT_MASS_THRESHOLD],
            |_, _, _| 0,
            &mut rng,
            &mut spray,
        );
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(plows.len(), 1);

        // Partial shrink re-grounds snowman within new bounds and baseline_y.
        let narrowed = span(50, 20, 120, 980);
        engine.step_toys(0.05, &[narrowed], &[0], |_, _, _| 0, &mut rng, &mut spray);
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen.len(), 1);
        assert!(snowmen[0].x >= narrowed.x0 as f32 && snowmen[0].x <= narrowed.x1 as f32);
        assert_eq!(snowmen[0].baseline_y, narrowed.baseline_y as f32);

        // Non-finite dt does not mutate state or consume RNG.
        let rng_before = rng.state();
        engine.step_toys(
            f32::NAN,
            &[narrowed],
            &[500],
            |_, _, _| 0,
            &mut rng,
            &mut spray,
        );
        assert_eq!(rng.state(), rng_before);

        // Shrinking below MIN_TOY_SPAN_WIDTH retires both toys immediately.
        let tiny = span(50, 20, 20 + MIN_TOY_SPAN_WIDTH - 1, 980);
        engine.step_toys(0.05, &[tiny], &[500], |_, _, _| 0, &mut rng, &mut spray);
        engine.fill_frame(&mut plows, &mut snowmen);
        assert!(plows.is_empty());
        assert!(snowmen.is_empty());

        // Cooldown prevents immediate snowplow re-dispatch right after retirement.
        engine.step_toys(0.05, &[s], &[500], |_, _, _| 0, &mut rng, &mut spray);
        engine.fill_frame(&mut plows, &mut snowmen);
        assert!(plows.is_empty());
    }

    #[test]
    fn snowplow_reverses_before_overlapping_snowman_on_same_taskbar_and_scales_buffer() {
        for (facing, ui_scale) in [
            (Facing::Right, 1.0f32),
            (Facing::Left, 1.0f32),
            (Facing::Right, 1.5f32),
        ] {
            let mut engine = ToysEngine::new();
            engine.set_ui_scale(ui_scale);
            let mut rng = SplitMix64::new(31415);
            let s = span(60, 0, 600, 1040);
            let mut cells = vec![3u8; s.width() as usize];
            let mut spray = Vec::new();
            let mut plows = Vec::new();
            let mut snowmen = Vec::new();

            // Spawn snowman first and let it settle on the taskbar.
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            engine.fill_frame(&mut plows, &mut snowmen);
            assert_eq!(snowmen.len(), 1);
            let mut snowman_x = snowmen[0].x;
            let expected_buffer = PLOW_SNOWMAN_BUFFER_PX * ui_scale;

            engine.trigger_snowplow_for_test(s, facing);
            let mut reversed = false;
            let mut retired = false;

            for _ in 0..300 {
                engine.step_toys(
                    0.05,
                    &[s],
                    &[0],
                    |_, cx0, cx1| clear_cell_slice(s.x0, &mut cells, cx0, cx1),
                    &mut rng,
                    &mut spray,
                );
                engine.fill_frame(&mut plows, &mut snowmen);
                if let Some(m) = snowmen.first() {
                    snowman_x = m.x;
                }
                if let Some(p) = plows.first() {
                    if let Some(m) = snowmen.first() {
                        assert!(
                            (p.x - m.x).abs() >= expected_buffer - 1e-3,
                            "snowplow overlapped snowman buffer: plow_x={}, snowman_x={}, buffer={expected_buffer}",
                            p.x,
                            m.x
                        );
                    }
                    if p.facing != facing {
                        reversed = true;
                    }
                } else if reversed {
                    retired = true;
                    break;
                }
            }

            assert!(reversed, "expected snowplow facing {facing:?} to reverse");
            assert!(retired, "expected reversed snowplow to exit cleanly");
            let snowman_col = (snowman_x.round() as i32 - s.x0).clamp(0, s.width() - 1) as usize;
            assert!(
                cells[snowman_col] > 0,
                "snow under snowman must remain untouched"
            );
        }

        // A snowman on a different taskbar y (>2px away) does not trigger reversal.
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(9876);
        let top_span = span(61, 0, 400, 40);
        let bottom_span = span(62, 0, 400, 1040);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();
        engine.trigger_snowman_now(top_span, &mut rng);
        engine.trigger_snowplow_for_test(bottom_span, Facing::Right);
        for _ in 0..200 {
            engine.step_toys(
                0.05,
                &[bottom_span, top_span],
                &[0, 0],
                |_, _, _| 0,
                &mut rng,
                &mut spray,
            );
            engine.fill_frame(&mut plows, &mut snowmen);
            if let Some(p) = plows.first() {
                assert_eq!(p.facing, Facing::Right);
            }
        }
    }

    #[test]
    fn snowplow_clears_at_front_blade_tip_and_pauses_before_reversing_at_snowman() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(77);
        let s = span(70, 100, 500, 1040);
        let mut cells = vec![4u8; s.width() as usize];
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        engine.trigger_snowplow_for_test(s, Facing::Right);
        let mut first_plow_frame = None;
        for _ in 0..40 {
            engine.step_toys(
                0.05,
                &[s],
                &[0],
                |_, cx0, cx1| clear_cell_slice(s.x0, &mut cells, cx0, cx1),
                &mut rng,
                &mut spray,
            );
            engine.fill_frame(&mut plows, &mut snowmen);
            if let Some(p) = plows.first()
                && p.pose == SnowplowPose::Plowing
                && !spray.is_empty()
            {
                first_plow_frame = Some((*p, spray[0]));
                break;
            }
        }
        let (p, first_spray) =
            first_plow_frame.expect("snowplow should clear and spray at blade tip");
        let blade_tip = p.x + PLOW_BLADE_OFFSET_PX;
        assert!(
            (first_spray.x - blade_tip).abs() <= 5.0,
            "expected spray at front blade tip x={blade_tip}, got {}",
            first_spray.x
        );
        assert!(
            p.x < s.x0 as f32,
            "cab should still be trailing left edge when blade enters"
        );

        // Now place snowman ahead and verify brief pause before facing flips and Exiting starts.
        let mut pause_engine = ToysEngine::new();
        pause_engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        pause_engine.fill_frame(&mut plows, &mut snowmen);
        let m_x = snowmen[0].x;
        pause_engine.trigger_snowplow_for_test(s, Facing::Right);

        let mut stopped_at_x = None;
        let mut paused_ticks = 0usize;
        let mut flipped_after_pause = false;
        for _ in 0..200 {
            pause_engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            pause_engine.fill_frame(&mut plows, &mut snowmen);
            let live_m_x = snowmen.first().map_or(m_x, |m| m.x);
            let Some(cur) = plows.first() else {
                break;
            };
            if (cur.x - (live_m_x - PLOW_SNOWMAN_BUFFER_PX)).abs() < 1e-2
                && cur.facing == Facing::Right
            {
                stopped_at_x = Some(cur.x);
                paused_ticks += 1;
            } else if stopped_at_x.is_some() && cur.facing == Facing::Left {
                assert_eq!(cur.pose, SnowplowPose::Exiting);
                flipped_after_pause = true;
                break;
            }
        }
        assert!(
            paused_ticks >= 3,
            "expected brief turnaround pause before flipping, got {paused_ticks}"
        );
        assert!(
            flipped_after_pause,
            "expected snowplow to flip into Exiting after pause"
        );
    }

    #[test]
    fn snowman_cursor_knock_spawns_puff_at_scaled_tier_height_on_hidpi() {
        let mut engine = ToysEngine::new();
        engine.set_ui_scale(2.0);
        let mut rng = SplitMix64::new(888);
        let s = span(71, 0, 500, 1000);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        let m = snowmen[0];
        assert_eq!(m.visible_tiers, 3);
        let mx = m.x.round() as i32;
        // At 2.0x scale, baseline 1000 -> head sits ~75..85 px above baseline (~y=920).
        let hit = engine.apply_cursor_knock(
            Some(CursorSample {
                x: mx + 30,
                y: 920,
                active: true,
            }),
            Some(CursorSample {
                x: mx - 30,
                y: 920,
                active: true,
            }),
            &mut rng,
            &mut spray,
        );
        assert!(hit);
        let avg_y = spray.iter().map(|p| p.y).sum::<f32>() / spray.len() as f32;
        assert!(
            avg_y < 945.0,
            "expected HiDPI knock puff near scaled head height (<945), got avg_y={avg_y}"
        );
    }

    #[test]
    fn continuous_60hz_cursor_swipe_knocks_only_one_tier_due_to_cooldown() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0xC001_D04E);
        let s = span(80, 0, 500, 1000);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen[0].visible_tiers, 3);
        let mx = snowmen[0].x.round() as i32;
        let my = snowmen[0].baseline_y as i32 - 12;

        // Four consecutive 60Hz ticks sweeping back and forth across the snowman (~900 px/s)
        // must only knock ONE tier off (3 -> 2), never wiping all 3 tiers in a single gesture.
        let mut prev = CursorSample {
            x: mx - 30,
            y: my,
            active: true,
        };
        let offsets = [-15, 0, 15, 30];
        for offset in offsets {
            engine.step_toys(1.0 / 60.0, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            let cur = CursorSample {
                x: mx + offset,
                y: my,
                active: true,
            };
            let _ = engine.apply_cursor_knock(Some(cur), Some(prev), &mut rng, &mut spray);
            prev = cur;
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen.len(), 1);
        assert_eq!(snowmen[0].visible_tiers, 2);
    }

    #[test]
    fn snowman_rolling_and_stacking_grow_tier_radii_smoothly_before_idle() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0xB01D);
        let s = span(81, 0, 500, 1000);
        let mut cells = vec![4u8; s.width() as usize];
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        engine.trigger_snowman_now(s, &mut rng);
        engine.fill_frame(&mut plows, &mut snowmen);
        let r0_start = snowmen[0].tier_radii[0];
        assert!(r0_start < BASE_TIER_RADII[0] * 0.5);

        // Mid-Rolling (~0.6s): base tier has grown smoothly and scooped nearby taskbar snow.
        for _ in 0..12 {
            engine.step_toys(
                0.05,
                &[s],
                &[0],
                |_, cx0, cx1| clear_cell_slice(s.x0, &mut cells, cx0, cx1),
                &mut rng,
                &mut spray,
            );
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen[0].pose, SnowmanPose::Rolling);
        assert!(snowmen[0].tier_radii[0] > r0_start);
        assert!(snowmen[0].tier_radii[0] < BASE_TIER_RADII[0]);
        assert!(cells.contains(&0));

        // Early Stacking (~1.5s total): tier 1 grows from small to full before tier 2 finishes.
        for _ in 0..18 {
            engine.step_toys(
                0.05,
                &[s],
                &[0],
                |_, cx0, cx1| clear_cell_slice(s.x0, &mut cells, cx0, cx1),
                &mut rng,
                &mut spray,
            );
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen[0].pose, SnowmanPose::Stacking);
        let r1_early = snowmen[0].tier_radii[1];
        assert!(r1_early < BASE_TIER_RADII[1]);

        // Idle (~3.5s total): all 3 tiers reach exact BASE_TIER_RADII.
        for _ in 0..40 {
            engine.step_toys(
                0.05,
                &[s],
                &[0],
                |_, cx0, cx1| clear_cell_slice(s.x0, &mut cells, cx0, cx1),
                &mut rng,
                &mut spray,
            );
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen[0].pose, SnowmanPose::Idle);
        assert_eq!(snowmen[0].visible_tiers, 3);
        assert_eq!(snowmen[0].tier_radii, BASE_TIER_RADII);
    }

    #[test]
    fn smart_snowplow_enters_from_wider_side_of_active_snowman_with_scaled_margin() {
        let mut engine = ToysEngine::new();
        engine.set_ui_scale(2.0);
        let mut rng = SplitMix64::new(0x5A17);
        let s = span(82, 0, 1200, 1000);
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        // Find a snowman near the left side of [0, 1200) -> smart dispatch must enter Facing::Left from right.
        for _ in 0..20 {
            engine.trigger_snowman_now(s, &mut rng);
            engine.fill_frame(&mut plows, &mut snowmen);
            if snowmen[0].x < 500.0 {
                break;
            }
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert!(snowmen[0].x < 600.0);

        engine.trigger_snowplow_smart(s);
        engine.fill_frame(&mut plows, &mut snowmen);
        let plow = plows[0];
        assert_eq!(plow.facing, Facing::Left);
        // At 200% DPI (ui_scale = 2.0), entry x >= span.x1 + 75 so blade & headlight cone stay offscreen.
        assert!(
            plow.x >= (s.x1 as f32) + 75.0,
            "expected scaled entry margin >= 75px beyond span.x1, got x={}",
            plow.x
        );
    }

    #[test]
    fn mixed_dpi_secondary_span_uses_own_scale_for_blade_margin_and_knock_hitbox() {
        let mut engine = ToysEngine::new();
        // Primary monitor is 1.0x, but secondary span is on a 2.0x HiDPI monitor.
        engine.set_ui_scale(1.0);
        let secondary = TaskbarSurfaceSpan::with_scale(WindowId(91), -2000, -1000, 1080, 2.0);
        let mut rng = SplitMix64::new(0xD0B1);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        // Spawn snowman on 2.0x secondary span and advance to full Idle state.
        engine.trigger_snowman_now(secondary, &mut rng);
        for _ in 0..80 {
            engine.step_toys(0.05, &[secondary], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        let man = snowmen[0];
        assert_eq!(man.visible_tiers, 3);
        assert!(
            man.x >= secondary.x0 as f32 + 48.0 - 1e-3
                && man.x <= secondary.x1 as f32 - 48.0 + 1e-3,
            "expected 2.0x edge inset >= 48px, got x={}",
            man.x
        );

        // Cursor knock at 2.0x head height (~80px above baseline=1080 -> y=1000) must hit!
        let mx = man.x.round() as i32;
        let hit = engine.apply_cursor_knock(
            Some(CursorSample {
                x: mx + 24,
                y: 1000,
                active: true,
            }),
            Some(CursorSample {
                x: mx - 24,
                y: 1000,
                active: true,
            }),
            &mut rng,
            &mut spray,
        );
        assert!(
            hit,
            "expected 2.0x secondary snowman head knock at y=1000 to hit"
        );

        // Smart snowplow on 2.0x secondary span uses 38*2=76px entry margin and 17.6*2=35.2px blade reach.
        let mut cells = vec![4u8; secondary.width() as usize];
        engine.trigger_snowplow_smart(secondary);
        engine.fill_frame(&mut plows, &mut snowmen);
        let p0 = plows[0];
        let margin_ok = match p0.facing {
            Facing::Right => p0.x <= secondary.x0 as f32 - 75.0,
            Facing::Left => p0.x >= secondary.x1 as f32 + 75.0,
        };
        assert!(
            margin_ok,
            "expected 2.0x plow entry margin >= 75px, got {p0:?}"
        );

        let mut cleared = false;
        for _ in 0..40 {
            let mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
            engine.step_toys(
                0.05,
                &[secondary],
                &[mass],
                |_, cx0, cx1| clear_cell_slice(secondary.x0, &mut cells, cx0, cx1),
                &mut rng,
                &mut spray,
            );
            if engine.plow_clear_span().is_some() {
                cleared = true;
                break;
            }
        }
        assert!(
            cleared,
            "expected 2.0x plow on secondary span to enter and clear drift"
        );
    }

    #[test]
    fn cursor_knock_velocity_threshold_is_consistent_across_30_60_and_120_hz() {
        for (rate_hz, dt, fast_step, slow_step) in [
            (30, 1.0 / 30.0, 16, 4),
            (60, 1.0 / 60.0, 8, 2),
            (120, 1.0 / 120.0, 4, 2),
        ] {
            let mut engine = ToysEngine::new();
            let mut rng = SplitMix64::new(0x3060_1200 + rate_hz);
            let s = span(120, 0, 500, 1000);
            let mut spray = Vec::new();
            let mut plows = Vec::new();
            let mut snowmen = Vec::new();

            for _ in 0..80 {
                engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            }
            engine.fill_frame(&mut plows, &mut snowmen);
            let m = snowmen[0];
            assert_eq!(m.visible_tiers, 3);
            let mx = m.x.round() as i32;
            let my = m.baseline_y as i32 - 12;

            // Slow drift across the snowman (~120..240 px/s) must NOT knock even across multiple ticks.
            let slow_hit = engine.apply_cursor_knock_with_dt(
                Some(CursorSample {
                    x: mx + slow_step / 2,
                    y: my,
                    active: true,
                }),
                Some(CursorSample {
                    x: mx - slow_step / 2,
                    y: my,
                    active: true,
                }),
                dt,
                &mut rng,
                &mut spray,
            );
            assert!(
                !slow_hit,
                "slow cursor at {rate_hz} Hz ({slow_step}px/{dt:.4}s) should not knock"
            );

            // Brisk ~480 px/s swipe at any poll rate MUST knock down one tier cleanly.
            let fast_hit = engine.apply_cursor_knock_with_dt(
                Some(CursorSample {
                    x: mx + fast_step / 2,
                    y: my,
                    active: true,
                }),
                Some(CursorSample {
                    x: mx - fast_step / 2,
                    y: my,
                    active: true,
                }),
                dt,
                &mut rng,
                &mut spray,
            );
            assert!(
                fast_hit,
                "brisk cursor swipe at {rate_hz} Hz ({fast_step}px/{dt:.4}s) should knock"
            );
        }
    }

    #[test]
    fn snowman_rolls_horizontally_during_rolling_and_settles_at_target_x() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0xA011_BEEF);
        let s = span(121, 0, 800, 1000);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        engine.trigger_snowman_now(s, &mut rng);
        engine.fill_frame(&mut plows, &mut snowmen);
        let start = snowmen[0];
        assert_eq!(start.pose, SnowmanPose::Rolling);
        let dir_sign = match start.facing {
            Facing::Right => 1.0,
            Facing::Left => -1.0,
        };

        let mut xs = vec![start.x];
        for _ in 0..25 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            engine.fill_frame(&mut plows, &mut snowmen);
            xs.push(snowmen[0].x);
        }
        let end = snowmen[0];
        assert_eq!(end.pose, SnowmanPose::Stacking);
        let rolled_delta = (end.x - start.x) * dir_sign;
        assert!(
            rolled_delta >= 15.0,
            "expected snowman to roll >=15px in facing direction during Rolling, delta={rolled_delta}"
        );
    }

    #[test]
    fn snowplow_turnaround_schedules_shorter_opposite_side_followup_when_snow_remains() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0xF011_0001);
        let s = span(122, 0, 400, 1000);
        let mut cells = vec![4u8; s.width() as usize];
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        // Keep an active snowman centered so the plow clears one half, turns around, and exits
        // with > PLOW_DRIFT_MASS_THRESHOLD left on the opposite half.
        engine.trigger_snowman_now(s, &mut rng);
        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        let mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
        engine.trigger_snowplow_smart(s);
        engine.fill_frame(&mut plows, &mut snowmen);
        let initial_facing = plows[0].facing;
        let _ = mass;

        // Run until the first plow completes its turnaround and exits cleanly.
        let mut saw_exit = false;
        for _ in 0..200 {
            let cur_mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
            engine.step_toys(
                0.05,
                &[s],
                &[cur_mass],
                |_, cx0, cx1| clear_cell_slice(s.x0, &mut cells, cx0, cx1),
                &mut rng,
                &mut spray,
            );
            engine.fill_frame(&mut plows, &mut snowmen);
            if plows.is_empty() {
                saw_exit = true;
                break;
            }
        }
        assert!(saw_exit, "first plow patrol should finish and exit");
        let mid_mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
        assert!(mid_mass >= PLOW_DRIFT_MASS_THRESHOLD);

        // Advance only 10 seconds (< 30s PLOW_COOLDOWN_SECS, > 8s PLOW_FOLLOWUP_COOLDOWN_SECS):
        // follow-up plow MUST dispatch automatically from the opposite side!
        let mut followup_facing = None;
        for _ in 0..200 {
            let cur_mass: u32 = cells.iter().map(|&h| u32::from(h)).sum();
            engine.step_toys(
                0.05,
                &[s],
                &[cur_mass],
                |_, cx0, cx1| clear_cell_slice(s.x0, &mut cells, cx0, cx1),
                &mut rng,
                &mut spray,
            );
            engine.fill_frame(&mut plows, &mut snowmen);
            if let Some(p) = plows.first() {
                followup_facing = Some(p.facing);
                break;
            }
        }
        assert_eq!(
            followup_facing,
            Some(match initial_facing {
                Facing::Right => Facing::Left,
                Facing::Left => Facing::Right,
            }),
            "expected opposite-side follow-up plow within 10s after turnaround"
        );
    }

    #[test]
    fn cursor_knock_rejects_long_dt_stalls_and_large_teleports() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0x57A1_1001);
        let s = span(123, 0, 1920, 1080);
        engine.trigger_snowman_now(s, &mut rng);

        let mut dummy = Vec::new();
        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut dummy);
        }
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen[0].visible_tiers, 3);

        let mx = snowmen[0].x.round() as i32;
        let my = (snowmen[0].baseline_y - 12.0).round() as i32;
        let prev = Some(CursorSample {
            x: mx - 60,
            y: my,
            active: true,
        });
        let cur = Some(CursorSample {
            x: mx + 60,
            y: my,
            active: true,
        });

        let mut spray = Vec::new();
        assert!(!engine.apply_cursor_knock_with_dt(cur, prev, 0.5, &mut rng, &mut spray));
        assert!(!engine.apply_cursor_knock_with_dt(cur, prev, 2.0, &mut rng, &mut spray));

        // 600px single-tick jump across snowman (> MAX_CONTINUOUS_SWEEP_PX) is a teleport, not a sweep.
        let teleport_prev = Some(CursorSample {
            x: mx - 300,
            y: my,
            active: true,
        });
        let teleport_cur = Some(CursorSample {
            x: mx + 300,
            y: my,
            active: true,
        });
        assert!(!engine.apply_cursor_knock_with_dt(
            teleport_cur,
            teleport_prev,
            1.0 / 60.0,
            &mut rng,
            &mut spray,
        ));
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen[0].visible_tiers, 3);

        // Brisk 60px swipe at 1/60s still knocks 1 tier.
        let brisk_prev = Some(CursorSample {
            x: mx - 30,
            y: my,
            active: true,
        });
        let brisk_cur = Some(CursorSample {
            x: mx + 30,
            y: my,
            active: true,
        });
        assert!(engine.apply_cursor_knock_with_dt(
            brisk_cur,
            brisk_prev,
            1.0 / 60.0,
            &mut rng,
            &mut spray,
        ));
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen[0].visible_tiers, 2);
    }

    #[test]
    fn snowplow_followup_pins_exact_split_span_on_shared_taskbar_owner() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0x5917_59A4);
        // Same taskbar HWND (WindowId(1)) split into two disjoint spans: A [0..700) and B [1100..1920).
        let span_a = span(1, 0, 700, 1032);
        let span_b = span(1, 1100, 1920, 1032);
        let spans = [span_a, span_b];
        let mut cells_a = vec![6u8; span_a.width() as usize];
        let mut cells_b = vec![4u8; span_b.width() as usize];
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        // Build snowman specifically on span B.
        engine.trigger_snowman_now(span_b, &mut rng);
        for _ in 0..80 {
            engine.step_toys(0.05, &spans, &[0, 0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.trigger_snowplow_smart(span_b);
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(plows.len(), 1);
        assert_eq!(plows[0].clip_x0, span_b.x0);
        assert_eq!(plows[0].clip_x1, span_b.x1);
        let initial_facing = plows[0].facing;

        let mut saw_exit = false;
        for _ in 0..400 {
            let ma: u32 = cells_a.iter().map(|&h| u32::from(h)).sum();
            let mb: u32 = cells_b.iter().map(|&h| u32::from(h)).sum();
            engine.step_toys(
                0.05,
                &spans,
                &[ma, mb],
                |_, cx0, cx1| {
                    if cx1 <= span_a.x1 {
                        clear_cell_slice(span_a.x0, &mut cells_a, cx0, cx1)
                    } else {
                        clear_cell_slice(span_b.x0, &mut cells_b, cx0, cx1)
                    }
                },
                &mut rng,
                &mut spray,
            );
            engine.fill_frame(&mut plows, &mut snowmen);
            if plows.is_empty() {
                saw_exit = true;
                break;
            }
        }
        assert!(saw_exit);

        let mut followup_plow = None;
        for _ in 0..200 {
            let ma: u32 = cells_a.iter().map(|&h| u32::from(h)).sum();
            let mb: u32 = cells_b.iter().map(|&h| u32::from(h)).sum();
            engine.step_toys(
                0.05,
                &spans,
                &[ma, mb],
                |_, cx0, cx1| {
                    if cx1 <= span_a.x1 {
                        clear_cell_slice(span_a.x0, &mut cells_a, cx0, cx1)
                    } else {
                        clear_cell_slice(span_b.x0, &mut cells_b, cx0, cx1)
                    }
                },
                &mut rng,
                &mut spray,
            );
            engine.fill_frame(&mut plows, &mut snowmen);
            if let Some(&p) = plows.first() {
                followup_plow = Some(p);
                break;
            }
        }
        let followup = followup_plow.expect("follow-up plow should launch on split taskbar");
        assert_eq!(
            (followup.clip_x0, followup.clip_x1),
            (span_b.x0, span_b.x1),
            "follow-up must return to exact split span B, not earlier span A on the same HWND"
        );
        assert_ne!(followup.facing, initial_facing);
    }

    #[test]
    fn lower_tier_swipe_launches_loose_snowball_drops_upper_tiers_and_leans_in_swipe_direction() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0x1E4A_B011);
        let s = span(130, 0, 600, 1000);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();
        let mut snowballs = Vec::new();

        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen[0].visible_tiers, 3);
        let mx = snowmen[0].x.round() as i32;
        let base_y = snowmen[0].baseline_y as i32;

        // Brisk left-to-right (+x) swipe through the base tier.
        let hit = engine.apply_cursor_knock(
            Some(CursorSample {
                x: mx + 24,
                y: base_y - 12,
                active: true,
            }),
            Some(CursorSample {
                x: mx - 24,
                y: base_y - 12,
                active: true,
            }),
            &mut rng,
            &mut spray,
        );
        assert!(hit);

        engine.fill_frame(&mut plows, &mut snowmen);
        engine.fill_snowballs(&mut snowballs);
        assert_eq!(snowmen.len(), 1);
        assert_eq!(snowmen[0].visible_tiers, 2);
        assert!(
            snowmen[0].tier_offsets_y[0] > 0.0,
            "remaining upper tier should be lifted at impact before dropping under gravity"
        );
        assert_eq!(snowballs.len(), 1);
        let ball_x0 = snowballs[0].x;

        let mut peak_lean = 0.0_f32;
        let mut saw_drop_settle = false;
        let mut saw_landing_squash = false;
        let mut saw_bounce = false;
        let mut prev_vy_up = true;
        let mut prev_y = snowballs[0].y;
        for _ in 0..60 {
            engine.step_toys(1.0 / 60.0, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            engine.fill_frame(&mut plows, &mut snowmen);
            engine.fill_snowballs(&mut snowballs);
            peak_lean = peak_lean.max(snowmen[0].lean_rad);
            if snowmen[0].tier_offsets_y[0] == 0.0 {
                saw_drop_settle = true;
                if snowmen[0].squash > 0.02 {
                    saw_landing_squash = true;
                }
            }
            if let Some(b) = snowballs.first() {
                let going_up = b.y < prev_y;
                if !prev_vy_up && going_up {
                    saw_bounce = true;
                }
                prev_vy_up = going_up;
                prev_y = b.y;
                assert!(b.y <= b.baseline_y);
            }
        }
        assert!(
            peak_lean > 0.05,
            "expected snowman to lean right in swipe direction, got peak_lean={peak_lean}"
        );
        assert!(saw_drop_settle, "expected remaining tier to drop to 0.0");
        assert!(
            saw_landing_squash,
            "expected positive landing squash on tier settle"
        );
        assert!(saw_bounce, "expected launched loose snowball to bounce");
        assert!(
            snowballs[0].x > ball_x0,
            "expected loose snowball to travel rightward in swipe direction"
        );
        // Lean should spring back toward upright over additional time.
        for _ in 0..90 {
            engine.step_toys(1.0 / 60.0, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert!(snowmen[0].lean_rad.abs() < peak_lean * 0.35);
    }

    #[test]
    fn cursor_proximity_makes_snowman_look_and_wave_without_knocking_or_emitting_spray() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0xA407_13E0);
        let s = span(131, 0, 600, 1000);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();

        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        let mx = snowmen[0].x.round() as i32;
        let my = snowmen[0].baseline_y as i32 - 24;
        spray.clear();

        // Cursor on the left side -> snowman looks left and waves without losing tiers or spraying.
        for _ in 0..8 {
            assert!(engine.apply_cursor_proximity(
                Some(CursorSample {
                    x: mx - 40,
                    y: my,
                    active: true,
                }),
                None,
            ));
            engine.step_toys(1.0 / 60.0, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen[0].visible_tiers, 3);
        assert!(spray.is_empty());
        assert!(snowmen[0].wave_strength > 0.2);
        assert!(snowmen[0].look_x < -0.2);

        // Cursor moves to the right side -> gaze shifts right.
        for _ in 0..16 {
            assert!(engine.apply_cursor_proximity(
                Some(CursorSample {
                    x: mx + 40,
                    y: my,
                    active: true,
                }),
                None,
            ));
            engine.step_toys(1.0 / 60.0, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert!(snowmen[0].look_x > 0.2);
    }

    #[test]
    fn idle_snowman_winds_up_and_tosses_playful_snowball() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0x7055_BA11);
        let s = span(132, 0, 800, 1000);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();
        let mut snowballs = Vec::new();

        // Advance until Idle begins.
        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            engine.fill_frame(&mut plows, &mut snowmen);
            if snowmen.first().is_some_and(|m| m.pose == SnowmanPose::Idle) {
                break;
            }
        }
        let man = snowmen[0];
        assert_eq!(man.pose, SnowmanPose::Idle);

        let mut spawned_ball = None;
        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            engine.fill_snowballs(&mut snowballs);
            if let Some(&b) = snowballs.first() {
                spawned_ball = Some(b);
                break;
            }
        }
        let first = spawned_ball.expect("expected idle snowman to toss a playful snowball");
        let dir = match man.facing {
            Facing::Right => 1.0_f32,
            Facing::Left => -1.0_f32,
        };
        for _ in 0..15 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_snowballs(&mut snowballs);
        assert_eq!(snowballs.len(), 1);
        assert!(
            (snowballs[0].x - first.x) * dir > 5.0,
            "expected tossed snowball to travel along snowman facing direction"
        );
    }

    #[test]
    fn snowplow_brakes_smoothly_greets_snowman_and_scoops_loose_snowballs() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0xB4A4_E500);
        let s = span(133, 0, 800, 1000);
        let mut spray = Vec::new();
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();
        let mut snowballs = Vec::new();

        // Spawn snowman and reach Idle, then wait until it tosses and the snowball settles on ground.
        engine.trigger_snowman_now(s, &mut rng);
        for _ in 0..160 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            engine.fill_snowballs(&mut snowballs);
            if let Some(b) = snowballs.first()
                && b.y >= b.baseline_y - b.radius - 0.5
            {
                break;
            }
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        let man = snowmen[0];
        let ball_before = snowballs[0];
        // Approach from the side where the tossed snowball sits (matching man.facing).
        let approach_facing = match man.facing {
            Facing::Right => Facing::Left,
            Facing::Left => Facing::Right,
        };
        engine.trigger_snowplow_for_test(s, approach_facing);

        let mut prev_x: Option<f32> = None;
        let mut cruise_step = 0.0_f32;
        let mut min_approach_step = f32::MAX;
        let mut saw_greeting_wave = false;
        let mut saw_scooped_ball_rise = false;
        let mut saw_turnaround = false;

        for _ in 0..700 {
            engine.step_toys(0.02, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            engine.fill_frame(&mut plows, &mut snowmen);
            engine.fill_snowballs(&mut snowballs);

            if let Some(b) = snowballs.first()
                && b.y < ball_before.y - 4.0
            {
                saw_scooped_ball_rise = true;
            }

            if let Some(p) = plows.first() {
                if p.facing != approach_facing {
                    saw_turnaround = true;
                    if snowmen[0].wave_strength > 0.2 {
                        saw_greeting_wave = true;
                    }
                    break;
                }
                if let Some(px) = prev_x {
                    let step = (p.x - px).abs();
                    if step > 0.0 {
                        let dist_to_buf = (p.x - man.x).abs() - PLOW_SNOWMAN_BUFFER_PX;
                        if dist_to_buf > 50.0 {
                            cruise_step = cruise_step.max(step);
                        } else if dist_to_buf > 1.0 {
                            min_approach_step = min_approach_step.min(step);
                        }
                    }
                }
                prev_x = Some(p.x);
            }
        }

        assert!(saw_turnaround, "expected snowplow to stop and turn around");
        assert!(
            min_approach_step < cruise_step * 0.75,
            "expected plow speed to brake smoothly near snowman: cruise={cruise_step}, min_approach={min_approach_step}"
        );
        assert!(
            saw_greeting_wave,
            "expected snowman to wave on snowplow turnaround greeting"
        );
        assert!(
            saw_scooped_ball_rise,
            "expected plowing blade to scoop grounded loose snowball upward"
        );
    }

    #[test]
    fn multiple_snowmen_build_without_overlap_and_recycle_at_cap() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0x5A0_4444);
        let s = span(80, 0, 1920, 1032);
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();
        let mut spray = Vec::new();

        for expected_count in 1..=super::MAX_SNOWMEN {
            engine.trigger_snowman_across_spans(&[s], &mut rng);
            engine.fill_frame(&mut plows, &mut snowmen);
            assert_eq!(snowmen.len(), expected_count);
        }

        // Let all 4 finish rolling/stacking to their resting targets and verify spacing.
        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen.len(), super::MAX_SNOWMEN);
        for i in 0..snowmen.len() {
            for j in (i + 1)..snowmen.len() {
                let dx = (snowmen[i].x - snowmen[j].x).abs();
                assert!(
                    dx >= super::SNOWMAN_MIN_SEPARATION_PX - 1.0,
                    "expected snowmen {i} and {j} separated by at least {}, got dx={dx}",
                    super::SNOWMAN_MIN_SEPARATION_PX
                );
            }
        }

        // Building one more caps active snowmen at MAX_SNOWMEN by recycling the oldest.
        let oldest_x = snowmen[0].x;
        engine.trigger_snowman_across_spans(&[s], &mut rng);
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen.len(), super::MAX_SNOWMEN);
        assert!(
            snowmen.iter().all(|m| (m.x - oldest_x).abs() > 1e-3),
            "expected oldest snowman at x={oldest_x} to be retired when exceeding cap"
        );

        // Step new snowman to full 3 tiers, then swipe only the first live snowman.
        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        let target_x = snowmen[0].x.round() as i32;
        let hit_y = (snowmen[0].baseline_y - 18.0).round() as i32;
        assert!(engine.apply_cursor_knock_with_dt(
            Some(CursorSample {
                x: target_x + 28,
                y: hit_y,
                active: true,
            }),
            Some(CursorSample {
                x: target_x - 28,
                y: hit_y,
                active: true,
            }),
            1.0 / 60.0,
            &mut rng,
            &mut spray,
        ));
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen.len(), super::MAX_SNOWMEN);
        assert_eq!(snowmen[0].visible_tiers, 2);
        assert!(
            snowmen[1..].iter().all(|m| m.visible_tiers == 3),
            "non-struck snowmen must remain untouched at 3 tiers"
        );
    }

    #[test]
    fn snowplow_brakes_greets_and_reverses_at_nearest_of_multiple_snowmen() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0x5A0_2222);
        let s = span(81, 0, 800, 1032);
        let mut plows = Vec::new();
        let mut snowmen = Vec::new();
        let mut spray = Vec::new();

        engine.trigger_snowman_across_spans(&[s], &mut rng);
        engine.trigger_snowman_across_spans(&[s], &mut rng);
        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        engine.fill_frame(&mut plows, &mut snowmen);
        assert_eq!(snowmen.len(), 2);

        let leftmost_idx = if snowmen[0].x <= snowmen[1].x { 0 } else { 1 };
        let leftmost_x = snowmen[leftmost_idx].x;
        let buffer = super::PLOW_SNOWMAN_BUFFER_PX;
        engine.trigger_snowplow_for_test(s, Facing::Right);

        let mut saw_turnaround = false;
        let mut greeted = false;
        for _ in 0..700 {
            engine.step_toys(0.02, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
            engine.fill_frame(&mut plows, &mut snowmen);
            if let Some(p) = plows.first() {
                if p.facing == Facing::Left {
                    saw_turnaround = true;
                    assert!(
                        (p.x - (leftmost_x - buffer)).abs() <= 0.5,
                        "expected plow to stop at leftmost snowman buffer ({}), got x={}",
                        leftmost_x - buffer,
                        p.x
                    );
                    greeted = snowmen[leftmost_idx].wave_strength > 0.2;
                    break;
                }
                assert!(
                    p.x <= leftmost_x - buffer + 0.5,
                    "plow crossed nearest snowman buffer: plow.x={}, limit={}",
                    p.x,
                    leftmost_x - buffer
                );
            }
        }
        assert!(
            saw_turnaround,
            "expected plow to reverse before leftmost snowman"
        );
        assert!(
            greeted,
            "expected nearest snowman to wave at arriving snowplow"
        );
    }

    #[test]
    fn cursor_sweep_bats_loose_snowball_and_emits_spray() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0xB477_1001);
        engine.snowman_cooldown = 12.5;
        engine.push_snowball(SnowballAgent {
            x: 240.0,
            y: 1020.0,
            vx: 0.0,
            vy: 0.0,
            radius: 6.0,
            baseline_y: 1032.0,
            clip_x0: 0,
            clip_x1: 800,
            ui_scale: 1.0,
            spin_rad: 0.0,
            spin_vel: 0.0,
            squash: 0.0,
            squash_vel: 0.0,
            ttl: 2.0,
        });

        let mut spray = Vec::new();
        let batted = engine.apply_cursor_knock_with_dt(
            Some(CursorSample {
                x: 260,
                y: 1020,
                active: true,
            }),
            Some(CursorSample {
                x: 220,
                y: 1022,
                active: true,
            }),
            1.0 / 60.0,
            &mut rng,
            &mut spray,
        );
        assert!(batted, "expected brisk sweep to bat the loose snowball");
        assert_eq!(engine.snowballs.len(), 1);
        let ball = &engine.snowballs[0];
        assert!(
            ball.vx > 80.0,
            "expected batted snowball rightward impulse, got vx={}",
            ball.vx
        );
        assert!(
            ball.vy < -50.0,
            "expected batted snowball upward loft, got vy={}",
            ball.vy
        );
        assert!(ball.spin_vel.abs() > 1.0, "expected batted snowball spin");
        assert!(
            !spray.is_empty(),
            "expected batting a snowball to emit snow spray puffs"
        );
        assert!(
            (engine.snowman_cooldown - 12.5).abs() < 1e-4,
            "batting a loose snowball alone must not reset snowman_cooldown"
        );
    }

    #[test]
    fn loose_snowball_hitting_snowman_triggers_wobble_bounce_and_wave() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0x5B01_2002);
        let s = span(82, 0, 800, 1032);
        let mut spray = Vec::new();
        engine.trigger_snowman_across_spans(&[s], &mut rng);
        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        spray.clear();

        let sm_x = engine.snowmen[0].x;
        let sm_y = engine.snowmen[0].baseline_y - 18.0;
        engine.push_snowball(SnowballAgent {
            x: sm_x - 32.0,
            y: sm_y,
            vx: 280.0,
            vy: -10.0,
            radius: 5.5,
            baseline_y: 1032.0,
            clip_x0: 0,
            clip_x1: 800,
            ui_scale: 1.0,
            spin_rad: 0.0,
            spin_vel: 5.0,
            squash: 0.0,
            squash_vel: 0.0,
            ttl: 3.1,
        });

        for _ in 0..12 {
            engine.step_toys(0.02, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        let ball = &engine.snowballs[0];
        assert!(
            ball.vx < 0.0,
            "expected snowball to rebound off snowman, got vx={}",
            ball.vx
        );
        let sm = &engine.snowmen[0];
        assert!(
            sm.lean_rad.abs() > 0.01 || sm.lean_vel.abs() > 0.05,
            "expected snowman to wobble on snowball impact"
        );
        assert!(
            sm.squash.abs() > 0.005 || sm.squash_vel.abs() > 0.05,
            "expected snowman to squash-bounce on snowball impact"
        );
        assert!(
            sm.wave_timer > 0.5,
            "expected snowman to wave after snowball impact, got {}",
            sm.wave_timer
        );
        assert!(
            !spray.is_empty(),
            "expected snowball-snowman impact to emit powder puffs"
        );
    }

    #[test]
    fn gentle_cursor_petting_adds_elastic_squash_bounce_and_wave() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0x9E77_3003);
        let s = span(83, 0, 800, 1032);
        let mut spray = Vec::new();
        engine.trigger_snowman_across_spans(&[s], &mut rng);
        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }

        let sm_x = engine.snowmen[0].x.round() as i32;
        let head_y = (engine.snowmen[0].baseline_y - 45.0).round() as i32;
        let before_tiers = engine.snowmen[0].visible_tiers;
        let reacted = engine.apply_cursor_proximity(
            Some(CursorSample {
                x: sm_x + 4,
                y: head_y,
                active: true,
            }),
            Some(CursorSample {
                x: sm_x - 4,
                y: head_y,
                active: true,
            }),
        );
        assert!(reacted);
        assert_eq!(engine.snowmen[0].visible_tiers, before_tiers);
        assert!(
            engine.snowmen[0].squash_vel > 0.3,
            "expected gentle petting to trigger elastic squash bounce, got {}",
            engine.snowmen[0].squash_vel
        );
        assert!(
            engine.snowmen[0].wave_timer >= 1.0,
            "expected gentle petting to extend wave timer, got {}",
            engine.snowmen[0].wave_timer
        );
    }

    #[test]
    fn stationary_cursor_hover_over_snowman_does_not_stack_squash_jitter() {
        let mut engine = ToysEngine::new();
        let mut rng = SplitMix64::new(0x40FE_4004);
        let s = span(84, 0, 800, 1032);
        let mut spray = Vec::new();
        engine.trigger_snowman_across_spans(&[s], &mut rng);
        for _ in 0..80 {
            engine.step_toys(0.05, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }

        let sm_x = engine.snowmen[0].x.round() as i32;
        let torso_y = (engine.snowmen[0].baseline_y - 26.0).round() as i32;
        let hover = Some(CursorSample {
            x: sm_x,
            y: torso_y,
            active: true,
        });
        for _ in 0..30 {
            assert!(engine.apply_cursor_proximity(hover, hover));
            engine.step_toys(1.0 / 60.0, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        }
        assert!(
            engine.snowmen[0].squash.abs() < 0.02,
            "expected stationary hover not to squash snowman, got {}",
            engine.snowmen[0].squash
        );
        assert!(
            engine.snowmen[0].squash_vel.abs() < 0.05,
            "expected stationary hover not to stack squash_vel, got {}",
            engine.snowmen[0].squash_vel
        );

        // Gentle cursor motion across torso triggers a single soft bounded bounce.
        let prev = Some(CursorSample {
            x: sm_x - 3,
            y: torso_y,
            active: true,
        });
        let next = Some(CursorSample {
            x: sm_x + 3,
            y: torso_y,
            active: true,
        });
        assert!(engine.apply_cursor_proximity(next, prev));
        engine.step_toys(1.0 / 60.0, &[s], &[0], |_, _, _| 0, &mut rng, &mut spray);
        assert!(engine.snowmen[0].squash.abs() < 0.14);
    }
}
