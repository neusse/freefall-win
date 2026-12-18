.. _brain_and_providers:

===================
Brain & Providers
===================

The Python brain (``src/freefall/``) handles screen planning, command parsing,
the safety gate, voice/Live sessions, provider adapters, and the MCP server.


+++++++++++++++
CLI Subcommands
+++++++++++++++

Run via ``python -m freefall.cli <command>`` or the installed ``freefall``
entry point:

- ``freefall doctor`` — Checks Python runtime, config, API keys, local servers
  (Ollama / LM Studio), screen capture, and microphone availability.
- ``freefall serve`` — Starts the loopback WebSocket brain
  (``ws://127.0.0.1:8765/v1/session``) for the Rust Windows client.
- ``freefall run`` — Runs a single task directly from the terminal (dry-run by
  default; ``--live`` enables local execution).
- ``freefall mcp`` — Exposes Freefall as an MCP server for external agents.
- ``freefall models`` — Lists available provider models from the catalog.


++++++++++++++++++
Model Providers
++++++++++++++++++

Provider specs use ``vendor:model`` syntax (via ``--provider``,
``FREEFALL_PROVIDER``, or ``config.toml``):

- **OpenRouter:** ``openrouter:<model>`` (``OPENROUTER_API_KEY``)
- **Anthropic:** ``anthropic:<model>`` (``ANTHROPIC_API_KEY``)
- **OpenAI:** ``openai:<model>`` (``OPENAI_API_KEY``)
- **Google Gemini:** ``gemini:<model>`` (``GEMINI_API_KEY`` or
  ``GOOGLE_API_KEY``)
- **DeepSeek:** ``deepseek:<model>`` (``DEEPSEEK_API_KEY``)
- **Local OpenAI-compatible servers:** ``ollama:<model>``, ``lmstudio:<model>``,
  ``vllm:<model>``, or ``openai-compatible:<model>`` (loopback by default;
  nothing leaves your PC)
- **Demo / Offline testing:** ``fake:demo`` or ``fake:scripted`` (zero network)

.. note::

   Windows support for the ``chatgpt:`` (Codex CLI) provider — replacing the
   POSIX ``os.getuid()`` check with native Windows NTFS ACL validation — is
   tracked in `issue #15 <https://github.com/neusse/freefall-win/issues/15>`__.


+++++++++++++++++++++++++++++++
Configuration & Hosted Services
+++++++++++++++++++++++++++++++

Configuration is loaded from ``~/.freefall/config.toml`` (or an explicit
``--config`` file), overridden by ``FREEFALL_*`` environment variables and CLI
flags. See :py:func:`freefall.config.load_config` and
:py:class:`freefall.config.Config` in :ref:`api_index`.

When ``freefall-windows`` or ``freefall.cmd`` starts the bundled brain, it
passes ``--only-named-hosted``:

- The safety decider defaults to the offline ``local`` checker, and cloud
  speech-to-text stays off unless explicitly configured — even if an API key
  exists in your environment.
- Before sending the first frame, the client prints every hosted service that
  will receive your screen, text, or audio.
