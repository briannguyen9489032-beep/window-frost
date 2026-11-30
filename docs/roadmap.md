# Window Frost — Atomic Roadmap (M2–M7)

Tasks are scoped for atomic commits (typically 100–350 LOC) with explicit crate ownership so independent workers in separate worktrees can execute in parallel without merge conflicts.

**Parallel Groups:** Tasks sharing a wave and touching disjoint crates/modules can run concurrently; tasks touching the same module execute sequentially or via clean contract boundaries in `wf-core`.

> **Status Legend:** `[x]` indicates implemented and verified in headless/unit checks on `HEAD`; `[ ]` indicates pending integration (`wf-app` host wiring), remaining optimization/stress tests, CI sign-off, or live interactive Windows 11 desktop verification.

---

## Milestone 2 — Visual & Physics Overhaul + Visual QA Harness (20 tasks)

### Wave 2A — Contracts & Headless Visual QA Foundation
- [x] **M2-01** (`wf-core`): Extend `Flake` (depth layer `u8`, rotation/flutter phase `f32`), `DriftSegment` or `DriftContour` (per-column heights or smoothed span support), and `CascadeClump` primitives in `crates/wf-core/src/lib.rs` (`frame.rs`). Verify: `cargo test -p wf-core --locked`.
- [x] **M2-02** (`wf-cli` new crate): Scaffold `crates/wf-cli` binary crate (`L4`, `unsafe_code = "deny"`) with pure-Rust uncompressed-store/zlib PNG writer (`src/png.rs`) and CRC32 check. Verify: `cargo test -p wf-cli --locked`.
- [x] **M2-03** (`wf-cli`): Add synthetic dark/light desktop backdrop generator and scripted scene runner (`render` subcommand writing single PNGs; multi-step contact sheet tiling deferred). Verify: `wf-cli` renders valid PNGs verified by unit test & visual inspection.

### Wave 2B — Multi-Depth Snowfall & Procedural Sprites
- [x] **M2-04** (`wf-render`): Expand `crates/wf-render/src/sprites.rs` with 6–8 original anti-aliased 32×32 procedural snowflake sprites (8 sprites: dendrites, hex plates, soft bokeh orbs, diamond motes) maintaining crisp edges at small radii. Verify: sprite symmetry & non-empty alpha tests.
- [x] **M2-05** (`wf-sim`): Implement 3 depth cohorts (far/mid/near) with depth-correlated size, alpha, fall speed, wind sensitivity, and pass-through probabilities. Verify: behavioral relation test (`near` speed/radius > `far`).
- [x] **M2-06** (`wf-sim`): Add time- and position-varying wind gust field (smooth noise/harmonic gusts + vertical flutter). Verify: deterministic wind displacement relation test.
- [x] **M2-07** (`wf-render`): Support flake sprite tint/luminance subtle variation by depth layer and smooth subpixel alpha blending. Verify: premultiplied BGRA invariant tests.

### Wave 2C — Sculpted Organic Snowdrifts
- [x] **M2-08** (`wf-sim`): Smooth drift pile relaxation (wider repose smoothing + endpoint taper masks) so window-top snow forms rounded organic mounds instead of flat step plateaus. Verify: slope smoothness & zero sudden step-drop invariants.
- [x] **M2-09** (`wf-render`): Overhaul `draw_drift` in `crates/wf-render/src/lib.rs` (`drift.rs`) to render sculpted contoured caps: soft 1–2px under-edge shadow onto the window border, icy blue-white vertical body gradient, bright top crest highlight, and tapered span ends. Verify: premultiplied invariant + visual PNG QA check.
- [x] **M2-10** (`wf-render`): Add subtle crystalline surface sparkle speckles along thick drift crests without breaking premultiplied BGRA invariants. Verify: `wf-render` tests + PNG inspection.

