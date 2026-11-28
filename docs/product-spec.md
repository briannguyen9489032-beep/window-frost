# Window Frost — Product Specification

Window Frost is an original Windows 11 desktop winter atmosphere application written in Rust. It renders a transparent, click-through, multi-monitor overlay where snowfall drifts, piles organically on desktop surfaces, reacts to window motion and cursor sweeps, grows crystalline icicles, and hosts autonomous winter desktop companions.

## Core Principles

- **Zero Focus Interference:** All overlay surfaces remain click-through (`WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`) so pointer clicks, drags, scrolling, and keyboard typing always pass straight to underlying applications.
- **Privacy by Design:** Window Frost reads only physical monitor rects, window bounding rectangles/z-order (`DWMWA_EXTENDED_FRAME_BOUNDS`), and cursor coordinates. It never captures, inspects, or stores window pixel contents, titles, or user input.
- **Deterministic Simulation & Visual QA:** All particle, drift, icicle, and toy physics live in pure-Rust `wf-sim` with seeded deterministic RNG, paired with a pure-Rust headless PNG snapshot CLI (`wf-cli`) so visual changes are verified before merging.
- **Unified Command Architecture:** Every user action and configuration change dispatches through `wf-core`'s `Command` enum so the tray menu, native settings window, persisted config, CLI, and automated tests share one code path.

---

## Milestone 2 — Visual & Physics Overhaul + Visual QA Harness

1. **Headless Visual QA CLI (`crates/wf-cli`):**
   - Pure-Rust PNG encoder (uncompressed/deflate zlib stream using standard library CRC32) with zero GPL/copyleft dependencies.
   - Scripted deterministic desktop scenarios (single window, two overlapping windows, close-cascade, drag-shake, taskbar + icicles) rendered over dark and light synthetic desktop backgrounds.
   - Emits inspectable PNG frames and frame-sequence contact sheets for agent and maintainer visual QA.
2. **Multi-Depth Parallax Snowfall & Wind Fields:**
   - Three visual depth cohorts (far small/dim/slow, mid balanced, near large/bright/pass-through) with smooth sinusoidal + spatially varying wind gusts and gentle flutter.
   - Expanded procedural 32×32 and 64×64 snowflake/crystal sprites with soft anti-aliased edges and subpixel placement.
3. **Sculpted Organic Snowdrifts:**
   - Replace flat rectangular top-edge bars with smoothly contoured snow caps: Gaussian/cosine-smoothed height profiles, subtle bottom ambient contact shadow onto the window frame, cool ice-blue lower shading, and bright frosted upper highlight crest.
   - Smooth tapered edges at exposed span endpoints and occluder seams so drifts never terminate as harsh vertical walls.
4. **Momentum-Based Drag/Shake Shedding & Close Cascades:**
   - Track per-window horizontal and vertical velocity across snapshots.
   - Slow drags carry partial snow briefly and shed trailing particles; rapid shaking or high acceleration breaks drifts into tumbling snow clumps proportional to impulse.
   - Closing, minimizing, or hiding a snow-laden window releases its entire accumulated pile as falling snow clumps (`CascadeClump`) that collide with and re-deposit onto lower-z exposed windows or the taskbar instead of vanishing.

## Milestone 3 — Taskbar, Screen Bottom & Pass-Through Cursor Brushing

1. **Taskbar & Screen Bottom Surfaces:**
   - Explicitly track Windows 11 primary (`Shell_TrayWnd`) and secondary (`Shell_SecondaryTrayWnd`) taskbars as settleable top ledges when enabled, plus fallback monitor bottom-edge accumulation when taskbars are auto-hidden.
   - Optional desktop icon shelf zone support when the desktop shell is visible.
2. **Pass-Through Cursor Snow Brushing:**
   - Sample global cursor position and velocity (`GetCursorPos`) without installing invasive hooks or stealing clicks.
   - Moving the cursor through falling flakes imparts gentle wake turbulence; sweeping the cursor through settled window or taskbar drifts parts/scoops snow outward in a soft particle spray while underlying apps still receive normal clicks and hovers.

