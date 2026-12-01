//! Window Frost desktop entry point.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use wf_core::{AppConfig, Command, CursorSource, Frame, HostAction, Rect, SceneSource};
use wf_render::SoftwareRasterizer;
use wf_sim::Simulation;
use wf_win32::{
    ConfigStore, DesktopTracker, OverlayPresenter, PowerState, SettingsWindow, SingleInstanceGuard,
    StartupEntry, TrayCommand, TrayHost, UpdateCheckEvent, UpdateCheckKind, UpdateCheckOutcome,
    UpdateChecker, UpdateInstallOutcome, UpdateInstaller, UpdatePrompt, UpdatePromptOutcome,
    Win32CursorSource,
};

const SIM_DT_SECS: f32 = 1.0 / 60.0;
const SIM_TICK_INTERVAL: Duration = Duration::from_nanos(16_666_667);
const PRESENT_INTERVAL: Duration = Duration::from_millis(16);
const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(16);
const PAUSED_WAIT_INTERVAL: Duration = Duration::from_millis(250);
const CONFIG_SAVE_DEBOUNCE: Duration = Duration::from_millis(500);
const CONFIG_RETRY_INTERVAL: Duration = Duration::from_secs(5);
const POWER_POLL_INTERVAL: Duration = Duration::from_secs(5);
const AUTO_UPDATE_INITIAL_DELAY: Duration = Duration::from_secs(2);
const AUTO_UPDATE_POLL_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_CATCHUP: Duration = Duration::from_millis(100);
const MAX_CONSECUTIVE_PRESENT_ERRORS: u32 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunMode {
    Running,
    Paused,
    Resuming,
}

trait OverlaySurface {
    fn sync_monitors(&mut self, monitors: &[Rect]) -> Result<(), String>;
    fn render_and_present(&mut self, frame: Frame<'_>) -> Result<(), String>;
    fn invalidate_all(&mut self);
    fn set_visible(&mut self, visible: bool);
}

struct Win32Surface<'a> {
    presenter: &'a mut OverlayPresenter,
    rasterizer: &'a mut SoftwareRasterizer,
}

impl OverlaySurface for Win32Surface<'_> {
    fn sync_monitors(&mut self, monitors: &[Rect]) -> Result<(), String> {
        self.presenter
            .sync_monitors(monitors)
            .map_err(|e| e.to_string())
    }

    fn render_and_present(&mut self, frame: Frame<'_>) -> Result<(), String> {
        self.presenter
            .render_and_present(self.rasterizer, frame)
            .map_err(|e| e.to_string())
    }

    fn invalidate_all(&mut self) {
        self.presenter.invalidate_all();
    }

    fn set_visible(&mut self, visible: bool) {
        self.presenter.set_visible(visible);
    }
}

/// Debounces configuration persistence across continuous UI edits.
#[derive(Debug, Clone, Default)]
struct ConfigSaver {
    dirty_since: Option<Instant>,
    next_retry_at: Option<Instant>,
}

impl ConfigSaver {
    const fn new() -> Self {
        Self {
            dirty_since: None,
            next_retry_at: None,
        }
    }

    /// Marks configuration dirty, resetting the 500ms debounce window from `now`.
    fn mark_dirty(&mut self, now: Instant) {
        self.dirty_since = Some(now);
        self.next_retry_at = None;
    }

    /// Invokes `save` when debounce and retry backoff have elapsed; clears dirty only on `Ok(())`.
    fn flush_if_due<E: std::fmt::Display>(
        &mut self,
        now: Instant,
        save: impl FnOnce() -> Result<(), E>,
    ) -> bool {
        let Some(since) = self.dirty_since else {
            return false;
        };
        if now.saturating_duration_since(since) < CONFIG_SAVE_DEBOUNCE {
            return false;
        }
        if self.next_retry_at.is_some_and(|retry| now < retry) {
            return false;
        }
        match save() {
            Ok(()) => {
                self.dirty_since = None;
                self.next_retry_at = None;
                true
            }
            Err(err) => {
                eprintln!("window-frost: failed to save config: {err}");
                self.next_retry_at = Some(now + CONFIG_RETRY_INTERVAL);
                false
            }
        }
    }

    /// Invokes `save` immediately when dirty; clears dirty only on `Ok(())`.
    fn flush_now<E: std::fmt::Display>(&mut self, save: impl FnOnce() -> Result<(), E>) -> bool {
        if self.dirty_since.is_none() {
            return false;
        }
        match save() {
            Ok(()) => {
                self.dirty_since = None;
                self.next_retry_at = None;
                true
            }
            Err(err) => {
                eprintln!("window-frost: failed to save config: {err}");
                false
            }
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty_since.is_some()
    }

    fn next_flush_deadline(&self, fallback: Instant) -> Instant {
        match self.dirty_since {
            Some(since) => {
                let debounce_at = since + CONFIG_SAVE_DEBOUNCE;
                let due_at = match self.next_retry_at {
                    Some(retry) => debounce_at.max(retry),
                    None => debounce_at,
                };
                fallback.min(due_at)
            }
            None => fallback,
        }
    }
}

/// Scales the base 60 FPS present interval by `1.0 / clamp(fps_scale, 0.25..=1.0)`.
fn effective_present_interval(fps_scale: f32) -> Duration {
    let scale = if fps_scale.is_finite() {
        fps_scale.clamp(0.25, 1.0)
    } else {
        1.0
    };
    if (scale - 1.0).abs() <= f32::EPSILON {
        PRESENT_INTERVAL
    } else {
        PRESENT_INTERVAL.div_f32(scale)
    }
}

#[derive(Debug, Clone)]
struct FramePacer {
    last_tick: Instant,
    accumulator: Duration,
    last_snapshot: Instant,
    last_present: Instant,
    sim_interval: Duration,
    snapshot_interval: Duration,
    present_interval: Duration,
    has_unpresented_update: bool,
}

impl FramePacer {
    fn new(now: Instant) -> Self {
        Self {
            last_tick: now,
            accumulator: Duration::ZERO,
            last_snapshot: now,
            last_present: now,
            sim_interval: SIM_TICK_INTERVAL,
            snapshot_interval: SNAPSHOT_INTERVAL,
            present_interval: PRESENT_INTERVAL,
            has_unpresented_update: false,
        }
    }

    fn set_present_interval(&mut self, interval: Duration) {
        self.present_interval = interval;
    }

    /// Scales simulation, snapshot, and presentation intervals for power throttling.
    pub fn set_throttle_scale(&mut self, fps_scale: f32) {
        self.set_present_interval(effective_present_interval(fps_scale));
        if fps_scale.is_finite() && fps_scale > 0.0 {
            if fps_scale >= 1.0 {
                self.sim_interval = SIM_TICK_INTERVAL;
                self.snapshot_interval = SNAPSHOT_INTERVAL;
            } else {
                self.sim_interval = Duration::from_secs_f32(
                    (SIM_TICK_INTERVAL.as_secs_f32() / fps_scale)
                        .clamp(SIM_TICK_INTERVAL.as_secs_f32(), 0.050),
                )
                .clamp(SIM_TICK_INTERVAL, Duration::from_millis(50));
                self.snapshot_interval = Duration::from_secs_f32(
                    (SNAPSHOT_INTERVAL.as_secs_f32() / fps_scale)
                        .clamp(SNAPSHOT_INTERVAL.as_secs_f32(), 0.100),
                )
                .clamp(SNAPSHOT_INTERVAL, Duration::from_millis(100));
            }
        } else {
            self.sim_interval = SIM_TICK_INTERVAL;
            self.snapshot_interval = SNAPSHOT_INTERVAL;
        }
    }

    fn sim_dt_secs(&self) -> f32 {
        if self.sim_interval == SIM_TICK_INTERVAL {
            SIM_DT_SECS
        } else {
            self.sim_interval.as_secs_f32().clamp(SIM_DT_SECS, 0.05)
        }
    }

    fn mark_dirty(&mut self) {
        self.has_unpresented_update = true;
    }

    fn reset_after_pause_or_menu(&mut self, now: Instant) {
        self.last_tick = now;
        self.accumulator = Duration::ZERO;
        self.last_snapshot = now;
        self.last_present = now;
        self.has_unpresented_update = false;
    }

    fn advance_clock(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.last_tick);
        self.last_tick = now;
        self.accumulator = (self.accumulator + elapsed).min(MAX_CATCHUP);
    }

    fn due_snapshot(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_snapshot) >= self.snapshot_interval
    }

    fn snapshot_dt_secs(&self, now: Instant) -> f32 {
        let elapsed = now
            .saturating_duration_since(self.last_snapshot)
            .as_secs_f32();
        if elapsed.is_finite() && elapsed > 0.0 {
            elapsed.clamp(0.005, 0.25)
        } else {
            self.snapshot_interval.as_secs_f32().clamp(0.005, 0.25)
        }
    }

    fn mark_snapshot(&mut self, now: Instant, updated: bool) {
        self.last_snapshot = now;
        if updated {
            self.has_unpresented_update = true;
        }
    }

    fn pop_sim_step(&mut self) -> bool {
        if self.accumulator >= self.sim_interval {
            self.accumulator -= self.sim_interval;
            self.has_unpresented_update = true;
            true
        } else {
            false
        }
    }

    fn due_present(&self, now: Instant) -> bool {
        self.has_unpresented_update
            && now.saturating_duration_since(self.last_present) >= self.present_interval
    }

    fn mark_presented(&mut self, now: Instant) {
        self.last_present = now;
        self.has_unpresented_update = false;
    }

    fn next_deadline(&self, now: Instant) -> Instant {
        let next_sim = now + self.sim_interval.saturating_sub(self.accumulator);
        let next_snapshot = self.last_snapshot + self.snapshot_interval;
        let mut deadline = next_sim.min(next_snapshot);
        if self.has_unpresented_update {
            deadline = deadline.min(self.last_present + self.present_interval);
        }
        deadline
    }
}

fn pace_after_commands(pacer: &mut FramePacer, had_activity: bool, now: Instant) {
    if had_activity {
        pacer.reset_after_pause_or_menu(now);
    } else {
        pacer.advance_clock(now);
    }
}

/// Normalizes a reported OS DPI scale factor into the supported `1.0..=2.5` range.
fn sanitize_display_scale(raw_scale: f32) -> f32 {
    if raw_scale.is_finite() && raw_scale > 0.0 {
        raw_scale.clamp(1.0, 2.5)
    } else {
        1.0
    }
}

/// Returns the active display scale reported by the Windows DPI query.
fn effective_display_scale() -> f32 {
    sanitize_display_scale(wf_win32::primary_display_scale())
}

fn collect_monitor_scales(monitors: &[Rect]) -> Vec<(Rect, f32)> {
    monitors
        .iter()
        .copied()
        .filter(|m| !m.is_empty())
        .map(|m| {
            (
                m,
                sanitize_display_scale(wf_win32::display_scale_for_rect(m)),
            )
        })
        .collect()
}

fn sync_display_scales(sim: &mut Simulation, monitors: &[Rect]) {
    sim.set_display_scale(effective_display_scale());
    sim.set_monitor_scales(collect_monitor_scales(monitors));
}

fn mark_tray_display_changed(display: &mut DisplaySyncState, requested: &mut bool) {
    display.pending_display_dirty = true;
    *requested = true;
}

#[derive(Debug, Clone, Default)]
struct DisplaySyncState {
    last_monitors: Vec<Rect>,
    pending_display_dirty: bool,
    consecutive_errors: u32,
}

fn handle_display_change<S: SceneSource, O: OverlaySurface>(
    tracker: &mut S,
    sim: &mut Simulation,
    surface: &mut O,
    display: &mut DisplaySyncState,
    mode: RunMode,
) -> Result<(), String> {
    let Ok(fresh) = tracker.snapshot() else {
        display.pending_display_dirty = true;
        return Ok(());
    };

    let layout_changed = fresh.monitors != display.last_monitors;
    let needs_rebuild = layout_changed || display.pending_display_dirty;
    display.last_monitors = fresh.monitors.clone();
    if needs_rebuild {
        sync_display_scales(sim, &display.last_monitors);
    }
    sim.apply_scene(fresh);

    if !needs_rebuild {
        display.pending_display_dirty = false;
        return Ok(());
    }

    surface.invalidate_all();
    if mode == RunMode::Running {
        let rebuilt = sync_and_present_with_recovery(
            surface,
            &display.last_monitors,
            sim.frame(),
            &mut display.consecutive_errors,
        )?;
        display.pending_display_dirty = !rebuilt;
    } else {
        display.pending_display_dirty = false;
    }
    Ok(())
}

fn apply_display_event<S: SceneSource, O: OverlaySurface>(
    tracker: &mut S,
    sim: &mut Simulation,
    surface: &mut O,
    display: &mut DisplaySyncState,
    mode: RunMode,
) -> Result<(), String> {
    if mode == RunMode::Resuming {
        // try_complete_resume owns the single fresh snapshot for this tick.
        display.pending_display_dirty = true;
        return Ok(());
    }
    handle_display_change(tracker, sim, surface, display, mode)
}

fn run_scheduled_snapshot<S: SceneSource, O: OverlaySurface>(
    tracker: &mut S,
    sim: &mut Simulation,
    surface: &mut O,
    display: &mut DisplaySyncState,
    pacer: &mut FramePacer,
    had_activity: bool,
    now: Instant,
) -> Result<(), String> {
    pace_after_commands(pacer, had_activity, now);
    if !pacer.due_snapshot(now) {
        return Ok(());
    }
    if display.pending_display_dirty {
        handle_display_change(tracker, sim, surface, display, RunMode::Running)?;
        pacer.mark_snapshot(now, !display.pending_display_dirty);
    } else {
        match tracker.snapshot() {
            Ok(scene) => {
                let snapshot_dt = pacer.snapshot_dt_secs(now);
                let layout_changed = scene.monitors != display.last_monitors;
                display.last_monitors = scene.monitors.clone();
                if layout_changed {
                    sync_display_scales(sim, &display.last_monitors);
                }
                sim.apply_scene_with_dt(scene, snapshot_dt);
                if layout_changed {
                    surface.invalidate_all();
                }
                pacer.mark_snapshot(now, true);
            }
            Err(_) => {
                // Retain last good scene on transient incomplete z-order walk.
                pacer.mark_snapshot(now, false);
            }
        }
    }
    Ok(())
}

