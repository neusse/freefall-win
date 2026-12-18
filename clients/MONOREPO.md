# freefall-win Repository Layout

`freefall-win` is a Windows-focused agent composed of a Python brain and a native Rust Windows client speaking the v1 loopback WebSocket protocol (`protocol/freefall-protocol.v1.json`).

## Layout

```
src/freefall/              Python brain (planners, providers, safety gate, MCP, voice)
tests/                     Brain and packaging tests
clients/
  protocol/                Rust: wire contract (events, envelope, payloads)
  core/                    Rust: session, safety, privacy, consent, owner-token, fakes
  brain/pycompat/          Rust brain: Python str/re compatibility
  brain/gate/              Rust brain: safety gate deny & key-combo rules
  brain/lines/             Rust brain: command-line grammar, key names, draw lines
  windows/                 Rust: Windows backends (WGC, UIA, SendInput, hooks, MSI)
  scripts/fake_brain.py    Real brain with scripted fake model for client tests
  Cargo.toml, Cargo.lock   Rust workspace (pinned dependencies)
protocol/
  freefall-protocol.v1.json
  README.md
docs/adr/                  Architecture Decision Records
pyproject.toml             Python brain package definition
```

## Build and Test (Windows)

```powershell
# Python brain tests
.\.venv\Scripts\python.exe -m pytest

# Rust workspace tests & clippy
cargo clippy --locked --manifest-path clients/Cargo.toml --workspace --all-targets -- -D warnings
cargo test --locked --manifest-path clients/Cargo.toml

# Real desktop E2E tests (Windows 10/11)
$env:FREEFALL_WINDOWS_E2E = "1"
cargo test --locked --manifest-path clients/Cargo.toml -p freefall-windows --test e2e_windows -- --test-threads=1

# MSI build & verification
pwsh clients/windows/packaging/build-msi.ps1 -HostPython python
```

## Rules the Client Keeps
- Dry-run is the default mode; Guide mode never injects input.
- Private mode binds to one app instance (PID + process creation time) and fails closed.
- UI Automation reads only the bound target; password fields (`IsPassword`) are never read or exposed.
- Esc twice stops everything; confirmations default to deny on timeout or close.
- Brain listens on loopback (`127.0.0.1`) only with mutual HMAC owner-token verification.
