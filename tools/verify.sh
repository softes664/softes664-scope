#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# The project's check gate, as CI runs it: format, clippy on both feature sets, the clippy runs of
# the capture recorder and of the traffic sender for Linux, the recorder's rules
# (tools/recorder-check.sh), the doc build, cargo deny, every step of the capture analyzer, which is
# a workspace of its own (tools/analyzer-steps.sh), the module size limit, the offline script tests,
# the open copy of HEAD with its leak scan and its licence headers (tools/header-check.sh), the
# local checks in tools/verify.d/ when that folder exists, then the full test suite. Stops at the
# first failing step.
#
# tools/verify.d/ is an optional folder for further checks of a checkout: every *.sh in it runs.
# Each finds in the environment variable VERIFY_CARGO_TEST whether to run cargo tests of its own: 1,
# or empty with --no-cargo-test.
#
# Usage: tools/verify.sh [--no-cargo-test]
#   --no-cargo-test   skip the last steps, `cargo test --workspace`, the analyzer on the fault
#                     scenarios and on the generated traffic and the viewer's test on the files of
#                     the analyzer, and the cargo tests of the analyzer and of the local checks
#
# Needs cargo-deny, zig (with cargo-zigbuild for tools/test-agent-build.sh, alone for
# tools/test-sender.sh), and cc and perl for tools/test-sender.sh and tools/test-card-check.sh.
# cargo deny fetches the advisory database, so that step needs the network.
# tools/test-workflow.sh runs actionlint when it is installed, and requires it when
# REQUIRE_ACTIONLINT=1. tools/test-recorder-netns.sh and tools/test-traffic-netns.sh need Linux and
# the right to make a network namespace; elsewhere they say that they were skipped, and fail with
# REQUIRE_NETNS (the first) or REQUIRE_TRAFFIC_NETNS (the second) naming a group. The second one names
# a group for which the kernel would have to load a module as not run.
# The open copy step uses gitleaks and leak patterns of your own (bench/leak-extra.txt) when they
# are present; without them its scan is incomplete, which this step accepts (tools/open-copy.sh
# exits 3).
#
# What it does not reach: tests marked #[ignore] (the long-run check, the bench check of the fault
# scenarios; the two test-*-netns.sh run those of the recorder and the sender), the bench smoke run,
# a fault scenario run or a card check (tools/card-check.sh) on real hardware, the working tree's
# uncommitted changes in the open copy step (it copies HEAD), and any script under tools/ that is
# neither a tools/test-*.sh listed below nor in tools/verify.d/.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

cargo_test=1
while [ $# -gt 0 ]; do
    case $1 in
    --no-cargo-test)
        cargo_test=
        shift
        ;;
    *)
        echo "usage: tools/verify.sh [--no-cargo-test]" >&2
        exit 2
        ;;
    esac
done

# Script tests that run offline and contact no host. Every tools/test-*.sh is either here or in
# not_run with its reason, so a new one cannot be missed.
script_tests=(
    tools/test-agent-build.sh
    tools/test-analyze-check.sh
    tools/test-analyzer-steps.sh
    tools/test-archive.sh
    tools/test-bench-target.sh
    tools/test-card-check.sh
    tools/test-deploy-agent.sh
    tools/test-header-check.sh
    tools/test-install-traffic-sender.sh
    tools/test-module-size.sh
    tools/test-open-copy.sh
    tools/test-recorder-check.sh
    tools/test-recorder-netns.sh
    tools/test-scenario-bench.sh
    tools/test-sender.sh
    tools/test-traffic-netns.sh
    tools/test-verify.sh
    tools/test-workflow.sh
)
# tools/test-agent.sh: a cargo test wrapper; `cargo test --workspace` covers its tests.
not_run=(
    tools/test-agent.sh
)

step() { echo "verify: $*" >&2; }

