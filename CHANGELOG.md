# Changelog

All notable changes to Window Frost are documented in this file.

The format follows Keep a Changelog conventions, and Window Frost uses Semantic Versioning.

## [0.4.0] - 2026-11-29

> **Status:** Major physics fidelity, 60 FPS motion craft, optical depth snowfall, sculpted snowbank overhang, ring-free corner frost, and per-monitor mixed-DPI scaling release (`Cargo.toml` bumped to `0.4.0`; **226** unit tests across 6 crates + **12/12** PE/manifest verifier self-tests passing; 4K 30-frame `winter_storm` benchmark: `sim p50=0.112ms`, `dirty p50=8.759ms / p95=11.285ms / max=13.736ms`). CI builds portable `x86_64-pc-windows-msvc` (`+crt-static`, embedded `RT_MANIFEST`) binaries automatically; live interactive Windows 11 desktop verification remains tracked as `PENDING` in [docs/verification-m1.md](docs/verification-m1.md).

### Added
- **60 FPS headless motion QA harness (`wf-cli`):** Added `wf-cli capture-motion` exporting raw 1280×720 60 FPS motion frames and a 4×2 keyframe storyboard PNG with a visible synthetic cursor across steady snowfall, diagonal window dragging, vigorous horizontal shaking, window closing, and pointer brushing phases.
- **Per-monitor mixed-DPI scaling (`wf-win32`, `wf-sim`, `wf-app`):** Added `wf-win32::display_scale_for_rect` (`MonitorFromRect` + `GetDpiForMonitor`), stored per-monitor `ui_scale` inside `MonitorOverlay` (scaling corner frost and winter toys per display), added `Simulation::set_monitor_scales` + `resolve_scale_for_point` so snowflakes and detached powder puffs size accurately per monitor and rescale seamlessly across mixed-DPI seams, and refreshed scales on DPI-only `TrayCommand::DisplayChanged` (`WM_DPICHANGED`) events even when monitor bounds stay unchanged.
- **Clamped sculpted snowbank bezel overhang (`wf-core`, `wf-render`, `wf-sim`):** Added `Frame::drift_overhangs` (`Frame::drift_overhang`) and `draw_drift_bezel_overhang_clamped` to drape a scalloped 2–3 px snow lip and soft bezel contact shadow over exposed window titlebars (`y..y+4`), sorted drifts back-to-front in `rebuild_frame`, clamped overhang drop against higher-z windows overlapping below the ledge, and blocked bleed across `MonitorBottom` and vertically stacked monitor seams with full `DirtyTracker` parity.

### Changed
- **Rate-independent & HiDPI-scaled drag/shake physics (`wf-sim`, `wf-render`, `wf-app`):** Replaced fixed unscaled pixel cutoffs with frame-rate-independent and per-monitor-DPI-scaled `GentleDrag` / `VigorousShake` thresholds, preserved an uneven surviving snow remnant across vigorous shakes while shedding irregular multi-lobed `CascadeClump` clusters (`sprite` variants `0, 2, 5, 6`), spawned shaken clumps strictly below `top_y` with downward velocity so they clear their own ledge without self-redepositing on tick 1, staggered close-avalanche vertical/mass spread with cap-pressure safety, added velocity-inherited 2-fragment shatter and partial snap ratios for icicles, and synced AC snapshot polling to `16ms` (60 Hz) matching presentation cadence.
- **Ring-free fBm corner frost (`wf-render`):** Replaced periodic sinusoidal rings in `corner_frost` with rotated 4-octave quintic value-noise fBm + domain-warped crystalline rime tufts that dissolve organically without concentric contour bands.
- **Snowbank lighting, owner-anchored details & optical depth snowfall (`wf-sim`, `wf-render`):** Added directional `dh/dx` slope lighting on snowbanks, anchored drift sparkles and icicle drip-ring phases to owner-local coordinates so textures stay rock-steady while dragging, added frozen icicle root meniscus collars (`t < 0.15`), split 3-plane z-order (`Far` flakes rendered behind drifts/icicles/toys), assigned soft bokeh/powder sprites to foreground `Near` flakes and crisp crystal shimmer (`flutter_phase_rad`) to `Mid` flakes, wired `flutter_phase` turbulence into ambient motion, settled live flakes on visible drift crest heights, refined per-depth micro-shadows, and redistributed carved pointer-brush mass onto capped plowed furrow rims (`brush_drift_columns_with_caps`).

## [0.3.0] - 2026-11-29

> **Status:** Major visual, physics, Windows 11 UI, and adaptive performance release (`Cargo.toml` bumped to `0.3.0`; **203** unit tests across 6 crates + **12/12** PE/manifest verifier self-tests passing). CI builds portable `x86_64-pc-windows-msvc` (`+crt-static`, embedded `RT_MANIFEST`) binaries automatically; live interactive Windows 11 desktop verification remains tracked in [docs/verification-m1.md](docs/verification-m1.md).

