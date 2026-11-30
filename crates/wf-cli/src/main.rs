//! Headless visual QA and command inspection CLI for Window Frost.

mod backdrop;
mod png;

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use backdrop::{Theme, draw_cursor_arrow, render_synthetic_backdrop};
use png::{composite_premul_bgra_over_backdrop, encode_rgba_png};
use wf_core::config::DEFAULT_FROST_VIGNETTE;
use wf_core::{
    BgraTarget, COMMAND_CATALOG, Command, CursorSample, Edge, Rasterizer, Rect, Scene,
    WeatherPreset, WindMode, WindowId, WindowSurface, WinterTheme,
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
    DesktopIcons,
}

impl Scenario {
    fn parse(name: &str) -> Result<Self, String> {
        match name {
            "two-windows" => Ok(Self::TwoWindows),
            "overlap-close" => Ok(Self::OverlapClose),
            "taskbar-basic" => Ok(Self::TaskbarBasic),
            "full-showcase" => Ok(Self::FullShowcase),
            "drag-inertia" => Ok(Self::DragInertia),
            "desktop-icons" => Ok(Self::DesktopIcons),
            other => Err(format!(
                "unknown scenario '{other}' (expected two-windows, overlap-close, taskbar-basic, full-showcase, drag-inertia, or desktop-icons)"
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
    wind_mode: Option<WindMode>,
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
            wind_mode: None,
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
        Scenario::DesktopIcons => {
            let mut list = vec![taskbar, front, back];
            let icon_specs = [
                (101, 1100, 72, 1164, 136),
                (102, 1188, 72, 1252, 136),
                (103, 1100, 176, 1164, 240),
                (104, 1188, 176, 1252, 240),
                (105, 1100, 280, 1164, 344),
                (106, 1188, 280, 1252, 344),
                // Partially/fully covered behind `back` window ([500..1080, 240..610])
                (107, 940, 300, 1004, 364),
            ];
            for (id_num, l, t, r, b) in icon_specs {
                list.push(WindowSurface::desktop_icon(
                    WindowId(id_num),
                    scale_rect(screen, l, t, r, b),
                    true,
                ));
            }
            list
        }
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
    if let Some(wind) = options.wind {
        let _ = sim.apply_command(Command::SetWind(wind));
    }
    if let Some(wind_mode) = options.wind_mode {
        let _ = sim.apply_command(Command::SetWindMode(wind_mode));
    }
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
    if let Some(wind_mode) = options.wind_mode {
        let _ = sim.apply_command(Command::SetWindMode(wind_mode));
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
    pub scale: f32,
    pub sim_p50_ms: f64,
    pub sim_p95_ms: f64,
    pub cold_full_ms: f64,
    pub full_p50_ms: f64,
    pub full_p95_ms: f64,
    pub full_max_ms: f64,
    pub cold_dirty_ms: f64,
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
    scale: f32,
    warmup_frames: usize,
) -> Result<BenchReport, String> {
    if width <= 0 || height <= 0 || frames == 0 {
        return Err("width, height, and frames must all be positive".to_string());
    }
    if !scale.is_finite() {
        return Err("--scale must be finite".to_string());
    }
    let clamped_scale = scale.clamp(0.75, 2.5);
    let w_usize = usize::try_from(width).map_err(|_| "width overflow".to_string())?;
    let h_usize = usize::try_from(height).map_err(|_| "height overflow".to_string())?;
    let stride = w_usize
        .checked_mul(4)
        .ok_or_else(|| "buffer stride overflow".to_string())?;
    let buf_len = stride
        .checked_mul(h_usize)
        .ok_or_else(|| "buffer size overflow".to_string())?;

    let screen = Rect::new(0, 0, width, height);
    let scene = build_scenario_scene(Scenario::FullShowcase, screen);
    let plow_at = warmup_frames / 2;

    // Pass 1: independent simulation + full-frame rasterizer (isolated working set).
    let mut sim_full = Simulation::new(0x0057_4631);
    sim_full.set_monitor_bottom_fallback(true);
    sim_full.set_display_scale(clamped_scale);
    sim_full.set_monitor_scales(vec![(screen, clamped_scale)]);
    let _ = sim_full.apply_command(Command::SetPreset(preset));
    sim_full.apply_scene(scene.clone());
    for step_idx in 0..warmup_frames {
        if step_idx == plow_at {
            sim_full.trigger_snowplow_for_test();
        }
        sim_full.step(1.0 / 60.0);
    }

    let mut full_buf = vec![0u8; buf_len];
    let mut full_raster = SoftwareRasterizer::new();
    let mut sim_samples = Vec::with_capacity(frames);
    let mut full_samples = Vec::with_capacity(frames);

    let t_cold = Instant::now();
    full_raster.draw(
        sim_full.frame(),
        BgraTarget {
            screen,
            stride,
            bytes: &mut full_buf,
        },
    );
    let cold_full_ms = t_cold.elapsed().as_secs_f64() * 1000.0;

    for _ in 0..frames {
        let t_sim = Instant::now();
        sim_full.step(1.0 / 60.0);
        sim_samples.push(t_sim.elapsed().as_secs_f64() * 1000.0);

        let frame = sim_full.frame();
        let t_full = Instant::now();
        full_raster.draw(
            frame,
            BgraTarget {
                screen,
                stride,
                bytes: &mut full_buf,
            },
        );
        full_samples.push(t_full.elapsed().as_secs_f64() * 1000.0);
    }
    drop(full_buf);
    drop(full_raster);
    drop(sim_full);

    // Pass 2 starts after the full-frame working set has been released.
    let mut sim_dirty = Simulation::new(0x0057_4631);
    sim_dirty.set_monitor_bottom_fallback(true);
    sim_dirty.set_display_scale(clamped_scale);
    sim_dirty.set_monitor_scales(vec![(screen, clamped_scale)]);
    let _ = sim_dirty.apply_command(Command::SetPreset(preset));
    sim_dirty.apply_scene(scene);
    for step_idx in 0..warmup_frames {
        if step_idx == plow_at {
            sim_dirty.trigger_snowplow_for_test();
        }
        sim_dirty.step(1.0 / 60.0);
    }

    let mut dirty_buf = vec![0u8; buf_len];
    let mut dirty_raster = SoftwareRasterizer::new();
    let mut dirty = DirtyTracker::default();
    let t_cold = Instant::now();
    let _ = dirty_raster.draw_dirty(
        sim_dirty.frame(),
        BgraTarget {
            screen,
            stride,
            bytes: &mut dirty_buf,
        },
        &mut dirty,
    );
    let cold_dirty_ms = t_cold.elapsed().as_secs_f64() * 1000.0;

    let mut dirty_samples = Vec::with_capacity(frames);
    for _ in 0..frames {
        sim_dirty.step(1.0 / 60.0);
        let frame = sim_dirty.frame();
        let t_dirty = Instant::now();
        let _ = dirty_raster.draw_dirty(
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
        scale: clamped_scale,
        sim_p50_ms,
        sim_p95_ms,
        cold_full_ms,
        full_p50_ms,
        full_p95_ms,
        full_max_ms,
        cold_dirty_ms,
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
            "--wind-mode" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "--wind-mode requires a value".to_string())?;
                options.wind_mode = Some(
                    WindMode::from_id(val).ok_or_else(|| format!("unknown wind mode '{val}'"))?,
                );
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

#[derive(Debug, Clone, PartialEq)]
struct CaptureMotionOptions {
    theme: Theme,
    winter_theme: WinterTheme,
    preset: WeatherPreset,
    wind: Option<f32>,
    wind_mode: Option<WindMode>,
    frost: f32,
    scale: f32,
    shake_hz: f32,
    shake_amp: f32,
    snapshot_every: usize,
    toys_demo: bool,
    raw_out: Option<PathBuf>,
    storyboard_out: Option<PathBuf>,
}

impl Default for CaptureMotionOptions {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            winter_theme: WinterTheme::ClassicFrost,
            preset: WeatherPreset::WinterStorm,
            wind: None,
            wind_mode: None,
            frost: DEFAULT_FROST_VIGNETTE,
            scale: 1.0,
            shake_hz: 2.2,
            shake_amp: 45.0,
            snapshot_every: 2,
            toys_demo: false,
            raw_out: None,
            storyboard_out: None,
        }
    }
}

fn parse_capture_motion_args(args: &[String]) -> Result<CaptureMotionOptions, String> {
    let mut options = CaptureMotionOptions::default();
    let mut idx = 0usize;
    while idx < args.len() {
        match args[idx].as_str() {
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
            "--wind" => {
                options.wind = Some(parse_finite_f32_arg(args, &mut idx, "--wind")?);
            }
            "--wind-mode" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "--wind-mode requires a value".to_string())?;
                options.wind_mode = Some(
                    WindMode::from_id(val).ok_or_else(|| format!("unknown wind mode '{val}'"))?,
                );
            }
            "--frost" => {
                options.frost = parse_finite_f32_arg(args, &mut idx, "--frost")?;
            }
            "--scale" => {
                let parsed = parse_finite_f32_arg(args, &mut idx, "--scale")?;
                if parsed <= 0.0 {
                    return Err(format!("--scale must be finite and > 0, got '{parsed}'"));
                }
                options.scale = parsed;
            }
            "--shake-hz" => {
                let parsed = parse_finite_f32_arg(args, &mut idx, "--shake-hz")?;
                if parsed <= 0.0 {
                    return Err(format!("--shake-hz must be finite and > 0, got '{parsed}'"));
                }
                options.shake_hz = parsed;
            }
            "--shake-amp" => {
                let parsed = parse_finite_f32_arg(args, &mut idx, "--shake-amp")?;
                if parsed < 0.0 {
                    return Err(format!(
                        "--shake-amp must be finite and >= 0, got '{parsed}'"
                    ));
                }
                options.shake_amp = parsed;
            }
            "--snapshot-every" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "--snapshot-every requires a value".to_string())?;
                let parsed = val
                    .parse::<usize>()
                    .map_err(|e| format!("invalid --snapshot-every value '{val}': {e}"))?;
                if parsed == 0 {
                    return Err("--snapshot-every must be >= 1".to_string());
                }
                options.snapshot_every = parsed;
            }
            "--raw-out" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "--raw-out requires a path".to_string())?;
                options.raw_out = Some(PathBuf::from(val));
            }
            "--storyboard-out" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "--storyboard-out requires a path".to_string())?;
                options.storyboard_out = Some(PathBuf::from(val));
            }
            "--toys-demo" => {
                options.toys_demo = true;
            }
            other => return Err(format!("unknown capture-motion flag: {other}")),
        }
        idx += 1;
    }

    if options.raw_out.is_none() && options.storyboard_out.is_none() {
        return Err(
            "capture-motion requires at least one of --raw-out or --storyboard-out".to_string(),
        );
    }
    Ok(options)
}

