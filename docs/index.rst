.. _index:

``freefall-win``: A Windows-First Voice & Screen Agent
======================================================

``freefall-win`` is an open-source, model-agnostic computer-use agent built
specifically for **Windows 10 and Windows 11**. It pairs a portable Python
brain (planners, safety gate, providers, local & cloud voice, MCP server) with
a native Rust Windows client (Windows.Graphics.Capture, UI Automation,
``SendInput``, low-level hooks, and a built-in WebView2 desktop app in
progress).

.. code-block:: powershell

   git clone https://github.com/neusse/freefall-win.git
   cd freefall-win
   py -3.12 -m venv .venv
   .\.venv\Scripts\python.exe -m pip install -e ".[dev]"
   .\.venv\Scripts\python.exe -m freefall.cli doctor

Run a safe offline dry-run with the scripted demo model (no API key, nothing
clicked or typed):

.. code-block:: powershell

   .\.venv\Scripts\python.exe -m freefall.cli run --provider fake:demo --decider local --text "show me a dry run"

New here? Start with :ref:`getting_started`, then read :ref:`windows_client`
and :ref:`safety`.

.. warning::

   **This software can view your screen and inject keyboard and pointer input.**

   By default, ``freefall-win`` runs in **dry-run** mode: it plans actions and
   shows what it would do without clicking or typing. Before enabling
   Background or Drive mode, read :ref:`safety` carefully. Pressing **Esc
   twice** stops everything in every mode, and **Private mode**
   (``--private APP``) restricts capture and actions to a single application
   instance. You are responsible for every action you authorize on your
   machine.

.. toctree::
   :maxdepth: 2
   :caption: Contents:

   getting-started
   windows-client
   desktop-app
   brain-and-providers
   safety
   api
   help
   contributing


--------------------
Where this came from
--------------------

``freefall-win`` is a Windows-only hard fork of `walidboulanouar/freefall
<https://github.com/walidboulanouar/freefall>`__ (MIT License). All macOS
Swift and Linux client code has been removed so every layer — capture, UI
Automation, input hooks, desktop UI, safety gate, and MSI packaging — is
designed, tested, and maintained for Windows first. The original MIT copyright
notice (``Copyright (c) 2026 Freefall contributors``) is preserved unchanged in
``LICENSE``.

See the `GitHub repository <https://github.com/neusse/freefall-win>`__ and
`Windows Roadmap Tracker <https://github.com/neusse/freefall-win/issues/2>`__
for current progress and open workstreams.


-----------------------
Disclaimer and licence
-----------------------

The software is provided **as is, without warranty of any kind**. The authors,
maintainers, and contributors accept no liability for unintended actions, data
loss, or any other consequence arising from its use.

The ``LICENSE`` file carries the binding MIT license text; where this page and
that file differ, ``LICENSE`` governs.