### Wave 2D — Realistic Window Motion, Shake Shedding & Close Cascades
- [x] **M2-11** (`wf-sim`): Track per-window `(dx, dy)` velocity and acceleration across scene snapshots in `OwnerPile` (`WindowMotionTracker`) with jitter debouncing preserved. Verify: unit tests distinguishing 1px jitter vs slow drag vs rapid shake.
- [x] **M2-12** (`wf-sim`): Implement partial inertia lag & edge-shedding during slow window drags so snow rides briefly and trails off realistically. Verify: slow-drag partial retention + shedding relation tests.
- [x] **M2-13** (`wf-sim`): Implement shake-impulse shedding: high acceleration / back-and-forth window shakes break large chunks off the drift into tumbling `CascadeClump` particles. Verify: high-impulse shake drops significantly more mass than steady slow move.
- [x] **M2-14** (`wf-sim`): Implement window close/minimize/cloak avalanche cascade: closing or minimizing an owner releases its drift mass as falling clumps (`CascadeClump`) at old window coordinates instead of deleting silently. Verify: close/minimize spawns clumps proportional to prior drift mass.
- [x] **M2-15** (`wf-sim`): Add clump-to-lower-ledge collision so cascading snow clumps from a moved/closed upper window settle onto exposed lower-z windows underneath! Verify: stacked two-window close test increases lower window's drift mass.
- [x] **M2-16** (`wf-render`): Render `CascadeClump` soft clustered snowballs/clumps with spin/stretch fade (`clump.rs`). Verify: `wf-render` clump bounds & premul tests.
- [x] **M2-17** (`wf-cli` + `docs`): Add M2 cascade/shake/sculpted-drift showcase scenarios (`overlap-close`, `full-showcase`) to `wf-cli` and verify rendered PNGs in headless tests.

### Wave 2E — Integration & Review
- [x] **M2-18** (`wf-app`): Wire new `Frame` primitives cleanly through `wf-app` pacing without allocation spikes (`OverlayPresenter::render_and_present` passes `Frame<'_>` slices directly). Verify: `wf-app` tests.
- [x] **M2-19** (`wf-sim` / `wf-render`): Hostile-input & multi-monitor negative-coordinate stress tests for new drift/clump math. Verify: `cargo test --workspace --locked`.
- [ ] **M2-20** (Release): Run full `fmt`, `clippy`, `test-verify.ps1`, and live interactive Windows 11 desktop visual QA; update `docs/verification-m1.md` / milestone matrix (live desktop sign-off pending).

---

## Milestone 3 — Taskbar, Screen Bottom & Cursor Snow Brushing (15 tasks)

### Wave 3A — Surface Tracking (`wf-core` + `wf-win32`)
- [x] **M3-01** (`wf-core`): Add `SurfaceKind` (`AppWindow`, `Taskbar`, `MonitorBottom`) and `CursorSample { x: i32, y: i32, active: bool }` to `Scene`. Verify: `wf-core` tests.
- [x] **M3-02** (`wf-win32`): Expose taskbar rects (`Shell_TrayWnd`, `Shell_SecondaryTrayWnd`) tagged `SurfaceKind::Taskbar` with `can_settle = true` when visible & uncloaked. Verify: unit tests for taskbar classification & auto-hide absence.
- [x] **M3-03** (`wf-sim`): Add fallback `MonitorBottom` settleable ledge on monitors without a visible bottom taskbar (auto-hide taskbar or secondary monitor without taskbar). Verify: simulation tests for taskbar-present vs auto-hidden bottom ledge.
- [x] **M3-04** (`wf-win32`): Sample global cursor position (`GetCursorPos`) via `Win32CursorSource` without installing global mouse hooks. Verify: signed multi-monitor coordinate preservation tests.

### Wave 3B — Cursor Snow Brushing & Wake Physics (`wf-sim` + `wf-app`)
- [x] **M3-05** (`wf-sim`): Track cursor velocity/sweep path across simulation steps in `Simulation` (`CursorBrushEngine`). Verify: stationary cursor causes zero disturbance.
- [x] **M3-06** (`wf-sim`): Implement falling-flake cursor wake turbulence (nearby ambient flakes deflect smoothly around fast cursor sweeps). Verify: deflection relation test.
- [x] **M3-07** (`wf-sim`): Implement settled-drift cursor snow-brushing/shoveling: sweeping cursor through window/taskbar drifts carves a smooth crater and launches brushed snow particles upward/outward in the sweep direction. Verify: sweep reduces local drift mass and increases active brushed particles.
- [x] **M3-08** (`wf-sim`): Ensure cursor brushing works across negative-coordinate monitors, ignores occluded/non-active regions, and leaves underlying click-through untouched. Verify: multi-monitor cursor sweep tests.
- [x] **M3-09** (`wf-app`): Pass high-frequency cursor samples (`Win32CursorSource`) cleanly into `Simulation` at 60 Hz sim ticks even between 50 ms window snapshots (`sample_and_apply_cursor`). Verify: `wf-app` loop tests.
- [x] **M3-10** (`wf-render`): Add subtle translucent wind/powder puff rendering for cursor-brushed snow spray. Verify: premul invariant + PNG visual check.