step "every tools/test-*.sh is listed"
for t in tools/test-*.sh; do
    case " ${script_tests[*]} ${not_run[*]} " in
    *" $t "*) ;;
    *)
        echo "verify: FAILED: $t is in neither script_tests nor not_run of tools/verify.sh" >&2
        exit 1
        ;;
    esac
done

step "cargo fmt --check"
cargo fmt --check

step "clippy, default features"
cargo clippy --workspace --all-targets -- -D warnings
step "clippy, no default features"
cargo clippy --workspace --all-targets --no-default-features -- -D warnings

# The system calls of these two are built for Linux only; the check links nothing, so it runs
# anywhere.
step "clippy, capture recorder for Linux"
cargo clippy -p softes664-capture-agent --target x86_64-unknown-linux-musl --all-targets -- \
    -D warnings
step "clippy, traffic sender for Linux"
cargo clippy -p softes664-traffic-sender --target x86_64-unknown-linux-musl --all-targets -- \
    -D warnings
# After clippy, which fetched the dependencies: recorder-check.sh runs cargo tree offline.
step "capture recorder rules"
tools/recorder-check.sh

step "cargo doc"
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps

step "cargo deny check"
cargo deny check --hide-inclusion-graph

# Unset would mean that the analyzer's tests run, so the variable is given in both cases.
step "capture analyzer"
VERIFY_CARGO_TEST="$cargo_test" tools/analyzer-steps.sh

step "module size limit"
tools/module-size.sh

for t in "${script_tests[@]}"; do
    step "$t"
    "$t"
done

step "open copy of HEAD"
if git rev-parse --verify --quiet HEAD >/dev/null 2>&1; then
    scan_flags=()
    [ -f bench/leak-extra.txt ] || scan_flags+=(--no-extra)
    command -v "${GITLEAKS:-gitleaks}" >/dev/null 2>&1 || scan_flags+=(--no-gitleaks)
    open_tmp=$(mktemp -d)
    trap 'rm -rf "$open_tmp"' EXIT
    set +e
    tools/open-copy.sh ${scan_flags[@]+"${scan_flags[@]}"} HEAD "$open_tmp/tree" >/dev/null
    status=$?
    set -e
    case $status in
    0 | 3) ;;
    *)
        echo "verify: FAILED: tools/open-copy.sh HEAD exited $status" >&2
        exit 1
        ;;
    esac
    step "licence header of every open file"
    tools/header-check.sh "$open_tmp/tree" >/dev/null
    rm -rf "$open_tmp"
else
    echo "verify: skip: not a git checkout" >&2
fi

# Local checks of this checkout, kept outside the script_tests list: every tools/verify.d/*.sh.
# The folder is optional.
export VERIFY_CARGO_TEST=$cargo_test
for t in tools/verify.d/*.sh; do
    [ -e "$t" ] || continue
    step "$t"
    "$t"
done

# named_tests N ARG...: runs the ignored tests that the filter among the arguments of `cargo test` names.
# Fails when they are not N: cargo itself passes without a test that has another name now.
named_tests() {
    local out n=$1
    shift
    out=$(mktemp)
    cargo test "$@" -- --ignored | tee "$out" || { rm -f "$out"; exit 1; }
    if ! grep -q "^test result: ok\. $n passed;" "$out"; then
        rm -f "$out"
        echo "verify: FAILED: not $n tests ran: cargo test $* -- --ignored" >&2
        exit 1
    fi
    rm -f "$out"
}

if [ -n "$cargo_test" ]; then
    step "cargo test --workspace"
    cargo test --workspace
    # The analyzer's own tests have built the program.
    export SCOPE_REAL_ANALYZER=$PWD/target/analyzer/debug/scope-analyze
    step "the analyzer on the fault scenarios"
    named_tests 2 -p scope-file --test scenarios the_analyzer_finds_the_faults
    step "the analyzer on the generated traffic"
    named_tests 1 -p scope-traffic --test analyzer the_analyzer_passes_the_traffic
    step "the viewer on the files of the analyzer"
    named_tests 3 -p softes664-scope --bins the_files_of_the_analyzer
fi

step "all green"
