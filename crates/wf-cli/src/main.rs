//! Headless visual QA and command inspection CLI for Window Frost.

mod backdrop;
mod png;

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use backdrop::{Theme, render_synthetic_backdrop};
use png::{composite_premul_bgra_over_backdrop, encode_rgba_png};
use wf_core::config::DEFAULT_FROST_VIGNETTE;
use wf_core::{
    BgraTarget, COMMAND_CATALOG, Command, CursorSample, Edge, Rasterizer, Rect, Scene,
    WeatherPreset, WindowId, WindowSurface, WinterTheme,
};
use wf_render::{DirtyTracker, SoftwareRasterizer};
use wf_sim::Simulation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scenario {
    TwoWindows,
    OverlapClose,
    TaskbarBasic,
    FullShowcase,
    DragInertia,
}

impl Scenario {
    fn parse(name: &str) -> Result<Self, String> {
        match name {
            "two-windows" => Ok(Self::TwoWindows),
            "overlap-close" => Ok(Self::OverlapClose),
            "taskbar-basic" => Ok(Self::TaskbarBasic),
            "full-showcase" => Ok(Self::FullShowcase),
            "drag-inertia" => Ok(Self::DragInertia),
            other => Err(format!(
                "unknown scenario '{other}' (expected two-windows, overlap-close, taskbar-basic, full-showcase, or drag-inertia)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct RenderOptions {
    scenario: Scenario,
    theme: Theme,
    winter_theme: WinterTheme,
    preset: WeatherPreset,
    scale: f32,
    frost: f32,
    flake_size: Option<f32>,
    snow_depth: Option<f32>,
    melt_speed: Option<f32>,
    intensity: Option<f32>,
    wind: Option<f32>,
    frames: usize,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            scenario: Scenario::TwoWindows,
            theme: Theme::Dark,
            winter_theme: WinterTheme::default(),
            preset: WeatherPreset::WinterStorm,
            scale: 1.0,
            frost: DEFAULT_FROST_VIGNETTE,
            flake_size: None,
            snow_depth: None,
            melt_speed: None,
            intensity: None,
            wind: None,
            frames: 600,
        }
    }
}

fn scale_rect(screen: Rect, left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    let w = i64::from(screen.width());
    let h = i64::from(screen.height());
    let l = (screen.left + ((i64::from(left) * w) / 1280) as i32)
        .clamp(screen.left, screen.right.saturating_sub(1));
    let t = (screen.top + ((i64::from(top) * h) / 720) as i32)
        .clamp(screen.top, screen.bottom.saturating_sub(1));
    let r = (screen.left + ((i64::from(right) * w) / 1280) as i32)
        .clamp(l.saturating_add(1), screen.right);
    let b = (screen.top + ((i64::from(bottom) * h) / 720) as i32)
        .clamp(t.saturating_add(1), screen.bottom);
    Rect::new(l, t, r, b)
}

fn build_scenario_scene(scenario: Scenario, screen: Rect) -> Scene {
    let front = WindowSurface::app(WindowId(1), scale_rect(screen, 200, 140, 740, 440), true);
    let back = WindowSurface::app(WindowId(2), scale_rect(screen, 500, 240, 1080, 610), true);
    let taskbar_h =
        ((i64::from(screen.height()) * 48) / 720).clamp(1, i64::from(screen.height())) as i32;
    let taskbar = WindowSurface::taskbar(
        WindowId(3),
        Rect::new(
            screen.left,
            screen.bottom - taskbar_h,
            screen.right,
            screen.bottom,
        ),
        Edge::Top,
        true,
    );

    let surfaces = match scenario {
        Scenario::TwoWindows | Scenario::OverlapClose | Scenario::DragInertia => vec![front, back],
        Scenario::TaskbarBasic | Scenario::FullShowcase => vec![taskbar, front, back],
    };

    Scene {
        monitors: vec![screen],
        surfaces,
        cursor: None,
    }
}

fn translate_rect_clamped(rect: Rect, dx: i32, dy: i32, bounds: Rect) -> Rect {
    let w = rect.width();
    let h = rect.height();
    let max_left = (bounds.right - w).max(bounds.left);
    let max_top = (bounds.bottom - h).max(bounds.top);
    let left = rect.left.saturating_add(dx).clamp(bounds.left, max_left);
    let top = rect.top.saturating_add(dy).clamp(bounds.top, max_top);
    Rect::new(left, top, left + w, top + h)
}

fn apply_cli_commands(sim: &mut Simulation, options: RenderOptions) {
    sim.set_display_scale(options.scale);
    let _ = sim.apply_command(Command::SetPreset(options.preset));
    let _ = sim.apply_command(Command::SetTheme(options.winter_theme));
    let _ = sim.apply_command(Command::SetFrostVignette(options.frost));
    if let Some(flake_size) = options.flake_size {
        let _ = sim.apply_command(Command::SetFlakeSize(flake_size));
    }
    if let Some(snow_depth) = options.snow_depth {
        let _ = sim.apply_command(Command::SetSnowDepth(snow_depth));
    }
    if let Some(melt_speed) = options.melt_speed {
        let _ = sim.apply_command(Command::SetMeltSpeed(melt_speed));
    }
    if let Some(intensity) = options.intensity {
        let _ = sim.apply_command(Command::SetIntensity(intensity));
    }
    if let Some(wind) = options.wind {
        let _ = sim.apply_command(Command::SetWind(wind));
    }
}

fn render_scenario_png(options: RenderOptions) -> Result<Vec<u8>, String> {
    let screen = Rect::new(0, 0, 1280, 720);
    let mut sim = Simulation::new(0x0057_4631);
    sim.set_monitor_bottom_fallback(true);
    apply_cli_commands(&mut sim, options);
    let mut scene = build_scenario_scene(options.scenario, screen);
    sim.apply_scene(scene.clone());

    const DRAG_SNAPSHOTS: usize = 40;
    const DRAG_TICKS_PER_SNAPSHOT: usize = 3;
    const DRAG_WINDOW_TICKS: usize = DRAG_SNAPSHOTS * DRAG_TICKS_PER_SNAPSHOT;
    let drag_start = if options.frames > DRAG_WINDOW_TICKS {
        options.frames - DRAG_WINDOW_TICKS
    } else {
        options.frames / 2
    };

    let close_at = options.frames.saturating_sub(45);
    let plow_at = options.frames.saturating_sub(280);
    let brush_start = options.frames.saturating_sub(18);
    for step_idx in 0..options.frames {
        if options.scenario == Scenario::OverlapClose
            && step_idx == close_at
            && !scene.surfaces.is_empty()
        {
            scene.surfaces.remove(0);
            sim.apply_scene(scene.clone());
        }
        if options.scenario == Scenario::DragInertia
            && step_idx >= drag_start
            && (step_idx - drag_start) % DRAG_TICKS_PER_SNAPSHOT == 0
            && let Some(front) = scene.surfaces.first_mut()
        {
            front.rect = translate_rect_clamped(front.rect, 2, 1, screen);
            sim.apply_scene(scene.clone());
        }
        if options.scenario == Scenario::FullShowcase {
            if step_idx == plow_at {
                sim.trigger_snowplow_for_test();
            }
            if step_idx >= brush_start && step_idx < brush_start + 8 {
                let offset = (step_idx - brush_start) as i32;
                sim.apply_cursor(
                    Some(CursorSample {
                        x: 260 + offset * 18,
                        y: 136,
                        active: true,
                    }),
                    1.0 / 60.0,
                );
            }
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

    let backdrop = render_synthetic_backdrop(&scene, screen, options.theme);
    let composited = composite_premul_bgra_over_backdrop(&overlay, &backdrop, width, height)?;
    encode_rgba_png(width as u32, height as u32, &composited)
}

/// Aggregated frame-timing statistics in milliseconds for simulation and rasterization.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BenchReport {
    pub frames: usize,
    pub width: i32,
    pub height: i32,
    pub sim_p50_ms: f64,
    pub sim_p95_ms: f64,
    pub full_p50_ms: f64,
    pub full_p95_ms: f64,
    pub full_max_ms: f64,
    pub dirty_p50_ms: f64,
    pub dirty_p95_ms: f64,
    pub dirty_max_ms: f64,
}

fn summarize_ms(samples: &[f64]) -> (f64, f64, f64) {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let last = sorted.len() - 1;
    let p50 = sorted[last / 2];
    let p95 = sorted[(last * 95) / 100];
    let max = sorted[last];
    (p50, p95, max)
}

fn run_benchmark(
    width: i32,
    height: i32,
    frames: usize,
    preset: WeatherPreset,
    warmup_frames: usize,
) -> Result<BenchReport, String> {
    if width <= 0 || height <= 0 || frames == 0 {
        return Err("width, height, and frames must all be positive".to_string());
    }
    let w_usize = usize::try_from(width).map_err(|_| "width overflow".to_string())?;
    let h_usize = usize::try_from(height).map_err(|_| "height overflow".to_string())?;
    let stride = w_usize
        .checked_mul(4)
        .ok_or_else(|| "buffer stride overflow".to_string())?;
    let buf_len = stride
        .checked_mul(h_usize)
        .ok_or_else(|| "buffer size overflow".to_string())?;

    let screen = Rect::new(0, 0, width, height);
    let mut sim = Simulation::new(0x0057_4631);
    sim.set_monitor_bottom_fallback(true);
    let _ = sim.apply_command(Command::SetPreset(preset));
    let scene = build_scenario_scene(Scenario::FullShowcase, screen);
    sim.apply_scene(scene);

    let plow_at = warmup_frames / 2;
    for step_idx in 0..warmup_frames {
        if step_idx == plow_at {
            sim.trigger_snowplow_for_test();
        }
        sim.step(1.0 / 60.0);
    }

    let mut full_buf = vec![0u8; buf_len];
    let mut dirty_buf = vec![0u8; buf_len];
    let mut raster = SoftwareRasterizer::new();
    let mut dirty = DirtyTracker::default();

    let mut sim_samples = Vec::with_capacity(frames);
    let mut full_samples = Vec::with_capacity(frames);
    let mut dirty_samples = Vec::with_capacity(frames);

    for _ in 0..frames {
        let t_sim = Instant::now();
        sim.step(1.0 / 60.0);
        sim_samples.push(t_sim.elapsed().as_secs_f64() * 1000.0);

        let frame = sim.frame();

        let t_full = Instant::now();
        raster.draw(
            frame,
            BgraTarget {
                screen,
                stride,
                bytes: &mut full_buf,
            },
        );
        full_samples.push(t_full.elapsed().as_secs_f64() * 1000.0);

        let t_dirty = Instant::now();
        let _ = raster.draw_dirty(
            frame,
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_buf,
            },
            &mut dirty,
        );
        dirty_samples.push(t_dirty.elapsed().as_secs_f64() * 1000.0);
    }

    let (sim_p50_ms, sim_p95_ms, _) = summarize_ms(&sim_samples);
    let (full_p50_ms, full_p95_ms, full_max_ms) = summarize_ms(&full_samples);
    let (dirty_p50_ms, dirty_p95_ms, dirty_max_ms) = summarize_ms(&dirty_samples);

    Ok(BenchReport {
        frames,
        width,
        height,
        sim_p50_ms,
        sim_p95_ms,
        full_p50_ms,
        full_p95_ms,
        full_max_ms,
        dirty_p50_ms,
        dirty_p95_ms,
        dirty_max_ms,
    })
}

fn parse_finite_f32_arg(args: &[String], idx: &mut usize, flag: &str) -> Result<f32, String> {
    *idx += 1;
    let val = args
        .get(*idx)
        .ok_or_else(|| format!("{flag} requires a value"))?;
    let parsed = val
        .parse::<f32>()
        .map_err(|e| format!("invalid {flag} value '{val}': {e}"))?;
    if !parsed.is_finite() {
        return Err(format!("{flag} must be finite, got '{val}'"));
    }
    Ok(parsed)
}

fn parse_render_args(args: &[String]) -> Result<(RenderOptions, PathBuf), String> {
    let mut options = RenderOptions::default();
    let mut out: Option<PathBuf> = None;

    let mut idx = 0usize;
    while idx < args.len() {
        match args[idx].as_str() {
            "--scenario" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "--scenario requires a value".to_string())?;
                options.scenario = Scenario::parse(val)?;
            }
            "--theme" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "--theme requires a value".to_string())?;
                options.theme = Theme::parse(val)?;
            }
            "--winter-theme" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "--winter-theme requires a value".to_string())?;
                options.winter_theme = WinterTheme::from_id(val)
                    .ok_or_else(|| format!("unknown winter theme '{val}'"))?;
            }
            "--preset" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "--preset requires a value".to_string())?;
                options.preset =
                    WeatherPreset::from_id(val).ok_or_else(|| format!("unknown preset '{val}'"))?;
            }
            "--scale" => {
                let parsed = parse_finite_f32_arg(args, &mut idx, "--scale")?;
                if parsed <= 0.0 {
                    return Err(format!("--scale must be finite and > 0, got '{parsed}'"));
                }
                options.scale = parsed;
            }
            "--frost" => {
                options.frost = parse_finite_f32_arg(args, &mut idx, "--frost")?;
            }
            "--flake-size" => {
                options.flake_size = Some(parse_finite_f32_arg(args, &mut idx, "--flake-size")?);
            }
            "--snow-depth" => {
                options.snow_depth = Some(parse_finite_f32_arg(args, &mut idx, "--snow-depth")?);
            }
            "--melt-speed" => {
                options.melt_speed = Some(parse_finite_f32_arg(args, &mut idx, "--melt-speed")?);
            }
            "--intensity" => {
                options.intensity = Some(parse_finite_f32_arg(args, &mut idx, "--intensity")?);
            }
            "--wind" => {
                options.wind = Some(parse_finite_f32_arg(args, &mut idx, "--wind")?);
            }
            "--frames" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "--frames requires a value".to_string())?;
                options.frames = val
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
    Ok((options, out_path))
}

