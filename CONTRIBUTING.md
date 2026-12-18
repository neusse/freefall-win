# Contributing to freefall-win

`freefall-win` is a Windows-first hard fork of Freefall (MIT).

## Local Setup (Windows PowerShell)

```powershell
py -3.12 -m venv .venv
.\.venv\Scripts\python.exe -m pip install -e ".[dev]"
.\.venv\Scripts\python.exe -m pytest
```

For the Rust client (`clients/`), if your checkout path is long, set a short Cargo target folder to avoid Windows `LNK1104` path-length limits:

```powershell
$env:CARGO_TARGET_DIR = "C:\ft"
cargo test --locked --manifest-path clients/Cargo.toml
```

## Rules
1. **Tests stay offline.** No network calls, no live desktop injection outside opt-in `FREEFALL_WINDOWS_E2E=1` tests.
2. **Dry-run stays the default.** Every action goes through the safety gate and kill switch (`Esc` twice).
3. **No remote telemetry or analytics.** Local JSONL only.
4. **Pin exact versions** for dependencies (`pyproject.toml`, `scripts/brain-lock-windows.txt`, `clients/Cargo.toml`).
5. **No secrets** in code, tests, fixtures, or git history.
6. **Preserve attribution** when adapting ideas or fixes from upstream or community PRs.
