# Changelog

All notable changes to Window Frost are documented in this file.

The format follows Keep a Changelog conventions, and Window Frost uses Semantic Versioning.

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
