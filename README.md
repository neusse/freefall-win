# freefall-win

**Talk, it clicks — built specifically for Windows 10/11.**

`freefall-win` is a Windows-only hard fork of [Freefall](https://github.com/walidboulanouar/freefall) (MIT License), focused exclusively on making a first-class native Windows desktop voice-and-screen agent with any model (local or cloud). All macOS Swift and Linux client code has been removed so every layer — capture, UI Automation, input, voice, GUI, safety gate, and MSI packaging — is designed and maintained for Windows first.

## Architecture

- **`clients/windows/`** — Native Rust Windows client (`freefall-windows`):
  - **Capture:** Windows.Graphics.Capture (full-screen + Private single-app compositing), D3D11 readback, WIC JPEG.
  - **Accessibility:** Windows UI Automation (`IUIAutomation`) with `IsPassword` protection.
  - **Input & Safety:** Background UIA/message actions, Drive `SendInput`, `WH_KEYBOARD_LL` / `WH_MOUSE_LL` hooks (`Esc` twice stops everything; user input takes over).
  - **Packaging:** WiX 5 MSI installer (`clients/windows/packaging/`) bundling PSF-signed embeddable Python and hash-locked dependencies.
- **`clients/core/` & `clients/protocol/`** — Shared Rust session, safety, privacy, owner-token HMAC handshake, and wire protocol (v1).
- **`clients/brain/`** — Rust safety gate (`freefall-gate`) and command-line parser (`freefall-lines`).
- **`src/freefall/`** — Python brain (planners, safety gate, providers, local & cloud voice, MCP server).
- **Desktop GUI (in progress — see [ADR 0001](docs/adr/0001-windows-gui-stack.md)):** Native Rust + built-in **WebView2** desktop app (system tray, Ask bar, onboarding, settings, history, confirmation countdown card, click-through Guide overlay, WASAPI voice & SAPI TTS).

## Quick Start (Windows Development)

> **Tip:** If Cargo hits Windows 260-character path limits (`LNK1104`), point `CARGO_TARGET_DIR` to a short folder:
> ```powershell
> $env:CARGO_TARGET_DIR = "C:\ft"
> ```

```powershell
# 1. Python brain setup
py -3.12 -m venv .venv
.\.venv\Scripts\python.exe -m pip install -e ".[dev]"
.\.venv\Scripts\python.exe -m pytest

# 2. Rust Windows client tests
cargo test --locked --manifest-path clients/Cargo.toml

# 3. Build Windows MSI (requires Python 3.13 host + WiX 5)
pwsh clients/windows/packaging/build-msi.ps1 -HostPython python
```

**Documentation:** [https://neusse.github.io/freefall-win/](https://neusse.github.io/freefall-win/)

See [clients/windows/README.md](clients/windows/README.md) for detailed Windows client architecture, modes, and MSI packaging notes, and check the [GitHub Issues](https://github.com/neusse/freefall-win/issues) for the active Windows roadmap.

## Safety Model
- **Dry-run by default** until you explicitly choose Background or Drive mode.
- **Esc twice stops everything**, in every mode.
- **Private mode (`--private APP`)** binds to one app instance (PID + process creation time) and fails closed.
- **Safety gate** confirms risky actions (sends, deletes, purchases, credentials, elevated/Defender/system commands) and refuses destructive shell commands.
- **Loopback-only brain** with mutual HMAC owner-token authentication.

## License & Attribution
MIT License. See [LICENSE](LICENSE). Originally forked from [Freefall](https://github.com/walidboulanouar/freefall) (`Copyright (c) 2026 Freefall contributors`).