fn run_cli(args: &[String]) -> Result<(), String> {
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err("usage: wf-cli <render|commands|bench> ...".to_string());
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
            let (options, out_path) = parse_render_args(&args[1..])?;
            if let Some(parent) = out_path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create output directory: {e}"))?;
            }
            let png_bytes = render_scenario_png(options)?;
            fs::write(&out_path, &png_bytes)
                .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;
            println!("wrote {} ({} bytes)", out_path.display(), png_bytes.len());
            Ok(())
        }
        "bench" => {
            let mut width = 3840i32;
            let mut height = 2160i32;
            let mut frames = 120usize;
            let mut preset = WeatherPreset::Blizzard;

            let mut idx = 1usize;
            while idx < args.len() {
                match args[idx].as_str() {
                    "--width" => {
                        idx += 1;
                        let val = args
                            .get(idx)
                            .ok_or_else(|| "--width requires a value".to_string())?;
                        width = val
                            .parse::<i32>()
                            .map_err(|e| format!("invalid --width value '{val}': {e}"))?;
                    }
                    "--height" => {
                        idx += 1;
                        let val = args
                            .get(idx)
                            .ok_or_else(|| "--height requires a value".to_string())?;
                        height = val
                            .parse::<i32>()
                            .map_err(|e| format!("invalid --height value '{val}': {e}"))?;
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
                    "--preset" => {
                        idx += 1;
                        let val = args
                            .get(idx)
                            .ok_or_else(|| "--preset requires a value".to_string())?;
                        preset = WeatherPreset::from_id(val)
                            .ok_or_else(|| format!("unknown preset '{val}'"))?;
                    }
                    other => return Err(format!("unknown bench flag: {other}")),
                }
                idx += 1;
            }

            let report = run_benchmark(width, height, frames, preset, 180)?;
            println!(
                "bench {}x{} ({} frames, preset={}):\n  sim:   p50={:.3}ms  p95={:.3}ms\n  full:  p50={:.3}ms  p95={:.3}ms  max={:.3}ms\n  dirty: p50={:.3}ms  p95={:.3}ms  max={:.3}ms",
                report.width,
                report.height,
                report.frames,
                preset.id(),
                report.sim_p50_ms,
                report.sim_p95_ms,
                report.full_p50_ms,
                report.full_p95_ms,
                report.full_max_ms,
                report.dirty_p50_ms,
                report.dirty_p95_ms,
                report.dirty_max_ms,
            );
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
    use super::{
        RenderOptions, Scenario, Theme, apply_cli_commands, parse_render_args, render_scenario_png,
        run_benchmark,
    };
    use std::path::PathBuf;
    use wf_core::{WeatherPreset, WinterTheme};
    use wf_sim::Simulation;

    #[test]
    fn renders_all_scenarios_to_valid_png_with_snow_pixels() {
        for scenario in [
            Scenario::TwoWindows,
            Scenario::OverlapClose,
            Scenario::TaskbarBasic,
            Scenario::FullShowcase,
            Scenario::DragInertia,
        ] {
            let dark_png = render_scenario_png(RenderOptions {
                scenario,
                theme: Theme::Dark,
                preset: WeatherPreset::WinterStorm,
                frames: 120,
                ..RenderOptions::default()
            })
            .expect("scenario render should succeed");
            assert_eq!(&dark_png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

            let zero_frames = render_scenario_png(RenderOptions {
                scenario,
                theme: Theme::Light,
                preset: WeatherPreset::GentleSnow,
                frames: 0,
                ..RenderOptions::default()
            })
            .expect("0-frame render should work");
            assert_ne!(dark_png, zero_frames);
        }
    }

    #[test]
    fn parse_render_args_supports_winter_theme_scale_frost_tuning_flags_and_drag_inertia() {
        let args: Vec<String> = [
            "--scenario",
            "drag-inertia",
            "--theme",
            "dark",
            "--winter-theme",
            "arctic_aurora",
            "--preset",
            "blizzard",
            "--scale",
            "1.75",
            "--frost",
            "0.85",
            "--flake-size",
            "1.6",
            "--snow-depth",
            "1.8",
            "--melt-speed",
            "0.4",
            "--intensity",
            "0.9",
            "--wind",
            "-0.6",
            "--frames",
            "600",
            "--out",
            "plan/drag.png",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();

        let (opts, out_path) = parse_render_args(&args).expect("valid render flags should parse");
        assert_eq!(opts.scenario, Scenario::DragInertia);
        assert_eq!(opts.theme, Theme::Dark);
        assert_eq!(opts.winter_theme, WinterTheme::ArcticAurora);
        assert_eq!(opts.preset, WeatherPreset::Blizzard);
        assert!((opts.scale - 1.75).abs() <= f32::EPSILON);
        assert!((opts.frost - 0.85).abs() <= f32::EPSILON);
        assert_eq!(opts.flake_size, Some(1.6));
        assert_eq!(opts.snow_depth, Some(1.8));
        assert_eq!(opts.melt_speed, Some(0.4));
        assert_eq!(opts.intensity, Some(0.9));
        assert_eq!(opts.wind, Some(-0.6));
        assert_eq!(opts.frames, 600);
        assert_eq!(out_path, PathBuf::from("plan/drag.png"));

        let bad_theme: Vec<String> = ["--winter-theme", "unknown_theme", "--out", "a.png"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert!(parse_render_args(&bad_theme).is_err());

        let bad_scale: Vec<String> = ["--scale", "0.0", "--out", "a.png"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert!(parse_render_args(&bad_scale).is_err());

        for flag in [
            "--frost",
            "--flake-size",
            "--snow-depth",
            "--melt-speed",
            "--intensity",
            "--wind",
        ] {
            let nan_args: Vec<String> = [flag, "NaN", "--out", "a.png"]
                .into_iter()
                .map(str::to_string)
                .collect();
            assert!(
                parse_render_args(&nan_args).is_err(),
                "{flag} should reject NaN"
            );

            let missing_args: Vec<String> = ["--out", "a.png", flag]
                .into_iter()
                .map(str::to_string)
                .collect();
            assert!(
                parse_render_args(&missing_args).is_err(),
                "{flag} without value should error"
            );
        }
    }

    #[test]
    fn apply_cli_commands_routes_tuning_flags_and_preserves_preset_defaults_when_omitted() {
        let mut preset_only = Simulation::new(1);
        apply_cli_commands(
            &mut preset_only,
            RenderOptions {
                preset: WeatherPreset::Blizzard,
                ..RenderOptions::default()
            },
        );
        let base_cfg = preset_only.config();
        assert!((base_cfg.intensity - WeatherPreset::Blizzard.default_intensity()).abs() <= 1e-6);
        assert!((base_cfg.wind - WeatherPreset::Blizzard.default_wind()).abs() <= 1e-6);

        let mut tuned = Simulation::new(1);
        apply_cli_commands(
            &mut tuned,
            RenderOptions {
                preset: WeatherPreset::Blizzard,
                winter_theme: WinterTheme::MoonlitSilver,
                scale: 1.5,
                frost: 0.7,
                flake_size: Some(1.65),
                snow_depth: Some(1.75),
                melt_speed: Some(0.25),
                intensity: Some(0.45),
                wind: Some(-0.8),
                ..RenderOptions::default()
            },
        );
        let cfg = tuned.config();
        assert_eq!(cfg.theme, WinterTheme::MoonlitSilver);
        assert!((tuned.display_scale() - 1.5).abs() <= 1e-6);
        assert!((cfg.frost_vignette - 0.7).abs() <= 1e-6);
        assert!((cfg.flake_size - 1.65).abs() <= 1e-6);
        assert!((cfg.snow_depth - 1.75).abs() <= 1e-6);
        assert!((cfg.melt_speed - 0.25).abs() <= 1e-6);
        assert!((cfg.intensity - 0.45).abs() <= 1e-6);
        assert!((cfg.wind - (-0.8)).abs() <= 1e-6);
    }

    #[test]
    fn renders_winter_themes_frost_scale_and_drag_inertia_scene() {
        for winter_theme in WinterTheme::ALL {
            let png = render_scenario_png(RenderOptions {
                scenario: Scenario::TwoWindows,
                theme: Theme::Dark,
                winter_theme,
                preset: WeatherPreset::WinterStorm,
                scale: 1.5,
                frost: 0.85,
                frames: 90,
                ..RenderOptions::default()
            })
            .expect("winter theme render should succeed");
            assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        }

        let static_png = render_scenario_png(RenderOptions {
            scenario: Scenario::TwoWindows,
            theme: Theme::Dark,
            winter_theme: WinterTheme::ClassicFrost,
            preset: WeatherPreset::WinterStorm,
            scale: 1.0,
            frost: 0.4,
            frames: 600,
            ..RenderOptions::default()
        })
        .expect("static two-windows render should succeed");
        let drag_png = render_scenario_png(RenderOptions {
            scenario: Scenario::DragInertia,
            theme: Theme::Dark,
            winter_theme: WinterTheme::ClassicFrost,
            preset: WeatherPreset::WinterStorm,
            scale: 1.0,
            frost: 0.4,
            frames: 600,
            ..RenderOptions::default()
        })
        .expect("drag-inertia render should succeed");

        assert_eq!(&drag_png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_ne!(
            drag_png, static_png,
            "drag-inertia 600-frame render should differ from stationary two-windows render"
        );
    }

    #[test]
    fn benchmark_reports_finite_non_negative_timings_and_validates_inputs() {
        let report = run_benchmark(320, 180, 8, WeatherPreset::WinterStorm, 30)
            .expect("benchmark should succeed");
        assert_eq!(report.frames, 8);
        assert_eq!(report.width, 320);
        assert_eq!(report.height, 180);

        for t in [
            report.sim_p50_ms,
            report.sim_p95_ms,
            report.full_p50_ms,
            report.full_p95_ms,
            report.full_max_ms,
            report.dirty_p50_ms,
            report.dirty_p95_ms,
            report.dirty_max_ms,
        ] {
            assert!(t.is_finite() && t >= 0.0, "invalid timing {t}");
        }

        assert!(run_benchmark(0, 180, 8, WeatherPreset::WinterStorm, 10).is_err());
        assert!(run_benchmark(320, 0, 8, WeatherPreset::WinterStorm, 10).is_err());
        assert!(run_benchmark(320, 180, 0, WeatherPreset::WinterStorm, 10).is_err());
    }
}
