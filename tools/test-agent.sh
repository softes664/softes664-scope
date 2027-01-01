#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Runs softes664-scope tests that need the program itself (the guard of a recorder),
# the stand-in for the recorder, the recorder itself, the fake ssh or the program
# that ends what a killed test run leaves.
# Focused test commands (`cargo test -p softes664-scope --test agent`, a name
# filter with a target selection) do not build them, so they are built first.
#
# Usage: tools/test-agent.sh [cargo test arguments...]
#   tools/test-agent.sh                    # all tests of the crate
#   tools/test-agent.sh agent::guard       # one module
#   tools/test-agent.sh --test agent       # one integration test file
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
cargo build -p softes664-capture-agent --bin softes664-capture-agent
cargo build -p softes664-scope --bin softes664-scope --example fake_recorder --example fake_ssh \
    --example end_with_tests
cargo test -p softes664-scope "$@"
