.. _api_index:

=========
API Index
=========

Every public Python brain class and function documented below is indexed
automatically at build time by the ``api-index`` extension, grouped by module
and linked directly to its documentation.

.. api-index::


-------------
Configuration
-------------

.. py:module:: freefall.config

.. autoclass:: freefall.config.Config
.. autoclass:: freefall.config.ConfigError
.. autofunction:: freefall.config.load_config
.. autofunction:: freefall.config.split_spec
.. autofunction:: freefall.config.check_base_url


---------------
Command Grammar
---------------

.. py:module:: freefall.commands

.. autoclass:: freefall.commands.Command
.. autoclass:: freefall.commands.LineParser
.. autofunction:: freefall.commands.parse_line
.. autofunction:: freefall.commands.parse_all
.. autofunction:: freefall.commands.format_command
.. autofunction:: freefall.commands.describe_command


----------------------
Default Model Picking
----------------------

.. py:module:: freefall.first_model

.. autofunction:: freefall.first_model.default_spec
.. autofunction:: freefall.first_model.default_model
.. autofunction:: freefall.first_model.pick
.. autofunction:: freefall.first_model.vision_model
.. autofunction:: freefall.first_model.unsafe
