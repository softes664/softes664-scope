#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of tools/analyzer-steps.sh on a copy of it in a temporary folder, offline, with stand-ins for
# cargo and for tools/analyze-check.sh:
# 1. it runs cargo fmt, clippy, doc and deny on the analyzer's manifest, then its rules once; its
#    `cargo test` runs when VERIFY_CARGO_TEST is unset or 1 and not when it is empty;
# 2. a failing cargo step, a failing `cargo test` and failing rules fail it.
#
# What it does not reach: what the steps check.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

mkdir -p "$tmp/tools" "$tmp/bin"
cp "$root/tools/analyzer-steps.sh" "$tmp/tools/"
export STEPS=$tmp/steps
# A stand-in keeps how it was called, and fails when that begins with $FAILS.
cat >"$tmp/bin/cargo" <<'STANDIN'
#!/usr/bin/env bash
call="${0##*/} $*"
echo "$call" >>"$STEPS"
[ -z "${FAILS-}" ] || [[ $call != "$FAILS"* ]]
STANDIN
chmod +x "$tmp/bin/cargo"
cp "$tmp/bin/cargo" "$tmp/tools/analyze-check.sh"

# steps WHAT STATUS STEPS ENV...: with the variables ENV the script ends with STATUS (0, or 1 for any
# failure) and has run STEPS, in this order: cargo's by their subcommand, all on the analyzer's
# manifest, and `rules` for tools/analyze-check.sh.
steps() {
    local what=$1 want=$2 expected=$3 status=0 ran
    shift 3
    : >"$STEPS"
    env -u VERIFY_CARGO_TEST PATH="$tmp/bin:$PATH" "$@" "$tmp/tools/analyzer-steps.sh" \
        >/dev/null 2>&1 || status=1
    ran=$(sed -n -e 's,^cargo \([a-z]*\) --manifest-path crates/scope-analyze/Cargo.toml .*,\1,p' \
        -e 's/^analyze-check.sh $/rules/p' "$STEPS" | tr '\n' ' ')
    if [ "$status" -eq "$want" ] && [ "$ran" = "$expected " ]; then
        pass "$what"
    else
        fail "$what: status $status, ran: $ran, steps: $(cat "$STEPS")"
    fi
}
steps "the tests run without VERIFY_CARGO_TEST" 0 "fmt clippy doc deny test rules"
steps "the tests run with VERIFY_CARGO_TEST=1" 0 "fmt clippy doc deny test rules" VERIFY_CARGO_TEST=1
steps "no tests with an empty VERIFY_CARGO_TEST" 0 "fmt clippy doc deny rules" VERIFY_CARGO_TEST=
steps "a failing clippy fails it" 1 "fmt clippy" FAILS="cargo clippy"
steps "a failing cargo test fails it" 1 "fmt clippy doc deny test" FAILS="cargo test"
steps "failing rules fail it" 1 "fmt clippy doc deny test rules" FAILS="analyze-check.sh"

if [ "$failed" -ne 0 ]; then
    echo "test-analyzer-steps: FAILED" >&2
    exit 1
fi
echo "test-analyzer-steps: all passed"
