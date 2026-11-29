# Window Frost

Window Frost is an original Rust desktop snowfall application for Windows 11. Snow drifts across every active monitor, accumulates organically on exposed window top edges and docked bottom taskbars, reacts to window motion and pointer sweeps, grows crystalline under-window icicles, and lets every mouse click and keyboard stroke pass straight through to the applications underneath.

## Features

- **Click-through transparent overlay:** Per-monitor layered topmost windows (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`) presented via `UpdateLayeredWindow` with premultiplied BGRA DIBs and Per-Monitor DPI Awareness v2.
- **Physical DWM window & taskbar tracking:** Bounded z-order traversal using `DWMWA_EXTENDED_FRAME_BOUNDS` and `DWMWA_CLOAKED`, `LWA_ALPHA == 0` filtering, out-of-context `EVENT_OBJECT_DESTROY` handle retirement, fullscreen foreground suppression, and visible docked bottom taskbar detection (`Shell_TrayWnd` / `Shell_SecondaryTrayWnd`, with auto-hide fallback ledges).
- **Multi-depth optical snowfall & seasonal themes:** 3-plane parallax (`Far` behind drifts/icicles/toys; translucent `Near` bokeh orbs and shimmering `Mid` crystals in front) across eight original 32×32 procedural sprites, subtle depth micro-shadows, five `WinterTheme` palettes (`ClassicFrost`, `ArcticAurora`, `MoonlitSilver`, `CozyHearth`, `HolidaySparkle`), and a spatially/temporally coherent wind field with `flutter_phase` turbulence.
- **Sculpted 3D pillow drifts, bezel overhang & ring-free corner frost:** Curvature-relaxed snowbanks with directional `dh/dx` slope lighting, scalloped bezel overhang lips with foreground occlusion clamping, owner-anchored crystal crest glints, visible crest-height flake landing, mass-conserving cursor furrow rims, and rotated 4-octave quintic fBm corner frost rendered through an 8-entry intensity-free LRU cache (`CornerFrostCache`).
- **Rate-independent & HiDPI-scaled window motion physics:** Per-monitor DPI-scaled velocity/acceleration tracking across 60 Hz (`16ms`) AC snapshots (`apply_scene_with_dt`)—gentle drags carry owner-space drifts and clustered icicles coherently across 10 Hz–60 Hz poll rates, vigorous shakes shed irregular multi-lobed `CascadeClump` clusters progressively while keeping a remnant, shaken icicles snap and shatter into 2-fragment slivers, and closing/minimizing an upper window launches vertically staggered avalanches onto exposed lower ledges.
- **Autonomous winter desktop toys:** Taskbar snow supports a miniature patrolling snowplow (reversing cleanly around snowmen while clearing lanes with spray) and an interactive 3-tier snowman (rolling/stacking, idle swaying, slow melt, and tier-by-tier cursor knock-down), both triggerable on demand.
- **Unified commands, modern Windows 11 UI & per-monitor mixed-DPI scaling:** All actions route through `wf-core`'s `Command` registry across the 32×32 frosted system tray menu and a compact, Per-Monitor DPI-aware, dark/light-themed Win32 Settings window (`ComCtl32 v6` + `PerMonitorV2` manifest), with `%APPDATA%\WindowFrost\config.json` atomic persistence, Startup registry sync, per-monitor `GetDpiForMonitor` scaling across overlays, toys, and snowfall (including seamless cross-seam flake rescaling), and AC/battery wakeup throttling (`60 FPS` AC target).
- **Standalone static-CRT executable:** Pure-Rust software rasterizer and zero-dependency JSON codec compiled as a portable Windows GUI binary (`+crt-static`, verified `RT_MANIFEST`).

## Workspace Architecture

| Crate | Layer | Responsibility |
|---|---|---|
| `crates/wf-core` | L0 | Zero-dependency shared geometry (`Rect`), `Scene` / `Frame` contracts, `AppConfig` / `WeatherPreset` / `BatteryMode` pure-Rust JSON codec, and unified `Command` registry |
| `crates/wf-sim` | L1 | Deterministic snowfall, depth wind field, z-order top/bottom occlusion, sculpted drift relaxation, shake/close cascade clumps, cursor snow brush, icicles/shards, and autonomous snowplow/snowman toys |
| `crates/wf-render` | L2 | Pure-Rust premultiplied BGRA software rasterizer (`draw` and `draw_dirty` via `DirtyTracker`), 8 procedural 32×32 snowflake sprites, sculpted drifts with skylight glints, clumps, icicles/shards, and toy sprites |
| `crates/wf-win32` | L3 | Windows 11 monitor enumeration, DWM window & taskbar tracker, global cursor sampler, layered overlay presenter, tray host, modeless DPI-aware Settings window, atomic config store, startup registry helper, power sampler, and single-instance guard |
| `crates/wf-cli` | L4 | Headless PNG scenario renderer (`render`), 60 FPS storyboard (`capture-motion`), toy choreography (`capture-motion --toys-demo`), command catalog (`commands`), and benchmark harness (`bench`) |
| `crates/wf-app` | L4 | `window-frost.exe` desktop host wiring message-aware frame pacing, resume gating, display-change recovery, and overlay presentation |

## Build & Verify

Run formatting, Clippy (`-D warnings`), per-crate debug and release `--locked` tests across all 6 crates, the locked Windows release build, and PE/static-CRT provenance checks:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1
```

Run the PE & `RT_MANIFEST` verifier self-test suite (17 fixture assertions):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\test-verify.ps1
```

The portable release executable is built at:

```text
target\x86_64-pc-windows-msvc\release\window-frost.exe
```

## Updates & Verification

Window Frost is offline-by-default with no background networking or telemetry code paths; build verification additionally inspects standard and delay-load PE import tables to reject `winhttp`, `wininet`, `ws2_32`, `wsock32`, `dnsapi`, `mswsock`, `urlmon`, `webio`, `iphlpapi`, and `cryptnet`.

- **Check the releases page manually:** Open **Tray -> Releases Page...** or click **Releases Page...** in Settings to open the public GitHub Releases page (`https://github.com/briannguyen9489032-beep/window-frost/releases/latest`) in your default browser.
- **Same-path portable upgrade:**
  1. Right-click the tray icon and choose **Quit Window Frost**.
  2. Verify the downloaded release checksum before replacing the binary:
     ```powershell
     Get-FileHash -Algorithm SHA256 .\window-frost.exe
     ```
  3. Rename your previous executable to `window-frost.exe.bak` for instant rollback, then copy the new `window-frost.exe` to the exact same path so any Windows Startup registry entry and your saved `%APPDATA%\WindowFrost\config.json` settings continue working seamlessly.

## Headless Visual QA & Benchmark CLI (`wf-cli`)

Render deterministic desktop scenarios to PNG over synthetic dark or light backdrops:

```powershell
cargo run -p wf-cli -- render --scenario full-showcase --theme dark --winter-theme arctic_aurora --preset winter_storm --frost 0.45 --frames 900 --out out\arctic-aurora.png
cargo run -p wf-cli -- render --scenario drag-inertia --theme dark --winter-theme classic_frost --preset winter_storm --frames 720 --out out\drag-inertia.png
```

Supported `--scenario` values: `two-windows`, `overlap-close`, `taskbar-basic`, `full-showcase`, `drag-inertia`.
Supported `--theme` values: `dark`, `light`, `win11-light`.
Supported `--winter-theme` values: `classic_frost`, `arctic_aurora`, `moonlit_silver`, `cozy_hearth`, `holiday_sparkle`.  
Supported `--preset` values: `light_flurry`, `gentle_snow`, `winter_storm`, `blizzard`.  
Additional tuning flags: `--scale <f32>`, `--frost <f32>`, `--flake-size <f32>`, `--snow-depth <f32>`, `--melt-speed <f32>`, `--intensity <f32>`, `--wind <f32>`.

Capture a deterministic 12s (720 frames @ 60 FPS) 1280×720 motion sequence + 4×2 keyframe storyboard PNG (`--snapshot-every 2` for 30 Hz or `6` for 10 Hz scene polling) or toy choreography storyboard (`capture-motion --toys-demo`):

```powershell
cargo run --release -p wf-cli -- capture-motion --theme dark --winter-theme classic_frost --preset winter_storm --frost 0.35 --snapshot-every 2 --raw-out out\motion.rgba --storyboard-out out\motion-storyboard.png
cargo run --release -p wf-cli -- capture-motion --toys-demo --theme dark --scale 2.0 --raw-out out\toys-demo.rgba --storyboard-out out\toys-demo.png
```

Inspect the registered `Command` catalog:

```powershell
cargo run -p wf-cli -- commands
```

Benchmark simulation and full-frame vs. dirty-bounds rasterizer frame times (defaults to 3840×2160, 120 frames, `blizzard` preset):

```powershell
cargo run --release -p wf-cli -- bench --width 3840 --height 2160 --frames 120 --preset blizzard
```

## Documentation & Governance

- [Changelog](CHANGELOG.md) — release history and version notes
- [Product Specification](docs/product-spec.md) — design goals, privacy boundaries, and milestone capabilities
- [Atomic Roadmap (M2–M7)](docs/roadmap.md) — implementation and verification checklist
- [Milestone 1 Verification Matrix](docs/verification-m1.md) — separates headless automated verification (`PASS`) and binary SHA-256 provenance from live Windows 11 desktop observations (`PENDING` until manually verified on a live desktop)
- [Agent Workflow Playbook](AGENTS.md)
- [Asset Attribution](ATTRIBUTION.md)
- [MIT License](LICENSE)
