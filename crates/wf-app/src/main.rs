//! Window Frost desktop entry point.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use wf_core::{Command, Frame, Rect, SceneSource};
use wf_render::SoftwareRasterizer;
use wf_sim::Simulation;
use wf_win32::{DesktopTracker, OverlayPresenter, SingleInstanceGuard, TrayCommand, TrayHost};

const SIM_DT_SECS: f32 = 1.0 / 60.0;
const SIM_TICK_INTERVAL: Duration = Duration::from_nanos(16_666_667);
const PRESENT_INTERVAL: Duration = Duration::from_millis(33);
const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(50);
const PAUSED_WAIT_INTERVAL: Duration = Duration::from_millis(250);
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

#[derive(Debug, Clone)]
struct FramePacer {
    last_tick: Instant,
    accumulator: Duration,
    last_snapshot: Instant,
    last_present: Instant,
    has_unpresented_update: bool,
}

impl FramePacer {
    fn new(now: Instant) -> Self {
        Self {
            last_tick: now,
            accumulator: Duration::ZERO,
            last_snapshot: now,
            last_present: now,
            has_unpresented_update: false,
        }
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
        now.saturating_duration_since(self.last_snapshot) >= SNAPSHOT_INTERVAL
    }

    fn mark_snapshot(&mut self, now: Instant, updated: bool) {
        self.last_snapshot = now;
        if updated {
            self.has_unpresented_update = true;
        }
    }

    fn pop_sim_step(&mut self) -> bool {
        if self.accumulator >= SIM_TICK_INTERVAL {
            self.accumulator -= SIM_TICK_INTERVAL;
            self.has_unpresented_update = true;
            true
        } else {
            false
        }
    }

    fn due_present(&self, now: Instant) -> bool {
        self.has_unpresented_update
            && now.saturating_duration_since(self.last_present) >= PRESENT_INTERVAL
    }

    fn mark_presented(&mut self, now: Instant) {
        self.last_present = now;
        self.has_unpresented_update = false;
    }

