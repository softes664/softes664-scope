#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of the traffic sender on a real kernel, on a veth pair in a network namespace of its own
# (crates/softes664-traffic-sender/tests/netns). Groups:
#   port    a port switched off and on, its queues, what ethtool tells; where the namespace may
#           mount a /sys
#   socket  two small files sent by the packet sockets of a sending, without its qdiscs: they arrive
#           whole, once and in order; a wrong FCS, which a port without a card refuses, and frames
#           that come too late are named; a port without a link refuses a frame; where the namespace
#           may mount a /sys
#   qdisc   the qdiscs of a sending: they let nothing out, a frame of a sending gets past them, and
#           they go again; where the namespace may mount a /sys
#   send    the same two files on ports with these qdiscs, and frames of any time, which go out at once
#
# A user namespace gives the rights, else the superuser's own (`unshare`). Everything made lies in
# the namespaces, which end with the processes in them; no interface, mount or setting of the
# machine is touched.
#
# A kernel loads the module of an interface or a qdisc when one of its kind is made, also from within
# a namespace, and keeps it for the whole machine, those next to a container too. So the script
# looks first, and only reads for it (/proc/modules, modules.builtin, /proc/kallsyms): a group whose
# parts are not all there is not run, and nothing is made for it.
#
# Usage: tools/test-traffic-netns.sh
#   ALLOW_MODULE_LOAD=1       run such a group all the same: the kernel may load what it lacks (veth,
#                             sch_mqprio, sch_etf and what they need). Only for a machine of your own.
#   REQUIRE_TRAFFIC_NETNS="GROUP ..."   the groups that have to run: one of them not run is a failure.
#                             Without it such a group is only named.
# Exit status: 0 every group that ran passed (the last line names each group as run or not run),
# 1 a test failed, a required group did not run or a test belongs to no group, 2 usage.
#
# Needs Linux, cargo, unshare, mount (util-linux), ip and tc (iproute2) and timeout (coreutils).
# What it does not reach: launch times by a card and its ring, its speed, pause frames, EEE and clock.
set -euo pipefail
PATH=$PATH:/usr/sbin:/sbin

# The longest time for the tests, in seconds.
deadline=120
crate=softes664-traffic-sender
groups=(port socket qdisc send)

# in_kernel MODULE: it is loaded or built in.
in_kernel() {
    grep -q "^$1 " /proc/modules 2>/dev/null ||
        grep -q "/$1\.ko" "/lib/modules/$(uname -r)/modules.builtin" 2>/dev/null
}
# lacks GROUP: what the kernel would have to load for it, or what cannot be told; nothing if it is all there.
lacks() {
    local module
    in_kernel veth || echo veth
    # It is there with the first look at it by anybody, module or not.
    [ "$1" = port ] || [ -e /proc/net/packet ] || echo af_packet
    [ "$1" = qdisc ] || [ "$1" = send ] || return 0
    for module in sch_mqprio sch_etf; do in_kernel "$module" || echo "$module"; done
    # Part of the kernel's scheduler and no module of its own, so in no list of modules.
    grep -q ' pfifo_enqueue$' /proc/kallsyms 2>/dev/null || echo pfifo
}
# may_run GROUP: the kernel loads nothing for it, or is allowed to; else the reason in $why.
may_run() {
    [ "${ALLOW_MODULE_LOAD:-}" != 1 ] || return 0
    why=$(lacks "$1" | paste -sd ' ' -)
    [ -n "$why" ] || return 0
    why="not in the kernel: $why; see ALLOW_MODULE_LOAD"
    return 1
}

# Below, inside the namespace: `--inside STEP ...`, called by this script alone.

# not_run GROUP REASON
not_run() {
    echo "$1 not run ($2)" >>"$results"
}

# run_group GROUP: its tests; adds the group's line to $results.
run_group() {
    local out count why
    may_run "$1" || { not_run "$1" "$why" && return; }
    out=$(mktemp "$scratch/out.XXXXXX")
    if ! TRAFFIC_NETNS_GROUP=$1 "$tests" --ignored --test-threads=1 "$1::" 2>&1 | tee "$out"; then
        echo "$1 FAILED" >>"$results"
        return 1
    fi
    count=$(sed -n 's/^test result: ok\. \([0-9][0-9]*\) passed.*/\1/p' "$out")
    if [ "${count:-0}" -eq 0 ]; then
        echo "test-traffic-netns: FAILED: no test of the group $1 ran" >&2
        echo "$1 FAILED" >>"$results"
        return 1
    fi
    echo "$1 run ($count tests)" >>"$results"
}

