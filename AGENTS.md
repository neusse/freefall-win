# freefall-win

Windows-only hard fork of Freefall (MIT). All macOS and Linux client code has been removed; our desktop GUI stack is Rust + built-in WebView2 (`docs/adr/0001-windows-gui-stack.md`). CI runs on-demand only when a PR is labeled `ready-to-land` (serialized one PR and one job at a time).

## Development workflow

### Strict TDD (mandatory)

All feature work and bug fixes MUST follow strict **red → green** TDD in vertical slices:

1. Identify the public seam under test (never couple tests to internals).
2. Write **one** failing test for the next slice and run it to observe **RED** before writing production code.
3. Write only enough production code to turn that test **GREEN**, then run it to confirm.
4. Repeat one vertical slice at a time; defer refactoring to the review stage after green.
5. Never batch all tests and all implementation in a single pass.

### Pull requests

- One focused, atomic PR per issue (do not combine multiple fixes into one PR).
- Use the `pr` skill template (`Summary`, `Evidence` with before/after, `Merge Danger`).

## Agent skills

### Issue tracker

Issues and specs live in GitHub Issues on `neusse/freefall-win` via the `gh` CLI (PRs as a request surface: off). See `docs/agents/issue-tracker.md`.

### Triage labels

Canonical five triage labels (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context layout (`GLOSSARY.md` and `docs/adr/` at the repo root). See `docs/agents/domain.md`.
