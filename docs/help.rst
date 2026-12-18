.. _help:

============
Getting Help
============

Even experienced Windows developers hit environment snags with screen capture,
UI Automation, or local model servers. This page walks through diagnosing
issues and filing actionable bug reports.

.. note::

   Bug reports, Windows hardware reports, and feature requests go to `the
   freefall-win issue tracker
   <https://github.com/neusse/freefall-win/issues>`__.


--------------
Before You Ask
--------------

Most issues are solved much faster by gathering four things first:

1. Check your version and git commit (``python -m freefall.cli --version`` and
   ``git rev-parse --short HEAD``).
2. Note your exact Windows build (``winver``), display scaling/multi-monitor
   layout, and whether you ran from PowerShell, ``cmd.exe``, or the MSI Start
   menu entry.
3. Run ``freefall doctor`` and capture the full output.
4. Capture the full error message or traceback — not just the last line.


-----------------------
Diagnostics & Logs
-----------------------

Run the built-in environment check first:

.. code-block:: powershell

   .\.venv\Scripts\python.exe -m freefall.cli doctor

When running the Rust client against a local brain, inspect both:

- **Client stderr / stdout:** Prints capture scope, hosted-service disclosure,
  command results, and any ``brain:`` error lines if the bundled brain exited.
- **Brain logs (``~/.freefall/``):** Records session events, command
  verdicts, and failure reasons.

.. warning::

   **Check logs before pasting them into a public issue.**

   ``freefall-win`` redacts known API keys and sensitive tokens in error
   messages, and ``--private`` mode excludes other apps' frames, **but
   automated redaction is never a substitute for reading what you share.**
   Window titles printed when ``--private`` finds no match can include your
   open file names — edit them out before posting. Never paste API keys,
   tokens, or raw ``config.toml`` secrets into an issue.


-------------------------
Common Windows Issues
-------------------------

**Cargo fails with ``LNK1104: cannot open file ...build_script_build-*.exe``**
   Your checkout path plus ``clients\target`` exceeded Windows' 260-character
   path limit. Set a short target folder before building:

   .. code-block:: powershell

      $env:CARGO_TARGET_DIR = "C:\ft"

**Start menu fails with exit code ``1073751882`` (Smart App Control)**
   Windows 11 Smart App Control in Enforce mode blocks unsigned binaries such
   as ``freefall-windows.exe``. Building from source locally or tracking code
   signing progress in `issue #14
   <https://github.com/neusse/freefall-win/issues/14>`__ addresses this.

**Port 8765 clash (Docker Desktop)**
   Docker Desktop also listens on ``127.0.0.1:8765``. Pass an alternate port
   until automatic port fallback lands (`issue #14
   <https://github.com/neusse/freefall-win/issues/14>`__):

   .. code-block:: powershell

      freefall-brain.cmd --port 8799
      freefall-windows --brain ws://127.0.0.1:8799/v1/session --text "..."

**``Windows.Graphics.Capture is not supported here`` or ``0x80070005``**
   WGC requires an interactive desktop session (not Session 0 / headless SSH)
   on Windows 10 1903+. Hardware/driver-specific ``0x80070005`` failures and
   DXGI/GDI fallback are tracked in `issue #3
   <https://github.com/neusse/freefall-win/issues/3>`__.

**``chatgpt:`` provider says Codex CLI not found on Windows**
   The upstream Codex trust check uses POSIX ``os.getuid()``. Native Windows
   NTFS ACL trust support is tracked in `issue #15
   <https://github.com/neusse/freefall-win/issues/15>`__.


------------------
Submit Your Ticket
------------------

A good bug report includes:

- **Exact command** and mode (``dry-run``, ``background``, ``guide``,
  ``--private APP``).
- **Target app** (classic Win32, Store/UWP app, Electron, browser) and Windows
  build number.
- **Full ``freefall doctor`` output** and redacted error/log lines.
- **Repro steps** (offline with ``--fake`` or ``fake:demo`` if possible).

Then `file an issue on GitHub
<https://github.com/neusse/freefall-win/issues/new>`__.
