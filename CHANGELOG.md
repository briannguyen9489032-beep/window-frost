# Changelog

All notable changes to Window Frost are documented in this file.

The format follows Keep a Changelog conventions, and Window Frost uses Semantic Versioning.

## [0.2.0] - Queued (M2–M7 Engine, UI & Verification)

> **Status:** Queued for the next version bump and release tag (`Cargo.toml` workspace version remains `0.1.0` until release sign-off). Engine, rendering, Win32 services, and headless CLI deliverables below are implemented across `wf-core`, `wf-sim`, `wf-render`, `wf-win32`, and `wf-cli`; final `wf-app` host wiring, CI sign-off, and live interactive Windows 11 desktop verification remain tracked in [docs/roadmap.md](docs/roadmap.md).

### Added
- **Multi-depth snowfall & wind field (`wf-core`, `wf-sim`, `wf-render`):** Added `DepthLayer` (`Far`, `Mid`, `Near`) flake cohorts with rotation and flutter phases, spatially and temporally coherent `WindField` gusts, depth-correlated speeds/sizes/tint, and 8 procedural 32×32 anti-aliased snowflake sprites.
- **Sculpted 3D drifts & skylight glints (`wf-sim`, `wf-render`):** Replaced flat drift bars with cosine/repose-smoothed organic mounds, endpoint taper masks, subpixel crest anti-aliasing, cool icy vertical body shading, soft under-edge contact shadows, and deterministic crystal sparkle glints on thick crests.
- **Motion-triggered cascade clumps (`wf-sim`, `wf-render`):** Added per-window velocity/acceleration tracking with 1px jitter debouncing, slow-drag trailing shedding, high-impulse shake clump shedding, and close/minimize/cloak avalanche cascades (`CascadeClump`) that settle onto exposed lower-z windows.
- **Physical taskbar & bottom-edge surfaces (`wf-core`, `wf-win32`, `wf-sim`):** Added `SurfaceKind::Taskbar` and `SurfaceKind::MonitorBottom` tracking, classifying visible docked bottom taskbars (`Shell_TrayWnd` / `Shell_SecondaryTrayWnd`) while skipping auto-hide or non-bottom edges and providing fallback monitor-bottom ledges.
- **Pass-through cursor snow brush (`wf-win32`, `wf-sim`, `wf-render`):** Added global `GetCursorPos` sampling (`Win32CursorSource`) with zero mouse hooks, wake turbulence on falling flakes, drift-column brushing/trough carving, and translucent powder spray puffs.
- **Crystalline under-window icicles & shards (`wf-core`, `wf-sim`, `wf-render`):** Added bottom-edge occlusion tracking, gradual stationary icicle nucleation/growth, ambient melting, faceted translucent icicle rendering with specular highlights and tip droplets, and motion/resize/close snapping into falling `FallingShard` slivers.
- **Autonomous winter desktop toys (`wf-core`, `wf-sim`, `wf-render`):** Added a taskbar-patrolling miniature snowplow (clearing drift columns ahead of its blade and launching snow spray) and a 3-tier snowman (rolling/stacking, idle swaying, melting, and tier-by-tier cursor knock-down).
- **Unified commands, presets, native Settings UI & persistence (`wf-core`, `wf-sim`, `wf-win32`):**
  - Added `WeatherPreset` (`LightFlurry`, `GentleSnow`, `WinterStorm`, `Blizzard`), `BatteryMode` (`AutoThrottle`, `PauseOnBattery`, `Full`), `AppConfig` with pure-Rust JSON codec, and the `Command` / `COMMAND_CATALOG` registry.
  - Expanded `TrayHost` context menu with weather presets submenu, `Clear Snow`, `Settings...`, `Pause / Resume`, and `Quit`.
  - Added modeless Per-Monitor DPI-aware native Win32 `SettingsWindow` (`WM_DPICHANGED`, `IsDialogMessageW` tab/Escape navigation).
  - Added atomic `%APPDATA%\WindowFrost\config.json` persistence (`ConfigStore`), Windows Startup registry management (`StartupEntry` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`), and AC/Battery Saver power sampling (`PowerState` / `PowerThrottle`).
- **Dirty-bounds rasterizer & headless QA CLI (`wf-render`, `wf-cli`, `scripts/verify.ps1`):**
  - Added `DirtyTracker` and `SoftwareRasterizer::draw_dirty` with bit-for-bit equivalence to full-frame `draw()`.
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
