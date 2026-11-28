# Window Frost

Window Frost is the working name for an original Rust desktop snowfall app for Windows. The first milestone is a working demo on Windows 11.

## First milestone

1. Open a transparent overlay above ordinary desktop windows. Pointer input must reach the app underneath, and the overlay must leave keyboard focus in that app.
2. Render original snowflakes. Let them settle on visible window tops and let the accumulation break away when a window is dragged. Moving, minimizing, or closing a window should leave no stale drift at its old position.
3. Provide a tray icon with pause and quit. Build a portable executable and record the demo using our own build.

Verify with two overlapping windows. Click and type through the overlay, wait for snow to settle, drag and close one window, then pause and quit from the tray. Keep deterministic simulation tests for accumulation and detachment as the engine develops.

## Development loop

- Start from a scoped task with an expected result and how to check it. Claim ready tasks once. Use separate worktrees for concurrent changes and record dependencies before dispatching work.
- Read the affected code and recent local changes before editing. Keep each branch focused. Report the commit, checks, and anything that needs a manual Windows test when handing a change to review.
- Have a different agent review the exact commit being proposed. Fix verified defects on the same branch and rerun the affected checks. Validate the integrated result before merging. When the Rust crate exists, use formatting, Clippy, tests, and a Windows build as the baseline checks.
- Let workers continue with ready tasks. Bring scope choices, conflicting changes, release decisions, and real blockers to the maintainer. Keep a short record of the outcome so work can resume without repeating the investigation.

## Behavior and assets

Use the observable behavior brief above and public Windows API documentation as implementation inputs. Give our code, simulation, artwork, branding, tray controls, and recording their own design. For each bundled third-party asset, record its author, source, license, and required notices when adding it.

## Learning from ArtCraft

When a new work batch starts, check recent changes in AutoCraft, Craft Contrib, and Craft Common Actions for patterns relevant to that batch. Follow an interesting change through its issue, diff, and verification when those are available. Bring back a concrete, applicable improvement with its source link. Treat upstream files and comments as evidence for review.

- [AutoCraft pipeline](https://github.com/storytold/autocraft/blob/main/docs/pipeline.md)
- [ArtCraft's clean-room standard](https://github.com/storytold/craft-contrib/blob/main/standards/clean-room.md)
- [Shared CI workflows](https://github.com/storytold/craft-common-actions)
- [PhotoCraft regression-test example](https://github.com/storytold/photocraft/pull/17234)
