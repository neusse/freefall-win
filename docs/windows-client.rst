.. _windows_client:

======================
Windows Client (Rust)
======================

``freefall-windows`` (located in ``clients/windows/``) is the native Rust
client built on ``freefall-client-core`` (``clients/core/``) and
``freefall-protocol`` (``clients/protocol/``). It communicates with the local
Python brain over loopback WebSocket (``ws://127.0.0.1:8765/v1/session``).


++++++++++++++
CLI Reference
++++++++++++++

.. code-block:: text

   freefall-windows [--brain ws://127.0.0.1:8765/v1/session] [--text "..."]
                    [--mode dry-run|background|guide] [--private APP]
                    [--display N] [--capture wgc|gdi] [--seconds N] [--yes]
   freefall-windows --check-capture
   freefall-windows --list-displays
   freefall-windows --fake ...

- **Default mode:** ``dry-run`` (plans actions without posting OS input).
- **Default scope:** Full screen (primary monitor, display 1).
- **``--display N``:** Selects 1-based full-screen monitor ``N`` (pinned by
  ``HMONITOR`` across live display rearrangements). Rejected if ``0``, out of
  range, or combined with ``--private``.
- **``--list-displays``:** Prints connected monitors locally (index,
  resolution, physical origin, and ``(primary)`` marker) without starting a
  brain, capturing frames, or installing input hooks. Runs standalone.
- **``--check-capture``:** Checks session, Windows privacy consent, WGC
  support, and D3D11 (hardware or WARP) locally without starting a brain,
  capturing frames, or installing input hooks. Runs standalone.
- **``--capture wgc|gdi``:** Selects the capture backend. ``wgc`` (Windows
  Graphics Capture, with Windows' yellow border) is the default. ``gdi`` is an
  opt-in full-screen fallback for display drivers without WGC; it refuses
  ``--private``, Session 0, and Windows privacy consent denial, and discloses
  that no yellow border is drawn.
- **``--private APP``:** Binds the session to the topmost visible instance of
  ``APP`` (identified by PID + process creation time). Fails closed if the
  target exits or its PID is reused.
- **``--mode background``:** Requires ``--private APP``; acts only on the bound
  app via UI Automation and window messages without moving your pointer.
- **``--mode guide``:** Explains and guides without posting input.
- **``--mode drive``:** Currently gated behind interactive consent and real
  desktop verification (tracked in `issue #5
  <https://github.com/neusse/freefall-win/issues/5>`__).
- **``--fake``:** Runs with fake capture, accessibility, and input backends on
  any machine — nothing is captured or touched.

**Exit Codes**

- ``0`` — Task completed, stopped by ``Esc`` twice, or connection check (no
  ``--text``) succeeded.
- ``1`` — Brain stopped the task, ``--seconds`` timed out, or startup failed.
- ``2`` — Invalid CLI arguments.
- ``3`` — Another Freefall instance already owns the brain on that port.


++++++++++++++++++++++++++
Private Mode Restrictions
++++++++++++++++++++++++++

- **Windows Terminal (``WindowsTerminal``):** Refused in ``--private`` mode
  because its tabs can host unrelated programs. Start a standalone console
  (``conhost.exe powershell``) and target that executable instead.
- **Store / UWP Apps:** Target the app's own executable (e.g. ``Notepad``,
  ``CalculatorApp``), not ``ApplicationFrameHost``, which hosts frames for
  every Store app and is explicitly refused.
- **Elevated / Administrator Windows:** Windows UIPI prevents a non-elevated
  client from receiving ``WH_KEYBOARD_LL`` hook events while an administrator
  window has focus. Click a normal window first or close the terminal to stop
  a run.


++++++++++++++++++++++++
Windows Backend Stack
++++++++++++++++++++++++

.. list-table::
   :header-rows: 1
   :widths: 22 48 30

   * - Subsystem
     - Windows API
     - Rust Module
   * - Process identity & window list
     - ``OpenProcess`` + ``GetProcessTimes``, ``EnumWindows``,
       ``DWMWA_CLOAKED``, ``DWMWA_EXTENDED_FRAME_BOUNDS``
     - ``clients/windows/src/winlist.rs``
   * - Full-screen & Private capture
     - ``Windows.Graphics.Capture`` (monitor or per-window composited on
       black) with D3D11 hardware/WARP staging readback, QPC frame timestamps,
       opt-in full-screen GDI fallback (``--capture gdi``), WIC JPEG (long
       edge capped at 1920 px)
     - ``clients/windows/src/win/capture.rs``, ``frame.rs``, ``win/jpeg.rs``
   * - Accessibility
     - ``IUIAutomation`` (``ElementFromHandleBuildCache`` on target windows)
     - ``clients/windows/src/uia.rs``, ``win/ax.rs``
   * - Secure fields
     - ``IsPassword`` cached; values are never fetched for password controls or
       their descendants
     - ``clients/windows/src/uia.rs``
   * - Background actions
     - ``InvokePattern``, ``TogglePattern``, ``SelectionItemPattern``,
       ``ExpandCollapsePattern``, ``ValuePattern.SetValue``, posted window
       messages
     - ``clients/windows/src/uia.rs``, ``background.rs``, ``win/input.rs``
   * - Drive input
     - ``SendInput`` tagged with ``EVENT_TAG`` in ``dwExtraInfo``, 15 ms
       per-character pacing, modifier & foreground guards, ``VkKeyScanExW``
     - ``clients/windows/src/keys.rs``, ``win/input.rs``
   * - Kill switch & takeover
     - Dedicated-thread ``WH_KEYBOARD_LL`` and ``WH_MOUSE_LL`` hooks (never
       swallowing input)
     - ``clients/windows/src/hooks.rs``, ``win/monitor.rs``


++++++++++++++++++++++++++
DPI & Multi-Monitor Model
++++++++++++++++++++++++++

The client declares **Per-Monitor DPI Awareness v2**, so coordinates are
physical pixels and every monitor reports scale ``1``. Full-screen capture
targets display 1 by default or the monitor selected with ``--display N``
(inspect available displays with ``--list-displays``); ``--private APP``
selects the monitor showing the largest portion of the target's topmost
visible window. Both ``--private`` and ``--display N`` pin their monitor by
``HMONITOR`` so adding or removing other monitors never shifts capture onto a
different display, and frames whose monitor changed mid-grab are discarded.
Temporary disconnects log ``UnknownDisplay`` and resume once the monitor
returns, while pointer actions against a moved display are refused with
``stale_target``.


+++++++++++++++++++++++++
MSI Packaging (WiX 5)
+++++++++++++++++++++++++

``clients/windows/packaging/build-msi.ps1`` builds ``Freefall-<version>-x64.msi``:

- Bundles statically linked ``freefall-windows.exe`` (``+crt-static``, no
  Visual C++ Redistributable required).
- Bundles ``python.org``'s **PSF-signed embeddable Python** (SHA-256 and
  Authenticode signer verified during build) with hash-locked dependencies from
  ``scripts/brain-lock-windows.txt``.
- Runs ``freefall-brain.cmd`` with ``python.exe -I -B`` (isolated mode, ignores
  user ``PYTHONPATH`` / site-packages).
- Verified automatically via ``scripts/ci/check_msi.py tables`` and
  ``clients/windows/packaging/check-msi.ps1`` (install, PATH/Start menu/import
  checks, and clean uninstall).

.. code-block:: powershell

   pwsh clients/windows/packaging/build-msi.ps1 -HostPython python
