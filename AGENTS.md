# freefall-win

Windows-only hard fork of Freefall (MIT). All macOS and Linux client code has been removed; our desktop GUI stack is Rust + built-in WebView2 (`docs/adr/0001-windows-gui-stack.md`). CI runs on-demand only when a PR is labeled `ready-to-land` (serialized one PR and one job at a time).

## Agent skills

### Issue tracker

Issues and specs live in GitHub Issues on `neusse/freefall-win` via the `gh` CLI (PRs as a request surface: off). See `docs/agents/issue-tracker.md`.

### Triage labels

Canonical five triage labels (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context layout (`GLOSSARY.md` and `docs/adr/` at the repo root). See `docs/agents/domain.md`.
