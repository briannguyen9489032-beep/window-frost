# Window Frost

Window Frost is an original, clean-room Rust desktop snowfall application for Windows 11.

The key words MUST, MUST NOT, SHOULD, SHOULD NOT, and MAY are used as in RFC 2119 and RFC 8174.

## Clean-Room & Originality

1. Every feature, module, sprite, icon, UI label, preset, and document MUST be original Window Frost design and wording.
2. You MUST learn behavior and ideas only from public OS/API specifications and Window Frost's own specifications ([docs/product-spec.md](docs/product-spec.md), [docs/roadmap.md](docs/roadmap.md)).
3. You MUST NOT copy, trace, sample, disassemble, decompile, instrument, or reference any third-party proprietary software, shaders, presets, UI strings, icons, or pixels.
4. You MUST NOT read, copy, or link GPL, LGPL, or AGPL source code. Permissively licensed crates MAY be added only when needed and their license MUST be compatible with MIT.
5. Every bundled third-party asset or dependency MUST record its author, source, license, and required notices in [ATTRIBUTION.md](ATTRIBUTION.md) in the same commit.
6. Local scratch notes, captures, or experiment logs MUST stay in the gitignored `plan/` or `log/` folders and MUST NOT be committed, published, linked, or embedded.

## Architecture & Safety

7. Workspace layering (strictly acyclic):
   - `crates/wf-core` (L0): zero-dependency shared geometry, commands, config, scene/frame contracts.
   - `crates/wf-sim` (L1): deterministic snowfall, occlusion, drift/icicle/toy simulation (`wf-core` only).
   - `crates/wf-render` (L2): pure-Rust premultiplied BGRA software rasterizer & sprites (`wf-core` only).
   - `crates/wf-win32` (L3): Windows 11 desktop, DWM, tray, startup, power, and layered overlay integration (`wf-core` + `windows`).
   - `crates/wf-app` / `crates/wf-cli` (L4): desktop host (`window-frost.exe`) and headless visual QA / automation CLI.
8. The workspace sets `unsafe_code = "deny"`. Only `crates/wf-win32` MAY opt in (`#![allow(unsafe_code)]`), and every `unsafe` block SHOULD carry a `// SAFETY:` comment explaining why the invariants hold.
9. User-facing actions and settings SHOULD route through `wf-core`'s registered `Command` enum so GUI controls, saved config, CLI commands, and automated tests execute the same engine path.
10. Non-test code SHOULD NOT panic. You MUST fix the code a lint reports instead of silencing it with `#[allow(...)]` or weakening workspace lints.
11. You MUST NOT report unsupported or placeholder behavior as success, and MUST NOT report an unrun check as passed.

## Tests & Visual QA

12. Tests SHOULD assert behavioral relations and invariants ("grew", "detached", "inside bounds", "changed") rather than brittle arbitrary tuning numbers or wall-clock timings.
13. Bug fixes SHOULD include a deterministic regression test that fails without the fix.
14. You MUST NOT delete, weaken, `#[ignore]`, or skip a test to make a check pass.
15. Visual and rendering changes MUST be verified by inspecting rendered headless PNG snapshots (`wf-cli`) before merging.

## Development Loop & Commits

16. Start from a scoped task in [docs/roadmap.md](docs/roadmap.md) with an expected result and verification check. Use separate worktrees for concurrent edits so workers do not collide on the same files.
17. Keep commits atomic (one scoped task per commit) and separate pure refactors from behavior changes.
18. You MUST NOT commit scratch files, `.claude/`, `.cursor/`, `plan/`, `log/`, secrets, or pass `--no-verify`.
19. If two distinct fixes for the same failing check do not resolve it, stop, report what failed and what was tried, and hand back rather than guessing or weakening gates.
20. Baseline checks before considering any Rust change ready:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
```

On Windows release/CI builds, also run `./scripts/test-verify.ps1` and `./scripts/verify.ps1`.