fn ensure_parent_dir(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create output directory: {e}"))?;
    }
    Ok(())
}

fn downsample_4x_into_tile(
    src_rgba: &[u8],
    src_w: usize,
    dst_rgba: &mut [u8],
    dst_w: usize,
    tile_col: usize,
    tile_row: usize,
) {
    let tile_w = src_w / 4;
    let tile_h = 180usize;
    let dst_x0 = tile_col * tile_w;
    let dst_y0 = tile_row * tile_h;
    for ty in 0..tile_h {
        let dst_row = (dst_y0 + ty) * dst_w * 4;
        for tx in 0..tile_w {
            let mut sum_r = 0u32;
            let mut sum_g = 0u32;
            let mut sum_b = 0u32;
            for sy in 0..4 {
                let srow = (ty * 4 + sy) * src_w * 4;
                for sx in 0..4 {
                    let soff = srow + (tx * 4 + sx) * 4;
                    sum_r += u32::from(src_rgba[soff]);
                    sum_g += u32::from(src_rgba[soff + 1]);
                    sum_b += u32::from(src_rgba[soff + 2]);
                }
            }
            let doff = dst_row + (dst_x0 + tx) * 4;
            dst_rgba[doff] = ((sum_r + 8) / 16) as u8;
            dst_rgba[doff + 1] = ((sum_g + 8) / 16) as u8;
            dst_rgba[doff + 2] = ((sum_b + 8) / 16) as u8;
            dst_rgba[doff + 3] = 255;
        }
    }
}