fn sync_and_present_with_recovery<O: OverlaySurface>(
    surface: &mut O,
    desired_monitors: &[Rect],
    frame: Frame<'_>,
    consecutive_errors: &mut u32,
) -> Result<bool, String> {
    if desired_monitors.is_empty() {
        // Intentional fullscreen suppression: tear down overlays cleanly with no upload.
        return match surface.sync_monitors(&[]) {
            Ok(()) => {
                *consecutive_errors = 0;
                Ok(true)
            }
            Err(err) => {
                *consecutive_errors += 1;
                surface.invalidate_all();
                if *consecutive_errors >= MAX_CONSECUTIVE_PRESENT_ERRORS {
                    Err(err)
                } else {
                    Ok(false)
                }
            }
        };
    }

    if let Err(err) = surface.sync_monitors(desired_monitors) {
        *consecutive_errors += 1;
        surface.invalidate_all();
        return if *consecutive_errors >= MAX_CONSECUTIVE_PRESENT_ERRORS {
            Err(err)
        } else {
            Ok(false)
        };
    }

    match surface.render_and_present(frame) {
        Ok(()) => {
            *consecutive_errors = 0;
            Ok(true)
        }
        Err(err) => {
            *consecutive_errors += 1;
            surface.invalidate_all();
            if *consecutive_errors >= MAX_CONSECUTIVE_PRESENT_ERRORS {
                Err(err)
            } else {
                Ok(false)
            }
        }
    }
}

fn try_complete_resume<S: SceneSource, O: OverlaySurface>(
    tracker: &mut S,
    sim: &mut Simulation,
    surface: &mut O,
    display: &mut DisplaySyncState,
) -> Result<bool, String> {
    let Ok(fresh) = tracker.snapshot() else {
        return Ok(false);
    };
    let layout_changed = fresh.monitors != display.last_monitors;
    let monitors = fresh.monitors.clone();
    if layout_changed || display.pending_display_dirty {
        sync_display_scales(sim, &monitors);
    }
    sim.apply_scene(fresh);

    if display.pending_display_dirty || layout_changed {
        surface.invalidate_all();
    }

    let uploaded = sync_and_present_with_recovery(
        surface,
        &monitors,
        sim.frame(),
        &mut display.consecutive_errors,
    )?;
    if !uploaded {
        display.pending_display_dirty = true;
        sim.set_paused(true);
        surface.set_visible(false);
        return Ok(false);
    }

    display.pending_display_dirty = false;
    display.last_monitors = monitors;
    sim.set_paused(false);
    surface.set_visible(true);
    Ok(true)
}

trait CommandHost {
    fn sync_tray(&mut self, cfg: AppConfig);
    fn set_tray_paused(&mut self, paused: bool);
    fn sync_settings(&mut self, cfg: AppConfig, paused: bool);
    fn show_settings(&mut self);
    fn open_release_page(&mut self) -> Result<(), String>;
    fn notify_release_page_error(&mut self, err: &str);
    fn request_update_check(&mut self, kind: UpdateCheckKind);
    fn show_update_install_prompt(&mut self, tag: &str) -> bool;
    fn show_update_error_prompt(&mut self, tag: &str, err: &str) -> bool;
    fn start_update_install(&mut self, tag: &str) -> bool;
    fn set_tray_available_update(&mut self, tag: Option<&str>);
    fn show_tray_notification(&mut self, title: &str, body: &str, open_releases_on_click: bool);
    fn set_startup_enabled(&mut self, enabled: bool) -> Result<(), String>;
    fn sample_power(&mut self) -> PowerState;
}

struct Win32CommandHost<'a> {
    tray: &'a mut TrayHost,
    settings: &'a mut SettingsWindow,
    update_checker: &'a mut UpdateChecker,
    update_prompt: &'a mut UpdatePrompt,
    update_installer: &'a mut UpdateInstaller,
    exe_path: Option<&'a Path>,
}

impl CommandHost for Win32CommandHost<'_> {
    fn sync_tray(&mut self, cfg: AppConfig) {
        self.tray.sync_config(cfg);
    }

    fn set_tray_paused(&mut self, paused: bool) {
        self.tray.set_paused(paused);
    }

    fn sync_settings(&mut self, cfg: AppConfig, paused: bool) {
        self.settings.sync_config(cfg, paused);
    }

    fn show_settings(&mut self) {
        self.settings.show();
    }

    fn open_release_page(&mut self) -> Result<(), String> {
        wf_win32::open_release_page().map_err(|e| e.to_string())
    }

    fn notify_release_page_error(&mut self, err: &str) {
        wf_win32::show_release_page_error(
            self.settings.dialog_hwnd_raw(),
            wf_core::config::RELEASES_LATEST_URL,
            err,
        );
    }

    fn request_update_check(&mut self, kind: UpdateCheckKind) {
        let _ = self.update_checker.start_check(kind);
    }

    fn show_update_install_prompt(&mut self, tag: &str) -> bool {
        self.update_prompt
            .show_install_prompt(tag, wf_core::APP_VERSION)
    }

    fn show_update_error_prompt(&mut self, tag: &str, err: &str) -> bool {
        self.update_prompt.show_error_fallback_prompt(tag, err)
    }

    fn start_update_install(&mut self, tag: &str) -> bool {
        let Some(exe) = self.exe_path else {
            return false;
        };
        self.update_installer
            .start_install(tag.to_string(), exe.to_path_buf())
    }

    fn set_tray_available_update(&mut self, tag: Option<&str>) {
        self.tray.set_available_update(tag);
    }

    fn show_tray_notification(&mut self, title: &str, body: &str, open_releases_on_click: bool) {
        self.tray
            .show_notification(title, body, open_releases_on_click);
    }

    fn set_startup_enabled(&mut self, enabled: bool) -> Result<(), String> {
        if let Some(path) = self.exe_path {
            StartupEntry::new()
                .set_enabled(path, enabled)
                .map_err(|e| e.to_string())
        } else {
            Err("executable path unavailable".to_string())
        }
    }

    fn sample_power(&mut self) -> PowerState {
        wf_win32::sample_power_state()
    }
}

struct UpdatePollState {
    next_auto_check_at: Instant,
    notified_tag: Option<String>,
}

impl UpdatePollState {
    fn new(now: Instant) -> Self {
        Self {
            next_auto_check_at: now + AUTO_UPDATE_INITIAL_DELAY,
            notified_tag: None,
        }
    }

    fn due_auto_check(&self, now: Instant, enabled: bool) -> bool {
        enabled && now >= self.next_auto_check_at
    }

    fn mark_auto_check_started(&mut self, now: Instant) {
        self.next_auto_check_at = now + AUTO_UPDATE_POLL_INTERVAL;
    }
}

fn handle_update_check_event<H: CommandHost>(
    event: UpdateCheckEvent,
    update_state: &mut UpdatePollState,
    host: &mut H,
) {
    match event.outcome {
        UpdateCheckOutcome::UpdateAvailable { tag } => {
            host.set_tray_available_update(Some(&tag));
            let should_notify = event.kind == UpdateCheckKind::Manual
                || update_state.notified_tag.as_deref() != Some(tag.as_str());
            if should_notify {
                let body = format!(
                    "Version {tag} is available (installed: v{}). Confirm the prompt or click to open GitHub Releases.",
                    wf_core::APP_VERSION
                );
                let _ = host.show_update_install_prompt(&tag);
                host.show_tray_notification("Window Frost Update Available", &body, true);
                update_state.notified_tag = Some(tag);
            }
        }
        UpdateCheckOutcome::UpToDate => {
            host.set_tray_available_update(None);
            if event.kind == UpdateCheckKind::Manual {
                let body = format!(
                    "You are running the latest version (v{}).",
                    wf_core::APP_VERSION
                );
                host.show_tray_notification("Window Frost is Up to Date", &body, false);
            }
        }
        UpdateCheckOutcome::Failed(err) => {
            if event.kind == UpdateCheckKind::Manual {
                let body = format!("Could not check GitHub Releases ({err}).");
                host.show_tray_notification("Update Check Failed", &body, false);
            }
        }
    }
}

fn handle_update_prompt_outcome<H: CommandHost>(outcome: UpdatePromptOutcome, host: &mut H) {
    match outcome {
        UpdatePromptOutcome::InstallAccepted { tag } => {
            let body = format!("Downloading {tag} and verifying SHA-256 checksum...");
            host.show_tray_notification("Updating Window Frost", &body, false);
            if !host.start_update_install(&tag) {
                let _ =
                    host.show_update_error_prompt(&tag, "could not locate running executable path");
            }
        }
        UpdatePromptOutcome::InstallDeclined { .. } | UpdatePromptOutcome::OpenReleasesDeclined => {
        }
        UpdatePromptOutcome::OpenReleasesAccepted => {
            if let Err(err) = host.open_release_page() {
                eprintln!("window-frost: failed to open release page: {err}");
                host.notify_release_page_error(&err);
            }
        }
    }
}

