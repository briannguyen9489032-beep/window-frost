# Window Frost — `v0.8.0` Continuation Handoff Guide

This document records the `v0.8.0` baseline and the Pass 17 continuation work so development and final Windows 11 sign-off can resume on another workstation.

---

## 1. Current State & Architecture (`v0.8.0`)

- **Version & Workspace:** `Cargo.toml` and `Cargo.lock` are at `0.8.0` across all 6 crates (`wf-core`, `wf-sim`, `wf-render`, `wf-win32`, `wf-app`, `wf-cli`), cleanly progressing from Pass 5 through Pass 16B (`v0.5.0 -> v0.6.0 -> v0.7.0 -> v0.8.0`).
- **Acyclic Layering (`AGENTS.md` #7–#8):**
  - `wf-core` (L0): shared geometry (`Rect`), `Frame`, `Command` catalog, `AppConfig`, canonical `sculpted_drift_crest_height`, and `DirtyRegionState`.
  - `wf-sim` (L1): deterministic snowfall, occlusion, mixed-DPI seam splitting, drag/shake cascade conservation, icicles, cursor brushing, and taskbar toys (`wf-core` only).
  - `wf-render` (L2): pure-Rust premultiplied BGRA rasterizer, `128px`-chunked `DriftChunkCache`, stationary tile retention, `PreparedCornerFrost`, and `DirtyTracker` (`wf-core` only).
  - `wf-win32` (L3): Win32 DWM occlusion, mixed-DPI monitor reconciliation, tray menu, startup registry entry, power status, layered overlay, and non-blocking `SettingsWindow` (`wf-core` + `windows`).
  - `wf-app` / `wf-cli` (L4): `window-frost.exe` runtime loop and headless visual QA / 4K benchmark CLI.
  - Workspace lint sets `unsafe_code = "deny"` everywhere except `crates/wf-win32/src/lib.rs:3` (`#![allow(unsafe_code)]`, with `// SAFETY:` comments on every `unsafe` block).

### Verified Counts at `v0.8.0`

- **`cargo test --workspace --locked`:** **307 passed, 0 failed, 0 ignored** (`wf-core` 13, `wf-sim` 127, `wf-render` 81, `wf-win32` 48, `wf-app` 27, `wf-cli` 11).
- **`.\scripts\test-verify.ps1`:** **17/17** PE / `RT_MANIFEST` / zero-network & zero-dynamic-CRT fixture assertions passing.
- **Static & Lint Gates:** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `git diff --check`, and `allow(` audit (matching only `crates/wf-win32/src/lib.rs:3`) all green.
- **Live Windows 11 Desktop Matrix:** All 7 physical desktop rows in [docs/verification-m1.md](verification-m1.md) remain `PENDING` until executed on a live Windows 11 desktop.

---

## 2. Baseline Verification & Visual QA Commands (PowerShell)

Run these from the repository root after cloning/pulling on the new machine:

```powershell
# Static gates & code safety checks
git diff --check
Select-String -Path "crates\*\src\*.rs" -Pattern "allow\("
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings

# Full deterministic workspace tests
cargo test --workspace --locked

# PE / manifest self-test
.\scripts\test-verify.ps1

# Optimized release build
cargo build --release --workspace --locked

# Independent sequential 4K (3840x2160, 120 frames) headless CPU raster benchmarks
.\target\release\wf-cli.exe bench --preset gentle_snow --width 3840 --height 2160 --scale 1.0 --frames 120
.\target\release\wf-cli.exe bench --preset blizzard    --width 3840 --height 2160 --scale 1.0 --frames 120
.\target\release\wf-cli.exe bench --preset gentle_snow --width 3840 --height 2160 --scale 2.0 --frames 120
.\target\release\wf-cli.exe bench --preset blizzard    --width 3840 --height 2160 --scale 2.0 --frames 120

# Headless 200% DPI Visual QA renders (dark & true Win11 light; write outside tracked dirs, e.g. gitignored plan/)
.\target\release\wf-cli.exe render --scenario full-showcase --theme dark        --winter-theme classic_frost --preset winter_storm --scale 2.0 --frost 0.35 --frames 900 --out p16-dark-200dpi-swirling.png
.\target\release\wf-cli.exe render --scenario full-showcase --theme win11-light --winter-theme classic_frost --preset winter_storm --scale 2.0 --frost 0.35 --frames 900 --out p16-true-win11-light-200dpi.png
```

Note on CI vs. local GNU toolchain: local `x86_64-pc-windows-gnullvm` builds link UCRT dynamically; GitHub Actions (`windows-latest` with `x86_64-pc-windows-msvc` + `+crt-static`) enforces `./scripts/verify.ps1 -CheckPePath` against the portable static-CRT executable.

---

## 3. `v0.8.0` 4K Software Raster Baseline

> All figures below are **headless CPU software raster timings** (`wf-cli bench`, `3840×2160`, 120 frames, independent sequential `full` and `dirty` passes), **not** live Windows 11 `UpdateLayeredWindow`/DWM frame deadlines.

| Preset & Scale | `sim p50 / p95` | `full p50 / p95 / max` | `dirty cold` | `dirty p50 / p95 / max` |
|---|---:|---:|---:|---:|
| `gentle_snow 1.0x` | `0.153 / 0.320ms` | `4.973 / 6.190 / 96.226ms` | `99.938ms` | `1.858 / 2.719 / 3.704ms` |
| `blizzard 1.0x` | `0.282 / 0.457ms` | `5.868 / 6.654 / 108.394ms` | `97.452ms` | `3.409 / 4.050 / 5.259ms` |
| `gentle_snow 2.0x` | `0.184 / 0.386ms` | `8.205 / 9.690 / 396.224ms` | `365.955ms` | `5.636 / 6.202 / 6.797ms` |
| `blizzard 2.0x` | `0.300 / 0.528ms` | `10.512 / 11.839 / 372.380ms` | `371.952ms` | `7.604 / 8.699 / 9.150ms` |

---

## 4. Pass 17 Progress

- Large cold corner-frost cache fills bake independent corners concurrently on systems with multiple available CPUs. Both paths use the same sampler. The large-tile parity test compares all five themes against the stateless render at 200% scale.
- The cached/direct drift comparison uses a local baseline at `y = 1800` and checks that it actually draws a drift before comparing pixels.
- Flakes trace the visible crest across each crossed column. The deterministic regression covers diagonal contact from both sides of a rising shoulder.
- The 4K benchmark measures both cold frames separately and releases the first pass’s renderer, simulation, and buffer before starting the dirty pass.
- The PE fixture suite exits successfully after its expected rejections. GitHub Actions previously marked the passing suite failed because it inherited the final fixture’s exit code. The runner’s exit-code check reproduced the failure locally and now returns zero after all 17 assertions pass. [Failing run on `main`](https://github.com/briannguyen9489032-beep/window-frost/actions/runs/46354522003)

### Cold-frame results at 4K and 200% scale

Median of three alternating runs per build and preset on one Windows 11 machine. Each run uses the headless `wf-cli bench` workload at 3840×2160 with 120 warm frames. The first frame still waits for the tiles to finish. Input responsiveness during live theme changes and display reconfiguration remains a Windows desktop test.

| Preset | Cold full before → after | Cold dirty before → after |
|---|---:|---:|
| Gentle Snow | 361 → 128 ms | 356 → 121 ms |
| Blizzard | 388 → 131 ms | 407 → 132 ms |

### Verification checkpoint

Windows CI at `ed6cdca398c67e7d118dfb9421476084f3f1b674` passed formatting, Clippy, 17 PE fixtures, and 310 tests in each of the debug and release profiles. It published a PE-verified portable executable with SHA-256 `251b6b65797b04c63c295e061d2980d3ab8be50b0ba5355c9c8876f9c1a8ec6b`. [Windows CI run and artifact](https://github.com/briannguyen9489032-beep/window-frost/actions/runs/46357724188)

The dark and light showcase renders and the drag, close, and toy storyboards were inspected during Pass 17. A local live input smoke attempt could not acquire foreground focus for its test window. The physical Windows 11 observations in the verification matrix remain pending. Resume with the two-window click, type, drag, and close sequence on an interactive desktop.

---

## 5. Live Windows 11 Desktop QA & `v1.0.0` Sign-Off Gate

Before updating [docs/verification-m1.md](verification-m1.md), [docs/roadmap.md](roadmap.md), and tagging `v1.0.0`:

- **Portable Static-CRT Launch & Single-Instance Guard (`verification-m1.md` Row 7):** Verify MSVC `+crt-static` `window-frost.exe` SHA-256 launches offline with no VC++ redistributable and rejects a second launch cleanly.
- **Transparent Click-Through, Focus & DWM Occlusion (`verification-m1.md` Rows 1–4):** Over real dark and light Windows 11 apps, verify zero dark/halo edges, pass-through clicks/scrolls/keyboard input, overlapping window occlusion, drag detachment, shake cascades, and minimize/close cleanup.
- **Transactional Settings, Tray & Startup (`verification-m1.md` Row 5, `M6-16`):** Test open-preset browsing + `Escape`/click-away cancel (verifying zero changes to custom sliders or `%APPDATA%\WindowFrost\config.json`), same-preset reset, keyboard `Tab` / screen-reader accessibility, `Releases Page...` browser handoff, and `HKCU\...\Run\WindowFrost` startup toggle.
- **Mixed-DPI / Negative-Origin Hot-Plug & Power (`verification-m1.md` Row 6, `M7-04..M7-07`):** Exercise `100%` + `200%` adjacent monitors, negative-origin portrait monitors, unplugging the secondary monitor while `SettingsWindow` is open, `F11` fullscreen suppression, sleep/lock resume, and battery throttling (`AutoThrottle` / `PauseOnBattery`).
- **Roadmap Gate Notes (`docs/roadmap.md`):** Keep `M5-16`, `M6-16`, `M7-07`, `M7-09`, `M7-11..M7-14` tied strictly to physical Windows 11 / CI evidence; `M7-03` remains guarded by safe capacity-invariance tests under the workspace `unsafe_code = "deny"` policy (external `GlobalAlloc` counting requires opting out of `deny` or an external harness).

## 6. Ongoing Verification and Product Comparison

At the start of each work batch, check `main` and the latest Windows CI run. Pick a ready roadmap task with a concrete expected result. Run the focused check after each fix, then run the workspace gate, inspect the relevant `wf-cli` PNGs, and have another contributor review the exact candidate commit. While checks are running, keep diagnosing failures and working through ready independent items. Record the tested commit, the portable executable’s SHA-256 when applicable, and any pending desktop checks here so the next batch can resume.

Craft Common Actions verifies each compiled input before packaging and checks that intermediate files stay out of the shipped set. Apply the same pattern to Window Frost by tying each live test and release claim to the specific PE-verified executable and its digest. [Upstream change and fixture checks](https://github.com/storytold/craft-common-actions/pull/432)

### Paid reference product

Use Snowfall for Windows as the working reference based on its public feature description. Compare what the vendor advertises with what Window Frost’s own build can demonstrate. Use the [Window Frost specification](product-spec.md) and public Windows API documentation for design and implementation. [Snowfall for Windows](https://snowfallmac.com/windows)

| Area | Public Snowfall description | Window Frost evidence and follow-up |
|---|---|---|
| Everyday use | Snow settles on open windows and the taskbar while clicks pass through. | Window Frost implements these behaviors. Run the overlapping-window click, type, drag, and close sequence using the PE-verified executable. |
| Effect controls | Separate controls for the snowman, snowplow, icicles, and pointer interaction. | Window Frost already has independent icicle and cursor controls. One setting controls its two toys. Consider separate toy controls after the Settings and accessibility checks. |
| Desktop icons | Snow can settle on desktop icons. | The Window Frost product spec already lists an optional desktop icon shelf. Treat it as a follow-up and verify Explorer visibility and input behavior if it enters scope. |
| Performance | The vendor describes GPU rendering and reduced work when idle. | Window Frost uses a CPU renderer with dirty updates and battery-aware throttling. Check live Settings responsiveness, fullscreen suppression, and 100%/200% mixed-DPI behavior as well as headless timing. |

### Toy interaction review

This review used Snowfall’s public browser demo and the vendor’s macOS recordings of knockdowns and snowball throws. The Windows product page describes waving and throwing. The licensed Windows build still needs a hands-on review. [Browser demo](https://snowfallmac.com/#try) · [Knockdown recording](https://snowfallmac.com/media/smash.mp4) · [Snowball recording](https://snowfallmac.com/media/throw.mp4) · [Windows features](https://snowfallmac.com/windows)

Window Frost’s seeded 60 FPS `capture-motion --toys-demo` at 200% scale produced a 10-second sequence. The capture uses `7473b8d`, whose toy simulation, toy renderer, and capture path match Pass 17. At approximately 6.5 and 7.7 seconds, the scripted cursor sweeps reduce the snowman from three tiers to two and then one.

| Interaction | Window Frost observation | Quality gap to investigate |
|---|---|---|
| Assembly and idle | The base rolls into place. The other tiers grow in place. Once assembled, the snowman sways and its scarf flutters. | The completed character has little activity after it settles. Snowfall shows a visible wind-up before a snowball throw. Prototype one original idle action with a clear start and end. |
| Knocking it down | A fast swipe hitting any tier removes the highest tier immediately and emits a puff. The remaining tiers stay in place. | In Snowfall’s Mac recording, the remaining body drops after a lower hit and individual parts keep moving. Start with a directional lean and recovery for Window Frost’s swipe, with a readable burst at contact. Keep the gesture click-through. |
| Snowplow and snow | The plow clears a visible path, sends spray up from the blade, and reverses before touching the snowman. | In the capture, it turns away before the two toys visually react to each other. Give Window Frost’s turnaround a readable brake, pause, and restart. Compare the snow at the blade and in the cleared trail frame by frame. |

For the next playtest, use the same two overlapping windows and 100% and 200% scaling. Record spawn, idle, a slow pointer pass, a fast swipe, a plow approach, and reset. Compare the time to the first visible response, whether the response direction and recovery read at native scale, and whether the underlying app receives ordinary clicks and typing. Repeat with a licensed Windows reference build or an uncut capture before making Windows-specific comparisons about feel or timing. The public browser and macOS footage support the interaction hypotheses. The playtest should use Window Frost’s own geometry, artwork, and controls.
