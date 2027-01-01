#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of tools/verify.sh's own guard, usage and hand-over to tools/verify.d/, on a copy of it in a
# temp root with a stub cargo that records its arguments, so no real build or test runs. The stub
# fails, but in cases 4 to 6:
# 1. a tools/test-*.sh listed in neither script_tests nor not_run stops it with status 1, naming
#    the file, before any cargo step;
# 2. with every tools/test-*.sh listed, the guard passes and the first cargo step runs;
# 3. an unknown flag is a usage error, status 2;
# 4. with a stub cargo that succeeds and stand-ins for the scripts it calls, tools/analyzer-steps.sh
#    runs once and it and a script in tools/verify.d/ find VERIFY_CARGO_TEST=1, and `cargo test`
#    runs; with --no-cargo-test both find it set and empty and `cargo test` does not run;
# 5. one ignored test fewer than verify.sh expects of a filter stops it, for each of its filters;
# 6. a script in tools/verify.d/ that fails stops it before `cargo test`.
# What it does not reach: what the steps check, and the open copy step, which needs a git checkout.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

fake=$tmp/root
mkdir -p "$fake/tools" "$tmp/bin"
cp "$root/tools/verify.sh" "$fake/tools/"
log=$tmp/cargo.log
printf '#!/bin/sh\necho "cargo $*" >>"%s"\nexit 1\n' "$log" >"$tmp/bin/cargo"
chmod +x "$tmp/bin/cargo"
# The names verify.sh lists, as empty files.
for t in $(grep -o 'tools/test-[A-Za-z0-9_-]*\.sh' "$fake/tools/verify.sh" | sort -u); do
    : >"$fake/$t"
done

run() {
    : >"$log"
    set +e
    out=$(PATH=$tmp/bin:$PATH "$fake/tools/verify.sh" "$@" 2>&1)
    status=$?
    set -e
}

# 1. a stray test script
: >"$fake/tools/test-zz-stray.sh"
run --no-cargo-test
if [ "$status" -eq 1 ] && [[ $out == *tools/test-zz-stray.sh* ]] && [ ! -s "$log" ]; then
    pass "an unlisted test script stops verify before any cargo step"
else
    fail "unlisted test script: status $status, output: $out, cargo: $(cat "$log")"
fi
rm "$fake/tools/test-zz-stray.sh"

# 2. every script listed
run --no-cargo-test
if [ "$status" -ne 0 ] && [[ $out != *"is in neither"* ]] && grep -q '^cargo fmt' "$log"; then
    pass "with every test script listed the guard passes"
else
    fail "all listed: status $status, output: $out, cargo: $(cat "$log")"
fi

# 3. usage
run --bogus
if [ "$status" -eq 2 ] && [ ! -s "$log" ]; then
    pass "an unknown flag is a usage error"
else
    fail "unknown flag: status $status, output: $out"
fi

# 4. the local checks learn whether cargo tests run
stand_in() {
    mkdir -p "$(dirname "$1")"
    printf '#!/bin/sh\n%s\n' "$2" >"$1"
    chmod +x "$1"
}
# cargo_finds FAULTS TRAFFIC FILES: a cargo that succeeds and runs FAULTS tests of the analyzer on the
# scenarios, TRAFFIC on the generated traffic and FILES of the viewer on its files.
cargo_finds() {
    stand_in "$tmp/bin/cargo" "echo \"cargo \$*\" >>'$log'
case \"\$*\" in *the_analyzer_finds_the_faults*) n=$1 ;; *the_analyzer_passes_the_traffic*) n=$2 ;; *the_files_of_the_analyzer*) n=$3 ;; *) n=9 ;; esac
echo \"test result: ok. \$n passed; 0 failed; 0 ignored; 0 measured; 9 filtered out\""
}
cargo_finds 2 1 3
for t in "$fake"/tools/test-*.sh "$fake"/tools/{module-size,recorder-check}.sh; do stand_in "$t" 'exit 0'; done
seen=$tmp/seen
stand_in "$fake/tools/verify.d/record.sh" "echo \"\${VERIFY_CARGO_TEST-unset}\" >'$seen'"
stand_in "$fake/tools/analyzer-steps.sh" "echo \"\${VERIFY_CARGO_TEST-unset}\" >>'$seen-analyzer'"
# No git checkout above the temp root counts.
export GIT_CEILING_DIRECTORIES=$tmp
# hands_over VALUE TESTS FLAG...: verify.sh with the flags passes, the analyzer's steps, run once, and
# the script in verify.d found VALUE, and `cargo test` ran TESTS times.
hands_over() {
    local value=$1 tests=$2 found analyzer ran
    shift 2
    rm -f "$seen" "$seen-analyzer"
    run "$@"
    found=$(cat "$seen" 2>/dev/null || echo "no run")
    analyzer=$(cat "$seen-analyzer" 2>/dev/null || echo "no run")
    ran=$(grep -c '^cargo test' "$log" || true)
    if [ "$status" -eq 0 ] && [ "$found" = "$value" ] && [ "$analyzer" = "$value" ] &&
        [ "$ran" -eq "$tests" ]; then
        pass "VERIFY_CARGO_TEST is '$value' for the analyzer and tools/verify.d/ with flags '$*'"
    else
        fail "flags '$*': status $status, VERIFY_CARGO_TEST '$found', analyzer '$analyzer', cargo: $(cat "$log"), output: $out"
    fi
}
hands_over 1 4
# The three that need the program which the analyzer's own tests have built.
last=$(tail -n 3 "$log")
if [[ $last == "cargo test "*the_analyzer_finds_the_faults*" --ignored"$'\n'"cargo test "*the_analyzer_passes_the_traffic*" --ignored"$'\n'"cargo test "*the_files_of_the_analyzer*" --ignored" ]]; then
    pass "the tests that run the analyzer come last"
else
    fail "the tests that run the analyzer: cargo: $(cat "$log")"
fi
hands_over '' 0 --no-cargo-test

# 5. a filter that names one test fewer
one_gone() {
    cargo_finds "$1" "$2" "$3"
    run
    if [ "$status" -eq 1 ] && [[ $out == *"tests ran: cargo test "*"$4"* ]] &&
        [[ $out != *"all green"* ]]; then
        pass "one test of $4 gone stops verify"
    else
        fail "one test of $4 gone: status $status, output: $out, cargo: $(cat "$log")"
    fi
}
one_gone 1 1 3 the_analyzer_finds_the_faults
one_gone 2 0 3 the_analyzer_passes_the_traffic
one_gone 2 1 2 the_files_of_the_analyzer
cargo_finds 2 1 3

# 6. a local check that fails, with one that passes after it
stand_in "$fake/tools/verify.d/fails.sh" 'exit 1'
run
if [ "$status" -ne 0 ] && [[ $out == *tools/verify.d/fails.sh* ]] && [[ $out != *"all green"* ]] &&
    ! grep -q '^cargo test' "$log"; then
    pass "a failing script in tools/verify.d/ stops verify before cargo test"
else
    fail "failing local check: status $status, output: $out, cargo: $(cat "$log")"
fi

if [ "$failed" -ne 0 ]; then
    echo "test-verify: FAILED" >&2
    exit 1
fi
echo "test-verify: all passed"
