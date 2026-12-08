.DEFAULT_GOAL := help
.PHONY: help release-tests unit viewer terminal layout integrity fuzz fuzz-render fuzz-reader monkey memory

PYTHON ?= $(or $(realpath .root-browser-venv),.root-browser-venv)/bin/python
SEED ?= 1729
CASES ?= 10000
FILES ?= 100
STEPS ?= 1000

help:
	@echo "Use 'make release-tests' for the full suite. See README.md for individual targets."

release-tests: unit terminal layout integrity fuzz monkey memory

unit:
	cargo test --locked
	timeout 5m "$(PYTHON)" -m unittest discover -s tests

viewer:
	cargo build --release --locked

terminal: viewer
	"$(PYTHON)" tests/terminal_views.py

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