### Wave 3C — Taskbar Edge Polish & QA
- [x] **M3-11** (`wf-sim`): Ensure taskbar drifts stay clamped below screen height, survive non-taskbar window moves, and respect fullscreen monitor suppression. Verify: taskbar occlusion & fullscreen suppression tests.
- [x] **M3-12** (`wf-win32`): Detect taskbar position changes (bottom/top/left/right or taskbar height/DPI scale changes) cleanly without stale drifts. Verify: unit test for moved/resized taskbar rect.
- [x] **M3-13** (`wf-cli`): Add M3 taskbar + cursor-sweep visual scenario (`taskbar-basic`, `full-showcase`) and inspect rendered PNGs.
- [x] **M3-14** (`wf-sim`): Dedicated `wf-sim` unit test asserting 1,000+ flakes + taskbar + cursor sweep stays within budget (`thousand_flake_blizzard_budget_maintains_bounds_and_invariants`, plus `wf-cli bench`).
- [ ] **M3-15** (Integration): Run full workspace tests, clippy, `wf-app` cursor wiring, and live Windows 11 desktop visual QA review.

---

## Milestone 4 — Under-Window Icicles (14 tasks)

### Wave 4A — Contracts & Growth Model (`wf-core` + `wf-sim`)
- [x] **M4-01** (`wf-core`): Add `Icicle` (`IcicleSegment`) and `FallingShard` frame primitives (`owner`, `x`, `y`, `length`, `width`, `alpha`, `glint_phase`). Verify: `wf-core` tests.
- [x] **M4-02** (`wf-sim`): Compute exposed bottom-edge window spans (front-to-back occlusion + monitor bottom clearance) so icicles never float inside lower-z windows or off-monitor. Verify: bottom-edge occlusion tests.
- [x] **M4-03** (`wf-sim`): Add per-owner icicle clusters that nucleate and grow gradually on stationary windows while snowfall is active. Verify: growth relation test over simulation time.
- [x] **M4-04** (`wf-sim`): Add ambient melting when snowfall slows/pauses or toggle is off, keeping icicle counts and lengths bounded. Verify: melt reduction test.
- [x] **M4-05** (`wf-sim`): Snap and convert icicles into falling `FallingShard` particles when a window moves beyond jitter, resizes bottom edge, minimizes, or closes. Verify: move/close detaches icicles and leaves zero stale icicles at old coords.
- [x] **M4-06** (`wf-sim`): Add falling shard gravity, rotation/fade, and monitor-bounds culling. Verify: shard lifetime & bounds tests.

### Wave 4B — Crystalline Rendering & Visual QA (`wf-render` + `wf-cli`)
- [x] **M4-07** (`wf-render`): Implement faceted crystalline icicle rasterizer (`icicle.rs`): tapered silhouette, cool cyan-white translucent body, left specular highlight ridge, and tip droplet highlight. Verify: premultiplied BGRA invariant & zero-overflow tests.
- [x] **M4-08** (`wf-render`): Implement falling shard rendering (sharp translucent ice slivers fading out). Verify: `wf-render` bounds tests.
- [x] **M4-09** (`wf-render`): Guard extreme icicle lengths/negative coords and clip cleanly against monitor edges and higher-z foreground occluders. Verify: occlusion clip test (`0` alpha inside foreground rect).
- [x] **M4-10** (`wf-sim`): Sync icicle feature toggle (`icicles_enabled`) cleanly (gradual melt or immediate clear). Verify: toggle tests.
- [x] **M4-11** (`wf-cli`): Add M4 icicle growth + snap/fall coverage in `full-showcase` scenario, render PNGs, and inspect visually.
- [x] **M4-12** (`wf-app` / `wf-sim`): Integration test for combined top-edge drifts + bottom-edge icicles on overlapping windows (`wf-sim` integration tests).
- [x] **M4-13** (`wf-sim`): Dedicated scale & hostile-input stress test for 50+ windows with icicles (`fifty_window_icicle_stress_respects_bounds_and_caps`).
- [ ] **M4-14** (Integration): Full workspace fmt/clippy/test + live Windows 11 desktop visual QA review.