fn handle_update_install_outcome<H: CommandHost>(
    outcome: UpdateInstallOutcome,
    host: &mut H,
) -> Option<PathBuf> {
    match outcome {
        UpdateInstallOutcome::ReadyToRelaunch { exe_path, .. } => Some(exe_path),
        UpdateInstallOutcome::Failed { tag, error } => {
            let _ = host.show_update_error_prompt(&tag, &error);
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LoopState {
    mode: RunMode,
    user_paused: bool,
    power_paused: bool,
    last_power_poll: Instant,
}

struct DispatchContext<'a, O: OverlaySurface, H: CommandHost> {
    sim: &'a mut Simulation,
    surface: &'a mut O,
    pacer: &'a mut FramePacer,
    config_saver: &'a mut ConfigSaver,
    host: &'a mut H,
    state: &'a mut LoopState,
}

fn apply_power_policy<O: OverlaySurface, H: CommandHost>(
    power_state: PowerState,
    now: Instant,
    ctx: &mut DispatchContext<'_, O, H>,
) {
    let throttle = wf_win32::effective_throttle(power_state, ctx.sim.config().battery_mode);
    ctx.pacer.set_throttle_scale(throttle.fps_scale);

    let prev_power_paused = ctx.state.power_paused;
    if throttle.paused {
        ctx.state.power_paused = true;
        if ctx.state.mode != RunMode::Paused {
            ctx.sim.set_paused(true);
            ctx.surface.set_visible(false);
            ctx.pacer.reset_after_pause_or_menu(now);
            ctx.state.mode = RunMode::Paused;
        }
    } else {
        ctx.state.power_paused = false;
        if !ctx.state.user_paused && ctx.state.mode == RunMode::Paused {
            ctx.state.mode = RunMode::Resuming;
        }
    }
    ctx.sim.set_runtime_density_scale(throttle.density_scale);

    if prev_power_paused != ctx.state.power_paused {
        ctx.host.set_tray_paused(ctx.state.user_paused);
        ctx.host
            .sync_settings(ctx.sim.config(), ctx.state.user_paused);
    }
}

fn dispatch_user_command<O: OverlaySurface, H: CommandHost>(
    cmd: Command,
    now: Instant,
    ctx: &mut DispatchContext<'_, O, H>,
) -> ControlFlow<()> {
    match cmd {
        Command::Quit => return ControlFlow::Break(()),
        Command::OpenSettings => {
            ctx.host
                .sync_settings(ctx.sim.config(), ctx.state.user_paused);
            ctx.host.show_settings();
        }
        Command::OpenReleasePage => {
            if let Err(err) = ctx.host.open_release_page() {
                eprintln!("window-frost: failed to open release page: {err}");
                ctx.host.notify_release_page_error(&err);
            }
        }
        Command::CheckForUpdates => {
            ctx.host.request_update_check(UpdateCheckKind::Manual);
        }
        Command::TogglePause => {
            ctx.state.user_paused = !ctx.state.user_paused;
            if ctx.state.user_paused {
                ctx.sim.set_paused(true);
                ctx.surface.set_visible(false);
                ctx.pacer.reset_after_pause_or_menu(now);
                ctx.state.mode = RunMode::Paused;
            } else if !ctx.state.power_paused && ctx.state.mode == RunMode::Paused {
                ctx.state.mode = RunMode::Resuming;
            }
            ctx.host.set_tray_paused(ctx.state.user_paused);
            ctx.host
                .sync_settings(ctx.sim.config(), ctx.state.user_paused);
        }
        Command::SetStartupEnabled(enabled) => {
            if let Err(err) = ctx.host.set_startup_enabled(enabled) {
                eprintln!("window-frost: failed to update startup setting: {err}");
                let cfg = ctx.sim.config();
                ctx.host.sync_tray(cfg);
                ctx.host.sync_settings(cfg, ctx.state.user_paused);
                return ControlFlow::Continue(());
            }
            let outcome = ctx.sim.apply_command(Command::SetStartupEnabled(enabled));
            let cfg = ctx.sim.config();
            ctx.host.sync_tray(cfg);
            ctx.host.sync_settings(cfg, ctx.state.user_paused);
            if outcome.config_changed {
                ctx.config_saver.mark_dirty(now);
            }
        }
        other => {
            let outcome = ctx.sim.apply_command(other);
            ctx.pacer.mark_dirty();
            let cfg = ctx.sim.config();
            ctx.host.sync_tray(cfg);
            ctx.host.sync_settings(cfg, ctx.state.user_paused);
            if outcome.config_changed
                || matches!(outcome.host_action, Some(HostAction::PersistConfig))
            {
                ctx.config_saver.mark_dirty(now);
            }
            if matches!(other, Command::SetBatteryMode(_)) {
                ctx.state.last_power_poll = now;
                let power = ctx.host.sample_power();
                apply_power_policy(power, now, ctx);
            }
        }
    }
    ControlFlow::Continue(())
}

const CURSOR_STALL_RESET_GAP: Duration = Duration::from_millis(250);

#[derive(Debug, Default, Clone, Copy)]
struct CursorSamplerState {
    last_sample_at: Option<Instant>,
}

impl CursorSamplerState {
    fn reset(&mut self) {
        self.last_sample_at = None;
    }

    /// Returns `Some(dt)` for continuous samples within `CURSOR_STALL_RESET_GAP`,
    /// or `None` when a fresh baseline must be established (first sample, reset, or long stall).
    fn sample_dt_or_rebaseline(&mut self, now: Instant) -> Option<f32> {
        let dt = match self.last_sample_at {
            Some(prev) => {
                let elapsed = now.saturating_duration_since(prev);
                if elapsed > CURSOR_STALL_RESET_GAP {
                    None
                } else {
                    Some(elapsed.as_secs_f32().clamp(SIM_DT_SECS, 0.25))
                }
            }
            None => None,
        };
        self.last_sample_at = Some(now);
        dt
    }
}

fn sample_and_apply_cursor_with_clock<C: CursorSource, F: FnOnce() -> Instant>(
    source: &mut C,
    sim: &mut Simulation,
    sampler: &mut CursorSamplerState,
    now_fn: F,
) {
    let cfg = sim.config();
    let needs_cursor =
        cfg.cursor_brush_enabled || (cfg.snowman_enabled && !sim.frame().snowmen.is_empty());
    if needs_cursor && let Ok(sample) = source.sample_cursor() {
        let now = now_fn();
        match sampler.sample_dt_or_rebaseline(now) {
            Some(dt) => sim.apply_cursor(Some(sample), dt),
            None => {
                // Clear any stale previous cursor position in Simulation before establishing baseline.
                sim.apply_cursor(None, SIM_DT_SECS);
                sim.apply_cursor(Some(sample), SIM_DT_SECS);
            }
        }
        return;
    }
    sampler.reset();
    sim.apply_cursor(None, SIM_DT_SECS);
}

#[cfg(test)]
fn sample_and_apply_cursor<C: CursorSource>(
    source: &mut C,
    sim: &mut Simulation,
    sampler: &mut CursorSamplerState,
    now: Instant,
) {
    sample_and_apply_cursor_with_clock(source, sim, sampler, || now);
}

fn initial_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5769_6E64_6F77_4672);
    nanos ^ 0x9E37_79B9_7F4A_7C15
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    if !wf_win32::init_dpi_awareness() {
        return Err("Per-Monitor DPI awareness initialization failed".into());
    }

    let Some(instance_guard) = SingleInstanceGuard::acquire("Local\\WindowFrostSingleInstance")?
    else {
        return Ok(());
    };
    let mut instance_guard = Some(instance_guard);

    let config_store = ConfigStore::new();
    let mut config = config_store.load();
    if let Ok(actual_startup) = StartupEntry::new().query_enabled() {
        config.startup_enabled = actual_startup;
    }

    let mut tracker = DesktopTracker::new()?;
    let mut presenter = OverlayPresenter::new()?;
    let mut tray = TrayHost::new()?;
    let mut sim = Simulation::new(initial_seed());
    sim.set_monitor_bottom_fallback(true);
    sim.apply_config(config);
    let active_config = sim.config();
    tray.sync_config(active_config);
    let mut settings = SettingsWindow::new(active_config)?;
    let mut cursor_source = Win32CursorSource::new();
    let mut cursor_sampler = CursorSamplerState::default();
    let mut update_checker = UpdateChecker::new();
    let mut update_prompt = UpdatePrompt::new();
    let mut update_installer = UpdateInstaller::new();
    let exe_path = std::env::current_exe().ok();
    if let Some(ref path) = exe_path {
        wf_win32::cleanup_previous_exe(path);
    }
    let mut relaunch_exe: Option<PathBuf> = None;
    let mut rasterizer = SoftwareRasterizer::new();

    let initial_scene = tracker.snapshot()?;
    let mut display_sync = DisplaySyncState {
        last_monitors: initial_scene.monitors.clone(),
        pending_display_dirty: false,
        consecutive_errors: 0,
    };
    sync_display_scales(&mut sim, &display_sync.last_monitors);
    sim.apply_scene(initial_scene);

    let start_now = Instant::now();
    let mut pacer = FramePacer::new(start_now);
    let mut config_saver = ConfigSaver::new();
    let mut update_state = UpdatePollState::new(start_now);
    let mut state = LoopState {
        mode: RunMode::Running,
        user_paused: false,
        power_paused: false,
        last_power_poll: start_now,
    };

    {
        let mut surface = Win32Surface {
            presenter: &mut presenter,
            rasterizer: &mut rasterizer,
        };
        let mut host = Win32CommandHost {
            tray: &mut tray,
            settings: &mut settings,
            update_checker: &mut update_checker,
            update_prompt: &mut update_prompt,
            update_installer: &mut update_installer,
            exe_path: exe_path.as_deref(),
        };
        let mut ctx = DispatchContext {
            sim: &mut sim,
            surface: &mut surface,
            pacer: &mut pacer,
            config_saver: &mut config_saver,
            host: &mut host,
            state: &mut state,
        };
        apply_power_policy(wf_win32::sample_power_state(), start_now, &mut ctx);
    }

    if state.mode == RunMode::Running {
        let mut surface = Win32Surface {
            presenter: &mut presenter,
            rasterizer: &mut rasterizer,
        };
        let _ = sync_and_present_with_recovery(
            &mut surface,
            &display_sync.last_monitors,
            sim.frame(),
            &mut display_sync.consecutive_errors,
        )
        .map_err(std::io::Error::other)?;
    }

    'main_loop: loop {
        let loop_start = Instant::now();
        tray.maintain();
        let tray_commands = tray.take_commands();
        let settings_commands = settings.take_commands();
        let display_dirty = presenter.take_display_dirty();
        let menu_ran = tray.take_menu_activity();
        if display_dirty {
            display_sync.pending_display_dirty = true;
        }
        let mut display_change_requested = display_dirty;
        let commands_dirtied_pacer = {
            let mut surface = Win32Surface {
                presenter: &mut presenter,
                rasterizer: &mut rasterizer,
            };
            let mut host = Win32CommandHost {
                tray: &mut tray,
                settings: &mut settings,
                update_checker: &mut update_checker,
                update_prompt: &mut update_prompt,
                update_installer: &mut update_installer,
                exe_path: exe_path.as_deref(),
            };
            let mut ctx = DispatchContext {
                sim: &mut sim,
                surface: &mut surface,
                pacer: &mut pacer,
                config_saver: &mut config_saver,
                host: &mut host,
                state: &mut state,
            };

            if let Some(update_event) = ctx.host.update_checker.poll() {
                handle_update_check_event(update_event, &mut update_state, ctx.host);
            }
            if let Some(prompt_outcome) = ctx.host.update_prompt.poll() {
                handle_update_prompt_outcome(prompt_outcome, ctx.host);
            }
            if let Some(install_outcome) = ctx.host.update_installer.poll()
                && let Some(path) = handle_update_install_outcome(install_outcome, ctx.host)
            {
                relaunch_exe = Some(path);
                break 'main_loop;
            }
            if update_state.due_auto_check(loop_start, ctx.sim.config().auto_update_check_enabled)
                && !ctx.host.update_checker.is_in_flight()
                && !ctx.host.update_prompt.is_open()
                && !ctx.host.update_installer.is_in_flight()
                && ctx
                    .host
                    .update_checker
                    .start_check(UpdateCheckKind::Automatic)
            {
                update_state.mark_auto_check_started(loop_start);
            }

            for cmd in tray_commands {
                match cmd {
                    TrayCommand::App(app_cmd) => {
                        if matches!(
                            dispatch_user_command(app_cmd, loop_start, &mut ctx),
                            ControlFlow::Break(())
                        ) {
                            break 'main_loop;
                        }
                    }
                    TrayCommand::DisplayChanged => {
                        mark_tray_display_changed(&mut display_sync, &mut display_change_requested);
                    }
                }
            }

            for app_cmd in settings_commands {
                if matches!(
                    dispatch_user_command(app_cmd, loop_start, &mut ctx),
                    ControlFlow::Break(())
                ) {
                    break 'main_loop;
                }
            }

            if loop_start.saturating_duration_since(ctx.state.last_power_poll)
                >= POWER_POLL_INTERVAL
            {
                ctx.state.last_power_poll = loop_start;
                let power = ctx.host.sample_power();
                apply_power_policy(power, loop_start, &mut ctx);
            }

            ctx.pacer.has_unpresented_update
        };

        config_saver.flush_if_due(loop_start, || config_store.save(&sim.config()));

        if display_change_requested {
            let mut surface = Win32Surface {
                presenter: &mut presenter,
                rasterizer: &mut rasterizer,
            };
            apply_display_event(
                &mut tracker,
                &mut sim,
                &mut surface,
                &mut display_sync,
                state.mode,
            )
            .map_err(std::io::Error::other)?;
        }

        let had_activity = display_dirty || menu_ran || display_change_requested;
        if had_activity {
            cursor_sampler.reset();
        }

        match state.mode {
            RunMode::Paused => {
                cursor_sampler.reset();
                let dialog_hwnd = settings.dialog_hwnd_raw();
                let wait_until =
                    config_saver.next_flush_deadline(Instant::now() + PAUSED_WAIT_INTERVAL);
                if !wf_win32::pump_messages_until_with_dialog(wait_until, dialog_hwnd) {
                    break 'main_loop;
                }
                pacer.reset_after_pause_or_menu(Instant::now());
                continue;
            }
            RunMode::Resuming => {
                cursor_sampler.reset();
                let completed = {
                    let mut surface = Win32Surface {
                        presenter: &mut presenter,
                        rasterizer: &mut rasterizer,
                    };
                    try_complete_resume(&mut tracker, &mut sim, &mut surface, &mut display_sync)
                        .map_err(std::io::Error::other)?
                };
                if completed {
                    tray.set_paused(state.user_paused);
                    settings.sync_config(sim.config(), state.user_paused);
                    pacer.reset_after_pause_or_menu(Instant::now());
                    state.mode = RunMode::Running;
                } else {
                    let dialog_hwnd = settings.dialog_hwnd_raw();
                    if !wf_win32::pump_messages_until_with_dialog(
                        Instant::now() + SNAPSHOT_INTERVAL,
                        dialog_hwnd,
                    ) {
                        break 'main_loop;
                    }
                    continue;
                }
            }
            RunMode::Running => {}
        }

        let loop_now = Instant::now();
        {
            let mut surface = Win32Surface {
                presenter: &mut presenter,
                rasterizer: &mut rasterizer,
            };
            run_scheduled_snapshot(
                &mut tracker,
                &mut sim,
                &mut surface,
                &mut display_sync,
                &mut pacer,
                had_activity,
                loop_now,
            )
            .map_err(std::io::Error::other)?;
        }
        if commands_dirtied_pacer {
            pacer.mark_dirty();
        }

        let sim_dt = pacer.sim_dt_secs();
        let mut sampled_cursor = false;
        while pacer.pop_sim_step() {
            if !sampled_cursor {
                sample_and_apply_cursor_with_clock(
                    &mut cursor_source,
                    &mut sim,
                    &mut cursor_sampler,
                    Instant::now,
                );
                sampled_cursor = true;
            }
            sim.step(sim_dt);
        }

        if pacer.due_present(loop_now) {
            let mut surface = Win32Surface {
                presenter: &mut presenter,
                rasterizer: &mut rasterizer,
            };
            let _ = sync_and_present_with_recovery(
                &mut surface,
                &display_sync.last_monitors,
                sim.frame(),
                &mut display_sync.consecutive_errors,
            )
            .map_err(std::io::Error::other)?;
            pacer.mark_presented(loop_now);
        }

        let next_deadline = pacer.next_deadline(Instant::now());
        let dialog_hwnd = settings.dialog_hwnd_raw();
        if !wf_win32::pump_messages_until_with_dialog(next_deadline, dialog_hwnd) {
            break 'main_loop;
        }
    }

    if config_saver.is_dirty() {
        config_saver.flush_now(|| config_store.save(&sim.config()));
    }
    if let Some(new_exe) = relaunch_exe {
        drop(tray);
        drop(settings);
        drop(presenter);
        drop(tracker);
        drop(instance_guard.take());
        let _ = std::process::Command::new(new_exe).spawn();
    }
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("window-frost error: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use wf_core::{Flake, Scene, WindowId, WindowSurface};
    use wf_sim::SimConfig;

    struct ScriptedSceneSource {
        responses: VecDeque<Result<Scene, &'static str>>,
    }

    impl SceneSource for ScriptedSceneSource {
        type Error = &'static str;

        fn snapshot(&mut self) -> Result<Scene, Self::Error> {
            self.responses
                .pop_front()
                .unwrap_or(Err("no scripted scene"))
        }
    }

    struct MockSurface {
        sync_results: VecDeque<Result<(), &'static str>>,
        present_results: VecDeque<Result<(), &'static str>>,
        synced: Vec<Vec<Rect>>,
        presented_drifts: Vec<usize>,
        invalidations: usize,
        visible: bool,
    }

    impl MockSurface {
        fn new() -> Self {
            Self {
                sync_results: VecDeque::new(),
                present_results: VecDeque::new(),
                synced: Vec::new(),
                presented_drifts: Vec::new(),
                invalidations: 0,
                visible: false,
            }
        }
    }

    impl OverlaySurface for MockSurface {
        fn sync_monitors(&mut self, monitors: &[Rect]) -> Result<(), String> {
            self.synced.push(monitors.to_vec());
            match self.sync_results.pop_front().unwrap_or(Ok(())) {
                Ok(()) => Ok(()),
                Err(e) => Err(e.to_string()),
            }
        }

        fn render_and_present(&mut self, frame: Frame<'_>) -> Result<(), String> {
            match self.present_results.pop_front().unwrap_or(Ok(())) {
                Ok(()) => {
                    self.presented_drifts.push(frame.drifts.len());
                    Ok(())
                }
                Err(e) => Err(e.to_string()),
            }
        }

        fn invalidate_all(&mut self) {
            self.invalidations += 1;
        }

        fn set_visible(&mut self, visible: bool) {
            self.visible = visible;
        }
    }

    #[test]
    fn next_deadline_does_not_spin_when_present_expired_without_step() {
        let t0 = Instant::now();
        let mut pacer = FramePacer::new(t0);
        pacer.accumulator = Duration::from_millis(1);
        let now = t0 + Duration::from_millis(40);
        pacer.last_tick = now;
        pacer.last_snapshot = now;
        pacer.has_unpresented_update = false;

        assert!(!pacer.due_present(now));
        let wait = pacer.next_deadline(now).saturating_duration_since(now);
        assert!(
            wait >= Duration::from_millis(15),
            "expected ~15.67ms wait without busy spin, got {wait:?}"
        );
    }

    #[test]
    fn next_deadline_includes_present_only_when_unpresented_update_exists() {
        let t0 = Instant::now();
        let mut pacer = FramePacer::new(t0);
        pacer.last_present = t0;
        let now = t0 + Duration::from_millis(8);
        pacer.last_tick = now;
        pacer.last_snapshot = now;
        pacer.accumulator = Duration::ZERO;
        pacer.has_unpresented_update = true;

        assert!(!pacer.due_present(now));
        assert_eq!(pacer.next_deadline(now), t0 + PRESENT_INTERVAL);
    }

    #[test]
    fn resume_stays_hidden_across_failed_snapshot_and_failed_upload_then_recovers() {
        let monitor = Rect::new(0, 0, 1920, 1080);
        let mut sim = Simulation::with_config(
            123,
            SimConfig {
                auto_spawn: false,
                ..SimConfig::default()
            },
        );
        sim.apply_scene(Scene {
            monitors: vec![monitor],
            surfaces: vec![WindowSurface::app(
                WindowId(1),
                Rect::new(100, 150, 300, 350),
                true,
            )],
            cursor: None,
        });
        sim.spawn_ambient_flake(Flake::basic(200.0, 145.0, 2.5, 0, 255), 0.0, 120.0);
        sim.step(0.1);
        assert!(sim.owner_drift_mass(WindowId(1)) > 0);

        sim.set_paused(true);
        let rng_before = sim.rng_state();
        let mut tracker = ScriptedSceneSource {
            responses: VecDeque::from([
                Err("transient incomplete z-order walk"),
                Ok(Scene {
                    monitors: vec![monitor],
                    surfaces: vec![],
                    cursor: None,
                }),
                Ok(Scene {
                    monitors: vec![monitor],
                    surfaces: vec![],
                    cursor: None,
                }),
            ]),
        };
        let mut surface = MockSurface::new();
        surface
            .present_results
            .push_back(Err("transient ULW error"));
        surface.present_results.push_back(Ok(()));

        let mut display = DisplaySyncState {
            last_monitors: vec![monitor],
            pending_display_dirty: false,
            consecutive_errors: 0,
        };

        // 1) Failed snapshot keeps simulation paused and overlay hidden.
        let r1 = try_complete_resume(&mut tracker, &mut sim, &mut surface, &mut display)
            .expect("transient snapshot error should retry");
        assert!(!r1);
        assert!(sim.is_paused());
        assert!(!surface.visible);
        assert_eq!(sim.rng_state(), rng_before);
        assert_eq!(display.consecutive_errors, 0);

        // 2) Snapshot succeeds, but upload fails -> must stay Resuming (paused + hidden)!
        let r2 = try_complete_resume(&mut tracker, &mut sim, &mut surface, &mut display)
            .expect("transient upload error should keep Resuming");
        assert!(!r2);
        assert!(sim.is_paused());
        assert!(!surface.visible);
        assert!(display.pending_display_dirty);
        assert_eq!(display.consecutive_errors, 1);
        assert_eq!(surface.invalidations, 1);

        // 3) Next attempt succeeds -> rebuilds overlays, uploads reconciled frame, reveals overlay.
        let r3 = try_complete_resume(&mut tracker, &mut sim, &mut surface, &mut display)
            .expect("reconciled resume should succeed");
        assert!(r3);
        assert!(!sim.is_paused());
        assert!(surface.visible);
        assert!(!display.pending_display_dirty);
        assert_eq!(display.consecutive_errors, 0);
        assert_eq!(surface.presented_drifts, vec![0]);
    }

    #[test]
    fn resume_with_display_dirty_takes_single_snapshot_and_invalidates_once() {
        let m1 = Rect::new(0, 0, 1920, 1080);
        let m2 = Rect::new(0, 0, 2560, 1440);
        let mut sim = Simulation::new(42);
        sim.set_paused(true);
        let mut tracker = CountingSceneSource {
            responses: VecDeque::from([Ok(Scene {
                monitors: vec![m2],
                surfaces: vec![],
                cursor: None,
            })]),
            calls: 0,
        };
        let mut surface = MockSurface::new();
        let mut display = DisplaySyncState {
            last_monitors: vec![m1],
            pending_display_dirty: true,
            consecutive_errors: 0,
        };

        apply_display_event(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Resuming,
        )
        .expect("display event in Resuming mode should defer to resume");
        assert_eq!(tracker.calls, 0);

        let completed = try_complete_resume(&mut tracker, &mut sim, &mut surface, &mut display)
            .expect("resume should succeed with single snapshot");

        assert!(completed);
        assert_eq!(tracker.calls, 1);
        assert!(!display.pending_display_dirty);
        assert_eq!(display.last_monitors, vec![m2]);
        assert_eq!(surface.invalidations, 1);
        assert_eq!(surface.synced, vec![vec![m2]]);
        assert_eq!(surface.presented_drifts.len(), 1);
        assert!(surface.visible);
        assert!(!sim.is_paused());
    }

    #[test]
    fn recovery_counts_consecutive_rebuild_and_upload_failures_and_allows_fullscreen_empty() {
        let monitor = Rect::new(0, 0, 1920, 1080);
        let frame = Frame::empty();
        let mut surface = MockSurface::new();
        let mut errors = 0u32;

        // Alternate rebuild (sync_monitors) and upload (render_and_present) failures.
        for i in 0..(MAX_CONSECUTIVE_PRESENT_ERRORS - 1) {
            if i % 2 == 0 {
                surface.sync_results.push_back(Err("rebuild failed"));
            } else {
                surface.sync_results.push_back(Ok(()));
                surface.present_results.push_back(Err("upload failed"));
            }
            let res = sync_and_present_with_recovery(&mut surface, &[monitor], frame, &mut errors);
            assert_eq!(res, Ok(false));
            assert_eq!(errors, i + 1);
        }

        // Intentional fullscreen suppression (&[]) clears overlays and resets errors cleanly.
        let suppressed = sync_and_present_with_recovery(&mut surface, &[], frame, &mut errors);
        assert_eq!(suppressed, Ok(true));
        assert_eq!(errors, 0);

        // Hitting MAX_CONSECUTIVE_PRESENT_ERRORS returns Err.
        for _ in 0..(MAX_CONSECUTIVE_PRESENT_ERRORS - 1) {
            surface.sync_results.push_back(Err("rebuild failed"));
            assert_eq!(
                sync_and_present_with_recovery(&mut surface, &[monitor], frame, &mut errors),
                Ok(false)
            );
        }
        surface.sync_results.push_back(Err("fatal rebuild failed"));
        let fatal = sync_and_present_with_recovery(&mut surface, &[monitor], frame, &mut errors);
        assert!(fatal.is_err());
        assert_eq!(errors, MAX_CONSECUTIVE_PRESENT_ERRORS);
    }

    #[test]
    fn display_change_coalesces_rebuild_and_skips_unchanged_layout_when_not_dirty() {
        let m1 = Rect::new(0, 0, 1920, 1080);
        let m2 = Rect::new(0, 0, 2560, 1440);
        let mut sim = Simulation::new(42);
        let mut tracker = ScriptedSceneSource {
            responses: VecDeque::from([
                Ok(Scene {
                    monitors: vec![m1],
                    surfaces: vec![],
                    cursor: None,
                }),
                Ok(Scene {
                    monitors: vec![m2],
                    surfaces: vec![],
                    cursor: None,
                }),
            ]),
        };
        let mut surface = MockSurface::new();
        let mut display = DisplaySyncState {
            last_monitors: vec![m1],
            pending_display_dirty: false,
            consecutive_errors: 0,
        };

        // Unchanged monitor layout with pending_dirty=false skips invalidation/present.
        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("unchanged display event should succeed");
        assert!(!display.pending_display_dirty);
        assert_eq!(surface.invalidations, 0);
        assert!(surface.synced.is_empty());

        // Changed monitor layout with pending_dirty=true invalidates and rebuilds once.
        display.pending_display_dirty = true;
        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("changed display event should succeed");
        assert!(!display.pending_display_dirty);
        assert_eq!(display.last_monitors, vec![m2]);
        assert_eq!(surface.invalidations, 1);
        assert_eq!(surface.synced, vec![vec![m2]]);
        assert_eq!(surface.presented_drifts.len(), 1);
    }

    #[test]
    fn failed_display_snapshot_retains_overlays_and_pending_dirty_until_recovery() {
        let m1 = Rect::new(0, 0, 1920, 1080);
        let m2 = Rect::new(0, 0, 2560, 1440);
        let mut sim = Simulation::new(42);
        let mut tracker = ScriptedSceneSource {
            responses: VecDeque::from([
                Err("transient topology error"),
                Ok(Scene {
                    monitors: vec![m2],
                    surfaces: vec![],
                    cursor: None,
                }),
            ]),
        };
        let mut surface = MockSurface::new();
        let mut display = DisplaySyncState {
            last_monitors: vec![m1],
            pending_display_dirty: true,
            consecutive_errors: 0,
        };

        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("failed topology snapshot should not abort loop");
        assert!(display.pending_display_dirty);
        assert_eq!(display.last_monitors, vec![m1]);
        assert_eq!(surface.invalidations, 0);
        assert!(surface.synced.is_empty());
        assert!(surface.presented_drifts.is_empty());

        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("recovered topology snapshot should rebuild once");
        assert!(!display.pending_display_dirty);
        assert_eq!(display.last_monitors, vec![m2]);
        assert_eq!(surface.invalidations, 1);
        assert_eq!(surface.synced, vec![vec![m2]]);
        assert_eq!(surface.presented_drifts.len(), 1);
    }

    struct CountingSceneSource {
        responses: VecDeque<Result<Scene, &'static str>>,
        calls: usize,
    }

    impl SceneSource for CountingSceneSource {
        type Error = &'static str;

        fn snapshot(&mut self) -> Result<Scene, Self::Error> {
            self.calls += 1;
            self.responses
                .pop_front()
                .unwrap_or(Err("no scripted scene"))
        }
    }

    #[test]
    fn pending_display_retry_follows_single_snapshot_deadline() {
        let m1 = Rect::new(0, 0, 1920, 1080);
        let m2 = Rect::new(0, 0, 2560, 1440);
        let t0 = Instant::now();
        let mut pacer = FramePacer::new(t0);
        let mut sim = Simulation::new(42);
        let mut tracker = CountingSceneSource {
            responses: VecDeque::from([
                Err("transient topology error"),
                Ok(Scene {
                    monitors: vec![m2],
                    surfaces: vec![],
                    cursor: None,
                }),
            ]),
            calls: 0,
        };
        let mut surface = MockSurface::new();
        let mut display = DisplaySyncState {
            last_monitors: vec![m1],
            pending_display_dirty: true,
            consecutive_errors: 0,
        };

        // Tick 1 at +60ms (even though 50ms deadline had passed): immediate event snapshots ONCE.
        let t1 = t0 + Duration::from_millis(60);
        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("initial failed display snapshot should not error");
        run_scheduled_snapshot(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            &mut pacer,
            true,
            t1,
        )
        .expect("rebased snapshot phase should not error");
        assert_eq!(tracker.calls, 1);
        assert!(display.pending_display_dirty);
        assert_eq!(surface.invalidations, 0);

        // Tick 2 before snapshot deadline: pending_dirty is true, no fresh event -> 0 calls.
        let t2 = t1 + (SNAPSHOT_INTERVAL / 2);
        run_scheduled_snapshot(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            &mut pacer,
            false,
            t2,
        )
        .expect("intermediate frame should wait for snapshot deadline");
        assert_eq!(tracker.calls, 1);
        assert!(display.pending_display_dirty);

        // Tick 3 past snapshot deadline: retries ONCE and recovers.
        let t3 = t1 + SNAPSHOT_INTERVAL + Duration::from_millis(5);
        run_scheduled_snapshot(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            &mut pacer,
            false,
            t3,
        )
        .expect("deadline retry should recover");
        assert_eq!(tracker.calls, 2);
        assert!(!display.pending_display_dirty);
        assert_eq!(display.last_monitors, vec![m2]);
        assert_eq!(surface.invalidations, 1);
        assert_eq!(surface.synced, vec![vec![m2]]);
        assert_eq!(surface.presented_drifts.len(), 1);
    }

    #[test]
    fn canceled_modal_menu_rebases_pacer_without_catchup_burst() {
        let t0 = Instant::now();
        let mut pacer = FramePacer::new(t0);
        let after_canceled_menu = t0 + Duration::from_secs(4);

        pace_after_commands(&mut pacer, true, after_canceled_menu);
        assert!(!pacer.pop_sim_step());
        assert!(!pacer.due_snapshot(after_canceled_menu));
        assert!(!pacer.due_present(after_canceled_menu));
    }

    struct MockCommandHost {
        synced_tray: Vec<AppConfig>,
        tray_paused: Vec<bool>,
        synced_settings: Vec<(AppConfig, bool)>,
        show_settings_calls: usize,
        release_page_opens: u32,
        release_page_error: Option<&'static str>,
        release_page_errors: Vec<String>,
        requested_update_checks: Vec<UpdateCheckKind>,
        update_install_prompts: Vec<String>,
        update_error_prompts: Vec<(String, String)>,
        started_update_installs: Vec<String>,
        start_install_result: bool,
        tray_available_updates: Vec<Option<String>>,
        tray_notifications: Vec<(String, String, bool)>,
        startup_calls: Vec<bool>,
        startup_error: Option<&'static str>,
        power_state: PowerState,
    }

    impl MockCommandHost {
        fn new() -> Self {
            Self {
                synced_tray: Vec::new(),
                tray_paused: Vec::new(),
                synced_settings: Vec::new(),
                show_settings_calls: 0,
                release_page_opens: 0,
                release_page_error: None,
                release_page_errors: Vec::new(),
                requested_update_checks: Vec::new(),
                update_install_prompts: Vec::new(),
                update_error_prompts: Vec::new(),
                started_update_installs: Vec::new(),
                start_install_result: true,
                tray_available_updates: Vec::new(),
                tray_notifications: Vec::new(),
                startup_calls: Vec::new(),
                startup_error: None,
                power_state: PowerState::default(),
            }
        }
    }

    impl CommandHost for MockCommandHost {
        fn sync_tray(&mut self, cfg: AppConfig) {
            self.synced_tray.push(cfg);
        }

        fn set_tray_paused(&mut self, paused: bool) {
            self.tray_paused.push(paused);
        }

        fn sync_settings(&mut self, cfg: AppConfig, paused: bool) {
            self.synced_settings.push((cfg, paused));
        }

        fn show_settings(&mut self) {
            self.show_settings_calls += 1;
        }

        fn open_release_page(&mut self) -> Result<(), String> {
            self.release_page_opens += 1;
            match self.release_page_error {
                Some(err) => Err(err.to_string()),
                None => Ok(()),
            }
        }

        fn notify_release_page_error(&mut self, err: &str) {
            self.release_page_errors.push(err.to_string());
        }

        fn request_update_check(&mut self, kind: UpdateCheckKind) {
            self.requested_update_checks.push(kind);
        }

        fn show_update_install_prompt(&mut self, tag: &str) -> bool {
            self.update_install_prompts.push(tag.to_string());
            true
        }

        fn show_update_error_prompt(&mut self, tag: &str, err: &str) -> bool {
            self.update_error_prompts
                .push((tag.to_string(), err.to_string()));
            true
        }

        fn start_update_install(&mut self, tag: &str) -> bool {
            self.started_update_installs.push(tag.to_string());
            self.start_install_result
        }

        fn set_tray_available_update(&mut self, tag: Option<&str>) {
            self.tray_available_updates.push(tag.map(ToOwned::to_owned));
        }

        fn show_tray_notification(
            &mut self,
            title: &str,
            body: &str,
            open_releases_on_click: bool,
        ) {
            self.tray_notifications.push((
                title.to_string(),
                body.to_string(),
                open_releases_on_click,
            ));
        }

        fn set_startup_enabled(&mut self, enabled: bool) -> Result<(), String> {
            self.startup_calls.push(enabled);
            match self.startup_error {
                Some(err) => Err(err.to_string()),
                None => Ok(()),
            }
        }

        fn sample_power(&mut self) -> PowerState {
            self.power_state
        }
    }

    struct ScriptedCursorSource {
        responses: VecDeque<Result<wf_core::CursorSample, &'static str>>,
        calls: usize,
    }

    impl CursorSource for ScriptedCursorSource {
        type Error = &'static str;

        fn sample_cursor(&mut self) -> Result<wf_core::CursorSample, Self::Error> {
            self.calls += 1;
            self.responses
                .pop_front()
                .unwrap_or(Err("no scripted cursor"))
        }
    }

    #[test]
    fn unified_command_dispatch_handles_settings_startup_pause_clear_and_quit() {
        use wf_core::{BatteryMode, WeatherPreset};

        let t0 = Instant::now();
        let monitor = Rect::new(0, 0, 1920, 1080);
        let mut sim = Simulation::with_config(
            99,
            SimConfig {
                auto_spawn: false,
                ..SimConfig::default()
            },
        );
        sim.apply_scene(Scene {
            monitors: vec![monitor],
            surfaces: vec![WindowSurface::app(
                WindowId(7),
                Rect::new(100, 200, 400, 400),
                true,
            )],
            cursor: None,
        });
        sim.spawn_ambient_flake(Flake::basic(200.0, 195.0, 3.0, 0, 255), 0.0, 120.0);
        sim.step(0.1);
        assert!(sim.owner_drift_mass(WindowId(7)) > 0);

        let mut surface = MockSurface::new();
        surface.visible = true;
        let mut pacer = FramePacer::new(t0);
        let mut saver = ConfigSaver::new();
        let mut host = MockCommandHost::new();
        let mut state = LoopState {
            mode: RunMode::Running,
            user_paused: false,
            power_paused: false,
            last_power_poll: t0,
        };

        let mut ctx = DispatchContext {
            sim: &mut sim,
            surface: &mut surface,
            pacer: &mut pacer,
            config_saver: &mut saver,
            host: &mut host,
            state: &mut state,
        };

        // 1) SetPreset updates config, syncs UI, dirties pacer & config saver.
        let flow = dispatch_user_command(
            Command::SetPreset(WeatherPreset::Blizzard),
            t0 + Duration::from_millis(10),
            &mut ctx,
        );
        assert!(matches!(flow, ControlFlow::Continue(())));
        assert_eq!(ctx.sim.config().preset, WeatherPreset::Blizzard);
        assert!(ctx.pacer.has_unpresented_update);
        assert!(ctx.config_saver.is_dirty());
        assert_eq!(
            ctx.host.synced_tray.last().map(|c| c.preset),
            Some(WeatherPreset::Blizzard)
        );
        assert_eq!(
            ctx.host.synced_settings.last().map(|(c, _)| c.preset),
            Some(WeatherPreset::Blizzard)
        );

        // 2) ClearSnow clears settled drift and marks pacer dirty without marking config dirty.
        ctx.pacer.mark_presented(t0 + Duration::from_millis(20));
        let mut dummy_saves = 0usize;
        assert!(ctx.config_saver.flush_now(|| {
            dummy_saves += 1;
            Ok::<(), &str>(())
        }));
        assert_eq!(dummy_saves, 1);
        assert!(!ctx.config_saver.is_dirty());

        let flow =
            dispatch_user_command(Command::ClearSnow, t0 + Duration::from_millis(30), &mut ctx);
        assert!(matches!(flow, ControlFlow::Continue(())));
        assert_eq!(ctx.sim.owner_drift_mass(WindowId(7)), 0);
        assert!(ctx.pacer.has_unpresented_update);
        assert!(!ctx.config_saver.is_dirty());

        // 3) SetStartupEnabled invokes startup handler and marks config dirty.
        let flow = dispatch_user_command(
            Command::SetStartupEnabled(true),
            t0 + Duration::from_millis(40),
            &mut ctx,
        );
        assert!(matches!(flow, ControlFlow::Continue(())));
        assert!(ctx.sim.config().startup_enabled);
        assert_eq!(ctx.host.startup_calls, vec![true]);
        assert!(ctx.config_saver.is_dirty());

        // 4) OpenSettings syncs and shows the settings window.
        let flow = dispatch_user_command(
            Command::OpenSettings,
            t0 + Duration::from_millis(50),
            &mut ctx,
        );
        assert!(matches!(flow, ControlFlow::Continue(())));
        assert_eq!(ctx.host.show_settings_calls, 1);

        // 5) TogglePause transitions Running -> Paused -> Resuming -> Paused.
        let flow = dispatch_user_command(
            Command::TogglePause,
            t0 + Duration::from_millis(60),
            &mut ctx,
        );
        assert!(matches!(flow, ControlFlow::Continue(())));
        assert!(ctx.state.user_paused);
        assert_eq!(ctx.state.mode, RunMode::Paused);
        assert!(ctx.sim.is_paused());
        assert!(!ctx.surface.visible);
        assert_eq!(ctx.host.tray_paused.last().copied(), Some(true));

        let flow = dispatch_user_command(
            Command::TogglePause,
            t0 + Duration::from_millis(70),
            &mut ctx,
        );
        assert!(matches!(flow, ControlFlow::Continue(())));
        assert!(!ctx.state.user_paused);
        assert_eq!(ctx.state.mode, RunMode::Resuming);
        assert_eq!(ctx.host.tray_paused.last().copied(), Some(false));

        let flow = dispatch_user_command(
            Command::TogglePause,
            t0 + Duration::from_millis(80),
            &mut ctx,
        );
        assert!(matches!(flow, ControlFlow::Continue(())));
        assert!(ctx.state.user_paused);
        assert_eq!(ctx.state.mode, RunMode::Paused);
        assert!(ctx.sim.is_paused());

        // 6) SetBatteryMode recomputes throttle immediately.
        ctx.host.power_state = PowerState {
            on_battery: true,
            battery_saver: false,
            battery_percent: Some(50),
        };
        let flow = dispatch_user_command(
            Command::SetBatteryMode(BatteryMode::AutoThrottle),
            t0 + Duration::from_millis(90),
            &mut ctx,
        );
        assert!(matches!(flow, ControlFlow::Continue(())));
        assert!(ctx.pacer.present_interval > PRESENT_INTERVAL);

        // 7) Quit returns ControlFlow::Break(()).
        let flow = dispatch_user_command(Command::Quit, t0 + Duration::from_millis(100), &mut ctx);
        assert!(matches!(flow, ControlFlow::Break(())));
    }

    #[test]
    fn open_release_page_dispatch_opens_url_without_modifying_config_or_running_state() {
        let t0 = Instant::now();
        let monitor = Rect::new(0, 0, 1920, 1080);
        let mut sim = Simulation::with_config(
            17,
            SimConfig {
                auto_spawn: false,
                ..SimConfig::default()
            },
        );
        sim.apply_scene(Scene {
            monitors: vec![monitor],
            surfaces: Vec::new(),
            cursor: None,
        });

        let mut surface = MockSurface::new();
        surface.visible = true;
        let mut pacer = FramePacer::new(t0);
        let mut saver = ConfigSaver::new();
        let mut host = MockCommandHost::new();
        let mut state = LoopState {
            mode: RunMode::Running,
            user_paused: false,
            power_paused: false,
            last_power_poll: t0,
        };
        let mut ctx = DispatchContext {
            sim: &mut sim,
            surface: &mut surface,
            pacer: &mut pacer,
            config_saver: &mut saver,
            host: &mut host,
            state: &mut state,
        };

        let flow = dispatch_user_command(
            Command::OpenReleasePage,
            t0 + Duration::from_millis(10),
            &mut ctx,
        );
        assert!(matches!(flow, ControlFlow::Continue(())));
        assert_eq!(ctx.host.release_page_opens, 1);
        assert!(ctx.host.release_page_errors.is_empty());
        assert!(!ctx.config_saver.is_dirty());
        assert!(!ctx.state.user_paused);
        assert_eq!(ctx.state.mode, RunMode::Running);

        ctx.host.release_page_error = Some("ShellExecuteW returned code 5");
        let flow_err = dispatch_user_command(
            Command::OpenReleasePage,
            t0 + Duration::from_millis(20),
            &mut ctx,
        );
        assert!(matches!(flow_err, ControlFlow::Continue(())));
        assert_eq!(ctx.host.release_page_opens, 2);
        assert_eq!(
            ctx.host.release_page_errors,
            vec!["ShellExecuteW returned code 5".to_string()]
        );
        assert!(!ctx.config_saver.is_dirty());
        assert!(!ctx.state.user_paused);
        assert_eq!(ctx.state.mode, RunMode::Running);
    }

    #[test]
    fn config_saver_debounces_500ms_and_flushes_immediately_on_exit() {
        let t0 = Instant::now();
        let mut saver = ConfigSaver::new();
        let mut saves = 0usize;

        assert!(!saver.is_dirty());
        assert!(!saver.flush_if_due(t0, || {
            saves += 1;
            Ok::<(), &str>(())
        }));
        assert!(!saver.flush_now(|| {
            saves += 1;
            Ok::<(), &str>(())
        }));
        assert_eq!(saves, 0);

        saver.mark_dirty(t0);
        assert!(saver.is_dirty());
        assert!(!saver.flush_if_due(t0 + Duration::from_millis(499), || {
            saves += 1;
            Ok::<(), &str>(())
        }));
        assert_eq!(saves, 0);

        // Continuous drag resets the 500ms window from the latest mark.
        let t_drag = t0 + Duration::from_millis(300);
        saver.mark_dirty(t_drag);
        assert!(!saver.flush_if_due(t0 + Duration::from_millis(500), || {
            saves += 1;
            Ok::<(), &str>(())
        }));
        assert_eq!(saves, 0);
        assert!(saver.is_dirty());

        // 500ms after the last drag flushes once.
        assert!(saver.flush_if_due(t_drag + CONFIG_SAVE_DEBOUNCE, || {
            saves += 1;
            Ok::<(), &str>(())
        }));
        assert_eq!(saves, 1);
        assert!(!saver.is_dirty());
        assert!(!saver.flush_if_due(t_drag + Duration::from_secs(2), || {
            saves += 1;
            Ok::<(), &str>(())
        }));
        assert_eq!(saves, 1);

        // Immediate flush on exit persists pending changes without waiting 500ms.
        saver.mark_dirty(t_drag + Duration::from_secs(3));
        assert!(saver.flush_now(|| {
            saves += 1;
            Ok::<(), &str>(())
        }));
        assert_eq!(saves, 2);
        assert!(!saver.is_dirty());
    }

    #[test]
    fn config_saver_retains_dirty_and_backs_off_on_save_failure_until_retry_succeeds() {
        let t0 = Instant::now();
        let mut saver = ConfigSaver::new();
        let mut attempts = 0usize;

        saver.mark_dirty(t0);
        let t_due = t0 + CONFIG_SAVE_DEBOUNCE;

        // First attempt fails -> dirty state stays set and sets 5s retry backoff.
        assert!(!saver.flush_if_due(t_due, || {
            attempts += 1;
            Err::<(), _>("disk full")
        }));
        assert_eq!(attempts, 1);
        assert!(saver.is_dirty());

        // Before CONFIG_RETRY_INTERVAL elapses, save is skipped and deadline respects backoff.
        let t_mid = t_due + Duration::from_secs(2);
        assert!(!saver.flush_if_due(t_mid, || {
            attempts += 1;
            Ok::<(), &str>(())
        }));
        assert_eq!(attempts, 1);
        assert!(saver.is_dirty());
        assert_eq!(
            saver.next_flush_deadline(t_mid + Duration::from_secs(30)),
            t_due + CONFIG_RETRY_INTERVAL
        );

        // Once CONFIG_RETRY_INTERVAL elapses, retry runs and clears dirty state on Ok(()).
        let t_retry = t_due + CONFIG_RETRY_INTERVAL;
        assert!(saver.flush_if_due(t_retry, || {
            attempts += 1;
            Ok::<(), &str>(())
        }));
        assert_eq!(attempts, 2);
        assert!(!saver.is_dirty());

        // flush_now failure retains dirty state; subsequent success clears it.
        saver.mark_dirty(t_retry + Duration::from_secs(1));
        assert!(!saver.flush_now(|| Err::<(), _>("permission denied")));
        assert!(saver.is_dirty());
        assert!(saver.flush_now(|| Ok::<(), &str>(())));
        assert!(!saver.is_dirty());
    }

    #[test]
    fn startup_command_failure_preserves_config_reverts_ui_and_skips_dirty_mark() {
        let t0 = Instant::now();
        let mut sim = Simulation::new(11);
        assert!(!sim.config().startup_enabled);
        let mut surface = MockSurface::new();
        let mut pacer = FramePacer::new(t0);
        let mut saver = ConfigSaver::new();
        let mut host = MockCommandHost::new();
        host.startup_error = Some("registry access denied");
        let mut state = LoopState {
            mode: RunMode::Running,
            user_paused: false,
            power_paused: false,
            last_power_poll: t0,
        };
        let mut ctx = DispatchContext {
            sim: &mut sim,
            surface: &mut surface,
            pacer: &mut pacer,
            config_saver: &mut saver,
            host: &mut host,
            state: &mut state,
        };

        let flow = dispatch_user_command(Command::SetStartupEnabled(true), t0, &mut ctx);
        assert!(matches!(flow, ControlFlow::Continue(())));
        assert_eq!(ctx.host.startup_calls, vec![true]);
        assert!(!ctx.sim.config().startup_enabled);
        assert!(!ctx.config_saver.is_dirty());
        assert_eq!(
            ctx.host
                .synced_settings
                .last()
                .map(|(c, _)| c.startup_enabled),
            Some(false)
        );
    }

    #[test]
    fn power_policy_auto_throttle_scales_sim_density_without_mutating_intensity() {
        use wf_core::BatteryMode;

        let t0 = Instant::now();
        let mut sim = Simulation::new(88);
        sim.apply_config(AppConfig::default());
        sim.apply_scene(Scene {
            monitors: vec![Rect::new(0, 0, 1920, 1080)],
            surfaces: vec![],
            cursor: None,
        });
        let base_intensity = sim.config().intensity;
        let ac_flakes = sim.ambient_flake_count();
        assert!(ac_flakes > 0);

        let mut surface = MockSurface::new();
        surface.visible = true;
        let mut pacer = FramePacer::new(t0);
        let mut saver = ConfigSaver::new();
        let mut host = MockCommandHost::new();
        let mut state = LoopState {
            mode: RunMode::Running,
            user_paused: false,
            power_paused: false,
            last_power_poll: t0,
        };
        let mut ctx = DispatchContext {
            sim: &mut sim,
            surface: &mut surface,
            pacer: &mut pacer,
            config_saver: &mut saver,
            host: &mut host,
            state: &mut state,
        };

        let _ = dispatch_user_command(
            Command::SetBatteryMode(BatteryMode::AutoThrottle),
            t0,
            &mut ctx,
        );

        // On battery -> 0.75 density scale.
        apply_power_policy(
            PowerState {
                on_battery: true,
                battery_saver: false,
                battery_percent: Some(65),
            },
            t0 + Duration::from_secs(5),
            &mut ctx,
        );
        let battery_flakes = ctx.sim.ambient_flake_count();
        assert!(battery_flakes < ac_flakes);
        assert_eq!(battery_flakes, ((ac_flakes as f64) * 0.75).round() as usize);
        assert!((ctx.sim.config().intensity - base_intensity).abs() <= f32::EPSILON);

        // Battery Saver -> 0.50 density scale.
        apply_power_policy(
            PowerState {
                on_battery: true,
                battery_saver: true,
                battery_percent: Some(20),
            },
            t0 + Duration::from_secs(10),
            &mut ctx,
        );
        let saver_flakes = ctx.sim.ambient_flake_count();
        assert!(saver_flakes < battery_flakes);
        assert_eq!(saver_flakes, ((ac_flakes as f64) * 0.50).round() as usize);
        assert!((ctx.sim.config().intensity - base_intensity).abs() <= f32::EPSILON);

        // AC restored -> 1.0 density scale restores baseline count.
        apply_power_policy(
            PowerState {
                on_battery: false,
                battery_saver: false,
                battery_percent: Some(90),
            },
            t0 + Duration::from_secs(15),
            &mut ctx,
        );
        assert_eq!(ctx.sim.ambient_flake_count(), ac_flakes);
        assert!((ctx.sim.config().intensity - base_intensity).abs() <= f32::EPSILON);
    }

    #[test]
    fn power_policy_scales_present_interval_and_preserves_user_pause() {
        use wf_core::BatteryMode;

        // Scaling and clamping behavior.
        assert_eq!(effective_present_interval(1.0), PRESENT_INTERVAL);
        assert_eq!(effective_present_interval(f32::NAN), PRESENT_INTERVAL);
        assert_eq!(effective_present_interval(f32::INFINITY), PRESENT_INTERVAL);
        assert_eq!(effective_present_interval(2.0), PRESENT_INTERVAL);
        assert_eq!(effective_present_interval(0.5), PRESENT_INTERVAL * 2);
        assert_eq!(effective_present_interval(0.0), PRESENT_INTERVAL * 4);

        let t0 = Instant::now();
        let mut pacer = FramePacer::new(t0);
        pacer.set_present_interval(effective_present_interval(0.5));
        pacer.mark_dirty();
        assert!(!pacer.due_present(t0 + PRESENT_INTERVAL));
        assert!(pacer.due_present(t0 + PRESENT_INTERVAL * 2));

        let mut sim = Simulation::new(77);
        let mut surface = MockSurface::new();
        surface.visible = true;
        let mut saver = ConfigSaver::new();
        let mut host = MockCommandHost::new();
        let mut state = LoopState {
            mode: RunMode::Running,
            user_paused: false,
            power_paused: false,
            last_power_poll: t0,
        };
        let mut ctx = DispatchContext {
            sim: &mut sim,
            surface: &mut surface,
            pacer: &mut pacer,
            config_saver: &mut saver,
            host: &mut host,
            state: &mut state,
        };

        // Switch to PauseOnBattery on AC -> still running.
        let _ = dispatch_user_command(
            Command::SetBatteryMode(BatteryMode::PauseOnBattery),
            t0,
            &mut ctx,
        );
        assert_eq!(ctx.state.mode, RunMode::Running);
        assert!(!ctx.state.power_paused);

        // Moving onto battery auto-pauses without marking user_paused.
        let on_battery = PowerState {
            on_battery: true,
            battery_saver: false,
            battery_percent: Some(60),
        };
        apply_power_policy(on_battery, t0 + Duration::from_secs(5), &mut ctx);
        assert!(ctx.state.power_paused);
        assert!(!ctx.state.user_paused);
        assert_eq!(ctx.state.mode, RunMode::Paused);
        assert!(ctx.sim.is_paused());
        assert!(!ctx.surface.visible);
        assert_eq!(ctx.host.tray_paused.last().copied(), Some(false));

        // Returning to AC auto-resumes when user did not pause.
        let on_ac = PowerState {
            on_battery: false,
            battery_saver: false,
            battery_percent: Some(65),
        };
        apply_power_policy(on_ac, t0 + Duration::from_secs(10), &mut ctx);
        assert!(!ctx.state.power_paused);
        assert_eq!(ctx.state.mode, RunMode::Resuming);

        // If the user paused manually, AC recovery must NOT auto-resume.
        ctx.state.mode = RunMode::Paused;
        ctx.state.user_paused = true;
        ctx.state.power_paused = true;
        apply_power_policy(on_ac, t0 + Duration::from_secs(15), &mut ctx);
        assert!(!ctx.state.power_paused);
        assert!(ctx.state.user_paused);
        assert_eq!(ctx.state.mode, RunMode::Paused);
    }

    #[test]
    fn sample_and_apply_cursor_forwards_active_samples_and_handles_disabled_or_error() {
        use wf_core::CursorSample;

        let monitor = Rect::new(0, 0, 1920, 1080);
        let mut sim = Simulation::with_config(
            55,
            SimConfig {
                auto_spawn: false,
                ..SimConfig::default()
            },
        );
        sim.apply_scene(Scene {
            monitors: vec![monitor],
            surfaces: vec![WindowSurface::app(
                WindowId(3),
                Rect::new(100, 200, 400, 400),
                true,
            )],
            cursor: None,
        });
        for x in (180..=260).step_by(4) {
            sim.spawn_ambient_flake(Flake::basic(x as f32, 195.0, 3.0, 0, 255), 0.0, 120.0);
        }
        sim.step(0.1);
        let initial_mass = sim.owner_drift_mass(WindowId(3));
        assert!(initial_mass > 0);

        let t0 = Instant::now();
        let mut sampler = CursorSamplerState::default();

        // When disabled, source is not sampled and drift mass stays intact.
        let _ = sim.apply_command(Command::SetCursorBrushEnabled(false));
        let mut disabled_source = ScriptedCursorSource {
            responses: VecDeque::from([Ok(CursorSample {
                x: 200,
                y: 198,
                active: true,
            })]),
            calls: 0,
        };
        sample_and_apply_cursor(&mut disabled_source, &mut sim, &mut sampler, t0);
        assert_eq!(disabled_source.calls, 0);
        assert_eq!(sim.owner_drift_mass(WindowId(3)), initial_mass);

        // Source errors pass None cleanly without panicking or altering drift.
        let _ = sim.apply_command(Command::SetCursorBrushEnabled(true));
        let mut err_source = ScriptedCursorSource {
            responses: VecDeque::from([Err("cursor query denied")]),
            calls: 0,
        };
        sample_and_apply_cursor(
            &mut err_source,
            &mut sim,
            &mut sampler,
            t0 + SIM_TICK_INTERVAL,
        );
        assert_eq!(err_source.calls, 1);
        assert_eq!(sim.owner_drift_mass(WindowId(3)), initial_mass);

        // Rapid active cursor sweep across the top ledge brushes away settled snow.
        let mut sweep_source = ScriptedCursorSource {
            responses: VecDeque::from([
                Ok(CursorSample {
                    x: 150,
                    y: 198,
                    active: true,
                }),
                Ok(CursorSample {
                    x: 280,
                    y: 198,
                    active: true,
                }),
            ]),
            calls: 0,
        };
        let t1 = t0 + SIM_TICK_INTERVAL * 2;
        sample_and_apply_cursor(&mut sweep_source, &mut sim, &mut sampler, t1);
        sample_and_apply_cursor(
            &mut sweep_source,
            &mut sim,
            &mut sampler,
            t1 + SIM_TICK_INTERVAL,
        );
        assert_eq!(sweep_source.calls, 2);
        assert!(
            sim.owner_drift_mass(WindowId(3)) < initial_mass,
            "expected cursor sweep to brush snow off window ledge"
        );
    }

    #[test]
    fn sample_and_apply_cursor_knocks_snowman_even_when_cursor_brush_disabled() {
        use wf_core::{CursorSample, Edge};

        let monitor = Rect::new(0, 0, 1920, 1080);
        let mut sim = Simulation::with_config(
            88,
            SimConfig {
                auto_spawn: false,
                ..SimConfig::default()
            },
        );
        sim.apply_scene(Scene {
            monitors: vec![monitor],
            surfaces: vec![WindowSurface::taskbar(
                WindowId(1),
                Rect::new(0, 1032, 1920, 1080),
                Edge::Top,
                true,
            )],
            cursor: None,
        });
        let _ = sim.apply_command(Command::SetCursorBrushEnabled(false));
        let _ = sim.apply_command(Command::SetToysEnabled(true));
        let _ = sim.apply_command(Command::TriggerSnowman);

        for _ in 0..80 {
            sim.step(0.05);
        }
        assert_eq!(sim.frame().snowmen.len(), 1);
        let man = sim.frame().snowmen[0];
        assert_eq!(man.visible_tiers, 3);
        let mx = man.x.round() as i32;
        let my = (man.baseline_y - 12.0).round() as i32;

        let mut source = ScriptedCursorSource {
            responses: VecDeque::from([
                Ok(CursorSample {
                    x: mx - 30,
                    y: my,
                    active: true,
                }),
                Ok(CursorSample {
                    x: mx + 30,
                    y: my,
                    active: true,
                }),
            ]),
            calls: 0,
        };
        let t0 = Instant::now();
        let mut sampler = CursorSamplerState::default();
        sample_and_apply_cursor(&mut source, &mut sim, &mut sampler, t0);
        sample_and_apply_cursor(&mut source, &mut sim, &mut sampler, t0 + SIM_TICK_INTERVAL);

        assert_eq!(source.calls, 2);
        assert_eq!(sim.frame().snowmen.len(), 1);
        assert_eq!(sim.frame().snowmen[0].visible_tiers, 2);
    }

    #[test]
    fn cursor_sample_after_frame_stall_uses_real_elapsed_dt_and_avoids_false_knock() {
        use wf_core::{CursorSample, Edge};

        let monitor = Rect::new(0, 0, 1920, 1080);
        let mut sim = Simulation::with_config(
            188,
            SimConfig {
                auto_spawn: false,
                ..SimConfig::default()
            },
        );
        sim.apply_scene(Scene {
            monitors: vec![monitor],
            surfaces: vec![WindowSurface::taskbar(
                WindowId(1),
                Rect::new(0, 1032, 1920, 1080),
                Edge::Top,
                true,
            )],
            cursor: None,
        });
        let _ = sim.apply_command(Command::SetCursorBrushEnabled(false));
        let _ = sim.apply_command(Command::SetToysEnabled(true));
        let _ = sim.apply_command(Command::TriggerSnowman);

        for _ in 0..80 {
            sim.step(0.05);
        }
        assert_eq!(sim.frame().snowmen.len(), 1);
        let man = sim.frame().snowmen[0];
        assert_eq!(man.visible_tiers, 3);
        let mx = man.x.round() as i32;
        let my = (man.baseline_y - 12.0).round() as i32;

        // 1) 60px over 150ms = 400 px/s (< 420 px/s threshold at 1x): must NOT knock a tier after a short stall.
        // 2) 120px over 2000ms (> 250ms gap): re-baselines cleanly and must NOT knock.
        // 3) sampler.reset() (pause/resume or tray menu): re-baselines cleanly and must NOT knock.
        // 4) 60px over 16ms = 3750 px/s (> 420 px/s threshold at 1x): MUST knock 1 tier.
        let mut source = ScriptedCursorSource {
            responses: VecDeque::from([
                Ok(CursorSample {
                    x: mx - 30,
                    y: my,
                    active: true,
                }),
                Ok(CursorSample {
                    x: mx + 30,
                    y: my,
                    active: true,
                }),
                Ok(CursorSample {
                    x: mx + 90,
                    y: my,
                    active: true,
                }),
                Ok(CursorSample {
                    x: mx - 60,
                    y: my,
                    active: true,
                }),
                Ok(CursorSample {
                    x: mx - 30,
                    y: my,
                    active: true,
                }),
                Ok(CursorSample {
                    x: mx + 30,
                    y: my,
                    active: true,
                }),
            ]),
            calls: 0,
        };
        let t0 = Instant::now();
        let mut sampler = CursorSamplerState::default();
        sample_and_apply_cursor(&mut source, &mut sim, &mut sampler, t0);
        sample_and_apply_cursor(
            &mut source,
            &mut sim,
            &mut sampler,
            t0 + Duration::from_millis(150),
        );
        assert_eq!(
            sim.frame().snowmen[0].visible_tiers,
            3,
            "slow sweep after 150ms stall must not trigger false snowman knock"
        );

        // 2000ms gap across snowman must re-baseline cleanly without knocking.
        sample_and_apply_cursor(
            &mut source,
            &mut sim,
            &mut sampler,
            t0 + Duration::from_millis(2150),
        );
        assert_eq!(
            sim.frame().snowmen[0].visible_tiers,
            3,
            "2000ms stall gap must re-baseline without false snowman knock"
        );

        // Explicit reset (pause/resume or tray menu) followed by jump across snowman must re-baseline.
        sampler.reset();
        sample_and_apply_cursor(
            &mut source,
            &mut sim,
            &mut sampler,
            t0 + Duration::from_millis(2166),
        );
        assert_eq!(
            sim.frame().snowmen[0].visible_tiers,
            3,
            "sampler reset must re-baseline Simulation cursor without false knock"
        );

        sample_and_apply_cursor(
            &mut source,
            &mut sim,
            &mut sampler,
            t0 + Duration::from_millis(2200),
        );
        sample_and_apply_cursor(
            &mut source,
            &mut sim,
            &mut sampler,
            t0 + Duration::from_millis(2216),
        );
        assert_eq!(
            sim.frame().snowmen[0].visible_tiers,
            2,
            "brisk 16ms sweep must still knock snowman tier cleanly"
        );
    }

    #[test]
    fn cursor_sample_after_delayed_snapshot_rebaselines_without_knock() {
        use std::cell::Cell;
        use std::rc::Rc;
        use wf_core::{CursorSample, Edge};

        struct DelayedClockCursorSource {
            inner: ScriptedCursorSource,
            clock: Rc<Cell<Instant>>,
            delay_on_call_2: Duration,
        }
        impl CursorSource for DelayedClockCursorSource {
            type Error = &'static str;

            fn sample_cursor(&mut self) -> Result<CursorSample, Self::Error> {
                let res = self.inner.sample_cursor();
                if self.inner.calls == 2 {
                    self.clock.set(self.clock.get() + self.delay_on_call_2);
                }
                res
            }
        }

        let monitor = Rect::new(0, 0, 1920, 1080);
        let mut sim = Simulation::with_config(
            189,
            SimConfig {
                auto_spawn: false,
                ..SimConfig::default()
            },
        );
        sim.apply_scene(Scene {
            monitors: vec![monitor],
            surfaces: vec![WindowSurface::taskbar(
                WindowId(1),
                Rect::new(0, 1032, 1920, 1080),
                Edge::Top,
                true,
            )],
            cursor: None,
        });
        let _ = sim.apply_command(Command::SetCursorBrushEnabled(false));
        let _ = sim.apply_command(Command::SetToysEnabled(true));
        let _ = sim.apply_command(Command::TriggerSnowman);
        for _ in 0..80 {
            sim.step(0.05);
        }
        assert_eq!(sim.frame().snowmen.len(), 1);
        let man = sim.frame().snowmen[0];
        assert_eq!(man.visible_tiers, 3);
        let mx = man.x.round() as i32;
        let my = (man.baseline_y - 12.0).round() as i32;

        // Iteration 1 sets baseline at t0. Iteration 2 begins 17ms later, then snapshot work delays 300ms
        // before OS cursor read happens at t0 + 317ms with a 120px move (~378 px/s < 420 px/s, > 250ms stall):
        // stamping at read time re-baselines instead of misclassifying as 17ms velocity.
        let t0 = Instant::now();
        let clock = Rc::new(Cell::new(t0));
        let mut source = DelayedClockCursorSource {
            inner: ScriptedCursorSource {
                responses: VecDeque::from([
                    Ok(CursorSample {
                        x: mx - 60,
                        y: my,
                        active: true,
                    }),
                    Ok(CursorSample {
                        x: mx + 60,
                        y: my,
                        active: true,
                    }),
                    Ok(CursorSample {
                        x: mx - 30,
                        y: my,
                        active: true,
                    }),
                    Ok(CursorSample {
                        x: mx + 30,
                        y: my,
                        active: true,
                    }),
                ]),
                calls: 0,
            },
            clock: Rc::clone(&clock),
            delay_on_call_2: Duration::from_millis(300),
        };
        let mut sampler = CursorSamplerState::default();
        sample_and_apply_cursor_with_clock(&mut source, &mut sim, &mut sampler, || clock.get());

        clock.set(t0 + Duration::from_millis(17));
        sample_and_apply_cursor_with_clock(&mut source, &mut sim, &mut sampler, || clock.get());
        assert_eq!(
            sim.frame().snowmen[0].visible_tiers,
            3,
            "300ms snapshot delay before OS cursor read must re-baseline without false knock"
        );

        // Next legitimate continuous 16ms brisk swipe still knocks cleanly.
        let t2 = clock.get() + Duration::from_millis(16);
        clock.set(t2);
        sample_and_apply_cursor_with_clock(&mut source, &mut sim, &mut sampler, || clock.get());
        clock.set(t2 + Duration::from_millis(16));
        sample_and_apply_cursor_with_clock(&mut source, &mut sim, &mut sampler, || clock.get());
        assert_eq!(
            sim.frame().snowmen[0].visible_tiers,
            2,
            "legitimate 60Hz brisk sweep after recovery must knock snowman tier"
        );
    }

    #[test]
    fn customization_commands_persist_while_interactive_toys_stay_transient() {
        use wf_core::WinterTheme;

        let t0 = Instant::now();
        let mut sim = Simulation::new(2026);
        let mut surface = MockSurface::new();
        let mut pacer = FramePacer::new(t0);
        let mut saver = ConfigSaver::new();
        let mut host = MockCommandHost::new();
        let mut state = LoopState {
            mode: RunMode::Running,
            user_paused: false,
            power_paused: false,
            last_power_poll: t0,
        };
        let mut ctx = DispatchContext {
            sim: &mut sim,
            surface: &mut surface,
            pacer: &mut pacer,
            config_saver: &mut saver,
            host: &mut host,
            state: &mut state,
        };

        let persistent_cmds = [
            Command::SetTheme(WinterTheme::ArcticAurora),
            Command::SetFlakeSize(1.65),
            Command::SetSnowDepth(1.80),
            Command::SetMeltSpeed(0.95),
            Command::SetFrostVignette(0.75),
        ];

        for (idx, cmd) in persistent_cmds.into_iter().enumerate() {
            let now = t0 + Duration::from_millis((idx as u64 + 1) * 10);
            ctx.pacer.mark_presented(now);
            assert!(!ctx.config_saver.is_dirty());
            let flow = dispatch_user_command(cmd, now, &mut ctx);
            assert!(matches!(flow, ControlFlow::Continue(())));
            assert!(ctx.pacer.has_unpresented_update);
            assert!(
                ctx.config_saver.is_dirty(),
                "persistent command {cmd:?} must mark ConfigSaver dirty"
            );
            assert!(ctx.config_saver.flush_now(|| Ok::<(), &str>(())));
            assert!(!ctx.config_saver.is_dirty());
        }

        let cfg = ctx.sim.config();
        assert_eq!(cfg.theme, WinterTheme::ArcticAurora);
        assert!((cfg.flake_size - 1.65).abs() <= f32::EPSILON);
        assert!((cfg.snow_depth - 1.80).abs() <= f32::EPSILON);
        assert!((cfg.melt_speed - 0.95).abs() <= f32::EPSILON);
        assert!((cfg.frost_vignette - 0.75).abs() <= f32::EPSILON);

        for (idx, cmd) in [
            Command::TriggerSnowplow,
            Command::TriggerSnowman,
            Command::ShakeAllSnow,
        ]
        .into_iter()
        .enumerate()
        {
            let now = t0 + Duration::from_millis(100 + (idx as u64 + 1) * 10);
            ctx.pacer.mark_presented(now);
            let flow = dispatch_user_command(cmd, now, &mut ctx);
            assert!(matches!(flow, ControlFlow::Continue(())));
            assert!(ctx.pacer.has_unpresented_update);
            assert!(
                !ctx.config_saver.is_dirty(),
                "transient command {cmd:?} must not mark ConfigSaver dirty"
            );
        }
    }

    #[test]
    fn sanitize_display_scale_respects_reported_os_dpi_and_bounds() {
        assert!((sanitize_display_scale(1.0) - 1.0).abs() <= f32::EPSILON);
        assert!((sanitize_display_scale(1.25) - 1.25).abs() <= f32::EPSILON);
        assert!((sanitize_display_scale(2.0) - 2.0).abs() <= f32::EPSILON);
        assert!((sanitize_display_scale(3.5) - 2.5).abs() <= f32::EPSILON);
        assert!((sanitize_display_scale(0.5) - 1.0).abs() <= f32::EPSILON);
        assert!((sanitize_display_scale(0.0) - 1.0).abs() <= f32::EPSILON);
        assert!((sanitize_display_scale(f32::NAN) - 1.0).abs() <= f32::EPSILON);
        assert!((sanitize_display_scale(f32::INFINITY) - 1.0).abs() <= f32::EPSILON);

        let os_scale = wf_win32::primary_display_scale();
        assert!((effective_display_scale() - os_scale).abs() <= f32::EPSILON);
    }

    #[test]
    fn layout_changed_updates_display_scale_across_change_snapshot_and_resume_paths() {
        let m_1080p = Rect::new(0, 0, 1920, 1080);
        let m_1440p = Rect::new(0, 0, 2560, 1440);
        let m_4k = Rect::new(0, 0, 3840, 2160);
        let expected_scale = effective_display_scale();
        let t0 = Instant::now();

        // 1) handle_display_change updates sim.display_scale() when monitor layout changes.
        let mut sim = Simulation::new(1);
        sim.set_display_scale(0.8);
        let mut tracker = ScriptedSceneSource {
            responses: VecDeque::from([Ok(Scene {
                monitors: vec![m_4k],
                surfaces: vec![],
                cursor: None,
            })]),
        };
        let mut surface = MockSurface::new();
        let mut display = DisplaySyncState {
            last_monitors: vec![m_1080p],
            pending_display_dirty: false,
            consecutive_errors: 0,
        };
        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("handle_display_change should succeed");
        assert!((sim.display_scale() - expected_scale).abs() <= f32::EPSILON);

        // 2) run_scheduled_snapshot updates sim.display_scale() when layout changes.
        sim.set_display_scale(0.8);
        let mut tracker = ScriptedSceneSource {
            responses: VecDeque::from([Ok(Scene {
                monitors: vec![m_1440p],
                surfaces: vec![],
                cursor: None,
            })]),
        };
        let mut pacer = FramePacer::new(t0);
        run_scheduled_snapshot(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            &mut pacer,
            false,
            t0 + SNAPSHOT_INTERVAL,
        )
        .expect("run_scheduled_snapshot should succeed");
        assert!((sim.display_scale() - expected_scale).abs() <= f32::EPSILON);
        assert_eq!(display.last_monitors, vec![m_1440p]);

        // 3) try_complete_resume updates sim.display_scale() when layout changes.
        sim.set_display_scale(0.8);
        sim.set_paused(true);
        let mut tracker = ScriptedSceneSource {
            responses: VecDeque::from([Ok(Scene {
                monitors: vec![m_4k],
                surfaces: vec![],
                cursor: None,
            })]),
        };
        let completed = try_complete_resume(&mut tracker, &mut sim, &mut surface, &mut display)
            .expect("try_complete_resume should succeed");
        assert!(completed);
        assert!((sim.display_scale() - expected_scale).abs() <= f32::EPSILON);
        assert_eq!(display.last_monitors, vec![m_4k]);
    }

    #[test]
    fn frame_pacer_set_throttle_scale_throttles_sim_snapshot_and_present_wakeups() {
        let t0 = Instant::now();
        let mut pacer = FramePacer::new(t0);
        assert_eq!(pacer.sim_interval, SIM_TICK_INTERVAL);
        assert_eq!(pacer.snapshot_interval, SNAPSHOT_INTERVAL);
        assert_eq!(pacer.present_interval, PRESENT_INTERVAL);
        assert!((pacer.sim_dt_secs() - SIM_DT_SECS).abs() <= f32::EPSILON);

        // Half speed (on battery): scaled sim (~33.33ms), scaled snapshot (> base, <= 100ms), 32ms present.
        pacer.set_throttle_scale(0.5);
        assert_eq!(pacer.present_interval, PRESENT_INTERVAL * 2);
        assert!(pacer.sim_interval > SIM_TICK_INTERVAL);
        assert!(pacer.sim_interval <= Duration::from_millis(34));
        assert!(pacer.snapshot_interval > SNAPSHOT_INTERVAL);
        assert!(pacer.snapshot_interval <= Duration::from_millis(100));
        assert!(pacer.sim_dt_secs() > SIM_DT_SECS);
        assert!(pacer.sim_dt_secs() <= 0.05);

        // At +20ms: neither scaled sim (~33.33ms) nor scaled snapshot (~32ms) is due yet.
        let t_early = t0 + Duration::from_millis(20);
        pacer.advance_clock(t_early);
        assert!(!pacer.pop_sim_step());
        assert!(!pacer.due_snapshot(t_early));
        assert_eq!(
            pacer.next_deadline(t_early),
            (t0 + pacer.sim_interval).min(t0 + pacer.snapshot_interval)
        );

        // At +35ms: sim fires once and snapshot deadline is reached at snapshot_interval.
        let t_sim = t0 + Duration::from_millis(35);
        pacer.advance_clock(t_sim);
        assert!(pacer.pop_sim_step());
        assert!(!pacer.pop_sim_step());
        assert!(pacer.due_snapshot(t0 + pacer.snapshot_interval));

        // Extreme low scale clamps sim_interval <= 50ms, snapshot_interval <= 100ms, sim_dt <= 0.05.
        pacer.set_throttle_scale(0.1);
        assert_eq!(pacer.sim_interval, Duration::from_millis(50));
        assert_eq!(pacer.snapshot_interval, Duration::from_millis(100));
        assert_eq!(pacer.present_interval, PRESENT_INTERVAL * 4);
        assert!((pacer.sim_dt_secs() - 0.05).abs() <= 1e-6);

        // Non-positive or non-finite scales fall back to baseline sim/snapshot intervals.
        for bad in [0.0, -0.5, f32::NAN, f32::INFINITY] {
            pacer.set_throttle_scale(bad);
            assert_eq!(pacer.sim_interval, SIM_TICK_INTERVAL);
            assert_eq!(pacer.snapshot_interval, SNAPSHOT_INTERVAL);
        }

        // Scale >= 1.0 restores full 60 FPS intervals.
        pacer.set_throttle_scale(1.5);
        assert_eq!(pacer.sim_interval, SIM_TICK_INTERVAL);
        assert_eq!(pacer.snapshot_interval, SNAPSHOT_INTERVAL);
        assert_eq!(pacer.present_interval, PRESENT_INTERVAL);
    }

    #[test]
    fn display_change_dirty_without_layout_change_refreshes_display_scales() {
        let m_1080p = Rect::new(0, 0, 1920, 1080);
        let expected_scale = effective_display_scale();
        let mut sim = Simulation::new(2);
        sim.set_display_scale(0.8);
        let mut tracker = ScriptedSceneSource {
            responses: VecDeque::from([Ok(Scene {
                monitors: vec![m_1080p],
                surfaces: vec![],
                cursor: None,
            })]),
        };
        let mut surface = MockSurface::new();
        let mut display = DisplaySyncState {
            last_monitors: vec![m_1080p],
            pending_display_dirty: true,
            consecutive_errors: 0,
        };

        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("handle_display_change should succeed");
        assert!((sim.display_scale() - expected_scale).abs() <= f32::EPSILON);
        assert!(!display.pending_display_dirty);
    }

    #[test]
    fn tray_display_changed_forces_dpi_refresh_even_when_monitor_rects_match() {
        let m_1080p = Rect::new(0, 0, 1920, 1080);
        let expected_scale = effective_display_scale();
        let mut sim = Simulation::new(3);
        sim.set_display_scale(0.8);
        let mut tracker = ScriptedSceneSource {
            responses: VecDeque::from([Ok(Scene {
                monitors: vec![m_1080p],
                surfaces: vec![],
                cursor: None,
            })]),
        };
        let mut surface = MockSurface::new();
        let mut display = DisplaySyncState {
            last_monitors: vec![m_1080p],
            pending_display_dirty: false,
            consecutive_errors: 0,
        };
        let mut display_change_requested = false;
        mark_tray_display_changed(&mut display, &mut display_change_requested);
        assert!(display_change_requested);
        assert!(display.pending_display_dirty);

        apply_display_event(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("apply_display_event should succeed");
        assert!((sim.display_scale() - expected_scale).abs() <= f32::EPSILON);
        assert!(surface.invalidations > 0);
        assert!(!display.pending_display_dirty);
    }

    #[test]
    fn simulated_mixed_dpi_hotplug_sequence_rebuilds_and_rescales_cleanly() {
        let m_primary = Rect::new(0, 0, 1920, 1080);
        let m_secondary_4k = Rect::new(1920, 0, 5760, 2160);
        let m_portrait_neg = Rect::new(-1080, 0, 0, 1920);

        let mut sim = Simulation::new(0x707_D91);
        sim.set_display_scale(1.0);
        sim.set_monitor_scales(vec![(m_primary, 1.0), (m_secondary_4k, 2.0)]);

        let scene_dual = Scene {
            monitors: vec![m_primary, m_secondary_4k],
            surfaces: vec![WindowSurface::app(
                WindowId(10),
                Rect::new(2200, 200, 3200, 700),
                true,
            )],
            cursor: None,
        };
        let scene_unplugged = Scene {
            monitors: vec![m_primary],
            surfaces: vec![WindowSurface::app(
                WindowId(11),
                Rect::new(100, 120, 900, 620),
                true,
            )],
            cursor: None,
        };
        let scene_portrait = Scene {
            monitors: vec![m_portrait_neg, m_primary],
            surfaces: vec![WindowSurface::app(
                WindowId(12),
                Rect::new(-900, 200, -100, 700),
                true,
            )],
            cursor: None,
        };
        let scene_dpi_only = scene_portrait.clone();

        let mut tracker = ScriptedSceneSource {
            responses: VecDeque::from([
                Ok(scene_dual),
                Ok(scene_unplugged),
                Ok(scene_portrait),
                Ok(scene_dpi_only),
            ]),
        };
        let mut surface = MockSurface::new();
        let mut display = DisplaySyncState::default();
        let mut display_change_requested = false;

        // 1) Initial dual mixed-DPI layout.
        display.pending_display_dirty = true;
        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("step 1 dual monitor sync should succeed");
        assert_eq!(surface.synced.len(), 1);
        assert_eq!(surface.synced[0], vec![m_primary, m_secondary_4k]);

        // 2) Unplug 4K secondary monitor.
        display.pending_display_dirty = true;
        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("step 2 monitor unplug should succeed");
        assert_eq!(surface.synced.len(), 2);
        assert_eq!(surface.synced[1], vec![m_primary]);

        // 3) Plug negative-origin portrait monitor at 200%.
        sim.set_monitor_scales(vec![(m_portrait_neg, 2.0), (m_primary, 1.0)]);
        display.pending_display_dirty = true;
        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("step 3 negative-origin portrait hotplug should succeed");
        assert_eq!(surface.synced.len(), 3);
        assert_eq!(surface.synced[2], vec![m_portrait_neg, m_primary]);

        // 4) Tray/WM_DPICHANGED refresh without geometry change invalidates overlays cleanly.
        let prev_invalidations = surface.invalidations;
        mark_tray_display_changed(&mut display, &mut display_change_requested);
        apply_display_event(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut display,
            RunMode::Running,
        )
        .expect("step 4 DPI-only refresh should succeed");
        assert!(surface.invalidations > prev_invalidations);
        assert!(!display.pending_display_dirty);
        sim.step(1.0 / 60.0);
        assert!(
            sim.frame()
                .flakes
                .iter()
                .all(|f| f.x.is_finite() && f.y.is_finite())
        );
    }

    #[test]
    fn check_for_updates_command_triggers_manual_check_without_dirtying_config() {
        let t0 = Instant::now();
        let monitor = Rect::new(0, 0, 1920, 1080);
        let mut sim = Simulation::with_config(
            29,
            SimConfig {
                auto_spawn: false,
                ..SimConfig::default()
            },
        );
        sim.apply_scene(Scene {
            monitors: vec![monitor],
            surfaces: Vec::new(),
            cursor: None,
        });

        let mut surface = MockSurface::new();
        surface.visible = true;
        let mut pacer = FramePacer::new(t0);
        let mut saver = ConfigSaver::new();
        let mut host = MockCommandHost::new();
        let mut state = LoopState {
            mode: RunMode::Running,
            user_paused: false,
            power_paused: false,
            last_power_poll: t0,
        };
        let mut ctx = DispatchContext {
            sim: &mut sim,
            surface: &mut surface,
            pacer: &mut pacer,
            config_saver: &mut saver,
            host: &mut host,
            state: &mut state,
        };

        let flow = dispatch_user_command(
            Command::CheckForUpdates,
            t0 + Duration::from_millis(10),
            &mut ctx,
        );
        assert!(matches!(flow, ControlFlow::Continue(())));
        assert_eq!(
            ctx.host.requested_update_checks,
            vec![UpdateCheckKind::Manual]
        );
        assert!(!ctx.config_saver.is_dirty());
        assert!(!ctx.state.user_paused);

        let flow_auto = dispatch_user_command(
            Command::SetAutoUpdateCheckEnabled(false),
            t0 + Duration::from_millis(20),
            &mut ctx,
        );
        assert!(matches!(flow_auto, ControlFlow::Continue(())));
        assert!(!ctx.sim.config().auto_update_check_enabled);
        assert!(ctx.config_saver.is_dirty());
    }

    #[test]
    fn auto_update_notification_deduplicates_same_tag_and_stays_silent_when_up_to_date_or_offline()
    {
        let t0 = Instant::now();
        let mut poll_state = UpdatePollState::new(t0);
        assert!(!poll_state.due_auto_check(t0, true));
        assert!(poll_state.due_auto_check(t0 + AUTO_UPDATE_INITIAL_DELAY, true));
        assert!(!poll_state.due_auto_check(t0 + AUTO_UPDATE_INITIAL_DELAY, false));

        poll_state.mark_auto_check_started(t0 + AUTO_UPDATE_INITIAL_DELAY);
        assert!(!poll_state.due_auto_check(
            t0 + AUTO_UPDATE_INITIAL_DELAY + Duration::from_secs(60),
            true
        ));
        assert!(poll_state.due_auto_check(
            t0 + AUTO_UPDATE_INITIAL_DELAY + AUTO_UPDATE_POLL_INTERVAL,
            true
        ));

        let mut host = MockCommandHost::new();
        // Automatic failure and up-to-date remain silent so offline users are never bothered.
        handle_update_check_event(
            UpdateCheckEvent {
                kind: UpdateCheckKind::Automatic,
                outcome: UpdateCheckOutcome::Failed("offline".to_string()),
            },
            &mut poll_state,
            &mut host,
        );
        assert!(host.tray_notifications.is_empty());

        handle_update_check_event(
            UpdateCheckEvent {
                kind: UpdateCheckKind::Automatic,
                outcome: UpdateCheckOutcome::UpToDate,
            },
            &mut poll_state,
            &mut host,
        );
        assert!(host.tray_notifications.is_empty());
        assert_eq!(host.tray_available_updates, vec![None]);

        // First automatic detection of v0.9.0 shows one clickable release toast AND interactive prompt.
        handle_update_check_event(
            UpdateCheckEvent {
                kind: UpdateCheckKind::Automatic,
                outcome: UpdateCheckOutcome::UpdateAvailable {
                    tag: "v0.9.0".to_string(),
                },
            },
            &mut poll_state,
            &mut host,
        );
        assert_eq!(host.update_install_prompts, vec!["v0.9.0".to_string()]);
        assert_eq!(host.tray_notifications.len(), 1);
        assert!(host.tray_notifications[0].2);
        assert!(host.tray_notifications[0].1.contains("v0.9.0"));

        // Second automatic detection of the exact same tag suppresses duplicate toast/prompt spam.
        handle_update_check_event(
            UpdateCheckEvent {
                kind: UpdateCheckKind::Automatic,
                outcome: UpdateCheckOutcome::UpdateAvailable {
                    tag: "v0.9.0".to_string(),
                },
            },
            &mut poll_state,
            &mut host,
        );
        assert_eq!(host.update_install_prompts.len(), 1);
        assert_eq!(host.tray_notifications.len(), 1);
    }

    #[test]
    fn manual_update_check_notifies_on_up_to_date_and_failure() {
        let mut poll_state = UpdatePollState::new(Instant::now());
        let mut host = MockCommandHost::new();

        handle_update_check_event(
            UpdateCheckEvent {
                kind: UpdateCheckKind::Manual,
                outcome: UpdateCheckOutcome::UpToDate,
            },
            &mut poll_state,
            &mut host,
        );
        assert_eq!(host.tray_notifications.len(), 1);
        assert_eq!(host.tray_notifications[0].0, "Window Frost is Up to Date");
        assert!(!host.tray_notifications[0].2);

        handle_update_check_event(
            UpdateCheckEvent {
                kind: UpdateCheckKind::Manual,
                outcome: UpdateCheckOutcome::Failed("timed out".to_string()),
            },
            &mut poll_state,
            &mut host,
        );
        assert_eq!(host.tray_notifications.len(), 2);
        assert_eq!(host.tray_notifications[1].0, "Update Check Failed");
        assert!(host.tray_notifications[1].1.contains("timed out"));
        assert!(!host.tray_notifications[1].2);
    }

    #[test]
    fn update_prompt_accept_starts_install_and_decline_is_noop() {
        let mut host = MockCommandHost::new();
        handle_update_prompt_outcome(
            UpdatePromptOutcome::InstallDeclined {
                tag: "v0.9.0".to_string(),
            },
            &mut host,
        );
        assert!(host.started_update_installs.is_empty());
        assert!(host.tray_notifications.is_empty());

        handle_update_prompt_outcome(
            UpdatePromptOutcome::InstallAccepted {
                tag: "v0.9.0".to_string(),
            },
            &mut host,
        );
        assert_eq!(host.started_update_installs, vec!["v0.9.0".to_string()]);
        assert_eq!(host.tray_notifications.len(), 1);
        assert_eq!(host.tray_notifications[0].0, "Updating Window Frost");
        assert!(host.update_error_prompts.is_empty());

        handle_update_prompt_outcome(UpdatePromptOutcome::OpenReleasesAccepted, &mut host);
        assert_eq!(host.release_page_opens, 1);
    }

    #[test]
    fn update_install_ready_returns_relaunch_path_and_failure_offers_releases_fallback() {
        let mut host = MockCommandHost::new();
        let target_exe = PathBuf::from("C:\\Apps\\window-frost.exe");
        let relaunch = handle_update_install_outcome(
            UpdateInstallOutcome::ReadyToRelaunch {
                exe_path: target_exe.clone(),
                tag: "v0.9.0".to_string(),
            },
            &mut host,
        );
        assert_eq!(relaunch, Some(target_exe));
        assert!(host.update_error_prompts.is_empty());

        let none_path = handle_update_install_outcome(
            UpdateInstallOutcome::Failed {
                tag: "v0.9.0".to_string(),
                error: "checksum mismatch".to_string(),
            },
            &mut host,
        );
        assert_eq!(none_path, None);
        assert_eq!(
            host.update_error_prompts,
            vec![("v0.9.0".to_string(), "checksum mismatch".to_string())]
        );
    }
}
