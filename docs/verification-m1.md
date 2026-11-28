# Window Frost — Verification Matrix

This matrix keeps headless automated verification strictly separated from live Windows 11 desktop observations. Behaviors not yet verified on a physical Windows 11 desktop remain marked `PENDING`.

## Headless / Automated Verification

| Check | Scope | Status | Evidence |
|---|---|---|---|
| `cargo fmt --all --check` | Workspace formatting across all 6 crates | PASS | Exited 0 with zero formatting diffs |
| `cargo clippy --workspace --all-targets -- -D warnings` | Static lints across `wf-core`, `wf-sim`, `wf-render`, `wf-win32`, `wf-app`, `wf-cli` | PASS | Exited 0 with zero warnings |
| `cargo test --workspace --locked` (`wf-core`) | `Rect` bounds, empty/inverted rects, negative coordinates, half-open `contains`, `intersect`, extreme signed bounds, `DirtyRegionState` frost rect invalidation, `AppConfig` JSON/sanitization, `WinterTheme`, and `Command` catalog/application | PASS | 11 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-sim`) | Z-order occlusion, upward drift clipping, monitor-top clearance, swept collision & frontmost tie-break, move/resize detachment, owner-space gentle-drag snow & icicle preservation, `apply_scene_with_dt`, 1px jitter round-trips/stash/shrink, multi-monitor spawn & culling, curvature/pillow snow relaxation, pass-through cohort, 10/100/200-window scale bounds, cascade clumps, clustered icicles/melt & shards, cursor brushing, snowplow/snowman non-overlap & knock-down, wind field, pause zero-RNG, and runtime/DPI scaling | PASS | 72 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-render`) | Premultiplied BGRA invariant, negative-origin offsets, clipping & padding safety, stride/buffer overflow fail-closed, 11-tap pillow drift shading & `DirtyRegionState` corner-frost dirty parity, 8-entry intensity-free `CornerFrostCache` LRU, bilinear 8-sprite flakes + light-mode micro-shadows, seasonal themes, clumps, icicles, falling shards, and scaled snowman/snowplow toys | PASS | 52 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-win32`) | `IdentityTable` lifecycle, destroy-queue overflow & per-hook isolation, tray event decoding & anchor selection, fullscreen/layered classifiers, monitor reconciliation, `ConfigStore` atomic persistence & fallback, `StartupEntry` quoting, `PowerState`/`effective_throttle`, `SettingsWindow` dark/light lifecycle, high-DPI fit & off-monitor restore clamp, `SingleInstanceGuard`, cursor sampling, and live `DesktopTracker::snapshot` smoke checks | PASS | 41 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-app`) | `FramePacer` deadline, battery wakeup scaling & menu rebase, unpresented update gating, rebuild/upload recovery + fullscreen `&[]` reset, display-change coalescing across real OS DPI updates, `try_complete_resume` reconciliation, `ConfigSaver` 500ms debounce & 5s retry backoff, `CommandHost` startup error rollback, and battery density throttling | PASS | 20 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-cli`) | Headless PNG encoding/CRC validation, scenario & tuning CLI parsing (`--winter-theme`, `--scale`, `--frost`, `--flake-size`, `--snow-depth`, `--melt-speed`, `--intensity`, `--wind`, `drag-inertia`), snapshot rendering, and deterministic CPU raster benchmark validation | PASS | 7 passed, 0 failed |
| Release binary & PE gate | Portable GUI binary build (`x86_64-pc-windows-msvc`, `+crt-static`, PE Subsystem `2`, embedded `RT_MANIFEST` ComCtl32 v6 + PerMonitorV2, zero dynamic CRT imports) via `./scripts/test-verify.ps1` (12/12 assertions) and `./scripts/verify.ps1` | CI (`windows-latest`) | Enforced via [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) and [`.github/workflows/release.yml`](../.github/workflows/release.yml) |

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
