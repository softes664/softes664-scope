#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Offline tests of tools/build-agent.sh, which build with cargo:
# 1. each of the programs is static and lies where build-agent.sh says; without a package it
#    builds softes664-scope; another package or a second one is a usage error (2);
# 2. build-agent.sh without zig on PATH prints the install hint and exits 1.
# What is done with them: tools/test-deploy-agent.sh.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

# 1. static programs
# check_static NAME PATH
check_static() {
    local info
    info=$(file "$2")
    if [ "$(basename "$2")" != "$1" ]; then
        fail "$1: the path printed is $2"
    elif [[ $info == *static* && $info != *"dynamically linked"* && $info != *interpreter* ]]; then
        pass "$1: static binary ($info)"
    else
        fail "$1: the binary is not static: $info"
    fi
}
binary=$("$root/tools/build-agent.sh")
check_static softes664-scope "$binary"
check_static softes664-capture-agent "$("$root/tools/build-agent.sh" softes664-capture-agent)"
check_static softes664-traffic-sender "$("$root/tools/build-agent.sh" softes664-traffic-sender)"
check_static scope-analyze "$("$root/tools/build-agent.sh" scope-analyze)"
check_static scope-traffic "$("$root/tools/build-agent.sh" scope-traffic)"
check_static card_check "$("$root/tools/build-agent.sh" card_check)"
check_static gen_scenario "$("$root/tools/build-agent.sh" gen_scenario)"
for wrong in softes664-analyze "" "softes664-scope softes664-capture-agent"; do
    arguments=("$wrong")
    [[ $wrong != *" "* ]] || read -ra arguments <<<"$wrong"
    set +e
    out=$("$root/tools/build-agent.sh" "${arguments[@]}" 2>&1)
    status=$?
    set -e
    if [ "$status" -eq 2 ] && [[ $out == "usage: "* ]]; then
        pass "package '$wrong': usage, exit 2"
    else
        fail "package '$wrong': status $status, output: $out"
    fi
done

# 2. no zig on PATH
stripped=
IFS=: read -ra dirs <<<"$PATH"
for d in "${dirs[@]}"; do
    [ -x "$d/zig" ] && continue
    stripped=${stripped:+$stripped:}$d
done
set +e
out=$(PATH=$stripped "$root/tools/build-agent.sh" 2>&1)
status=$?
set -e
if [ "$status" -eq 1 ] && [[ $out == *"brew install zig"* ]]; then
    pass "missing zig: install hint, exit 1"
else
    fail "missing zig: status $status, output: $out"
fi

exit "$failed"
