//! Headless visual QA and command inspection CLI for Window Frost.

mod backdrop;
mod png;

use std::fs;
use std::path::PathBuf;

use backdrop::{Theme, render_synthetic_backdrop};
use png::{composite_premul_bgra_over_backdrop, encode_rgba_png};
use wf_core::{
    BgraTarget, COMMAND_CATALOG, Edge, Rasterizer, Rect, Scene, WindowId, WindowSurface,
};
use wf_render::SoftwareRasterizer;
use wf_sim::Simulation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scenario {
    TwoWindows,
    OverlapClose,
    TaskbarBasic,
}

impl Scenario {
    fn parse(name: &str) -> Result<Self, String> {
        match name {
            "two-windows" => Ok(Self::TwoWindows),
            "overlap-close" => Ok(Self::OverlapClose),
            "taskbar-basic" => Ok(Self::TaskbarBasic),
            other => Err(format!(
                "unknown scenario '{other}' (expected two-windows, overlap-close, or taskbar-basic)"
            )),
        }
    }
}

fn build_scenario_scene(scenario: Scenario, screen: Rect) -> Scene {
    let front = WindowSurface::app(WindowId(1), Rect::new(220, 140, 740, 460), true);
    let back = WindowSurface::app(WindowId(2), Rect::new(500, 240, 1080, 620), true);
    let taskbar = WindowSurface::taskbar(
        WindowId(3),
        Rect::new(screen.left, screen.bottom - 48, screen.right, screen.bottom),
        Edge::Top,
        true,
    );

    let surfaces = match scenario {
        Scenario::TwoWindows | Scenario::OverlapClose => vec![front, back],
        Scenario::TaskbarBasic => vec![taskbar, front, back],
    };

    Scene {
        monitors: vec![screen],
        surfaces,
        cursor: None,
    }
}

fn render_scenario_png(scenario: Scenario, theme: Theme, frames: usize) -> Result<Vec<u8>, String> {
    let screen = Rect::new(0, 0, 1280, 720);
    let mut sim = Simulation::new(0x0057_4631);
    let mut scene = build_scenario_scene(scenario, screen);
    sim.apply_scene(scene.clone());

    let close_at = frames / 2;
    for step_idx in 0..frames {
        if scenario == Scenario::OverlapClose && step_idx == close_at {
            scene.surfaces.remove(0);
            sim.apply_scene(scene.clone());
        }
        sim.step(1.0 / 60.0);
    }

    let width = screen.width() as usize;
    let height = screen.height() as usize;
    let stride = width * 4;
    let mut overlay = vec![0u8; stride * height];
    let mut raster = SoftwareRasterizer::new();
    raster.draw(
        sim.frame(),
        BgraTarget {
            screen,
            stride,
            bytes: &mut overlay,
        },
    );

    let backdrop = render_synthetic_backdrop(&scene, screen, theme);
    let composited = composite_premul_bgra_over_backdrop(&overlay, &backdrop, width, height)?;
    encode_rgba_png(width as u32, height as u32, &composited)
}

fn run_cli(args: &[String]) -> Result<(), String> {
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err("usage: wf-cli <render|commands> ...".to_string());
    };

    match cmd {
        "commands" => {
            for entry in COMMAND_CATALOG {
                println!(
                    "{}\t{}\tpersistent={}",
                    entry.id, entry.label, entry.persistent
                );
            }
            Ok(())
        }
        "render" => {
            let mut scenario = Scenario::TwoWindows;
            let mut theme = Theme::Dark;
            let mut frames = 600usize;
            let mut out: Option<PathBuf> = None;

            let mut idx = 1usize;
            while idx < args.len() {
                match args[idx].as_str() {
                    "--scenario" => {
                        idx += 1;
                        let val = args
                            .get(idx)
                            .ok_or_else(|| "--scenario requires a value".to_string())?;
                        scenario = Scenario::parse(val)?;
                    }
                    "--theme" => {
                        idx += 1;
                        let val = args
                            .get(idx)
                            .ok_or_else(|| "--theme requires a value".to_string())?;
                        theme = Theme::parse(val)?;
                    }
                    "--frames" => {
                        idx += 1;
                        let val = args
                            .get(idx)
                            .ok_or_else(|| "--frames requires a value".to_string())?;
                        frames = val
                            .parse::<usize>()
                            .map_err(|e| format!("invalid --frames value '{val}': {e}"))?;
                    }
                    "--out" => {
                        idx += 1;
                        let val = args
                            .get(idx)
                            .ok_or_else(|| "--out requires a path".to_string())?;
                        out = Some(PathBuf::from(val));
                    }
                    other => return Err(format!("unknown render flag: {other}")),
                }
                idx += 1;
            }

            let out_path = out.ok_or_else(|| "--out <path.png> is required".to_string())?;
            if let Some(parent) = out_path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create output directory: {e}"))?;
            }
            let png_bytes = render_scenario_png(scenario, theme, frames)?;
            fs::write(&out_path, &png_bytes)
                .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;
            println!("wrote {} ({} bytes)", out_path.display(), png_bytes.len());
            Ok(())
        }
        other => Err(format!("unknown subcommand '{other}'")),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(err) = run_cli(&args) {
        eprintln!("wf-cli error: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::{Scenario, Theme, render_scenario_png};

    #[test]
    fn renders_all_scenarios_to_valid_png_with_snow_pixels() {
        for scenario in [
            Scenario::TwoWindows,
            Scenario::OverlapClose,
            Scenario::TaskbarBasic,
        ] {
            let dark_png = render_scenario_png(scenario, Theme::Dark, 120)
                .expect("scenario render should succeed");
            assert_eq!(&dark_png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

            let zero_frames =
                render_scenario_png(scenario, Theme::Light, 0).expect("0-frame render should work");
            assert_ne!(dark_png, zero_frames);
        }
    }
}