    fn next_deadline(&self, now: Instant) -> Instant {
        let next_sim = now + SIM_TICK_INTERVAL.saturating_sub(self.accumulator);
        let next_snapshot = self.last_snapshot + SNAPSHOT_INTERVAL;
        let mut deadline = next_sim.min(next_snapshot);
        if self.has_unpresented_update {
            deadline = deadline.min(self.last_present + PRESENT_INTERVAL);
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

fn handle_display_change<S: SceneSource, O: OverlaySurface>(
    tracker: &mut S,
    sim: &mut Simulation,
    surface: &mut O,
    last_monitors: &mut Vec<Rect>,
    mode: RunMode,
    pending_display_dirty: &mut bool,
    consecutive_errors: &mut u32,
) -> Result<(), String> {
    let Ok(fresh) = tracker.snapshot() else {
        *pending_display_dirty = true;
        return Ok(());
    };

    let layout_changed = fresh.monitors != *last_monitors;
    let needs_rebuild = layout_changed || *pending_display_dirty;
    *last_monitors = fresh.monitors.clone();
    sim.apply_scene(fresh);

    if !needs_rebuild {
        *pending_display_dirty = false;
        return Ok(());
    }

    surface.invalidate_all();
    if mode == RunMode::Running {
        let rebuilt = sync_and_present_with_recovery(
            surface,
            last_monitors,
            sim.frame(),
            consecutive_errors,
        )?;
        *pending_display_dirty = !rebuilt;
    } else {
        *pending_display_dirty = false;
    }
    Ok(())
}

fn apply_display_event<S: SceneSource, O: OverlaySurface>(
    tracker: &mut S,
    sim: &mut Simulation,
    surface: &mut O,
    last_monitors: &mut Vec<Rect>,
    mode: RunMode,
    pending_display_dirty: &mut bool,
    consecutive_errors: &mut u32,
) -> Result<(), String> {
    if mode == RunMode::Resuming {
        // try_complete_resume owns the single fresh snapshot for this tick.
        *pending_display_dirty = true;
        return Ok(());
    }
    handle_display_change(
        tracker,
        sim,
        surface,
        last_monitors,
        mode,
        pending_display_dirty,
        consecutive_errors,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_scheduled_snapshot<S: SceneSource, O: OverlaySurface>(
    tracker: &mut S,
    sim: &mut Simulation,
    surface: &mut O,
    last_monitors: &mut Vec<Rect>,
    pacer: &mut FramePacer,
    had_activity: bool,
    now: Instant,
    pending_display_dirty: &mut bool,
    consecutive_errors: &mut u32,
) -> Result<(), String> {
    pace_after_commands(pacer, had_activity, now);
    if !pacer.due_snapshot(now) {
        return Ok(());
    }
    if *pending_display_dirty {
        handle_display_change(
            tracker,
            sim,
            surface,
            last_monitors,
            RunMode::Running,
            pending_display_dirty,
            consecutive_errors,
        )?;
        pacer.mark_snapshot(now, !*pending_display_dirty);
    } else {
        match tracker.snapshot() {
            Ok(scene) => {
                let layout_changed = scene.monitors != *last_monitors;
                *last_monitors = scene.monitors.clone();
                sim.apply_scene(scene);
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
    last_monitors: &mut Vec<Rect>,
    pending_display_dirty: &mut bool,
    consecutive_errors: &mut u32,
) -> Result<bool, String> {
    let Ok(fresh) = tracker.snapshot() else {
        return Ok(false);
    };
    let layout_changed = fresh.monitors != *last_monitors;
    let monitors = fresh.monitors.clone();
    sim.apply_scene(fresh);

    if *pending_display_dirty || layout_changed {
        surface.invalidate_all();
    }

    let uploaded =
        sync_and_present_with_recovery(surface, &monitors, sim.frame(), consecutive_errors)?;
    if !uploaded {
        *pending_display_dirty = true;
        sim.set_paused(true);
        surface.set_visible(false);
        return Ok(false);
    }

    *pending_display_dirty = false;
    *last_monitors = monitors;
    sim.set_paused(false);
    surface.set_visible(true);
    Ok(true)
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

    let Some(_instance_guard) = SingleInstanceGuard::acquire("Local\\WindowFrostSingleInstance")?
    else {
        return Ok(());
    };

    let mut tracker = DesktopTracker::new()?;
    let mut presenter = OverlayPresenter::new()?;
    let mut tray = TrayHost::new()?;
    let mut sim = Simulation::new(initial_seed());
    let mut rasterizer = SoftwareRasterizer::new();

    let initial_scene = tracker.snapshot()?;
    let mut last_monitors = initial_scene.monitors.clone();
    sim.apply_scene(initial_scene);

    let mut consecutive_present_errors = 0u32;
    {
        let mut surface = Win32Surface {
            presenter: &mut presenter,
            rasterizer: &mut rasterizer,
        };
        let _ = sync_and_present_with_recovery(
            &mut surface,
            &last_monitors,
            sim.frame(),
            &mut consecutive_present_errors,
        )
        .map_err(std::io::Error::other)?;
    }

    let mut mode = RunMode::Running;
    let mut pacer = FramePacer::new(Instant::now());
    let mut pending_display_dirty = false;

    loop {
        tray.maintain();
        let commands = tray.take_commands();
        let display_dirty = presenter.take_display_dirty();
        let menu_ran = tray.take_menu_activity();
        let had_activity = !commands.is_empty() || display_dirty || menu_ran;
        if display_dirty {
            pending_display_dirty = true;
        }
        let mut display_change_requested = display_dirty;

        for cmd in commands {
            match cmd {
                TrayCommand::App(Command::Quit) => return Ok(()),
                TrayCommand::App(Command::TogglePause) => match mode {
                    RunMode::Running => {
                        sim.set_paused(true);
                        tray.set_paused(true);
                        presenter.set_visible(false);
                        pacer.reset_after_pause_or_menu(Instant::now());
                        mode = RunMode::Paused;
                    }
                    RunMode::Paused => {
                        mode = RunMode::Resuming;
                    }
                    RunMode::Resuming => {
                        sim.set_paused(true);
                        tray.set_paused(true);
                        presenter.set_visible(false);
                        pacer.reset_after_pause_or_menu(Instant::now());
                        mode = RunMode::Paused;
                    }
                },
                TrayCommand::App(_) => {}
                TrayCommand::DisplayChanged => {
                    display_change_requested = true;
                }
            }
        }

        if display_change_requested {
            let mut surface = Win32Surface {
                presenter: &mut presenter,
                rasterizer: &mut rasterizer,
            };
            apply_display_event(
                &mut tracker,
                &mut sim,
                &mut surface,
                &mut last_monitors,
                mode,
                &mut pending_display_dirty,
                &mut consecutive_present_errors,
            )
            .map_err(std::io::Error::other)?;
        }

        match mode {
            RunMode::Paused => {
                if !wf_win32::pump_messages_until(Instant::now() + PAUSED_WAIT_INTERVAL) {
                    return Ok(());
                }
                pacer.reset_after_pause_or_menu(Instant::now());
                continue;
            }
            RunMode::Resuming => {
                let completed = {
                    let mut surface = Win32Surface {
                        presenter: &mut presenter,
                        rasterizer: &mut rasterizer,
                    };
                    try_complete_resume(
                        &mut tracker,
                        &mut sim,
                        &mut surface,
                        &mut last_monitors,
                        &mut pending_display_dirty,
                        &mut consecutive_present_errors,
                    )
                    .map_err(std::io::Error::other)?
                };
                if completed {
                    tray.set_paused(false);
                    pacer.reset_after_pause_or_menu(Instant::now());
                    mode = RunMode::Running;
                } else {
                    if !wf_win32::pump_messages_until(Instant::now() + SNAPSHOT_INTERVAL) {
                        return Ok(());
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
                &mut last_monitors,
                &mut pacer,
                had_activity,
                loop_now,
                &mut pending_display_dirty,
                &mut consecutive_present_errors,
            )
            .map_err(std::io::Error::other)?;
        }

        while pacer.pop_sim_step() {
            sim.step(SIM_DT_SECS);
        }

        if pacer.due_present(loop_now) {
            let mut surface = Win32Surface {
                presenter: &mut presenter,
                rasterizer: &mut rasterizer,
            };
            let _ = sync_and_present_with_recovery(
                &mut surface,
                &last_monitors,
                sim.frame(),
                &mut consecutive_present_errors,
            )
            .map_err(std::io::Error::other)?;
            pacer.mark_presented(loop_now);
        }

        let next_deadline = pacer.next_deadline(Instant::now());
        if !wf_win32::pump_messages_until(next_deadline) {
            return Ok(());
        }
    }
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
        let now = t0 + Duration::from_millis(20);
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

        let mut last_monitors = vec![monitor];
        let mut pending_dirty = false;
        let mut errors = 0u32;

        // 1) Failed snapshot keeps simulation paused and overlay hidden.
        let r1 = try_complete_resume(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("transient snapshot error should retry");
        assert!(!r1);
        assert!(sim.is_paused());
        assert!(!surface.visible);
        assert_eq!(sim.rng_state(), rng_before);
        assert_eq!(errors, 0);

        // 2) Snapshot succeeds, but upload fails -> must stay Resuming (paused + hidden)!
        let r2 = try_complete_resume(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("transient upload error should keep Resuming");
        assert!(!r2);
        assert!(sim.is_paused());
        assert!(!surface.visible);
        assert!(pending_dirty);
        assert_eq!(errors, 1);
        assert_eq!(surface.invalidations, 1);

        // 3) Next attempt succeeds -> rebuilds overlays, uploads reconciled frame, reveals overlay.
        let r3 = try_complete_resume(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("reconciled resume should succeed");
        assert!(r3);
        assert!(!sim.is_paused());
        assert!(surface.visible);
        assert!(!pending_dirty);
        assert_eq!(errors, 0);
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
        let mut last_monitors = vec![m1];
        let mut pending_dirty = true;
        let mut errors = 0u32;

        apply_display_event(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            RunMode::Resuming,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("display event in Resuming mode should defer to resume");
        assert_eq!(tracker.calls, 0);

        let completed = try_complete_resume(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("resume should succeed with single snapshot");

        assert!(completed);
        assert_eq!(tracker.calls, 1);
        assert!(!pending_dirty);
        assert_eq!(last_monitors, vec![m2]);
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
        let mut last_monitors = vec![m1];
        let mut errors = 0u32;
        let mut pending_dirty = false;

        // Unchanged monitor layout with pending_dirty=false skips invalidation/present.
        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            RunMode::Running,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("unchanged display event should succeed");
        assert!(!pending_dirty);
        assert_eq!(surface.invalidations, 0);
        assert!(surface.synced.is_empty());

        // Changed monitor layout with pending_dirty=true invalidates and rebuilds once.
        pending_dirty = true;
        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            RunMode::Running,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("changed display event should succeed");
        assert!(!pending_dirty);
        assert_eq!(last_monitors, vec![m2]);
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
        let mut last_monitors = vec![m1];
        let mut pending_dirty = true;
        let mut errors = 0u32;

        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            RunMode::Running,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("failed topology snapshot should not abort loop");
        assert!(pending_dirty);
        assert_eq!(last_monitors, vec![m1]);
        assert_eq!(surface.invalidations, 0);
        assert!(surface.synced.is_empty());
        assert!(surface.presented_drifts.is_empty());

        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            RunMode::Running,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("recovered topology snapshot should rebuild once");
        assert!(!pending_dirty);
        assert_eq!(last_monitors, vec![m2]);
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
        let mut last_monitors = vec![m1];
        let mut pending_dirty = true;
        let mut errors = 0u32;

        // Tick 1 at +60ms (even though 50ms deadline had passed): immediate event snapshots ONCE.
        let t1 = t0 + Duration::from_millis(60);
        handle_display_change(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            RunMode::Running,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("initial failed display snapshot should not error");
        run_scheduled_snapshot(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            &mut pacer,
            true,
            t1,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("rebased snapshot phase should not error");
        assert_eq!(tracker.calls, 1);
        assert!(pending_dirty);
        assert_eq!(surface.invalidations, 0);

        // Tick 2 at +16ms later: pending_dirty is true, no fresh event, 50ms deadline NOT due -> 0 calls.
        let t2 = t1 + Duration::from_millis(16);
        run_scheduled_snapshot(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            &mut pacer,
            false,
            t2,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("intermediate frame should wait for 50ms deadline");
        assert_eq!(tracker.calls, 1);
        assert!(pending_dirty);

        // Tick 3 at +55ms after t1: single 50ms deadline fires -> retries ONCE and recovers.
        let t3 = t1 + Duration::from_millis(55);
        run_scheduled_snapshot(
            &mut tracker,
            &mut sim,
            &mut surface,
            &mut last_monitors,
            &mut pacer,
            false,
            t3,
            &mut pending_dirty,
            &mut errors,
        )
        .expect("deadline retry should recover");
        assert_eq!(tracker.calls, 2);
        assert!(!pending_dirty);
        assert_eq!(last_monitors, vec![m2]);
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
}
