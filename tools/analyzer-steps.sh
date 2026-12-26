#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# The check steps of the analyzer, crates/scope-analyze, which is a workspace of its own and so not
# in the other cargo steps of tools/verify.sh: format, clippy, doc build, cargo deny (with the root's
# deny.toml), its tests and its rules (tools/analyze-check.sh). Stops at the first failing step. Its
# build folder is target/analyzer.
#
# tools/verify.sh runs it and gives it VERIFY_CARGO_TEST: with an empty value (`--no-cargo-test`) the
# crate's tests are left out; unset, as when the script runs by itself, or with any other value they
# run.
#
# What it does not reach: the ignored timing tests, the static build for Linux
# (tools/build-agent.sh), and the rules over the history. The library crates/scope-decode has its
# format, lints and tests in tools/verify.sh, which also runs the tests of this script and of
# tools/analyze-check.sh.
#
# Usage: tools/analyzer-steps.sh
set -euo pipefail

cd "$(dirname "$0")/.."
manifest=(--manifest-path crates/scope-analyze/Cargo.toml)
build=("${manifest[@]}" --target-dir target/analyzer --locked)

step() { echo "analyzer: $*" >&2; }

step "cargo fmt --check"
cargo fmt "${manifest[@]}" --check
step "clippy"
cargo clippy "${build[@]}" --all-targets -- -D warnings
step "cargo doc"
RUSTDOCFLAGS="-D warnings" cargo doc "${build[@]}" --no-deps
step "cargo deny check"
cargo deny "${manifest[@]}" --config deny.toml check --hide-inclusion-graph
if [ -n "${VERIFY_CARGO_TEST-1}" ]; then
    step "cargo test"
    cargo test "${build[@]}"
else
    step "cargo test: skipped, VERIFY_CARGO_TEST is empty"
fi

# After clippy, which fetched the dependencies: analyze-check.sh runs cargo tree offline.
step "tools/analyze-check.sh"
tools/analyze-check.sh
step "all green"