### Added
- **Seasonal `WinterTheme` palettes & atmosphere customization (`wf-core`, `wf-sim`, `wf-render`, `wf-win32`):** Added five coordinated palettes (`ClassicFrost`, `ArcticAurora`, `MoonlitSilver`, `CozyHearth`, `HolidaySparkle`) across flakes, sculpted drifts, icicles, and corner frost, plus `flake_size`, `snow_depth`, `melt_speed` (wired to both drifts and icicles), and `frost_vignette` configuration with backward-compatible `v0.2.0` JSON deserialization.
- **Organic curved corner frost & intensity-free 8-entry LRU cache (`wf-render`, `wf-core`):** Added procedurally warped frosted-window mist and curved ice-rime tendrils cached at base density in an 8-entry LRU `CornerFrostCache` (multi-monitor safe and stutter-free during slider drags), with `DirtyRegionState::last_frost_rects` keeping sparse dirty updates compact.
- **Interactive toy & shake actions (`wf-core`, `wf-sim`, `wf-win32`):** Registered `Command::TriggerSnowplow`, `Command::TriggerSnowman`, and `Command::ShakeAllSnow` across the Settings window quick-action bar and system tray menu.
- **ComCtl32 v6 + PerMonitorV2 application manifest & PE verifier hardening (`wf-app`, `scripts/`):** Embedded `window-frost.manifest` across both MSVC and GNU toolchains with fail-loud build checks and BOM-aware UTF-8/UTF-16 `RT_MANIFEST` validation in `scripts/verify.ps1` and `scripts/test-verify.ps1`.
- **Expanded headless QA CLI (`wf-cli`):** Added `drag-inertia` scenario plus `--winter-theme`, `--scale`, `--frost`, `--flake-size`, `--snow-depth`, `--melt-speed`, `--intensity`, and `--wind` options.

### Changed
- **Visual contour & light-mode contrast (`wf-sim`, `wf-render`):** Upgraded live pillow snowbank deposition + bidirectional curvature relaxation, switched drift rendering to a smooth 11-tap pillow kernel, replaced hard diamond sprite #5 with a soft 6-petalled frost blossom crystal, spaced icicles organically in 2–3-icicle clusters, and added subtle cool slate-blue micro-shadows for crisp flake legibility on light desktops.
- **60 FPS pacing, gentle-drag physics & power/DPI accuracy (`wf-sim`, `wf-win32`, `wf-app`):** Upgraded AC presentation target to 60 FPS (`16ms`) and snapshots to 40 Hz (`25ms`) with real elapsed `snapshot_dt` motion tracking (`apply_scene_with_dt`), translated window drifts and icicles cleanly in owner space across gentle drags (`<= 28px`) with bounded powder-puff shedding, prevented same-taskbar snowplow/snowman overlap, wired real OS DPI scale across all layout/resume transitions, and scaled sim/snapshot/present wakeup cadence under `BatteryMode::AutoThrottle`.
- **Modern Windows 11 Settings & tray chrome (`wf-win32`):** Added light/dark theme detection (`AppsUseLightTheme`, `WM_SETTINGCHANGE`), DWM dark titlebar and rounded corners, `SetWindowTheme` + `WM_CTLCOLOR*` dark/light control styling, compact high-DPI work-area layout fitting, off-monitor restore clamping, owned 32×32 frost crystal window `HICON`, and a crisp 32×32 tray icon with `Winter Theme` and action shortcuts.

## [0.2.0] - 2026-11-28

> **Status:** Complete M2–M7 engine, native UI, desktop host wiring, power throttling, dirty-region optimization, and headless QA tooling release (`Cargo.toml` bumped to `0.2.0`). CI builds portable `x86_64-pc-windows-msvc` (`+crt-static`) binaries automatically on tag `v0.2.0`; live interactive Windows 11 desktop sign-off remains tracked in [docs/roadmap.md](docs/roadmap.md) and [docs/verification-m1.md](docs/verification-m1.md).

