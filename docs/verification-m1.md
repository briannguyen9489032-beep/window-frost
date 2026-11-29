# Window Frost — Verification Matrix

This matrix keeps headless automated verification strictly separated from live Windows 11 desktop observations. Behaviors not yet verified on a physical Windows 11 desktop remain marked `PENDING`.

## Headless / Automated Verification

| Check | Scope | Status | Evidence |
|---|---|---|---|
| `cargo fmt --all --check` | Workspace formatting across all 6 crates | PASS | Exited 0 with zero formatting diffs |
| `cargo clippy --workspace --all-targets -- -D warnings` | Static lints across `wf-core`, `wf-sim`, `wf-render`, `wf-win32`, `wf-app`, `wf-cli` | PASS | Exited 0 with zero warnings |
| `cargo test --workspace --locked` (`wf-core`) | `Rect` bounds, empty/inverted rects, negative coordinates, half-open `contains`, `intersect`, extreme signed bounds, `DirtyRegionState` frost rect invalidation, `AppConfig` JSON/sanitization, `WinterTheme`, `SnowplowState` clip/scale fields, canonical `sculpted_drift_crest_height`, and `Command` catalog/application | PASS | 13 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-sim`) | Z-order occlusion, mixed-DPI seam splitting across top ledges & icicles (horizontal & stacked `y - 1` scaling for caps, deposits & cascades), upward & downward drift overhang clamping, monitor-top clearance, swept collision & canonical `sculpted_drift_crest_height` shoulder/interior crest contact, move/resize detachment, HiDPI-scaled rate-independent gentle-drag & progressive shake shedding without self-redeposit, locality-bounded saturated-pool cascade conservation, clustered icicles/shatter shards, mixed-DPI flake/puff scaling across monitor seams, cursor wake & capped furrow rims, snowplow clip/split-span follow-up/non-overlap & stall/teleport knock guards, 10k-step checkpoint soak (`M5-15`), 50-window occluded icicle stress (`M4-13`), 1,000-flake 4K Blizzard sweep (`M3-14`), steady-state scratch capacity invariance, pause zero-RNG | PASS | 127 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-render`) | Premultiplied BGRA invariant, negative-origin & vertical-seam safety, clipping & padding safety, canonical rounded corner drift shoulders & baseline-relative directional slope-lit 15-tap pillow drifts (`base_y=1800` 4K parity) + precomposed single-blend clamped bezel overhangs, `128px`-chunked 128-entry `DriftChunkCache` bit-for-bit parity over populated `[32, 28, 21, 96]` and 50-window targets, `DirtyRegionState` stationary drift tile retention, compositor transitions (z-order swap, removals, chunk `127/128` + tile `31/32` mutations, dirty-rect containment), `None` idle skip & scratch capacity invariance, `PreparedCornerFrost` restore, `div255_round_x2` SWAR parity, bit-exact unrotated 1D flake fast path, icicle tip/span culling, owner-anchored sparkles & icicle drip-rings, 5-theme light-mode & rotated fBm corner frost, 8-entry `CornerFrostCache` LRU, 3-plane flake depth z-order & Mid crystal shimmer, clumps, meniscus icicles, falling shards, and scaled/clipped toys | PASS | 81 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-win32`) | `IdentityTable` lifecycle, destroy-queue overflow & per-hook isolation, tray event decoding & anchor selection, fullscreen/layered classifiers, monitor reconciliation, `display_scale_for_rect` + per-monitor `MonitorOverlay` `ui_scale`, `ConfigStore` atomic persistence & fallback, `StartupEntry` quoting, `PowerState`/`effective_throttle`, `SettingsWindow` dark/light lifecycle, `CBN_SELENDOK` `(Custom)` reset & transactional `CB_GETDROPPEDSTATE`/`CBN_SELENDCANCEL` preview cancel, dual-axis high-DPI fit & off-monitor / secondary-4K unplug restore clamp, GitHub release URL pinning, `SingleInstanceGuard`, cursor sampling, and live `DesktopTracker::snapshot` smoke checks | PASS | 48 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-app`) | `FramePacer` 60 Hz (`16ms`) AC snapshot/present intervals, battery wakeup scaling & menu rebase, unpresented update gating, rebuild/upload recovery + fullscreen `&[]` reset, display-change, simulated mixed-DPI hot-plug sequence, & `TrayCommand::DisplayChanged` DPI-only refresh without monitor rect change, `try_complete_resume` reconciliation, `ConfigSaver` debounce/backoff, stall-safe cursor elapsed-`dt` & OS-read timestamping after delayed snapshots, `OpenReleasePage` error dialog forwarding, and `CommandHost` rollback | PASS | 27 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-cli`) | Headless PNG encoding/CRC validation, scenario & tuning CLI parsing (`--winter-theme`, `--scale`, `--frost`, `--flake-size`, `--snow-depth`, `--melt-speed`, `--intensity`, `--wind`, `drag-inertia`), `capture-motion` & `toys-demo` 60 FPS storyboard verification, snapshot rendering, and independent sequential 4K CPU raster benchmark (`cold_dirty_ms` + warm `p50`/`p95`/`max`) validation | PASS | 11 passed, 0 failed |
| Release binary & PE gate | Portable GUI binary build (`x86_64-pc-windows-msvc`, `+crt-static`, PE Subsystem `2`, embedded `RT_MANIFEST` ComCtl32 v6 + PerMonitorV2, zero dynamic CRT or banned network DLL imports across 10 blocked DLLs) via `./scripts/test-verify.ps1` (17/17 assertions) and `./scripts/verify.ps1` | CI (`windows-latest`) | Enforced via [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) and [`.github/workflows/release.yml`](../.github/workflows/release.yml) |

## Artifact Provenance

Live Windows 11 desktop verification and release validation bind directly to the tested portable binary digest:

- **Release Artifacts:** `window-frost.exe` and `window-frost.exe.sha256` built, PE-verified (`x86_64-pc-windows-msvc`, `+crt-static`, Subsystem `2`), and published by [`.github/workflows/release.yml`](../.github/workflows/release.yml) on release tags.
- **Verification Gate:** `./scripts/test-verify.ps1` + `./scripts/verify.ps1` (`cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, debug & release `--locked` tests, PE standard & delay-import CRT check).

## Actual Windows 11 Desktop Observations

| Behavior | Target | Status | Notes |
|---|---|---|---|
| Transparent overlay opens above desktop windows | `wf-win32` / `wf-app` | PENDING | Requires live desktop session |
| Click-through reaches underlying apps; keyboard focus preserved | `wf-win32` / `wf-app` | PENDING | Requires live desktop session |
| Two overlapping windows occlusion & settling on visible top edges | `wf-app` | PENDING | Requires live desktop session |
| Drag detachment at old position + zero stale drifts on minimize/close | `wf-app` | PENDING | Requires live desktop session |
| System tray icon menu dismissal, Pause/Resume, Settings, and Quit | `wf-win32` / `wf-app` | PENDING | Requires live desktop session |
| Mixed-DPI / negative-origin left monitor and 4K frame budget timing | `wf-win32` / `wf-app` | PENDING | Requires live desktop session |
| Portable `window-frost.exe` launch without separate install (static CRT) | `wf-app` | PENDING | Requires live desktop session |