fn capture_motion_sequence(
    options: &CaptureMotionOptions,
    warmup_frames: usize,
    total_frames: usize,
) -> Result<(), String> {
    const WIDTH: usize = 1280;
    const HEIGHT: usize = 720;
    const KEYFRAME_INDICES: [usize; 8] = [90, 192, 270, 348, 408, 468, 540, 630];

    let screen = Rect::new(0, 0, WIDTH as i32, HEIGHT as i32);
    let mut sim = Simulation::new(0x0057_4631);
    sim.set_monitor_bottom_fallback(true);
    sim.set_display_scale(options.scale);
    sim.set_monitor_scales(vec![(screen, options.scale)]);
    let _ = sim.apply_command(Command::SetPreset(options.preset));
    if let Some(wind) = options.wind {
        let _ = sim.apply_command(Command::SetWind(wind));
    }
    if let Some(wind_mode) = options.wind_mode {
        let _ = sim.apply_command(Command::SetWindMode(wind_mode));
    }
    let _ = sim.apply_command(Command::SetTheme(options.winter_theme));
    let _ = sim.apply_command(Command::SetFrostVignette(options.frost));

    let front_id = WindowId(1);
    let back_id = WindowId(2);
    let taskbar =
        WindowSurface::taskbar(WindowId(3), Rect::new(0, 672, 1280, 720), Edge::Top, true);
    let front_surface = WindowSurface::app(front_id, Rect::new(260, 150, 740, 350), true);
    let back_surface = WindowSurface::app(back_id, Rect::new(200, 440, 1080, 650), true);
    let mut scene = Scene {
        monitors: vec![screen],
        surfaces: vec![taskbar, front_surface, back_surface],
        cursor: None,
    };
    let snapshot_dt = (options.snapshot_every as f32) / 60.0;
    sim.apply_scene_with_dt(scene.clone(), snapshot_dt);

    for step_idx in 0..warmup_frames {
        if step_idx == warmup_frames / 2 {
            sim.trigger_snowplow_for_test();
        }
        sim.step(1.0 / 60.0);
    }

    let mut raw_writer = if let Some(raw_path) = &options.raw_out {
        ensure_parent_dir(raw_path)?;
        let file = File::create(raw_path)
            .map_err(|e| format!("failed to create {}: {e}", raw_path.display()))?;
        Some(BufWriter::with_capacity(WIDTH * HEIGHT * 4, file))
    } else {
        None
    };

    let board_w = WIDTH; // 4 * (1280 / 4)
    let board_h = 360usize; // 2 * (720 / 4)
    let mut storyboard = options
        .storyboard_out
        .as_ref()
        .map(|_| vec![0u8; board_w * board_h * 4]);

    let stride = WIDTH * 4;
    let mut overlay = vec![0u8; stride * HEIGHT];
    let mut raster = SoftwareRasterizer::new();

    let front_start = scene.surfaces[1].rect;
    let back_rect = scene.surfaces[2].rect;
    let mut front_fx = front_start.left as f32;
    let mut front_fy = front_start.top as f32;
    let front_w = front_start.width();
    let front_h = front_start.height();
    let mut shake_origin = front_start;

    let initial_mass = sim.owner_drift_mass(front_id);
    let mut post_drag_mass = initial_mass;
    let mut post_shake_mass = initial_mass;
    let mut remnant_slits = 0usize;
    let mut peak_shake_clumps = 0usize;
    let mut back_before_close = sim.owner_drift_mass(back_id);
    let mut back_after_close = back_before_close;

    let shake_amp_px = options.shake_amp * options.scale;
    for frame_idx in 0..total_frames {
        let mut cursor_pos: Option<(i32, i32)> = None;
        let mut front_closed = false;

        if (180..360).contains(&frame_idx) {
            // Phase B (3.0s..6.0s): centered drag away from screen walls and directly above back.
            if frame_idx < 270 {
                front_fx += 220.0 / 90.0;
                front_fy += 45.0 / 90.0;
            } else if frame_idx < 330 {
                // -60 px over 60 frames.
                front_fx -= 1.0;
            }
            let new_left = (front_fx.round() as i32).clamp(screen.left, screen.right - front_w);
            let new_top = (front_fy.round() as i32).clamp(screen.top, screen.bottom - front_h);
            let rect = Rect::new(new_left, new_top, new_left + front_w, new_top + front_h);
            if let Some(front) = scene.surfaces.get_mut(1) {
                front.rect = rect;
            }
            shake_origin = rect;
            cursor_pos = Some((rect.left + 160, rect.top + 16));
            if (frame_idx - 180).is_multiple_of(options.snapshot_every) || frame_idx == 359 {
                sim.apply_scene_with_dt(scene.clone(), snapshot_dt);
            }
        } else if (360..510).contains(&frame_idx) {
            // Phase C (6.0s..8.5s): centered horizontal shake away from screen edges above back.
            let shake_t = (frame_idx - 360) as f32 / 60.0;
            let dx = (shake_amp_px * (shake_t * std::f32::consts::TAU * options.shake_hz).sin())
                .round() as i32;
            let new_left =
                (shake_origin.left + dx).clamp(screen.left, screen.right - shake_origin.width());
            let rect = Rect::new(
                new_left,
                shake_origin.top,
                new_left + shake_origin.width(),
                shake_origin.bottom,
            );
            if let Some(front) = scene.surfaces.get_mut(1) {
                front.rect = rect;
            }
            cursor_pos = Some((rect.left + 160, rect.top + 16));
            if (frame_idx - 360).is_multiple_of(options.snapshot_every) {
                sim.apply_scene_with_dt(scene.clone(), snapshot_dt);
            }
        } else if frame_idx == 510 {
            // Phase D (8.5s): close/remove front window directly above back.
            if scene.surfaces.len() > 2 {
                scene.surfaces.remove(1);
                sim.apply_scene_with_dt(scene.clone(), snapshot_dt);
            }
            front_closed = true;
        } else if (560..640).contains(&frame_idx) {
            front_closed = true;
            let u = (frame_idx - 560) as f32 / 79.0;
            let sweep_x =
                (back_rect.left as f32 + 60.0 + u * ((back_rect.width() - 120).max(40) as f32))
                    .round() as i32;
            let sweep_y = back_rect.top - 4;
            cursor_pos = Some((sweep_x, sweep_y));
            sim.apply_cursor(
                Some(CursorSample {
                    x: sweep_x,
                    y: sweep_y,
                    active: true,
                }),
                1.0 / 60.0,
            );
        } else if frame_idx > 510 {
            front_closed = true;
            if frame_idx == 640 {
                sim.apply_cursor(None, 1.0 / 60.0);
            }
        }

        if frame_idx == 179 && !front_closed {
            sim.apply_scene_with_dt(scene.clone(), snapshot_dt);
        }

        sim.step(1.0 / 60.0);

        if frame_idx == 359 {
            post_drag_mass = sim.owner_drift_mass(front_id);
        }
        if (360..510).contains(&frame_idx) {
            peak_shake_clumps = peak_shake_clumps.max(sim.frame().clumps.len());
        }
        if frame_idx == 509 {
            post_shake_mass = sim.owner_drift_mass(front_id);
            back_before_close = sim.owner_drift_mass(back_id);
            let front_segs: Vec<_> = sim
                .frame()
                .drifts
                .iter()
                .filter(|d| d.owner == front_id)
                .copied()
                .collect();
            remnant_slits = front_segs
                .windows(2)
                .filter(|pair| pair[1].x0 - pair[0].x1() <= 3)
                .count();
        }
        if frame_idx == 559 {
            back_after_close = sim.owner_drift_mass(back_id);
        }

        overlay.fill(0);
        raster.draw(
            sim.frame(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut overlay,
            },
        );
        let backdrop = render_synthetic_backdrop(&scene, screen, options.theme);
        let mut composited =
            composite_premul_bgra_over_backdrop(&overlay, &backdrop, WIDTH, HEIGHT)?;
        if let Some((cx, cy)) = cursor_pos {
            draw_cursor_arrow(&mut composited, WIDTH, HEIGHT, cx, cy);
        } else if !front_closed && let Some(front) = scene.surfaces.get(1) {
            draw_cursor_arrow(
                &mut composited,
                WIDTH,
                HEIGHT,
                front.rect.left + 160,
                front.rect.top + 16,
            );
        } else {
            draw_cursor_arrow(
                &mut composited,
                WIDTH,
                HEIGHT,
                back_rect.right - 90,
                back_rect.top - 24,
            );
        }

        if let Some(writer) = raw_writer.as_mut() {
            writer
                .write_all(&composited)
                .map_err(|e| format!("failed to write raw frame {frame_idx}: {e}"))?;
        }
        if let Some(board) = storyboard.as_mut()
            && let Some(slot) = KEYFRAME_INDICES.iter().position(|&idx| idx == frame_idx)
        {
            downsample_4x_into_tile(&composited, WIDTH, board, board_w, slot % 4, slot / 4);
        }
    }

    if let Some(mut writer) = raw_writer {
        writer
            .flush()
            .map_err(|e| format!("failed to flush raw motion video: {e}"))?;
    }
    if let (Some(board_path), Some(board)) = (&options.storyboard_out, &storyboard) {
        ensure_parent_dir(board_path)?;
        let png = encode_rgba_png(board_w as u32, board_h as u32, board)?;
        fs::write(board_path, &png)
            .map_err(|e| format!("failed to write {}: {e}", board_path.display()))?;
        println!("wrote {} ({} bytes)", board_path.display(), png.len());
    }
    if let Some(raw_path) = &options.raw_out {
        println!(
            "wrote {} ({} frames @ 1280x720 RGBA)",
            raw_path.display(),
            total_frames
        );
    }
    let init_f = initial_mass.max(1) as f32;
    let post_shake_pct = (post_shake_mass as f32 * 100.0) / init_f;
    let post_shake_vs_drag = if post_drag_mass > 0 {
        (post_shake_mass as f32 * 100.0) / post_drag_mass as f32
    } else {
        0.0
    };
    println!(
        "capture-motion summary: snap_every={} shake_hz={:.2} shake_amp={:.1} scale={:.2} initial_mass={} post_drag_mass={} ({:.1}%) post_shake_mass={} (vs_init={:.1}%, vs_drag={:.1}%) peak_shake_clumps={} remnant_slits={} back_before_close={} back_after_close={} (+{})",
        options.snapshot_every,
        options.shake_hz,
        options.shake_amp,
        options.scale,
        initial_mass,
        post_drag_mass,
        (post_drag_mass as f32 * 100.0) / init_f,
        post_shake_mass,
        post_shake_pct,
        post_shake_vs_drag,
        peak_shake_clumps,
        remnant_slits,
        back_before_close,
        back_after_close,
        back_after_close.saturating_sub(back_before_close),
    );
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ToysDemoSummary {
    initial_tiers: u8,
    tiers_after_first_sweep: u8,
    tiers_after_second_sweep: u8,
}

fn capture_toys_demo_sequence(
    options: &CaptureMotionOptions,
    warmup_frames: usize,
    total_frames: usize,
) -> Result<ToysDemoSummary, String> {
    const WIDTH: usize = 1280;
    const HEIGHT: usize = 720;
    const KEYFRAME_INDICES: [usize; 8] = [30, 100, 195, 255, 315, 385, 455, 560];

    let screen = Rect::new(0, 0, WIDTH as i32, HEIGHT as i32);
    let mut sim = Simulation::new(0x0057_4731);
    sim.set_monitor_bottom_fallback(true);
    sim.set_display_scale(options.scale);
    sim.set_monitor_scales(vec![(screen, options.scale)]);
    let _ = sim.apply_command(Command::SetPreset(options.preset));
    if let Some(wind) = options.wind {
        let _ = sim.apply_command(Command::SetWind(wind));
    }
    if let Some(wind_mode) = options.wind_mode {
        let _ = sim.apply_command(Command::SetWindMode(wind_mode));
    }
    let _ = sim.apply_command(Command::SetTheme(options.winter_theme));
    let _ = sim.apply_command(Command::SetFrostVignette(options.frost));

    let taskbar =
        WindowSurface::taskbar(WindowId(3), Rect::new(0, 672, 1280, 720), Edge::Top, true);
    let left_win = WindowSurface::app(WindowId(1), Rect::new(140, 120, 620, 320), true);
    let right_win = WindowSurface::app(WindowId(2), Rect::new(560, 210, 1140, 440), true);
    let scene = Scene {
        monitors: vec![screen],
        surfaces: vec![taskbar, left_win, right_win],
        cursor: None,
    };
    sim.apply_scene_with_dt(scene.clone(), 1.0 / 30.0);

    // Build natural taskbar & window snow before triggering the live toy lifecycle sequence.
    let _ = sim.apply_command(Command::SetToysEnabled(false));
    for _ in 0..warmup_frames {
        sim.step(1.0 / 60.0);
    }
    let _ = sim.apply_command(Command::SetToysEnabled(true));

    let mut raw_writer = if let Some(raw_path) = &options.raw_out {
        ensure_parent_dir(raw_path)?;
        let file = File::create(raw_path)
            .map_err(|e| format!("failed to create {}: {e}", raw_path.display()))?;
        Some(BufWriter::with_capacity(WIDTH * HEIGHT * 4, file))
    } else {
        None
    };

    let board_w = WIDTH;
    let board_h = 360usize;
    let mut storyboard = options
        .storyboard_out
        .as_ref()
        .map(|_| vec![0u8; board_w * board_h * 4]);
    let stride = WIDTH * 4;
    let mut overlay = vec![0u8; stride * HEIGHT];
    let mut raster = SoftwareRasterizer::new();

    let mut initial_tiers = 0u8;
    let mut tiers_after_first_sweep = 0u8;
    let mut tiers_after_second_sweep = 0u8;

    for frame_idx in 0..total_frames {
        if frame_idx == 10 {
            let _ = sim.apply_command(Command::TriggerSnowman);
        } else if frame_idx == 180 && sim.frame().snowplows.is_empty() {
            let _ = sim.apply_command(Command::TriggerSnowplow);
        }

        let mut cursor_pos: Option<(i32, i32)> = None;
        if let Some(man) = sim.frame().snowmen.first().copied() {
            let mx = man.x.round() as i32;
            let hit_y = (man.baseline_y - 22.0 * options.scale).round() as i32;
            let span_hw = (54.0 * options.scale).round() as i32;
            if (380..=392).contains(&frame_idx) {
                let u = (frame_idx - 380) as f32 / 12.0;
                let cx = ((mx - span_hw) as f32 + u * (2 * span_hw) as f32).round() as i32;
                cursor_pos = Some((cx, hit_y));
                sim.apply_cursor(
                    Some(CursorSample {
                        x: cx,
                        y: hit_y,
                        active: true,
                    }),
                    1.0 / 60.0,
                );
            } else if (450..=462).contains(&frame_idx) {
                let u = (frame_idx - 450) as f32 / 12.0;
                let cx = ((mx + span_hw) as f32 - u * (2 * span_hw) as f32).round() as i32;
                cursor_pos = Some((cx, hit_y));
                sim.apply_cursor(
                    Some(CursorSample {
                        x: cx,
                        y: hit_y,
                        active: true,
                    }),
                    1.0 / 60.0,
                );
            } else if frame_idx == 393 || frame_idx == 463 {
                sim.apply_cursor(None, 1.0 / 60.0);
            }
        }

        sim.step(1.0 / 60.0);

        if frame_idx == 370 {
            initial_tiers = sim.frame().snowmen.first().map_or(0, |m| m.visible_tiers);
        } else if frame_idx == 400 {
            tiers_after_first_sweep = sim.frame().snowmen.first().map_or(0, |m| m.visible_tiers);
        } else if frame_idx == 470 {
            tiers_after_second_sweep = sim.frame().snowmen.first().map_or(0, |m| m.visible_tiers);
        }

        overlay.fill(0);
        raster.draw(
            sim.frame(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut overlay,
            },
        );
        let backdrop = render_synthetic_backdrop(&scene, screen, options.theme);
        let mut composited =
            composite_premul_bgra_over_backdrop(&overlay, &backdrop, WIDTH, HEIGHT)?;
        if let Some((cx, cy)) = cursor_pos {
            draw_cursor_arrow(&mut composited, WIDTH, HEIGHT, cx, cy);
        }

        if let Some(writer) = raw_writer.as_mut() {
            writer
                .write_all(&composited)
                .map_err(|e| format!("failed to write raw frame {frame_idx}: {e}"))?;
        }
        if let Some(board) = storyboard.as_mut()
            && let Some(slot) = KEYFRAME_INDICES.iter().position(|&idx| idx == frame_idx)
        {
            downsample_4x_into_tile(&composited, WIDTH, board, board_w, slot % 4, slot / 4);
        }
    }

    if let Some(mut writer) = raw_writer {
        writer
            .flush()
            .map_err(|e| format!("failed to flush raw toys demo video: {e}"))?;
    }
    if let (Some(board_path), Some(board)) = (&options.storyboard_out, &storyboard) {
        ensure_parent_dir(board_path)?;
        let png = encode_rgba_png(board_w as u32, board_h as u32, board)?;
        fs::write(board_path, &png)
            .map_err(|e| format!("failed to write {}: {e}", board_path.display()))?;
        println!("wrote {} ({} bytes)", board_path.display(), png.len());
    }
    if let Some(raw_path) = &options.raw_out {
        println!(
            "wrote {} ({} frames @ 1280x720 RGBA)",
            raw_path.display(),
            total_frames
        );
    }
    println!(
        "toys-demo summary: scale={:.2} tiers_before_knock={} after_sweep1={} after_sweep2={}",
        options.scale, initial_tiers, tiers_after_first_sweep, tiers_after_second_sweep
    );
    Ok(ToysDemoSummary {
        initial_tiers,
        tiers_after_first_sweep,
        tiers_after_second_sweep,
    })
}

fn run_cli(args: &[String]) -> Result<(), String> {
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err("usage: wf-cli <render|capture-motion|commands|bench> ...".to_string());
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
        "capture-motion" => {
            let options = parse_capture_motion_args(&args[1..])?;
            if options.toys_demo {
                let _ = capture_toys_demo_sequence(&options, 180, 600)?;
                Ok(())
            } else {
                capture_motion_sequence(&options, 360, 720)
            }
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
            let mut scale_arg: Option<f32> = None;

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
                    "--scale" => {
                        scale_arg = Some(parse_finite_f32_arg(args, &mut idx, "--scale")?);
                    }
                    other => return Err(format!("unknown bench flag: {other}")),
                }
                idx += 1;
            }

            let scale = scale_arg.unwrap_or(if width >= 3000 { 2.0 } else { 1.0 });
            let report = run_benchmark(width, height, frames, preset, scale, 180)?;
            println!(
                "bench {}x{} ({} frames, preset={}, scale={:.2}):\n  sim:   p50={:.3}ms  p95={:.3}ms\n  full:  cold={:.3}ms  p50={:.3}ms  p95={:.3}ms  max={:.3}ms\n  dirty: cold={:.3}ms  p50={:.3}ms  p95={:.3}ms  max={:.3}ms",
                report.width,
                report.height,
                report.frames,
                preset.id(),
                report.scale,
                report.sim_p50_ms,
                report.sim_p95_ms,
                report.cold_full_ms,
                report.full_p50_ms,
                report.full_p95_ms,
                report.full_max_ms,
                report.cold_dirty_ms,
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
        CaptureMotionOptions, RenderOptions, Scenario, Theme, apply_cli_commands,
        capture_motion_sequence, parse_capture_motion_args, parse_render_args, render_scenario_png,
        run_benchmark,
    };
    use std::path::PathBuf;
    use wf_core::{WeatherPreset, WindMode, WinterTheme};
    use wf_sim::Simulation;

    #[test]
    fn renders_all_scenarios_to_valid_png_with_snow_pixels() {
        for scenario in [
            Scenario::TwoWindows,
            Scenario::OverlapClose,
            Scenario::TaskbarBasic,
            Scenario::FullShowcase,
            Scenario::DragInertia,
            Scenario::DesktopIcons,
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
                wind_mode: Some(WindMode::Swirling),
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
        assert_eq!(cfg.wind_mode, WindMode::Swirling);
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
        let report = run_benchmark(320, 180, 8, WeatherPreset::WinterStorm, 1.0, 30)
            .expect("benchmark should succeed");
        assert_eq!(report.frames, 8);
        assert_eq!(report.width, 320);
        assert_eq!(report.height, 180);
        assert!((report.scale - 1.0).abs() <= f32::EPSILON);

        for t in [
            report.sim_p50_ms,
            report.sim_p95_ms,
            report.cold_full_ms,
            report.full_p50_ms,
            report.full_p95_ms,
            report.full_max_ms,
            report.cold_dirty_ms,
            report.dirty_p50_ms,
            report.dirty_p95_ms,
            report.dirty_max_ms,
        ] {
            assert!(t.is_finite() && t >= 0.0, "invalid timing {t}");
        }

        let hidpi = run_benchmark(320, 180, 6, WeatherPreset::WinterStorm, 2.0, 20)
            .expect("2.0x HiDPI benchmark should succeed");
        assert!((hidpi.scale - 2.0).abs() <= f32::EPSILON);

        assert!(run_benchmark(0, 180, 8, WeatherPreset::WinterStorm, 1.0, 10).is_err());
        assert!(run_benchmark(320, 0, 8, WeatherPreset::WinterStorm, 1.0, 10).is_err());
        assert!(run_benchmark(320, 180, 0, WeatherPreset::WinterStorm, 1.0, 10).is_err());
    }

    #[test]
    fn capture_motion_parses_flags_and_writes_valid_storyboard() {
        let args: Vec<String> = [
            "--theme",
            "light",
            "--winter-theme",
            "arctic_aurora",
            "--preset",
            "blizzard",
            "--wind",
            "-0.75",
            "--wind-mode",
            "gusty",
            "--frost",
            "0.45",
            "--scale",
            "2.0",
            "--shake-hz",
            "3.0",
            "--shake-amp",
            "40.0",
            "--snapshot-every",
            "6",
            "--raw-out",
            "plan/motion/test.rgba",
            "--storyboard-out",
            "plan/motion/test.png",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        let parsed = parse_capture_motion_args(&args).expect("valid capture-motion flags");
        assert_eq!(parsed.theme, Theme::Light);
        assert_eq!(parsed.winter_theme, WinterTheme::ArcticAurora);
        assert_eq!(parsed.preset, WeatherPreset::Blizzard);
        assert_eq!(parsed.wind, Some(-0.75));
        assert_eq!(parsed.wind_mode, Some(WindMode::Gusty));
        assert!((parsed.frost - 0.45).abs() <= f32::EPSILON);
        assert!((parsed.scale - 2.0).abs() <= f32::EPSILON);
        assert!((parsed.shake_hz - 3.0).abs() <= f32::EPSILON);
        assert!((parsed.shake_amp - 40.0).abs() <= f32::EPSILON);
        assert_eq!(parsed.snapshot_every, 6);

        let zero_hz: Vec<String> = ["--shake-hz", "0", "--storyboard-out", "a.png"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert!(parse_capture_motion_args(&zero_hz).is_err());

        let zero_snap: Vec<String> = ["--snapshot-every", "0", "--storyboard-out", "a.png"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert!(parse_capture_motion_args(&zero_snap).is_err());

        let no_out: Vec<String> = ["--theme", "dark"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert!(parse_capture_motion_args(&no_out).is_err());

        let temp_board = std::env::temp_dir().join("wf-cli-capture-motion-smoke.png");
        let _ = std::fs::remove_file(&temp_board);
        capture_motion_sequence(
            &CaptureMotionOptions {
                storyboard_out: Some(temp_board.clone()),
                ..CaptureMotionOptions::default()
            },
            10,
            100,
        )
        .expect("smoke capture-motion should succeed");
        let bytes = std::fs::read(&temp_board).expect("storyboard png written");
        assert_eq!(&bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        let _ = std::fs::remove_file(&temp_board);
    }

    #[test]
    fn toys_demo_sequence_builds_snowman_and_knocks_tiers_3_to_2_to_1() {
        let summary = super::capture_toys_demo_sequence(
            &CaptureMotionOptions {
                toys_demo: true,
                theme: Theme::Dark,
                preset: WeatherPreset::WinterStorm,
                wind: Some(0.45),
                ..CaptureMotionOptions::default()
            },
            180,
            600,
        )
        .expect("toys-demo capture should succeed");
        assert_eq!(summary.initial_tiers, 3);
        assert_eq!(summary.tiers_after_first_sweep, 2);
        assert_eq!(summary.tiers_after_second_sweep, 1);
    }
}
