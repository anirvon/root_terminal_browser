.DEFAULT_GOAL := help
.PHONY: help release-tests unit viewer screenshots terminal terminal-rust layout integrity fuzz fuzz-render fuzz-reader monkey memory

PYTHON ?= $(or $(realpath .root-browser-venv),.root-browser-venv)/bin/python
SEED ?= 1729
CASES ?= 10000
FILES ?= 100
STEPS ?= 1000

help:
	@echo "Use 'make release-tests' for the full suite. See docs/manual.md for individual targets."
	@echo "Use 'make screenshots' to update the README images from the sample file."
	@echo "Use './tools/prepare_release.sh X.Y.Z' to prepare and test a local release."

release-tests: unit terminal-rust terminal layout integrity fuzz monkey memory

unit:
	cargo test --locked
	timeout 5m "$(PYTHON)" -m unittest discover -s tests

viewer:
	cargo build --release --locked

screenshots: viewer
	PYTHONPATH=tests "$(PYTHON)" tools/readme_screenshots.py

terminal: viewer
	"$(PYTHON)" tests/terminal_views.py

terminal-rust: viewer
	cargo test --release --locked --bin root-browser reader::tests::replaces_invalid_bytes_in_reader_replies -- --ignored --exact
	cargo test --release --locked --test terminal -- --ignored

layout: viewer
	"$(PYTHON)" tests/terminal_layout.py

integrity: viewer
	"$(PYTHON)" tests/terminal_integrity.py

fuzz: fuzz-render fuzz-reader

fuzz-render:
	ROOT_BROWSER_FUZZ_SEED=$(SEED) ROOT_BROWSER_FUZZ_CASES=$(CASES) timeout 30m cargo test --locked --bin root-browser render_fuzz::generated_plots -- --ignored --exact

fuzz-reader:
	"$(PYTHON)" tests/fuzz_reader.py --seed $(SEED) --files $(FILES)

monkey: viewer
	"$(PYTHON)" tests/terminal_monkey.py --seed $(SEED) --steps $(STEPS)

memory: viewer
	ROOT_BROWSER_TEST_VALGRIND=1 "$(PYTHON)" tests/terminal_integrity.py
