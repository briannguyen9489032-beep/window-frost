<h1 align="center">Window Frost</h1>

<p align="center">Let it snow on your Windows 11 desktop.</p>

<p align="center">
  <a href="https://github.com/briannguyen9489032-beep/window-frost/releases/latest/download/window-frost.exe"><strong>Download for Windows 11 (x64)</strong></a>
  · <a href="#watch-the-demo">Watch the demo</a>
  · <a href="#preview-gallery">See the gallery</a>
</p>

## Watch the demo

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/snowfall-preview.webp">
  <img src="docs/media/snowfall-preview.gif" alt="A snow-covered window shakes, then closes. Its snow falls onto the window below.">
</picture>

[Replay the GIF](docs/media/snowfall-preview.gif?raw=true)

[Download the full 12-second demo (MP4)](docs/media/window-frost-demo.mp4?raw=true). Snow settles on two windows, follows a gentle drag, breaks loose when shaken, and cascades when the upper window closes.

The demo and gallery were rendered by Window Frost’s own renderer from the [v0.8.0 source build](https://github.com/briannguyen9489032-beep/window-frost/tree/bd647fc1ff28d96cfae413987f79ec4ab8cf1f7a) on simulated desktops. The download points to the [latest published release](https://github.com/briannguyen9489032-beep/window-frost/releases/latest). To try the version shown here, [build it from source](#build-and-verify).

## Try it on Windows 11

1. Download `window-frost.exe` to a folder you want to keep it in and double-click it. It runs as a portable app.
2. Open two overlapping windows and keep working as the snow builds up. The overlay lets you click and type in the apps underneath. Try dragging a window gently, shaking it, or closing it.
3. Right-click the Window Frost icon in the notification area. Use **Settings…** to change the weather preset or winter theme, **Pause Snowfall** for a clear desktop, and **Quit Window Frost** to exit. If the icon is hidden, open the tray overflow.

When launched, Window Frost automatically checks [GitHub Releases](https://github.com/briannguyen9489032-beep/window-frost/releases/latest) in the background using a lightweight WinHTTP request (zero telemetry; you can toggle **Auto-Check for Updates** or trigger **Check for Updates...** from the tray menu). When a newer version is found, a prompt automatically asks whether you want to update now—if you confirm, it downloads `window-frost.exe`, verifies its SHA-256 against `window-frost.exe.sha256`, swaps the binary cleanly, and relaunches automatically (or you can update manually by verifying `Get-FileHash .\window-frost.exe` against the published `.sha256`). Your settings are saved in `%APPDATA%\WindowFrost\config.json`.

## Preview gallery

| Arctic Aurora · Dark desktop | Classic Frost · Light desktop |
| --- | --- |
| [![Mint-colored snowbanks with icicles, corner frost, a snowplow, and a snowman on a dark desktop](docs/media/arctic-aurora.png)](docs/media/arctic-aurora.png) | [![Blue-tinted snowbanks and icicles on a light desktop, with a red snowplow and a snowman at the bottom](docs/media/classic-frost.png)](docs/media/classic-frost.png) |

- **Snow that follows your windows.** Flakes collect along exposed window tops and the bottom taskbar. Snowbanks move with a gentle drag, shake loose in clumps, and can spill onto a window below when you close the one above.
- **Your kind of winter.** Choose anything from a light flurry to a blizzard, switch between five winter themes, and adjust wind, flake size, and frost.
- **A little desktop play.** Brush snow aside with your pointer, send a tiny snowplow down the taskbar, or build a snowman.

## Build and verify

On Windows with the Rust MSVC toolchain, run these commands from the repository root. The first checks the PE verifier. The second runs formatting, Clippy, locked debug and release tests, and the portable build and PE checks.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\test-verify.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1
```

Run the locally built desktop app from `target\x86_64-pc-windows-msvc\release\window-frost.exe`.

<details>
<summary>Headless rendering and workspace layout</summary>

Generate a deterministic PNG, record a motion sequence, or benchmark the software renderer with `wf-cli`. The motion capture writes 12 seconds of 1280×720 RGBA frames at 60 FPS and a PNG storyboard. The raw capture is about 2.5 GiB.

```powershell
cargo run --release --locked -p wf-cli -- render --scenario full-showcase --theme dark --winter-theme arctic_aurora --preset winter_storm --scale 1.75 --frost 0.50 --frames 900 --out log\arctic-aurora.png
cargo run --release --locked -p wf-cli -- capture-motion --theme dark --winter-theme arctic_aurora --preset winter_storm --scale 1.5 --frost 0.48 --snapshot-every 2 --raw-out log\motion.rgba --storyboard-out log\storyboard.png
cargo run --release --locked -p wf-cli -- bench --width 3840 --height 2160 --frames 120 --preset blizzard
cargo run --release --locked -p wf-cli -- commands
```

| Crate | Responsibility |
| --- | --- |
| [`wf-core`](crates/wf-core) | Geometry, frame contracts, configuration, and commands |
| [`wf-sim`](crates/wf-sim) | Deterministic snowfall, occlusion, drifts, icicles, and toys |
| [`wf-render`](crates/wf-render) | Procedural artwork and software rasterization |
| [`wf-win32`](crates/wf-win32) | Windows overlay, window tracking, tray, Settings, and system integration |
| [`wf-app`](crates/wf-app) | Desktop application and frame pacing |
| [`wf-cli`](crates/wf-cli) | Headless images, motion capture, and benchmarks |

</details>

## Project docs

- [Changelog](CHANGELOG.md) and [product specification](docs/product-spec.md)
- [v0.8.0 engineering handoff](docs/handoff-v0.8.0.md) and [roadmap](docs/roadmap.md)
- [Verification matrix](docs/verification-m1.md) for automated checks and pending live Windows 11 observations
- [Contributor guidance](AGENTS.md), [attribution](ATTRIBUTION.md), and [MIT license](LICENSE)
