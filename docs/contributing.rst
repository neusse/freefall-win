.. _contributing:

============
Contributing
============

``freefall-win`` is a Windows-first hard fork of Freefall (MIT). All macOS and
Linux client code has been removed so contributions can focus entirely on
making Windows reliable, fast, and native.


+++++++++++++++++++
Local Development
+++++++++++++++++++

.. code-block:: powershell

   py -3.12 -m venv .venv
   .\.venv\Scripts\python.exe -m pip install -e ".[dev]"

   # Python brain tests
   .\.venv\Scripts\python.exe -m pytest -p no:cacheprovider

   # Rust Windows client tests & Clippy
   $env:CARGO_TARGET_DIR = "C:\ft"
   cargo clippy --locked --manifest-path clients/Cargo.toml --workspace --all-targets -- -D warnings
   cargo test --locked --manifest-path clients/Cargo.toml

To run the real-desktop Windows end-to-end suite (against the built-in Win32
fixture app):

.. code-block:: powershell

   $env:FREEFALL_WINDOWS_E2E = "1"
   cargo test --locked --manifest-path clients/Cargo.toml -p freefall-windows --test e2e_windows -- --test-threads=1


+++++++++++++++++++++++++
Building Documentation
+++++++++++++++++++++++++

Documentation uses Sphinx with ``sphinx_rtd_theme`` and strict cross-reference
checking (``-W``):

.. code-block:: powershell

   .\.venv\Scripts\python.exe -m pip install -r docs/requirements.txt
   .\.venv\Scripts\sphinx-build.exe -W docs/ docs-build


+++++++++++++++++++++++++++++++++++++++
CI Policy (On-Demand ``ready-to-land``)
+++++++++++++++++++++++++++++++++++++++

To avoid wasting Windows runner minutes on work-in-progress commits and
rebases:

- **CI does not run automatically** on pushes or routine PR updates.
- Rebase your PR onto ``main`` and apply the **``ready-to-land``** label when
  it is selected to merge.
- Runs are serialized repo-wide (**one PR at a time**) and execute strictly
  one job at a time from cheapest Ubuntu checks (``lint``, ``schema``,
  ``leak-scan``, ``workflows``, ``gitleaks``, ``audit``) through Windows
  ``python-windows``, ``rust-windows``, and ``msi``.
- Documentation builds run on Ubuntu when ``docs/**`` changes on ``main`` (or
  via manual dispatch) and publish automatically to
  `https://neusse.github.io/freefall-win/
  <https://neusse.github.io/freefall-win/>`__.


+++++++++++++++++++++++
Project Ground Rules
+++++++++++++++++++++++

1. **Tests stay offline.** Use ``fake:demo``, mocked transports, and synthetic
   frames outside opt-in ``FREEFALL_WINDOWS_E2E=1`` runs.
2. **Dry-run stays the default.** Every action goes through the safety gate
   and ``Esc`` twice kill switch.
3. **Pin exact dependencies** in ``pyproject.toml``,
   ``scripts/brain-lock-windows.txt``, and ``clients/Cargo.toml``.
4. **No remote telemetry or analytics.**
5. **Preserve MIT attribution** when adapting fixes from upstream or community
   PRs.
6. **Agent configuration:** Repo-level engineering skill conventions live in
   ``AGENTS.md`` and ``docs/agents/``.
