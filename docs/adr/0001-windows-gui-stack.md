# ADR 0001: Windows Desktop UI Stack — Rust + Built-in WebView2

- **Status:** Accepted
- **Date:** 2026-12-18

## Context
`freefall-win` is a Windows-only hard fork of Freefall (MIT). The existing Windows client (`clients/windows`, `freefall-windows.exe`) is a headless CLI binary paired with a dry-run `cmd.exe` launcher (`freefall.cmd`). To deliver a first-class Windows 11 desktop application (system tray, Ask bar, onboarding, settings, task history, floating confirmation countdown card, click-through Guide drawing overlay, and voice UI), we evaluated three Rust-based GUI architectures from the broader Freefall community:

1. **Pure Rust Win32 (`windows` crate only):** Minimal binary and zero webview dependencies, but building and maintaining a modern themed dashboard, 3-step onboarding, History cards, and rich overlays in raw Win32 is slow and yields a dated UX.
2. **Rust + Built-in WebView2 (single workspace crate, e.g. `clients/windows-app`):** Directly links `freefall-client-core` and `clients/windows` inside the existing Cargo workspace, renders lightweight static HTML/CSS/JS surfaces (`index.html`, `confirm.html`, `overlay.html`) via Windows 11's pre-installed WebView2 runtime, and requires no Node.js, npm bundler, or Tauri framework.
3. **Tauri 2 Cross-Platform Shell:** Feature-rich, but introduces a separate Cargo workspace, a large Tauri dependency tree, and Linux abstraction layers that `freefall-win` does not need.

## Decision
We commit to **Option 2: Rust + Built-in WebView2** inside the existing `clients/` Cargo workspace.

## Consequences
- **Single Rust workspace:** The desktop app (`freefall.exe`), shared core (`clients/core`), protocol (`clients/protocol`), and Windows OS backends (`clients/windows`) compile and test together with `cargo`.
- **Zero frontend build chain:** Static HTML/CSS/JS views keep builds fast, auditable, and simple to package into the WiX MSI alongside `WebView2Loader.dll`.
- **Full safety & privacy isolation:** Overlay and confirmation windows use `WDA_EXCLUDEFROMCAPTURE`, confirmations deny on timeout/close, API keys live in Windows Credential Manager, and Drive mode requires explicit user consent.
- **Cherry-pickable improvements:** Non-UI Windows improvements (e.g., off-thread capture/UIA, 4 Hz changed-frame streaming, Codex NTFS ACL checks, WASAPI audio, SAPI TTS) integrate cleanly into `clients/core`, `clients/windows`, and `src/freefall/`.
