# Window Frost — Milestone 1 Verification Matrix

Per ArtCraft Craft Contrib RFC-0052's verified-surface rule ([issue #24](https://github.com/storytold/craft-contrib/issues/24), [PR #52 review](https://github.com/storytold/craft-contrib/pull/52#pullrequestreview-6093469000)), this matrix keeps headless automated tests strictly separated from live Windows 11 desktop observations and leaves unrun behaviors marked `PENDING`.

## Headless / Automated Verification

| Check | Scope | Status | Evidence |
|---|---|---|---|
| `cargo fmt --all --check` | Workspace formatting | PASS | Exited 0 after Batch 2 edits |
| `cargo clippy --workspace --all-targets -- -D warnings` | Static lints across `wf-core`, `wf-sim`, `wf-render`, `wf-win32`, `wf-app` | PASS | Exited 0 with zero warnings |
| `cargo test --workspace` (`wf-core`) | `Rect` width/height, empty/inverted rects, negative coords, half-open `contains`, `intersect` | PASS | 3 passed, 0 failed (debug & release) |
| `cargo test --workspace` (`wf-sim`) | Z-order partial/full/swapped occlusion, occluder-only windows, monitor gaps & negative x, upward drift clipping under higher-z windows, monitor-top clearance & vertical/staggered seam checks, extreme negative foreground bottom overflow guard, swept hit + right-endpoint exclusion + frontmost tie-break, move/resize single detach & aging out, vanished owner purge & fresh ID isolation, newly covered cell purge, paused zero-RNG & resume reconciliation | PASS | 13 passed, 0 failed (debug & release) |
| `cargo test --workspace` (`wf-render`) | Negative-origin BGRA offset, premultiplied alpha invariant for flakes/drifts, out-of-bounds/clipped rendering & padding preservation, buffer clear, stride/buffer overflow fail-closed, clamped drift zero-alpha inside foreground rects | PASS | 6 passed, 0 failed (debug & release) |
| `cargo test --workspace` (`wf-win32`) | `IdentityTable` destroy/absence retirement, `NOTIFYICON_VERSION_4` `LOWORD` event & signed `WPARAM` coordinate decoding, live physical `EnumDisplayMonitors` smoke check | PASS | 3 passed, 0 failed (debug & release) |
| `cargo build --release --target x86_64-pc-windows-msvc --locked` + PE check | Portable GUI binary build (`target/x86_64-pc-windows-msvc/release/window-frost.exe`) | PASS | 354,816 bytes; PE Subsystem `2` (`IMAGE_SUBSYSTEM_WINDOWS_GUI`); OS-only DLL imports (`kernel32`, `ntdll`, `user32`, `gdi32`, `shell32`, `dwmapi`, `oleaut32`, `bcryptprimitives`, `api-ms-win-core-synch-l1-2-0`), zero `VCRUNTIME`/`MSVCP` CRT imports |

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
