.. _desktop_app:

=====================================
Windows Desktop App (Rust + WebView2)
=====================================

Today, ``freefall-windows`` ships as a terminal client plus a dry-run Start
menu launcher (``freefall.cmd``). A full native Windows 11 desktop application
is actively planned and tracked in our repository roadmap.


++++++++++++++++++++++++++++++++
Architecture Decision (ADR 0001)
++++++++++++++++++++++++++++++++

As recorded in ``docs/adr/0001-windows-gui-stack.md``, ``freefall-win`` has
committed to **Rust + Windows built-in WebView2** (crate
``clients/windows-app``, binary ``freefall.exe``) inside the existing
``clients/`` Cargo workspace:

- **Single Cargo workspace:** Directly links ``freefall-client-core`` and
  ``clients/windows`` — no separate IPC daemon or duplicate safety logic.
- **Zero Node / Tauri / Electron toolchain:** Renders lightweight static
  HTML/CSS/JS surfaces (``index.html``, ``confirm.html``, ``overlay.html``)
  using the WebView2 runtime pre-installed on Windows 11.
- **Safety isolation:** Confirmation and Guide overlay windows use
  ``WDA_EXCLUDEFROMCAPTURE`` so Freefall never captures its own UI, and API
  keys are stored in **Windows Credential Manager** rather than plaintext
  config files.


++++++++++++++++++
Planned Surfaces
++++++++++++++++++

1. **System Tray & Main Dashboard** (`issue #8
   <https://github.com/neusse/freefall-win/issues/8>`__)
   Notification-area icon, light/dark command bar, mode selector (Dry-run,
   Background, Guide, consented Drive), Private target app picker, 3-step
   onboarding, Settings, and persisted History.
2. **Visual Overlays** (`issue #9
   <https://github.com/neusse/freefall-win/issues/9>`__)
   Always-on-top confirmation countdown card (denies on timeout/close, never
   self-approves), transparent click-through Guide drawing overlay
   (``circle``, ``arrow``, ``highlight``, ``point``, ``clear`` — refusing to
   draw over password fields), and optional agent cursor feedback.
3. **Voice (WASAPI Mic + SAPI TTS)** (`issue #10
   <https://github.com/neusse/freefall-win/issues/10>`__, `issue #11
   <https://github.com/neusse/freefall-win/issues/11>`__)
   Global push-to-talk hotkey, WASAPI 24 kHz mono PCM16 capture, Live duplex
   voice playback, on-device STT, and SAPI spoken replies that cancel
   immediately on ``Esc`` twice or barge-in.
4. **MSI Packaging** (`issue #14
   <https://github.com/neusse/freefall-win/issues/14>`__)
   Stage ``freefall.exe`` and ``WebView2Loader.dll`` into the WiX MSI so the
   Start menu launches the native desktop app directly.
