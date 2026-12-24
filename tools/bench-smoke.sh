#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Smoke test of the bench capture path: wake the host and wait for its ssh, capture
# 5 s of one End System through its capture agent, fetch the file, then `info` on it.
# Prints each step and stops at the first failure (exit 1).
#
# Usage: tools/bench-smoke.sh [--end-system NAME] [--host-table PATH]
#   --end-system NAME   the End System to capture, as the agent names it (default: the only one
#                       the agent has; `capture` refuses when there are several)
#   --host-table PATH   table on the host (default: the newest the agent lists)
#
# Configuration, each from its variable, else from its key in bench/bench.toml (copy
# bench/bench.example.toml):
#   SCOPE_BENCH           target         user@host of the bench host
#   SCOPE_BENCH_WOL       bench_wol      "MAC broadcast:port" of its magic packet
#   SCOPE_CAPTURE_HOST    capture_host   the address of its capture agent, as
#                                        `capture --host` takes it (ssh://user@host)
# Also: SCOPE_BIN (the softes664-scope binary, default a release build of this
# checkout), SCOPE_SSH (default ssh, also for `capture`) and SCOPE_WAKE_WAIT (seconds
# to wait for ssh after the magic packet, default 180). Needs python3, which sends the
# magic packet. The capture is written to the default capture directory,
# ~/Documents/softes664-scope/captures/.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=tools/bench-lib.sh
. "$root/tools/bench-lib.sh"

usage() {
    echo "usage: tools/bench-smoke.sh [--end-system NAME] [--host-table PATH]" >&2
    exit 2
}

say() {
    echo "bench-smoke: $*" >&2
}

die() {
    echo "bench-smoke: FAILED: $*" >&2
    exit 1
}

table=()
end_system=()
while [ $# -gt 0 ]; do
    case $1 in
        --end-system)
            [ $# -ge 2 ] && [ -n "$2" ] || usage
            end_system=("--end-system=$2")
            shift 2
            ;;
        --host-table)
            [ $# -ge 2 ] && [ -n "$2" ] || usage
            table=(--host-table "$2")
            shift 2
            ;;
        -h | --help)
            usage
            ;;
        *)
            echo "bench-smoke: unknown argument: $1" >&2
            usage
            ;;
    esac
done
if [ ${#table[@]} -eq 0 ]; then
    table=(--newest-host-table)
fi

bench=$("$root/tools/bench-target.sh")
bench_wol=$(conf SCOPE_BENCH_WOL bench_wol)
capture_host=$(conf SCOPE_CAPTURE_HOST capture_host)
host "$bench" "the bench target"
agent_address "$capture_host" capture_host
ssh_cmd=${SCOPE_SSH:-ssh}
wake_wait=${SCOPE_WAKE_WAIT:-180}

if [ -n "${SCOPE_BIN:-}" ]; then
    bin=$SCOPE_BIN
else
    say "build softes664-scope (release)"
    cargo build --release --quiet --manifest-path "$root/Cargo.toml" -p softes664-scope ||
        die "build"
    bin=$root/target/release/softes664-scope
fi
[ -x "$bin" ] || die "no binary at $bin"

wake "bench host" "$bench_wol"
wait_ssh "bench host" "$bench"

# an empty array with `set -u` needs the `+` form in bash before 4.4, as on macOS
choice=(${end_system[@]+"${end_system[@]}"} "${table[@]}")
say "capture: 5 s, ${choice[*]}"
if ! out=$("$bin" capture --host "$capture_host" "${choice[@]}" --seconds 5); then
    die "capture"
fi
echo "$out"

# The result line: "wrote <path>: <n> frames, <n> bytes, sha256 <hex>".
file=$(printf '%s\n' "$out" | sed -n 's/^wrote \(.*\): [0-9]* frames, .*$/\1/p' | tail -n 1)
[ -n "$file" ] || die "no 'wrote' line in the capture output"
[ -f "$file" ] || die "captured file missing: $file"

say "info $file"
"$bin" info "$file" || die "info"

say "OK: $file"
