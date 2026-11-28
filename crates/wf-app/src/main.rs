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

    let mut last_tick = Instant::now();
    let mut accumulator = Duration::ZERO;
    let mut last_snapshot = Instant::now();
    let mut last_present = Instant::now();

    loop {
        let now = Instant::now();

        for cmd in tray.take_commands() {
            match cmd {
                TrayCommand::Quit => return Ok(()),
                TrayCommand::TogglePause => {
                    if !sim.is_paused() {
                        sim.set_paused(true);
                        tray.set_paused(true);
                        presenter.set_visible(false);
                        accumulator = Duration::ZERO;
                    } else {
                        let fresh = tracker.snapshot()?;
                        presenter.sync_monitors(&fresh.monitors)?;
                        sim.apply_scene(fresh);
                        sim.set_paused(false);
                        tray.set_paused(false);
                        last_tick = Instant::now();
                        last_snapshot = last_tick;
                        last_present = last_tick;
                        accumulator = Duration::ZERO;
                        presenter.render_and_present(&mut rasterizer, sim.frame())?;
                        presenter.set_visible(true);
                    }
                }
                TrayCommand::DisplayChanged => {
                    let fresh = tracker.snapshot()?;
                    presenter.sync_monitors(&fresh.monitors)?;
                    sim.apply_scene(fresh);
                    if !sim.is_paused() {
                        presenter.render_and_present(&mut rasterizer, sim.frame())?;
                    }
                }
            }
        }

        if sim.is_paused() {
            if !wf_win32::pump_messages_until(Instant::now() + PAUSED_WAIT_INTERVAL) {
                return Ok(());
            }
            last_tick = Instant::now();
            accumulator = Duration::ZERO;
            continue;
        }

        let elapsed = now.saturating_duration_since(last_tick);
        last_tick = now;
        accumulator = (accumulator + elapsed).min(MAX_CATCHUP);

        if now.saturating_duration_since(last_snapshot) >= SNAPSHOT_INTERVAL {
            let scene = tracker.snapshot()?;
            presenter.sync_monitors(&scene.monitors)?;
            sim.apply_scene(scene);
            last_snapshot = now;
        }

        let mut stepped = false;
        while accumulator >= SIM_TICK_INTERVAL {
            sim.step(SIM_DT_SECS);
            accumulator -= SIM_TICK_INTERVAL;
            stepped = true;
        }

        if stepped && now.saturating_duration_since(last_present) >= PRESENT_INTERVAL {
            presenter.render_and_present(&mut rasterizer, sim.frame())?;
            last_present = now;
        }

        let next_sim = Instant::now() + (SIM_TICK_INTERVAL.saturating_sub(accumulator));
        let next_present = last_present + PRESENT_INTERVAL;
        let next_snapshot = last_snapshot + SNAPSHOT_INTERVAL;
        let next_deadline = next_sim.min(next_present).min(next_snapshot);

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
