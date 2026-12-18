# freefall-win: developer & CI targets.
PY := .venv/bin/python
CLI := $(PY) -m freefall.cli
CLIENTS := clients/Cargo.toml

.PHONY: help venv brain doctor demo test test-python test-brain test-protocol test-gate-parity test-lines-parity test-clients test-windows check-windows build-clients clean

help:
	@echo "make doctor      check permissions, keys and models"
	@echo "make demo        safe dry run with the scripted demo model (no key)"
	@echo "make brain       run the brain on ws://127.0.0.1:8765"
	@echo "make test        Python tests and Rust Windows client tests"
	@echo "make ci          CI gate: lint, schema, Python, Rust, security"
	@echo "make fmt         format Python (ruff) and Rust (cargo fmt)"
	@echo "make clean       remove .venv and build output"

RUST_TOOLCHAIN := 1.98.1
WINDOWS_TARGET := x86_64-pc-windows-msvc

venv:
	@if [ ! -x $(PY) ]; then if command -v uv >/dev/null 2>&1; then uv venv --quiet --python ">=3.11" .venv; else python3 -m venv .venv; fi; fi
	@if command -v uv >/dev/null 2>&1; then uv pip install --quiet --python $(PY) -e '.[dev]'; else $(PY) -m pip install --quiet --disable-pip-version-check -e '.[dev]'; fi

brain: venv
	$(CLI) serve

doctor: venv
	$(CLI) doctor

demo: venv
	$(CLI) run --provider fake:demo --decider local --text "show me a dry run"

test: test-brain test-clients

test-python: test-brain

test-brain: venv
	$(PY) -m pytest -p no:cacheprovider

test-protocol: venv
	$(PY) -m pytest -p no:cacheprovider tests/test_protocol_spec.py
	cargo test --locked --manifest-path $(CLIENTS) -p freefall-client-core --test spec
	cargo test --locked --manifest-path $(CLIENTS) -p freefall-protocol --test spec

test-gate-parity: venv
	$(PY) -m pytest -p no:cacheprovider tests/test_gate_parity_fixture.py
	cargo test --locked --manifest-path $(CLIENTS) -p freefall-gate
	cargo test --locked --release --manifest-path $(CLIENTS) -p freefall-gate --test backtracking

test-lines-parity: venv
	$(PY) -m pytest -p no:cacheprovider tests/test_lines_parity_fixture.py
	cargo test --locked --manifest-path $(CLIENTS) -p freefall-pycompat -p freefall-lines

test-clients: venv
	FREEFALL_PYTHON=$(abspath $(PY)) cargo test --locked --manifest-path $(CLIENTS)

test-windows:
	cargo test --locked --manifest-path $(CLIENTS) -p freefall-windows

check-windows:
	RUSTFLAGS="-D warnings" RUSTC="$$(rustup which --toolchain $(RUST_TOOLCHAIN) rustc)" \
		"$$(rustup which --toolchain $(RUST_TOOLCHAIN) cargo)" check --locked --manifest-path $(CLIENTS) \
		--workspace --all-targets --target $(WINDOWS_TARGET)

build-clients:
	cargo build --locked --release --manifest-path $(CLIENTS)

clean:
	rm -rf .venv dist .scratch

# ---------------------------------------------------------------- CI gate
TOOLS_BIN := .tools/bin
TPY := .tools/venv/bin
TOOLCHAIN_BIN = $(dir $(shell rustup which --toolchain $(RUST_TOOLCHAIN) cargo))
CARGO = PATH="$(TOOLCHAIN_BIN):$$PATH" cargo
PYTEST_ARGS := -p no:cacheprovider --basetemp .scratch/pytest-tmp
GATE_PY = $(firstword $(wildcard $(PY)) $(wildcard $(TPY)/python) python3)
LEAK_SCAN = $(GATE_PY) scripts/ci/gate.py leaks

