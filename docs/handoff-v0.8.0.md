# Window Frost — `v0.8.0` Continuation Handoff Guide

This document summarizes the verified state of Window Frost at `v0.8.0` (`main` after Pass 16A / Pass 16B) so development and final Windows 11 sign-off can resume cleanly on a new workstation.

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

# PE / manifest self-test (standalone: negative fixtures set child $LASTEXITCODE internally, so check $? rather than $LASTEXITCODE)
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

## 4. Next Recommended Engineering Pass — Pass 17 (Pre-`v1.0.0` Polish)

1. **P1 — Synchronous Cold 4K `200%` Corner-Frost Cache Bake (`~366–414ms`):**
   - `ensure_entry_and_premul` / `sample_corner_pixel_base` in `crates/wf-render/src/frost.rs` synthesizes up to four `440×440` 4-octave fBm corner patches inline on the message-pump thread during startup, first uncached `WinterTheme` switches, and layout/DPI changes.
   - Speed up cold corner-frost tile synthesis (preserving visual quality across all 5 themes) or bound per-tick generation work so cold paint/theme/DPI transitions do not block Settings/Tray input handling.
2. **P2 — 4K Drift Parity Witness Screen Crop (`crates/wf-render/src/lib.rs`):**
   - In `cached_drift_body_matches_direct_at_4k_baseline_1800_witness`, set `screen.top = 0` (height covering `0..1820`) so the uncached direct reference path truly exercises `base_y = 1800` instead of cropping to local `y = 60`.
3. **P2 — Diagonal Crest Strike Collision (`crates/wf-sim/src/lib.rs`):**
   - Inside flake-to-drift sweep collision, evaluate `visible_crest_height_at` at the interpolated landing column (`x_hit`) in addition to the incoming column so steep diagonal downward strikes into rising open-end shoulders cannot tunnel without registering contact.
4. **P2 — `wf-cli bench` Pass Symmetry (`crates/wf-cli/src/main.rs`):**
   - Inside `run_benchmark`, explicitly `drop` `sim_full` and `full_raster` alongside `full_buf` before allocating pass two (`dirty`), and report `cold_full_ms` separately from warm `full p50/p95/max` symmetrically with `dirty`.

---

## 5. Live Windows 11 Desktop QA & `v1.0.0` Sign-Off Gate

Before updating [docs/verification-m1.md](verification-m1.md), [docs/roadmap.md](roadmap.md), and tagging `v1.0.0`:

- **Portable Static-CRT Launch & Single-Instance Guard (`verification-m1.md` Row 7):** Verify MSVC `+crt-static` `window-frost.exe` SHA-256 launches offline with no VC++ redistributable and rejects a second launch cleanly.
- **Transparent Click-Through, Focus & DWM Occlusion (`verification-m1.md` Rows 1–4):** Over real dark and light Windows 11 apps, verify zero dark/halo edges, pass-through clicks/scrolls/keyboard input, overlapping window occlusion, drag detachment, shake cascades, and minimize/close cleanup.
- **Transactional Settings, Tray & Startup (`verification-m1.md` Row 5, `M6-16`):** Test open-preset browsing + `Escape`/click-away cancel (verifying zero changes to custom sliders or `%APPDATA%\WindowFrost\config.json`), same-preset reset, keyboard `Tab` / screen-reader accessibility, `Releases Page...` browser handoff, and `HKCU\...\Run\WindowFrost` startup toggle.
- **Mixed-DPI / Negative-Origin Hot-Plug & Power (`verification-m1.md` Row 6, `M7-04..M7-07`):** Exercise `100%` + `200%` adjacent monitors, negative-origin portrait monitors, unplugging the secondary monitor while `SettingsWindow` is open, `F11` fullscreen suppression, sleep/lock resume, and battery throttling (`AutoThrottle` / `PauseOnBattery`).
- **Roadmap Gate Notes (`docs/roadmap.md`):** Keep `M5-16`, `M6-16`, `M7-07`, `M7-09`, `M7-11..M7-14` tied strictly to physical Windows 11 / CI evidence; `M7-03` remains guarded by safe capacity-invariance tests under the workspace `unsafe_code = "deny"` policy (external `GlobalAlloc` counting requires opting out of `deny` or an external harness).
