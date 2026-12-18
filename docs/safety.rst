.. _safety:

================
Safety & Privacy
================

Because ``freefall-win`` can see your screen and inject keyboard and pointer
events, safety controls are enforced at multiple independent layers across the
Python brain and Rust client.


++++++++++++++++++++++
Core Safety Invariants
++++++++++++++++++++++

1. **Dry-run by default:** Without an explicit mode flag, ``freefall-windows``
   and ``freefall run`` plan actions and print them without posting OS input.
2. **Esc twice stops everything:** Low-level Windows hooks
   (``WH_KEYBOARD_LL`` / ``WH_MOUSE_LL``) run on a dedicated thread and never
   swallow user input. Pressing ``Esc`` twice cancels the session in every
   mode; if the hook loop fails unexpectedly, the client stops fail-safe.
3. **User takeover:** In Drive mode, any non-tagged user keyboard press, mouse
   click, or scroll interrupts the agent and releases all held keys and
   buttons.
4. **Private mode fails closed:** ``--private APP`` binds to a specific PID and
   process creation time (``GetProcessTimes``). Only that app's windows are
   composited (on black); if the process exits, no window is visible, or
   capture fails, no frame is sent.
5. **Password field protection:** UI Automation caches ``IsPassword`` and never
   reads values from password controls or their descendants, and refuses
   element actions targeting them. Visual frame blacking-out of password
   rectangles is tracked in `issue #12
   <https://github.com/neusse/freefall-win/issues/12>`__.


+++++++++++++++++++
The Safety Gate
+++++++++++++++++++

Every planned action passes through the safety gate
(``src/freefall/safety/gate.py`` and the parity-tested Rust crate
``clients/brain/gate/``):

- **Hard-deny rules:** Destructive shell commands (disk wipes, recursive
  deletes, obfuscated PowerShell / ``cmd.exe`` chains, piped remote scripts,
  launching another Freefall agent with safety disabled) are refused outright.
- **Confirmation rules:** Sending messages/emails, deleting files
  (``Shift+Delete``), purchases/payments, credential entry, quitting apps,
  and risky Windows system shortcuts (``Win+L``, ``Win+R``, ``Alt+F4``)
  require explicit confirmation.
- **Fail-closed defaults:** A confirmation timeout (or a headless client with
  no UI) answers **no**.

Additional Windows Defender, PowerShell, and ``cmd.exe`` hardening rules are
tracked in `issue #13 <https://github.com/neusse/freefall-win/issues/13>`__.


+++++++++++++++++++++++++++++++++++++
Loopback Isolation & Owner-Token Auth
+++++++++++++++++++++++++++++++++++++

- The brain listens on loopback (``127.0.0.1``) only — never on a network
  interface.
- When the Windows client or launcher starts a bundled brain, it generates a
  fresh 32-byte ``FREEFALL_OWNER_TOKEN``. Every session verifies mutual
  HMAC-SHA256 proofs (``freefall owner app`` / ``freefall owner brain``)
  before sending any frame or accepting any command. The token itself never
  crosses the WebSocket.
- Zero remote telemetry or analytics are collected.