---

## Milestone 5 — Autonomous Winter Desktop Toys (16 tasks)

### Wave 5A — Contracts & Snowplow (`wf-core` + `wf-sim` + `wf-render`)
- [x] **M5-01** (`wf-core`): Add `SnowplowState` and `SnowmanState` (tier radii, scarf/hat state, pose, facing direction) to `Frame`. Verify: `wf-core` tests.
- [x] **M5-02** (`wf-sim`): Implement `SnowplowAgent` state machine (dormant → enter from offscreen edge → patrol along taskbar ledge → scoop snow ahead of blade → exit cleanly). Verify: patrol lifecycle & bounds tests.
- [x] **M5-03** (`wf-sim`): Connect snowplow blade position to taskbar drift heightfield: clear columns swept by blade and launch celebratory snow spray proportional to cleared mass! Verify: plow reduces taskbar drift mass along its path.
- [x] **M5-04** (`wf-sim`): Handle taskbar resize/disappearance/fullscreen suppression mid-plow cleanly without leaving orphan sprites. Verify: mid-patrol surface change test.
- [x] **M5-05** (`wf-render`): Render original pixel-crisp/vector mini snowplow (cab, curved angled plow blade, amber beacon/headlight glow, treads) with left/right facing flip (`toy.rs`). Verify: premul BGRA & mirror-orientation tests.

### Wave 5B — Snowman Companion & Interactive Knock-Down
- [x] **M5-06** (`wf-sim`): Implement `SnowmanAgent` state machine (roll base → stack torso → stack head → accessorize → idle sway → slow melt). Verify: assembly progression & melt completion tests.
- [x] **M5-07** (`wf-sim`): Implement cursor knock-down interaction: brisk cursor sweeps hitting the snowman knock off head/torso/base snowball-by-snowball into flying snow puffs! Verify: cursor collision decrements snowman tiers and spawns particles.
- [x] **M5-08** (`wf-sim`): Re-ground snowman smoothly if taskbar adjusts or clear cleanly if taskbar vanishes/minimizes. Verify: surface-loss cleanup test.
- [x] **M5-09** (`wf-render`): Render original 3-tier miniature snowman with subtle shading, winter scarf, top hat/beanie, carrot/coal details, and per-tier destruction visibility (`toy.rs`). Verify: premul invariant & tier visibility tests.
- [x] **M5-10** (`wf-sim`): Add cooldown/budget rules so snowplow and snowman feel charming and occasional rather than spammy. Verify: deterministic cooldown tests.

### Wave 5C — Visual QA & Integration
- [x] **M5-11** (`wf-cli`): Add M5 snowplow clearing taskbar + snowman showcase (`full-showcase`) in `wf-cli`; verify rendered PNGs.
- [x] **M5-12** (`wf-sim`): Toggle behavior test (`toys_enabled = false` clears/retires toys cleanly).
- [x] **M5-13** (`wf-app`): Wire `Frame` toy primitives into `wf-app` overlay presentation (`OverlayPresenter::render_and_present` passes `Frame<'_>` slices directly).
- [x] **M5-14** (`wf-render`): Verify toy rendering clips cleanly to monitor bounds and passes stride/padding tests.
- [x] **M5-15** (`wf-sim`): Long-run (10,000-step) deterministic stability test for toys + snow + icicles (`long_run_10000_step_deterministic_stability_with_toys_icicles_and_closes`).
- [ ] **M5-16** (Integration): Full workspace checks + live Windows 11 desktop visual QA review.

---

