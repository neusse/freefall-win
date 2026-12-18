.. _getting_started:

===============
Getting Started
===============

This guide takes you from a fresh Windows 10/11 machine to a working local
brain, Rust Windows client, and test suite.

.. warning::

   ``freefall-win`` defaults to **dry-run** mode (nothing is clicked or typed).
   Review :ref:`safety` before running Background or Drive mode against real
   desktop windows.


+++++++++++++
Prerequisites
+++++++++++++

- **Windows 10 (1903+) or Windows 11** (x64)
- **Python 3.11 – 3.13** (Python 3.12 recommended for local development; Python
  3.13 host required if building the MSI)
- **Rust toolchain 1.98.1+** via `rustup <https://rustup.rs/>`__ with MSVC
  build tools (Visual Studio C++ Build Tools)
- **Git for Windows**

.. tip::

   **Avoid Windows 260-character path errors (``LNK1104``):** Cargo build
   scripts under ``clients\target`` can exceed Windows' legacy ``MAX_PATH``
   limit when your checkout path is long. Clone into a short path, or set a
   short target directory for your PowerShell session:

   .. code-block:: powershell

      $env:CARGO_TARGET_DIR = "C:\ft"


++++++++++++++++++++++++
Install From Source
++++++++++++++++++++++++

Clone the repository and create a local Python virtual environment:

.. code-block:: powershell

   git clone https://github.com/neusse/freefall-win.git
   cd freefall-win
   py -3.12 -m venv .venv
   .\.venv\Scripts\python.exe -m pip install -e ".[dev]"

Verify your environment with ``doctor``:

.. code-block:: powershell

   .\.venv\Scripts\python.exe -m freefall.cli doctor


++++++++++++++++++++++++++
Run a Safe Dry-Run Session
++++++++++++++++++++++++++

**Option 1: Python CLI demo (no API key needed)**

.. code-block:: powershell

   .\.venv\Scripts\python.exe -m freefall.cli run --provider fake:demo --decider local --text "show me a dry run"

**Option 2: Brain + Rust Windows Client (with fake backends)**

Start the brain in terminal 1:

.. code-block:: powershell

   .\.venv\Scripts\python.exe -m freefall.cli serve --provider fake:demo --decider local

Connect the native Rust Windows client in terminal 2 (``--fake`` captures
nothing and touches no real input):

.. code-block:: powershell

   $env:CARGO_TARGET_DIR = "C:\ft"
   cargo run --locked --manifest-path clients/Cargo.toml -p freefall-windows -- --fake --text "show me a dry run"


++++++++++++++++++++++
Configure a Real Model
++++++++++++++++++++++

Set the API key for your preferred provider in PowerShell (or run a local
Ollama / LM Studio vision model — see :ref:`brain_and_providers`):

.. code-block:: powershell

   # Example: OpenRouter
   $env:OPENROUTER_API_KEY = "sk-or-..."
   .\.venv\Scripts\python.exe -m freefall.cli serve

   # Example: Local Ollama vision model (nothing leaves your PC)
   .\.venv\Scripts\python.exe -m freefall.cli serve --provider ollama:qwen3-vl:4b-instruct --decider local

Next, read :ref:`windows_client` for capture scopes, Private mode, and MSI
packaging.
