# Window Frost

Window Frost is an original Rust desktop snowfall application for Windows 11. Snow drifts across every active monitor, accumulates organically on exposed window top edges and docked bottom taskbars, reacts to window motion and pointer sweeps, grows crystalline under-window icicles, and lets every mouse click and keyboard stroke pass straight through to the applications underneath.

## Features

- **Click-through transparent overlay:** Per-monitor layered topmost windows (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`) presented via `UpdateLayeredWindow` with premultiplied BGRA DIBs and Per-Monitor DPI Awareness v2.
- **Physical DWM window & taskbar tracking:** Bounded z-order traversal using `DWMWA_EXTENDED_FRAME_BOUNDS` and `DWMWA_CLOAKED`, `LWA_ALPHA == 0` filtering, out-of-context `EVENT_OBJECT_DESTROY` handle retirement, fullscreen foreground suppression, and visible docked bottom taskbar detection (`Shell_TrayWnd` / `Shell_SecondaryTrayWnd`, with auto-hide fallback ledges).
- **Multi-depth snowfall & gusty wind field:** Depth-sorted `Far`, `Mid`, and `Near` flake cohorts across eight original 32×32 procedural snowflake sprites, driven by a spatially and temporally coherent wind field with horizontal gusts and vertical flutter.
- **Sculpted 3D drifts & skylight glints:** Smoothly relaxed organic snowdrifts featuring subpixel anti-aliased crests, cool icy vertical body shading, soft contact shadows, tapered span ends, and deterministic crystalline skylight glints along thick crests.
- **Window motion shedding & cascade clumps:** Per-window velocity and acceleration tracking across snapshots with 1px jitter debouncing—slow drags shed trailing particles, vigorous shakes break off tumbling `CascadeClump` clusters, and closing or minimizing an upper window avalanches its snow onto exposed lower windows below.
- **Pass-through cursor snow brush:** Global cursor sampling (`GetCursorPos`) without invasive mouse hooks imparts wake turbulence to falling flakes and carves brushed troughs with flying powder spray through settled window and taskbar drifts.
- **Under-window crystalline icicles & ice shards:** Stationary exposed bottom window edges gradually nucleate and grow faceted translucent icicles with specular ridges and tip droplets; ambient melt trims them when snowfall slows, and moving, resizing, or closing a window snaps them into tumbling `FallingShard` slivers.
- **Docked taskbar snow & autonomous winter toys:** Taskbar snow supports a miniature patrolling snowplow (clearing a lane ahead of its blade and tossing celebratory snow spray) and an interactive 3-tier snowman (rolling and stacking on the taskbar, swaying gently, and breaking apart tier-by-tier under brisk cursor sweeps).
- **Unified commands, presets, native Settings UI & persistence:** All user actions route through `wf-core`'s `Command` registry, backing the system tray menu (`Light Flurry`, `Gentle Snow`, `Winter Storm`, `Blizzard`, `Clear Snow`, `Settings...`, `Pause / Resume`, `Quit`), a modeless Per-Monitor DPI-aware Win32 Settings window (`WM_DPICHANGED`, `IsDialogMessageW`), atomic JSON persistence at `%APPDATA%\WindowFrost\config.json`, optional Windows Startup registration (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`), and AC/battery power-aware throttling (`AutoThrottle`, `PauseOnBattery`, `Full`).
- **Headless PNG visual QA & 4K benchmark CLI:** `wf-cli` renders deterministic dark/light desktop scenarios to pure-Rust PNGs, inspects registered commands, and benchmarks full-frame vs. dirty-bounds (`DirtyTracker` / `draw_dirty`) rasterization at up to 4K resolution.
- **Standalone static-CRT executable:** Pure-Rust software rasterizer and zero-dependency JSON codec compiled as a portable Windows GUI binary (`+crt-static`).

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

Run the PE verifier self-test suite (8 fixture assertions):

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
cargo run -p wf-cli -- render --scenario full-showcase --theme dark --preset winter_storm --frames 600 --out out\full-showcase.png
cargo run -p wf-cli -- render --scenario overlap-close --theme light --preset blizzard --frames 360 --out out\overlap-close.png
```

Supported `--scenario` values: `two-windows`, `overlap-close`, `taskbar-basic`, `full-showcase`.  
Supported `--theme` values: `dark`, `light`.  
Supported `--preset` values: `light_flurry`, `gentle_snow`, `winter_storm`, `blizzard`.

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