### Added
- **Multi-depth snowfall & wind field (`wf-core`, `wf-sim`, `wf-render`):** Added `DepthLayer` (`Far`, `Mid`, `Near`) flake cohorts with rotation and flutter phases, spatially and temporally coherent `WindField` gusts, depth-correlated speeds/sizes/tint, and 8 procedural 32×32 anti-aliased snowflake sprites.
- **Sculpted 3D drifts & skylight glints (`wf-sim`, `wf-render`):** Replaced flat drift bars with cosine/repose-smoothed organic mounds, endpoint taper masks, subpixel crest anti-aliasing, cool icy vertical body shading, soft under-edge contact shadows, and deterministic crystal sparkle glints on thick crests.
- **Motion-triggered cascade clumps (`wf-sim`, `wf-render`):** Added per-window velocity/acceleration tracking with 1px jitter debouncing, slow-drag trailing shedding, high-impulse shake clump shedding, and close/minimize/cloak avalanche cascades (`CascadeClump`) that settle onto exposed lower-z windows.
- **Physical taskbar & bottom-edge surfaces (`wf-core`, `wf-win32`, `wf-sim`):** Added `SurfaceKind::Taskbar` and `SurfaceKind::MonitorBottom` tracking, classifying visible docked bottom taskbars (`Shell_TrayWnd` / `Shell_SecondaryTrayWnd`) while skipping auto-hide or non-bottom edges and providing fallback monitor-bottom ledges.
- **Pass-through cursor snow brush (`wf-win32`, `wf-sim`, `wf-render`, `wf-app`):** Added global `GetCursorPos` sampling (`Win32CursorSource`) wired at 60 Hz with zero mouse hooks, wake turbulence on falling flakes, drift-column brushing/trough carving, and translucent powder spray puffs.
- **Crystalline under-window icicles & shards (`wf-core`, `wf-sim`, `wf-render`):** Added bottom-edge occlusion tracking, gradual stationary icicle nucleation/growth, ambient melting, faceted translucent icicle rendering with specular highlights and tip droplets, and motion/resize/close snapping into falling `FallingShard` slivers.
- **Autonomous winter desktop toys (`wf-core`, `wf-sim`, `wf-render`):** Added a taskbar-patrolling miniature snowplow (clearing drift columns ahead of its blade and launching snow spray) and a 3-tier snowman (rolling/stacking, idle swaying, melting, and tier-by-tier cursor knock-down).
- **Unified commands, presets, native Settings UI & persistence (`wf-core`, `wf-sim`, `wf-win32`, `wf-app`):**
  - Added `WeatherPreset` (`LightFlurry`, `GentleSnow`, `WinterStorm`, `Blizzard`), `BatteryMode` (`AutoThrottle`, `PauseOnBattery`, `Full`), `AppConfig` with zero-dep JSON codec supporting full JSON string escapes, and the `Command` / `COMMAND_CATALOG` registry.
  - Expanded `TrayHost` context menu with weather presets submenu, `Clear Snow`, `Settings...`, `Pause / Resume`, and `Quit`.
  - Added modeless Per-Monitor DPI-aware native Win32 `SettingsWindow` (`WM_DPICHANGED`, `IsDialogMessageW` tab and Escape navigation).
  - Wired `%APPDATA%\WindowFrost\config.json` atomic persistence (`ConfigStore` with 500ms debounced writes and retry backoff on failure), Windows Startup registry sync (`StartupEntry` with non-destructive rollback on error), AC/Battery Saver frame-rate + flake-density throttling (`effective_throttle` + `set_runtime_density_scale`), and unified `wf-app` command dispatch.
- **Dirty-bounds rasterizer & headless QA CLI (`wf-core`, `wf-render`, `wf-win32`, `wf-cli`, `scripts/verify.ps1`):**
  - Added `DirtyRegionState` (`DirtyTracker`), `SoftwareRasterizer::draw_dirty`, and `Rasterizer::draw_tracked`, wired into `MonitorOverlay::render_and_present` to skip redundant `UpdateLayeredWindow` presents on unchanged empty frames.
  - Added `crates/wf-cli` with pure-Rust PNG encoder (`render` across `two-windows`, `overlap-close`, `taskbar-basic`, and `full-showcase` scenarios in `dark`/`light` themes), `commands` catalog dump, and 4K `bench` timing (`sim`, `full`, and `dirty` p50/p95/max ms).
  - Updated `scripts/verify.ps1` to include `wf-cli` in debug and release `--locked` crate verification.

### Changed
- Refined snow drift smoothing, clump silhouettes, baseline grounding, and light-theme contrast across `wf-sim` and `wf-render`.

## [0.1.0] - Initial MVP

### Added
- **Click-through multi-monitor overlay (`wf-win32`, `wf-app`):** Per-monitor topmost layered transparent windows (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`) presented via `UpdateLayeredWindow` with premultiplied BGRA DIBs and Per-Monitor DPI Awareness v2.
- **Physical DWM desktop tracker (`wf-win32`):** Z-order window traversal with `DWMWA_EXTENDED_FRAME_BOUNDS` and `DWMWA_CLOAKED` filtering, out-of-context `EVENT_OBJECT_DESTROY` handle retirement, fullscreen monitor suppression, and mirror-adapter display reconciliation.
- **Core snowfall & accumulation engine (`wf-core`, `wf-sim`, `wf-render`):** Deterministic snowfall simulation, front-to-back top-edge occlusion with upward clearance clamping, lateral snowbank relaxation, drag detachment, pure-Rust software rasterizer, and 32×32 procedural snowflake sprites.
- **Desktop resilience & build verification (`wf-win32`, `wf-app`, `scripts/`):** System tray icon (`Pause` / `Resume` / `Quit`), `TaskbarCreated` recovery, single-instance OS mutex, message-aware `FramePacer`, and `scripts/verify.ps1` + `scripts/test-verify.ps1` static-CRT PE provenance checks.