.PHONY: ci tools fmt ci-lint ci-style ci-types ci-schema ci-python ci-rust ci-security ci-secrets ci-deps ci-workflows ci-leaks ci-conflicts

ci: ci-lint ci-schema ci-python ci-rust ci-security
	@echo "make ci: PASS"

CI_TOOLS := tools-python tools-gitleaks tools-actionlint tools-cargo-deny
.PHONY: $(CI_TOOLS)
tools: $(CI_TOOLS)

$(CI_TOOLS):
	@scripts/ci/tools.sh $(@:tools-%=%)

fmt: tools-python
	$(TPY)/ruff check --fix .
	$(TPY)/ruff format .
	$(CARGO) fmt --manifest-path $(CLIENTS) --all

ci-lint: ci-style ci-types

ci-style: tools-python venv
	$(TPY)/ruff check .
	$(TPY)/ruff format --check .
	$(CARGO) fmt --manifest-path $(CLIENTS) --all --check

ci-types: tools-python venv
	@n=$$($(TPY)/mypy --python-executable $(PY) 2>&1 | grep -c ': error:' || true); \
		echo "mypy (report only, not a gate yet): $$n error(s) in src/"

ci-schema: venv
	@mkdir -p .scratch
	$(PY) -m pytest $(PYTEST_ARGS) tests/test_protocol_spec.py

ci-python: venv
	@mkdir -p .scratch/coverage
	$(PY) -m coverage run -m pytest $(PYTEST_ARGS)
	$(PY) -m coverage report --format=total

ci-rust: venv
	$(CARGO) clippy --locked --manifest-path $(CLIENTS) --workspace --all-targets -- -D warnings
	@if ! rustup target list --toolchain $(RUST_TOOLCHAIN) --installed | grep -qx $(WINDOWS_TARGET); then \
		echo "missing: rustup target add $(WINDOWS_TARGET) --toolchain $(RUST_TOOLCHAIN)"; exit 1; fi
	$(CARGO) clippy --locked --manifest-path $(CLIENTS) --workspace --all-targets --target $(WINDOWS_TARGET) -- -D warnings
	FREEFALL_PYTHON=$(abspath $(PY)) $(CARGO) test --locked --manifest-path $(CLIENTS)
	$(CARGO) test --locked --release --manifest-path $(CLIENTS) -p freefall-gate --test backtracking

ci-security: ci-secrets ci-deps ci-workflows ci-leaks ci-conflicts

ci-secrets: tools-gitleaks
	$(TOOLS_BIN)/gitleaks detect --source . --no-banner --redact --exit-code 1

ci-deps: tools-python tools-cargo-deny
	$(TPY)/python scripts/ci/gate.py pins --out .scratch/ci/pins.txt
	$(TPY)/pip-audit --strict --progress-spinner off --no-deps --disable-pip -r .scratch/ci/pins.txt
	@if [ -f scripts/brain-lock-windows.txt ]; then \
		$(TPY)/pip-audit --strict --progress-spinner off --require-hashes --disable-pip -r scripts/brain-lock-windows.txt; fi
	$(TPY)/pip-audit --strict --progress-spinner off --require-hashes --disable-pip -r scripts/ci/requirements-tools.txt
	PATH="$(TOOLCHAIN_BIN):$$PATH" $(TOOLS_BIN)/cargo-deny --manifest-path $(CLIENTS) --locked check

ci-workflows: tools-python tools-actionlint
	@sh scripts/ci/test_tools.sh
	$(TOOLS_BIN)/actionlint
	$(TPY)/zizmor --no-progress --min-severity low .github
	$(TPY)/python scripts/ci/gate.py workflows

ci-leaks:
	$(LEAK_SCAN)

ci-conflicts:
	$(GATE_PY) scripts/ci/gate.py conflicts

.PHONY: bench-speed bench-report
bench-speed: venv
	$(PY) scripts/bench_speed.py $(ARGS)

bench-report: venv
	$(PY) scripts/bench_report.py