inside() {
    local step=$1 failed=0 why group no_sys no_tc
    shift
    if [ "$(readlink /proc/self/ns/net)" = "$TRAFFIC_OUTSIDE_NETNS" ]; then
        echo "test-traffic-netns: still in the network namespace of the machine" >&2
        exit 1
    fi
    case $step in
    probe) ip link set lo up ;;
    groups)
        tests=$1 results=$2 scratch=$3
        no_sys='' no_tc=''
        why=$(mount -t sysfs sysfs /sys 2>&1) || no_sys="no /sys of the namespace: ${why//$'\n'/ }"
        [ -e /usr/sbin/tc ] || [ -e /usr/bin/tc ] || no_tc="there is no tc"
        for group in "${groups[@]}"; do
            case $group in
            port | socket) why=$no_sys ;;
            *) why=${no_sys:-$no_tc} ;;
            esac
            if [ -n "$why" ]; then
                not_run "$group" "$why"
            else
                run_group "$group" || failed=1
            fi
        done
        ;;
    esac
    exit "$failed"
}

if [ "${1:-}" = --inside ]; then
    shift
    inside "$@"
fi
if [ $# -ne 0 ]; then
    echo "usage: tools/test-traffic-netns.sh" >&2
    exit 2
fi

read -r -a required <<<"${REQUIRE_TRAFFIC_NETNS:-}"
for group in ${required[@]+"${required[@]}"}; do
    if [[ " ${groups[*]} " != *" $group "* ]]; then
        echo "test-traffic-netns: REQUIRE_TRAFFIC_NETNS names no group: $group (there are: ${groups[*]})" >&2
        exit 2
    fi
done

# skip REASON: no group can run.
skip() {
    local line
    echo "test-traffic-netns: skipped: $1"
    line=$(printf ', %s not run' "${groups[@]}")
    if [ "${#required[@]}" -gt 0 ]; then
        echo "test-traffic-netns: FAILED: required and not run: ${required[*]}" >&2
        echo "test-traffic-netns: groups: ${line#, }"
        exit 1
    fi
    echo "test-traffic-netns: groups: ${line#, }"
    exit 0
}

[ "$(uname -s)" = Linux ] || skip "this is no Linux"
for program in unshare mount ip timeout; do
    command -v "$program" >/dev/null 2>&1 || skip "there is no $program"
done

root=$(cd "$(dirname "$0")/.." && pwd)
self=$root/tools/$(basename "$0")
cd "$root"
TRAFFIC_OUTSIDE_NETNS=$(readlink /proc/self/ns/net)
export TRAFFIC_OUTSIDE_NETNS

# The rights: a user namespace, or those of the superuser.
rights=(unshare --user --map-root-user --net --mount)
if ! why=$(timeout -k 5 30 "${rights[@]}" "$self" --inside probe 2>&1); then
    echo "test-traffic-netns: a user namespace does not do: ${why//$'\n'/ }"
    [ "$(id -u)" -eq 0 ] || skip "no right to make a network namespace"
    rights=(unshare --net --mount)
    why=$(timeout -k 5 30 "${rights[@]}" "$self" --inside probe 2>&1) ||
        skip "no right to make a network namespace: ${why//$'\n'/ }"
fi

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
results=$scratch/results
: >"$results"

cargo test -p "$crate" --test netns --no-run --message-format=json >"$scratch/build.json"
tests=$(sed -n 's/.*"executable":"\([^"]*\/netns-[^"]*\)".*/\1/p' "$scratch/build.json")
if [ ! -x "$tests" ]; then
    echo "test-traffic-netns: FAILED: cargo names no test program: '$tests'" >&2
    exit 1
fi

failed=0
# A test that no group has would never run.
while IFS= read -r name; do
    [[ " ${groups[*]} " == *" ${name%%::*} "* ]] && continue
    echo "test-traffic-netns: FAILED: the test $name belongs to no group" >&2
    failed=1
done < <("$tests" --list --ignored | sed -n 's/: test$//p')

status=0
timeout -k 5 "$deadline" "${rights[@]}" "$self" --inside groups "$tests" "$results" "$scratch" ||
    status=$?
[ "$status" -eq 0 ] || failed=1
[ "$status" -ne 124 ] && [ "$status" -ne 137 ] ||
    echo "test-traffic-netns: FAILED: not done after $deadline s" >&2

line=
for group in "${groups[@]}"; do
    result=$(grep "^$group " "$results" | tail -n 1) || result="$group FAILED (no result)"
    case $result in *FAILED*) failed=1 ;; esac
    if [[ " ${required[*]-} " == *" $group "* && $result == "$group not run"* ]]; then
        echo "test-traffic-netns: FAILED: the group $group is required" >&2
        failed=1
    fi
    line="$line, $result"
done
[ "$failed" -eq 0 ] || echo "test-traffic-netns: FAILED" >&2
echo "test-traffic-netns: groups: ${line#, }"
exit "$failed"
