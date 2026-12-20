# Configuration file for the Sphinx documentation builder.
#
# Replicated from the Schwab-py-NG Sphinx documentation framework:
# sphinx_rtd_theme, strict cross-reference checking (nitpicky + -W),
# custom api_index extension, and GitHub Pages publishing (.nojekyll).

import os
import sys

sys.path.insert(0, os.path.abspath("../src"))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "_ext"))

# -- Project information -----------------------------------------------------

project = "freefall-win"
copyright = "2026 Freefall contributors, 2026 freefall-win contributors"
author = "freefall-win contributors"

# -- General configuration ---------------------------------------------------

extensions = [
    "sphinx.ext.autodoc",
    # Creates the .nojekyll marker GitHub Pages needs to serve Sphinx's
    # underscore-prefixed asset directories such as _static.
    "sphinx.ext.githubpages",
    "sphinx_rtd_theme",
    "api_index",
]

templates_path = ["_templates"]

# Exclude agent skill configs and standalone Markdown ADRs from Sphinx rst builds.
exclude_patterns = [
    "agents",
    "agents/*",
    "adr",
    "adr/*",
    "_build",
    "Thumbs.db",
    ".DS_Store",
]

# -- Options for HTML output -------------------------------------------------

html_theme = "sphinx_rtd_theme"
html_static_path = ["_static"]

add_module_names = True
master_doc = "index"
autodoc_member_order = "bysource"

# Every cross-reference must resolve. -W turns each warning into a build error.
nitpicky = True
nitpick_ignore = [
    ("py:class", "pathlib.Path"),
    ("py:class", "Path"),
    ("py:class", "Any"),
    ("py:class", "Callable"),
    ("py:class", "freefall.commands.Command"),
    ("py:class", "freefall.commands.Parsed"),
    ("py:class", "freefall.commands.Rejected"),
    ("py:class", "freefall.config.Config"),
    ("py:class", "freefall.types.DisplayGeometry"),
    ("py:class", "freefall.types.Frame"),
]