## Milestone 6 — Command Registry, Settings UI, Presets & Config (16 tasks)

### Wave 6A — Unified Command & Config Engine (`wf-core` + `wf-sim`)
- [x] **M6-01** (`wf-core`): Define `WeatherPreset`, `BatteryMode`, `AppConfig` (with schema version + validated ranges), and `Command` enum covering all user/CLI/tray/settings actions. Verify: clamping & default config tests.
- [x] **M6-02** (`wf-core`): Implement lightweight pure-Rust JSON config parser/serializer (zero-dep deterministic JSON codec). Verify: round-trip & malformed-input fallback tests.
- [x] **M6-03** (`wf-sim`): Implement `Simulation::apply_command(&mut self, cmd: Command)` and `apply_config(&mut self, cfg: &AppConfig)` mapping presets and sliders smoothly to `SimConfig`. Verify: every `Command` variant changes observable sim state or reports cleanly.
- [x] **M6-04** (`wf-sim`): Implement `ClearSnow` command (clears settled drifts, icicles, toys, and clumps cleanly without breaking active window tracking). Verify: zero drift/icicle mass post-clear.

### Wave 6B — Persistence, Startup & Native Tray/Settings UI (`wf-win32` + `wf-app`)
- [x] **M6-05** (`wf-win32`): Implement `%APPDATA%\WindowFrost\config.json` atomic load/save helper (`ConfigStore`). Verify: temp-dir round-trip & corrupt-file recovery tests.
- [x] **M6-06** (`wf-win32`): Implement Windows Startup toggle (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` `WindowFrost`) with explicit query/enable/disable functions (`StartupEntry`). Verify: unit-tested command-line quoting & path formatting.
- [x] **M6-07** (`wf-win32`): Upgrade `TrayHost` menu with Weather Preset submenu (`Light Flurry`, `Gentle Snow`, `Winter Storm`, `Blizzard`), `Clear Snow`, `Settings...`, `Pause / Resume`, and `Quit`, syncing checked states. Verify: menu command ID mapping tests.
- [x] **M6-08** (`wf-win32`): Build original non-blocking native Win32 Settings window (`SettingsWindow`) with preset dropdown, Intensity & Wind sliders, Battery Mode selector, feature checkboxes (Accumulation, Taskbar Snow, Cursor Brush, Icicles, Winter Toys, Launch at Startup), Clear Snow, and Pause/Resume, dispatching `Command`s live. Verify: DPI-aware layout + keyboard tab/Escape handling + clean destroy without quitting tray host.
- [x] **M6-09** (`wf-app`): Wire `Command` bus in `wf-app`: tray actions, live settings window edits, immediate simulation update, and debounced config persistence on disk (`dispatch_user_command` + `ConfigSaver`). Verify: mock command-dispatch integration tests.
- [x] **M6-10** (`wf-cli`): Add `wf-cli commands` and `--preset` support so automated headless runs test every `WeatherPreset` and inspect `COMMAND_CATALOG` (`--config` file loading deferred). Verify: CLI smoke test across all presets.

### Wave 6C — Accessibility, Polish & Verification
- [x] **M6-11** (`wf-win32`): Ensure `SettingsWindow` controls use proper labels, tab order, keyboard navigation (`IsDialogMessageW`), and Per-Monitor DPI scaling (`WM_DPICHANGED`). Verify: unit tests for DPI scaling math.
- [x] **M6-12** (`wf-app`): Add panic-free graceful error recovery in `wf-app` if config directory is read-only or startup registry update fails (retains dirty state with retry backoff; preserves config and reverts startup UI checkbox on error). Verify: injected-error regression tests.
- [x] **M6-13** (`wf-cli`): Support headless rendering across all 4 `WeatherPreset` levels and inspect PNGs.
- [x] **M6-14** (`wf-core` / `wf-sim`): Command sweep tests exercising `COMMAND_CATALOG` and `apply_command` (`wf-core` + `wf-sim`).
- [x] **M6-15** (`ATTRIBUTION.md` + `README.md`): Update documentation for all settings, presets, and CLI flags.
- [ ] **M6-16** (Integration): Full `wf-app` integration + PE verification + live Windows 11 desktop tray/settings smoke check.

---

## Milestone 7 — Adaptive Low-Power Mode, Optimization & `v1.0.0` (14 tasks)

### Wave 7A — Rendering Performance & Dirty Regions
- [x] **M7-01** (`wf-render`): Add `DirtyTracker` / `draw_dirty` dirty-bounds optimization to `SoftwareRasterizer` (clear & blend only active regions when prior frame bounds are tracked, falling back cleanly on resize). Verify: pixel-exact equivalence test against full-frame `draw()`.
- [x] **M7-02** (`wf-win32`): Support skip-present / dirty-band `UpdateLayeredWindow` optimization when frame content is empty or unchanged (`DirtyRegionState` + `Rasterizer::draw_tracked` + `MonitorOverlay::render_and_present`). Verify: presenter state tests.
- [ ] **M7-03** (`wf-render` / `wf-sim`): Zero-allocation steady-state frame loop (steady-state `Simulation`, `occlusion`, `icicles`, `apply_scene_ref_with_dt`, and `SoftwareRasterizer` scratch reuse + safe capacity-invariance tests landed with `unsafe_code = "deny"` preserved; external `GlobalAlloc` counting test remains open under workspace `unsafe_code` policy).

### Wave 7B — Power Awareness & Multi-Monitor Resilience
- [x] **M7-04** (`wf-win32`): Add `PowerState` / `PowerThrottle` sampler (`GetSystemPowerStatus`: AC vs battery, Battery Saver flag). Verify: power-policy decision unit tests.
- [x] **M7-05** (`wf-core` + `wf-app`): `BatteryMode` (`AutoThrottle`, `PauseOnBattery`, `Full`) wired across `AppConfig`, `SettingsWindow`, `apply_power_policy`, and `Simulation::set_runtime_density_scale` for dynamic FPS + flake density throttling without mutating saved intensity. Verify: power-state throttling unit tests.
- [x] **M7-06** (`wf-app`): Reduce background wakeups (`MsgWaitForMultipleObjectsEx`) when idle/paused/fullscreen-suppressed/battery-throttled (`FramePacer::set_throttle_scale` scales sim, snapshot, and present intervals). Verify: `FramePacer` throttle & deadline tests.
- [ ] **M7-07** (`wf-win32`): Harden mixed-DPI multi-monitor & monitor hot-plug recovery with settings window open (per-monitor `GetDpiForMonitor` scaling across overlays, toys, and snowfall + DPI-only `WM_DPICHANGED` refresh + `simulated_mixed_dpi_hotplug_sequence_rebuilds_and_rescales_cleanly` + secondary 4K unplug work-area clamp `settings_window_clamps_back_to_primary_after_secondary_4k_unplug` landed; live physical multi-monitor hot-plug QA pending). Verify: simulated monitor hot-plug tests.

### Wave 7C — Release Engineering & `v1.0.0` Sign-Off
- [x] **M7-08** (`wf-cli`): Add 4K benchmark subcommand (`bench`) reporting sim/full/dirty `p50`/`p95`/`max` raster frame times. Verify: `wf-cli` benchmark unit test + CLI execution.
- [ ] **M7-09** (`wf-cli`): Generate comprehensive visual regression gallery across M2–M6 features and perform final maintainer visual sign-off.
- [x] **M7-10** (`scripts/verify.ps1`): Update `verify.ps1` to validate all crates (`wf-cli`), embedded `RT_MANIFEST`, zero dynamic CRT imports, and `unsafe_code = "deny"` compliance. Verify: `./scripts/test-verify.ps1` + CI checks.
- [ ] **M7-11** (`docs`): Update `README.md`, `CHANGELOG.md`, and verification matrix for `v1.0.0` (`v0.9.0` docs updated; `v1.0.0` sign-off pending).
- [ ] **M7-12** (`Cargo.toml`): Bump workspace version cleanly when maintainer approves `v1.0.0`.
- [ ] **M7-13** (CI): Verify GitHub Actions Windows CI (`x86_64-pc-windows-msvc` static-CRT) green on `main`.
- [ ] **M7-14** (Release): Tag & publish `v1.0.0` portable Windows release.
