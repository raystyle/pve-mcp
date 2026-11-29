default:
    @just --list

# Format check (does not modify)
fmt:
    cargo fmt --all -- --check

# Lints: zero warnings, all targets
lint:
    cargo clippy --workspace --all-targets -- -D warnings

# Test suite via nextest (process isolation; env/cwd-sensitive tests break in
# cargo test's threaded model)
test:
    cargo nextest run --workspace

# Doc tests (nextest does not run them)
test-doc:
    cargo test --doc --workspace

# Dev-system consistency lint (asset graph: docs↔facts, ADR index, hooks,
# skills, terminology, credential red line). Node layer — checks clippy
# cannot express. Precedent: oxc tsrs source.mjs (Node lints alongside
# clippy), vulnforge system-lint (asset graph).
system-lint:
    node tools/system-lint.mjs

# Dev-system dependency graph health (fact source -> derived doc sync).
# STALE edges are loop debt: sync the derived side or adjudicate with ignore.
# deps mode: just graph deps <path-fragment> shows reverse deps.
graph:
    node tools/system-graph.mjs health

# Reverse deps: which faces must be re-checked after touching a path.
graph-deps target:
    node tools/system-graph.mjs deps {{target}}

# The full check gate
ci: fmt lint test test-doc system-lint graph

# Release build (thin-LTO)
build:
    cargo build --release --workspace
