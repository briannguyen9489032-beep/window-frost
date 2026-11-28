# Window Frost — Milestone 1 Verification Matrix

Per ArtCraft Craft Contrib RFC-0052's verified-surface rule ([issue #24](https://github.com/storytold/craft-contrib/issues/24), [PR #52 review](https://github.com/storytold/craft-contrib/pull/52#pullrequestreview-6093469000)), this matrix keeps headless automated tests strictly separated from live Windows 11 desktop observations and leaves unrun behaviors marked `PENDING`.

## Headless / Automated Verification

| Check | Scope | Status | Evidence |
|---|---|---|---|
| `cargo fmt --all --check` | Workspace formatting | PASS | Exited 0 after Batch 3 review fixes |
| `cargo clippy --workspace --all-targets -- -D warnings` | Static lints across `wf-core`, `wf-sim`, `wf-render`, `wf-win32`, `wf-app` | PASS | Exited 0 with zero warnings |
| `cargo test --workspace --locked` (`wf-core`) | `Rect` width/height, empty/inverted rects, negative coords, half-open `contains`, `intersect` | PASS | 3 passed, 0 failed (debug & release `--locked`) |
| `cargo test --workspace --locked` (`wf-sim`) | Z-order partial/full/swapped occlusion, occluder-only windows, monitor gaps & negative x, upward drift clipping under higher-z windows, monitor-top clearance & vertical/staggered seam checks, extreme negative foreground bottom overflow guard, swept hit + right-endpoint exclusion + frontmost tie-break, move/resize single detach & aging out, bottom-edge resize preservation, paused-move zero-detach purge, area-weighted multi-monitor spawn & horizontal gap/column culling, lateral snow relaxation, pass-through depth cohort, 10/100-window scale & 50-owner / 2,550-ledge fragmented occluder non-overlap bounds, vanished owner purge & fresh ID isolation, newly covered cell purge, paused zero-RNG & resume reconciliation | PASS | 20 passed, 0 failed (debug & release `--locked`) |
| `cargo test --workspace --locked` (`wf-render`) | Negative-origin BGRA offset, premultiplied alpha invariant for flakes/drifts, out-of-bounds/clipped rendering & padding preservation, buffer clear, stride/buffer overflow fail-closed, clamped drift zero-alpha inside foreground rects, sloped 1px drift peak height preservation, 32x32 bilinear `draw()` +0.25px centroid sensitivity & subpixel flake falloff | PASS | 8 passed, 0 failed (debug & release `--locked`) |
| `cargo test --workspace --locked` (`wf-win32`) | `IdentityTable` destroy/absence & incomplete-snapshot preservation, `NOTIFYICON_VERSION_4` `LOWORD` event & icon-rect/cursor anchor selection, fullscreen monitor suppression & maximized/single-flag-framed/zero-alpha classifier rejections, `SingleInstanceGuard` mutex acquire/block/drop, live physical `EnumDisplayMonitors` & `DesktopTracker::snapshot` smoke checks | PASS | 8 passed, 0 failed (debug & release `--locked`) |
| `cargo test --workspace --locked` (`wf-app`) | `FramePacer` non-spinning deadline when present expired without step, unpresented update gating, unified rebuild/upload recovery + fullscreen `&[]` reset, and `try_complete_resume` keeping overlay hidden across failed snapshots and failed uploads until reconciliation + upload succeed | PASS | 4 passed, 0 failed (debug & release `--locked`) |
| `cargo build --release --target x86_64-pc-windows-msvc --locked` + PE check | Portable GUI binary build (`target/x86_64-pc-windows-msvc/release/window-frost.exe`) | PASS | 373,248 bytes; PE Subsystem `2` (`IMAGE_SUBSYSTEM_WINDOWS_GUI`); OS-only DLL imports (`kernel32`, `ntdll`, `user32`, `gdi32`, `shell32`, `dwmapi`, `oleaut32`, `bcryptprimitives`, `api-ms-win-core-synch-l1-2-0`), zero `VCRUNTIME`/`MSVCP` CRT imports |
| Visual + 4K CPU raster baseline (`after-batch3.png`) | Offline 1280x720 25s simulation render + 96-frame 4K `SoftwareRasterizer` timing | PASS | `SIM_PEAK=8`, `FRONT_BODY_PX=832`, 4K CPU rasterizer `p50=4.684 ms`, `p95=5.603 ms` (`UpdateLayeredWindow` / DWM desktop timing remains `PENDING` below) |

## Artifact Provenance

Following ArtCraft `craft-common-actions` [PR #149](https://github.com/storytold/craft-common-actions/pull/149), live Windows 11 desktop verification and demo recordings must bind directly to the exact tested binary digest:

- **Artifact:** `target/x86_64-pc-windows-msvc/release/window-frost.exe`
- **Size:** `373,248` bytes
- **SHA-256:** `796fe4e351509fdeeaaad9ea10ab3c42f188af5cfdc47e48e1d3d9e7801b0bb6`
- **PE Subsystem:** `2` (`IMAGE_SUBSYSTEM_WINDOWS_GUI`, static CRT)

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
