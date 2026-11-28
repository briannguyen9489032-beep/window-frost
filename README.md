# Window Frost

Window Frost is an original Rust desktop snowfall overlay for Windows 11. Snow falls across every active monitor, settles naturally along exposed window top edges, breaks away when a window is dragged, and lets mouse clicks and keyboard focus pass through to the apps underneath.

## Features

- **Click-through transparent overlay:** Per-monitor layered top-most windows (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`) presented via `UpdateLayeredWindow` with premultiplied BGRA DIBs.
- **Physical DWM window tracking:** Bounded z-order traversal using `DWMWA_EXTENDED_FRAME_BOUNDS` and `DWMWA_CLOAKED`, `LWA_ALPHA == 0` filtering, out-of-context `EVENT_OBJECT_DESTROY` handle retirement, and Per-Monitor DPI Awareness v2.
- **Smooth snow accumulation & physics:** Front-to-back top-edge occlusion with upward vertical clearance clamping, local angle-of-repose snowbank relaxation, depth pass-through flakes, single-shot detachment on top/left window moves, and instant purge on minimize/close/cloak.
- **Desktop safety & tray controls:** System tray icon (`Pause Snowfall` / `Resume Snowfall` / `Quit Window Frost`), `TaskbarCreated` recovery, single-instance OS mutex, fullscreen foreground suppression, and display/DPI invalidation recovery.
- **Original artwork & static CRT:** Procedural 32×32 snowflake sprites and rasterizer in pure Rust; compiled as a standalone portable Windows GUI executable (`+crt-static`).

## Workspace Architecture

| Crate | Responsibility |
|---|---|
| `crates/wf-core` | Zero-dependency shared geometry, scene, frame, and trait contracts |
| `crates/wf-sim` | Deterministic snowfall, z-order occlusion, lateral relaxation, and detachment simulation |
| `crates/wf-render` | Pure-Rust premultiplied BGRA software rasterizer and 32×32 procedural sprites |
| `crates/wf-win32` | Windows 11 monitor, DWM tracker, layered overlay presenter, tray host, and single-instance guard |
| `crates/wf-app` | `window-frost.exe` binary wiring message-aware pacing, resume gating, and error recovery |

## Build & Verify

Run the full formatting, Clippy, per-crate non-zero test, locked release build, and PE/static-CRT provenance checks on Windows:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1
```

The portable release executable is built at:

```text
target\x86_64-pc-windows-msvc\release\window-frost.exe
```

## Verification & Governance

- [Milestone 1 Verification Matrix](docs/verification-m1.md) — separates headless automated verification (`PASS`) and binary SHA-256 provenance from live Windows 11 desktop observations (`PENDING` until manually verified on desktop).
- [Agent Workflow Playbook](AGENTS.md)
- [Asset Attribution](ATTRIBUTION.md)
- [MIT License](LICENSE)
