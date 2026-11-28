//! Window Frost desktop entry point.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use wf_core::SceneSource;
use wf_render::SoftwareRasterizer;
use wf_sim::Simulation;
use wf_win32::{DesktopTracker, OverlayPresenter, TrayCommand, TrayHost};

const SIM_DT_SECS: f32 = 1.0 / 60.0;
const SIM_TICK_INTERVAL: Duration = Duration::from_nanos(16_666_667);
const PRESENT_INTERVAL: Duration = Duration::from_millis(33);
const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(50);
const PAUSED_WAIT_INTERVAL: Duration = Duration::from_millis(250);
const MAX_CATCHUP: Duration = Duration::from_millis(100);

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

fn initial_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5769_6E64_6F77_4672);
    nanos ^ 0x9E37_79B9_7F4A_7C15
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    wf_win32::init_dpi_awareness();

    let mut tracker = DesktopTracker::new()?;
    let mut presenter = OverlayPresenter::new()?;
    let mut tray = TrayHost::new()?;
    let mut sim = Simulation::new(initial_seed());
    let mut rasterizer = SoftwareRasterizer::new();

    let initial_scene = tracker.snapshot()?;
    presenter.sync_monitors(&initial_scene.monitors)?;
    sim.apply_scene(initial_scene);
    presenter.render_and_present(&mut rasterizer, sim.frame())?;

    let mut pacer = FramePacer::new(Instant::now());

    loop {
        let now = Instant::now();
        let commands = tray.take_commands();
        let had_commands = !commands.is_empty();

        for cmd in commands {
            match cmd {
                TrayCommand::Quit => return Ok(()),
                TrayCommand::TogglePause => {
                    if !sim.is_paused() {
                        sim.set_paused(true);
                        tray.set_paused(true);
                        presenter.set_visible(false);
                        pacer.reset_after_pause_or_menu(Instant::now());
                    } else {
                        if let Ok(fresh) = tracker.snapshot() {
                            presenter.sync_monitors(&fresh.monitors)?;
                            sim.apply_scene(fresh);
                        }
                        sim.set_paused(false);
                        tray.set_paused(false);
                        presenter.render_and_present(&mut rasterizer, sim.frame())?;
                        presenter.set_visible(true);
                        pacer.reset_after_pause_or_menu(Instant::now());
                    }
                }
                TrayCommand::DisplayChanged => {
                    if let Ok(fresh) = tracker.snapshot() {
                        presenter.sync_monitors(&fresh.monitors)?;
                        sim.apply_scene(fresh);
                    }
                    if !sim.is_paused() {
                        presenter.render_and_present(&mut rasterizer, sim.frame())?;
                    }
                    pacer.reset_after_pause_or_menu(Instant::now());
                }
            }
        }

        if sim.is_paused() {
            if !wf_win32::pump_messages_until(Instant::now() + PAUSED_WAIT_INTERVAL) {
                return Ok(());
            }
            pacer.reset_after_pause_or_menu(Instant::now());
            continue;
        }

        if had_commands {
            pacer.reset_after_pause_or_menu(now);
        } else {
            pacer.advance_clock(now);
        }

        if pacer.due_snapshot(now) {
            match tracker.snapshot() {
                Ok(scene) => {
                    presenter.sync_monitors(&scene.monitors)?;
                    sim.apply_scene(scene);
                    pacer.mark_snapshot(now, true);
                }
                Err(_) => {
                    // Retain last good scene on transient incomplete z-order walk.
                    pacer.mark_snapshot(now, false);
                }
            }
        }

        while pacer.pop_sim_step() {
            sim.step(SIM_DT_SECS);
        }

        if pacer.due_present(now) {
            presenter.render_and_present(&mut rasterizer, sim.frame())?;
            pacer.mark_presented(now);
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
}
