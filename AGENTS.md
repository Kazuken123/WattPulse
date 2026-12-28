# WattPulse

Read [the math guardrail](.agent/rules/math-proof-guardrail.md) for every task.
If present, `PROJECT_CONTEXT.md` is the local handoff. It is intentionally
ignored by Git. Check the current worktree before relying on any snapshot.

## Required verification

Run `npm run verify:math` from the repository root before completing **any**
task, including documentation. On Windows PowerShell use `npm.cmd run verify:math`.
All three layers must exit successfully. Report a failure or unavailable
prerequisite explicitly. Keep the proofs, assertions and tolerances intact.

When changing a shared formula, update every engine that implements it and
extend `tests/fixtures/math-parity-vectors.json`. New calculations need a Z3
invariant and property tests, including Rust checks where applicable.
See [CONTRIBUTING.md](CONTRIBUTING.md) for the additional checks before a PR.

## Project constraints

- WattPulse is a Tauri v2 desktop application. Keep the Windows HUD native
  and the dashboard on demand. Linux and macOS use the Tauri HUD window.
- Preserve the Vietnamese interface, shared UI Bundle in `src/ui/`, existing
  motion, and pixel mascot animations. Respect user settings, especially
  disabled refresh-rate switching. Keep hardware assumptions out of UI labels.
- Keep Rust IPC types in `src-tauri/src/types.rs` aligned with
  `src/types/telemetry.ts`. Distinguish measured wall power from estimates.
- Use temporary data for tests. Preserve SQLite history, WAL and SHM files,
  settings, backups and Enterprise data. Keep machine-specific paths, secrets
  and build outputs out of commits.
- Building and testing are separate from deploying. Leave the running app,
  installed executable, startup registration and optional services alone
  unless the task calls for changing them.