## Milestone 4 — Under-Window Icicles

1. **Growth & Lifecycle:**
   - Stationary, exposed bottom edges of ordinary windows gradually nucleate and grow icicles over time while snow falls.
   - Occluded segments beneath higher-z windows or clipped by monitor bottoms remain clear.
   - Subtle ambient melting gradually tapers icicles when snowfall slows or pauses; manual or preset wind/melt rules keep counts bounded.
2. **Crystalline Rendering:**
   - Tapered multi-faceted icicle geometry with translucent icy blue-white interior gradient, crisp vertical highlight facet, and soft tip droplet glints.
3. **Break & Fall Physics:**
   - Moving, shaking, resizing, or closing a host window snaps affected icicles into falling shard particles that accelerate downward and fade cleanly.

## Milestone 5 — Autonomous Winter Desktop Toys

1. **Taskbar Mini Snowplow:**
   - Periodically spawns along an active taskbar edge when accumulated drift mass exceeds a threshold.
   - Drives smoothly across the taskbar ledge, scooping settled snow ahead of its blade and tossing a lively arc of snow particles upward/aside, leaving a cleared lane behind.
   - Original pixel-crisp procedural/vector sprite rendering with soft headlights and treads.
2. **Taskbar Mini Snowman:**
   - Periodically rolls and stacks itself from nearby taskbar snow into a 3-tier miniature snowman with original winter accessories (scarf, hat, twig arms).
   - Slowly melts over time or can be knocked apart tier-by-tier / snowball-by-snowball when swept briskly by the cursor, scattering puff particles.

## Milestone 6 — Command Registry, Presets, Settings UI & Config Persistence

1. **Command Registry & Weather Presets:**
   - Centralized `Command` dispatcher in `wf-core` / `wf-sim`:
     - `SetPreset(WeatherPreset)` (`LightFlurry`, `GentleSnow`, `WinterStorm`, `Blizzard`)
     - `SetIntensity(f32)`, `SetWind(f32)`
     - `SetAccumulationEnabled(bool)`, `SetIciclesEnabled(bool)`, `SetCursorBrushEnabled(bool)`, `SetTaskbarSnowEnabled(bool)`, `SetToysEnabled(bool)`
     - `ClearSnow`, `TogglePause`, `SetStartupEnabled(bool)`, `OpenSettings`, `Quit`
2. **Persistence & Startup:**
   - Atomic JSON config read/write under `%APPDATA%\WindowFrost\config.json` (zero hand-rolled fragile serialization issues, fail-safe defaults on corrupt/missing file).
   - Optional Launch at Windows Startup via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` managed strictly through a user-initiated command.
3. **Native Windows Settings Window & Polished Tray Menu:**
   - Clean native Win32/Common Controls or pure-Rust layered Settings dialog opened from the tray icon, exposing preset selector, intensity/wind sliders, feature toggles, Clear Snow, Startup toggle, and Pause/Quit.
   - Expanded tray context menu with quick Preset submenu, Clear Snow, Settings, Pause/Resume, and Quit.

## Milestone 7 — Adaptive Low-Power Mode, Render Optimization & `v1.0.0` Release

1. **Render Performance & Dirty-Region Optimization:**
   - Skip full-buffer clear/upload when paused or empty; track dirty horizontal/vertical bands or active bounding regions to reduce CPU memory bandwidth and `UpdateLayeredWindow` cost on 4K/multi-monitor setups.
   - Optional idle frame-rate scaling when snowfall is sparse and scene is static.
2. **Power & Fullscreen Intelligence:**
   - Monitor AC/battery status via `GetSystemPowerStatus`; optionally throttle intensity/FPS or pause on low battery when configured.
   - Maintain strict fullscreen-app suppression and multi-monitor mixed-DPI resilience.
3. **`v1.0.0` Verification & Portable Release:**
   - Full automated test & visual QA gallery across all milestones, manual Windows 11 verification matrix completion, and signed/hashed static-CRT portable `v1.0.0` release.
