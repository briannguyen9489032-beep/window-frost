# Window Frost — Verification Matrix

This matrix keeps headless automated verification strictly separated from live Windows 11 desktop observations. Behaviors not yet verified on a physical Windows 11 desktop remain marked `PENDING`.

## Headless / Automated Verification

| Check | Scope | Status | Evidence |
|---|---|---|---|
| `cargo fmt --all --check` | Workspace formatting across all 6 crates | PASS | Exited 0 with zero formatting diffs |
| `cargo clippy --workspace --all-targets -- -D warnings` | Static lints across `wf-core`, `wf-sim`, `wf-render`, `wf-win32`, `wf-app`, `wf-cli` | PASS | Exited 0 with zero warnings |
| `cargo test --workspace --locked` (`wf-core`) | `Rect` bounds, empty/inverted rects, negative coordinates, half-open `contains`, `intersect`, extreme signed bounds, `AppConfig` JSON/sanitization, and `Command` catalog/application | PASS | 9 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-sim`) | Z-order occlusion, upward drift clipping, monitor-top clearance, swept collision & frontmost tie-break, move/resize detachment, 1px jitter round-trips/stash/shrink, multi-monitor spawn & culling, lateral snow relaxation, pass-through cohort, 10/100/200-window scale bounds, cascade clumps, icicles & shards, cursor brushing, toys, wind field, pause zero-RNG, and runtime density scaling | PASS | 59 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-render`) | Premultiplied BGRA invariant, negative-origin offsets, clipping & padding safety, stride/buffer overflow fail-closed, sloped drift shading & dirty-rect equivalence, bilinear 8-sprite flakes, clumps, icicles, falling shards, and snowman/snowplow toys | PASS | 32 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-win32`) | `IdentityTable` lifecycle, destroy-queue overflow & per-hook isolation, tray event decoding & anchor selection, fullscreen/layered classifiers, monitor reconciliation, `ConfigStore` atomic persistence & fallback, `StartupEntry` quoting, `PowerState`/`effective_throttle`, `SettingsWindow` lifecycle, `SingleInstanceGuard`, cursor sampling, and live `DesktopTracker::snapshot` smoke checks | PASS | 34 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-app`) | `FramePacer` deadline & menu rebase, unpresented update gating, rebuild/upload recovery + fullscreen `&[]` reset, display-change coalescing, `try_complete_resume` reconciliation, `ConfigSaver` 500ms debounce & 5s retry backoff, `CommandHost` startup error rollback, and battery density throttling | PASS | 16 passed, 0 failed |
| `cargo test --workspace --locked` (`wf-cli`) | Headless PNG encoding/CRC validation, scenario snapshot rendering, and deterministic CPU raster benchmark validation | PASS | 4 passed, 0 failed |
| Release binary & PE gate | Portable GUI binary build (`x86_64-pc-windows-msvc`, `+crt-static`, PE Subsystem `2`, zero dynamic CRT imports) via `./scripts/test-verify.ps1` and `./scripts/verify.ps1` | CI (`windows-latest`) | Enforced via [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) and [`.github/workflows/release.yml`](../.github/workflows/release.yml) |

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
