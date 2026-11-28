# Window Frost — Milestone 1 Verification Matrix

Per ArtCraft Craft Contrib RFC-0052's verified-surface rule ([issue #24](https://github.com/storytold/craft-contrib/issues/24), [PR #52 review](https://github.com/storytold/craft-contrib/pull/52#pullrequestreview-6093469000)), this matrix keeps headless automated tests strictly separated from live Windows 11 desktop observations and leaves unrun behaviors marked `PENDING`.

## Headless / Automated Verification

| Check | Scope | Status | Evidence |
|---|---|---|---|
| `./scripts/test-verify.ps1` | PE verifier self-tests (standard + delay-import CRT rejection, section/table bleed, path-hash isolation) | PASS | 8/8 PE fixture assertions passed |
| `cargo fmt --all --check` | Workspace formatting | PASS | Exited 0 on merged `main` (`e6a038d`) |
| `cargo clippy --workspace --all-targets -- -D warnings` | Static lints across `wf-core`, `wf-sim`, `wf-render`, `wf-win32`, `wf-app` | PASS | Exited 0 with zero warnings |
| `cargo test --workspace --locked` (`wf-core`) | `Rect` width/height, empty/inverted rects, negative coords, half-open `contains`, `intersect`, extreme signed bounds | PASS | 4 passed, 0 failed (debug & release `--locked`) |
| `cargo test --workspace --locked` (`wf-sim`) | Z-order partial/full/swapped occlusion, occluder-only windows, monitor gaps & negative x, upward drift clipping under higher-z windows, monitor-top clearance & vertical/staggered seam checks, extreme negative foreground bottom overflow guard, swept hit + right-endpoint exclusion + frontmost tie-break, move/resize single detach & aging out, bottom-edge resize & paused-resize preservation, 1px jitter round-trips/stash/shrink detachment, area-weighted multi-monitor spawn & horizontal gap/column culling, lateral snow relaxation, pass-through depth cohort, 10/100/200-window scale & fragmented occluder non-overlap bounds, vanished owner purge & fresh ID isolation, newly covered cell purge, paused zero-RNG & resume reconciliation | PASS | 31 passed, 0 failed (debug & release `--locked`) |
| `cargo test --workspace --locked` (`wf-render`) | Negative-origin BGRA offset, premultiplied alpha invariant for flakes/drifts, out-of-bounds/clipped rendering & padding preservation, buffer clear, stride/buffer overflow fail-closed, clamped drift zero-alpha inside foreground rects, sloped 1px drift peak height preservation, 32x32 bilinear `draw()` +0.25px centroid sensitivity, extreme/non-finite guard & large radius | PASS | 10 passed, 0 failed (debug & release `--locked`) |
| `cargo test --workspace --locked` (`wf-win32`) | `IdentityTable` destroy/absence & incomplete-snapshot preservation, destroy-queue overflow & per-hook router isolation, `NOTIFYICON_VERSION_4` `LOWORD` event & icon-rect/cursor anchor selection, fullscreen monitor suppression & maximized/single-flag-framed/zero-alpha classifier rejections, adapter/mirror reconciliation & canonicalization, `SingleInstanceGuard` mutex acquire/block/drop, live physical `EnumDisplayMonitors` & `DesktopTracker::snapshot` smoke checks | PASS | 15 passed, 0 failed (debug & release `--locked`) |
| `cargo test --workspace --locked` (`wf-app`) | `FramePacer` non-spinning deadline & canceled-menu rebase, unpresented update gating, unified rebuild/upload recovery + fullscreen `&[]` reset, display-change coalescing & single-deadline retry, and `try_complete_resume` keeping overlay hidden across failed snapshots and failed uploads until reconciliation + upload succeed | PASS | 9 passed, 0 failed (debug & release `--locked`) |
| `cargo build --release --target x86_64-pc-windows-msvc --locked` + PE check | Portable GUI binary build (`target/x86_64-pc-windows-msvc/release/window-frost.exe`) | CI (`windows-latest`) | Enforced on every `main` push and `v*` tag release via `.github/workflows/ci.yml` and `.github/workflows/release.yml` (`+crt-static`, PE Subsystem `2`, zero dynamic CRT imports) |
| Visual + 4K CPU raster baseline (`after-batch3.png`) | Offline 1280x720 25s simulation render + 96-frame 4K `SoftwareRasterizer` timing | PASS | `SIM_PEAK=8`, `FRONT_BODY_PX=832`, 4K CPU rasterizer `p50=4.684 ms`, `p95=5.603 ms` (`UpdateLayeredWindow` / DWM desktop timing remains `PENDING` below) |

## Artifact Provenance

Following ArtCraft `craft-common-actions` [PR #149](https://github.com/storytold/craft-common-actions/pull/149), live Windows 11 desktop verification and demo recordings must bind directly to the exact tested binary digest:

- **Official `v0.1.0` Release Artifacts:** `window-frost.exe` and `window-frost.exe.sha256` built, PE-verified (`x86_64-pc-windows-msvc`, `+crt-static`, Subsystem `2`), and attached by [`.github/workflows/release.yml`](../.github/workflows/release.yml) on tag `v0.1.0`.
- **Verification Gate:** `./scripts/test-verify.ps1` + `./scripts/verify.ps1` (`cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, debug & release `--locked` tests, PE standard & delay-import CRT check).

## Actual Windows 11 Desktop Observations

| Behavior | Target | Status | Notes |
|---|---|---|---|
| Transparent overlay opens above desktop windows | `wf-win32` / `wf-app` | PENDING | Batch 2 |
| Click-through reaches underlying apps; keyboard focus preserved | `wf-win32` / `wf-app` | PENDING | Batch 2 |
| Two overlapping windows occlusion & settling on visible top edges | `wf-app` | PENDING | Batch 2 |
| Drag detachment at old position + zero stale drifts on minimize/close | `wf-app` | PENDING | Batch 2 |
| System tray icon menu dismissal, Pause/Resume, and Quit | `wf-win32` / `wf-app` | PENDING | Batch 2 |
| Mixed-DPI / negative-origin left monitor and 4K frame budget timing | `wf-win32` / `wf-app` | PENDING | Batch 2 |
| Portable `window-frost.exe` launch without separate install (static CRT) | `wf-app` | PENDING | Batch 2 |
