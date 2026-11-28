# Window Frost

Window Frost is an original Rust desktop snowfall application for Windows 11. Snow drifts across every active monitor, accumulates organically on exposed window top edges and docked bottom taskbars, reacts to window motion and pointer sweeps, grows crystalline under-window icicles, and lets every mouse click and keyboard stroke pass straight through to the applications underneath.

## Features

- **Click-through transparent overlay:** Per-monitor layered topmost windows (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`) presented via `UpdateLayeredWindow` with premultiplied BGRA DIBs and Per-Monitor DPI Awareness v2.
- **Physical DWM window & taskbar tracking:** Bounded z-order traversal using `DWMWA_EXTENDED_FRAME_BOUNDS` and `DWMWA_CLOAKED`, `LWA_ALPHA == 0` filtering, out-of-context `EVENT_OBJECT_DESTROY` handle retirement, fullscreen foreground suppression, and visible docked bottom taskbar detection (`Shell_TrayWnd` / `Shell_SecondaryTrayWnd`, with auto-hide fallback ledges).
- **Multi-depth snowfall & seasonal themes:** Depth-sorted `Far`, `Mid`, and `Near` flake cohorts across eight original 32×32 procedural snowflake sprites, subtle light-mode micro-shadows, five `WinterTheme` palettes (`ClassicFrost`, `ArcticAurora`, `MoonlitSilver`, `CozyHearth`, `HolidaySparkle`), and a spatially/temporally coherent wind field with gusts and flutter.
- **Sculpted 3D pillow drifts & organic corner frost:** Curvature-relaxed snowbanks with an 11-tap pillow smoother, subpixel anti-aliased crests, cool icy shading, crystal crest glints, and optional curved frosted-window corner rime rendered through an 8-entry intensity-free LRU cache (`CornerFrostCache`).
- **Window motion inertia, cascade clumps & clustered icicles:** Per-window velocity/acceleration tracking across 40 Hz snapshots (`snapshot_dt`)—gentle drags carry owner-space drifts and clustered icicles smoothly with soft trailing powder puffs, vigorous shakes shed tumbling `CascadeClump` clusters, and closing or minimizing an upper window avalanches snow onto exposed lower ledges.
- **Autonomous winter desktop toys:** Taskbar snow supports a miniature patrolling snowplow (reversing cleanly around snowmen while clearing lanes with spray) and an interactive 3-tier snowman (rolling/stacking, idle swaying, slow melt, and tier-by-tier cursor knock-down), both triggerable on demand.
- **Unified commands, modern Windows 11 UI & adaptive power/DPI:** All actions route through `wf-core`'s `Command` registry across the 32×32 frosted system tray menu and a compact, Per-Monitor DPI-aware, dark/light-themed Win32 Settings window (`ComCtl32 v6` + `PerMonitorV2` manifest), with `%APPDATA%\WindowFrost\config.json` atomic persistence, Startup registry sync, real OS DPI scaling, and AC/battery wakeup throttling (`60 FPS` AC target).
- **Standalone static-CRT executable:** Pure-Rust software rasterizer and zero-dependency JSON codec compiled as a portable Windows GUI binary (`+crt-static`, verified `RT_MANIFEST`).

## Workspace Architecture

| Crate | Layer | Responsibility |
|---|---|---|
| `crates/wf-core` | L0 | Zero-dependency shared geometry (`Rect`), `Scene` / `Frame` contracts, `AppConfig` / `WeatherPreset` / `BatteryMode` pure-Rust JSON codec, and unified `Command` registry |
| `crates/wf-sim` | L1 | Deterministic snowfall, depth wind field, z-order top/bottom occlusion, sculpted drift relaxation, shake/close cascade clumps, cursor snow brush, icicles/shards, and autonomous snowplow/snowman toys |
| `crates/wf-render` | L2 | Pure-Rust premultiplied BGRA software rasterizer (`draw` and `draw_dirty` via `DirtyTracker`), 8 procedural 32×32 snowflake sprites, sculpted drifts with skylight glints, clumps, icicles/shards, and toy sprites |
| `crates/wf-win32` | L3 | Windows 11 monitor enumeration, DWM window & taskbar tracker, global cursor sampler, layered overlay presenter, tray host, modeless DPI-aware Settings window, atomic config store, startup registry helper, power sampler, and single-instance guard |
| `crates/wf-cli` | L4 | Headless PNG scenario renderer (`render`), command catalog inspector (`commands`), and simulation/rasterizer performance benchmark harness (`bench`) |
| `crates/wf-app` | L4 | `window-frost.exe` desktop host wiring message-aware frame pacing, resume gating, display-change recovery, and overlay presentation |

## Build & Verify

Run formatting, Clippy (`-D warnings`), per-crate debug and release `--locked` tests across all 6 crates, the locked Windows release build, and PE/static-CRT provenance checks:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1
```

Run the PE & `RT_MANIFEST` verifier self-test suite (12 fixture assertions):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\test-verify.ps1
```

The portable release executable is built at:

```text
target\x86_64-pc-windows-msvc\release\window-frost.exe
```

## Headless Visual QA & Benchmark CLI (`wf-cli`)

Render deterministic desktop scenarios to PNG over synthetic dark or light backdrops:

```powershell
cargo run -p wf-cli -- render --scenario full-showcase --theme dark --winter-theme arctic_aurora --preset winter_storm --frost 0.45 --frames 900 --out out\arctic-aurora.png
cargo run -p wf-cli -- render --scenario drag-inertia --theme dark --winter-theme classic_frost --preset winter_storm --frames 720 --out out\drag-inertia.png
```

Supported `--scenario` values: `two-windows`, `overlap-close`, `taskbar-basic`, `full-showcase`, `drag-inertia`.  
Supported `--theme` values: `dark`, `light`.  
Supported `--winter-theme` values: `classic_frost`, `arctic_aurora`, `moonlit_silver`, `cozy_hearth`, `holiday_sparkle`.  
Supported `--preset` values: `light_flurry`, `gentle_snow`, `winter_storm`, `blizzard`.  
Additional tuning flags: `--scale <f32>`, `--frost <f32>`, `--flake-size <f32>`, `--snow-depth <f32>`, `--melt-speed <f32>`, `--intensity <f32>`, `--wind <f32>`.

Inspect the registered `Command` catalog:

```powershell
cargo run -p wf-cli -- commands
```

Benchmark simulation and full-frame vs. dirty-bounds rasterizer frame times (defaults to 3840×2160, 120 frames, `blizzard` preset):

```powershell
cargo run --release -p wf-cli -- bench --width 3840 --height 2160 --frames 120 --preset blizzard
```

## Documentation & Governance

- [Changelog](CHANGELOG.md) — release history and queued `0.2.0` milestones
- [Product Specification](docs/product-spec.md) — design goals, privacy boundaries, and milestone capabilities
- [Atomic Roadmap (M2–M7)](docs/roadmap.md) — implementation and verification checklist
- [Milestone 1 Verification Matrix](docs/verification-m1.md) — separates headless automated verification (`PASS`) and binary SHA-256 provenance from live Windows 11 desktop observations (`PENDING` until manually verified on a live desktop)
- [Agent Workflow Playbook](AGENTS.md)
- [Asset Attribution](ATTRIBUTION.md)
- [MIT License](LICENSE)
