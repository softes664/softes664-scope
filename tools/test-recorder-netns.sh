#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of the capture recorder on a real kernel, on a veth pair in a network namespace of its own
# (crates/softes664-capture-agent/tests/netns). Groups:
#   socket    the packet socket, its ring, rtnetlink, ethtool, signals
#   files     the loss count, the carrier and the settings in /sys, where the namespace may mount one
#   recording whole recordings in mode host, stand-ins answering for the card; the program itself
#             refused on what is no card; where the namespace may mount a /sys
#   refusal   packet steering not 0 that the recorder may not change; the superuser of the host only
#   change    packet steering set to 0; the superuser of the host only
# The kernel lets nobody else write the steering, not even root of a user namespace.
#
# A user namespace gives the rights, else the superuser's own (`unshare`). Everything made lies in
# the namespaces, which end with the processes in them; no interface, mount or setting of the host is
# touched.
#
# Usage: tools/test-recorder-netns.sh
#   REQUIRE_NETNS="GROUP ..."   the groups that have to run: one of them not run (another system, no
#                     right to make the namespace, no /sys, a program missing) is a failure. Without
#                     it such a group is only named.
# Exit status: 0 every group that ran passed (the last line names each group as run or not run),
# 1 a test failed, a required group did not run or a test belongs to no group, 2 usage.
#
# Needs Linux, cargo, and unshare, mount (util-linux), ip (iproute2) and timeout (coreutils).
# What it does not reach: a real card: its stamps, clock, registers and counters.
set -euo pipefail

# The longest time for the tests of one run, in seconds.
deadline=180
crate=softes664-capture-agent
groups=(socket files recording refusal change)
# filter_of GROUP: how the names of its tests begin.
filter_of() {
    case $1 in
    refusal | change) echo "steering::$1::" ;;
    *) echo "$1::" ;;
    esac
}

# Below, inside the namespace: `--inside STEP ...`, called by this script alone.

# make_pair: the interfaces of the tests, made here only where a test cannot make them itself.
make_pair() {
    ip link add cap0 type veth peer name cap1
}

# run_group GROUP: its tests; adds the group's line to $results.
run_group() {
    local out count
    out=$(mktemp "$scratch/out.XXXXXX")
    if ! "$tests" --ignored --test-threads=1 "$(filter_of "$1")" 2>&1 | tee "$out"; then
        echo "$1 FAILED" >>"$results"
        return 1
    fi
    count=$(sed -n 's/^test result: ok\. \([0-9][0-9]*\) passed.*/\1/p' "$out")
    if [ "${count:-0}" -eq 0 ]; then
        echo "test-recorder-netns: FAILED: no test of the group $1 ran" >&2
        echo "$1 FAILED" >>"$results"
        return 1
    fi
    echo "$1 run ($count tests)" >>"$results"
}

# not_run GROUP REASON
not_run() {
    echo "$1 not run ($2)" >>"$results"
}

# mount_sys: the /sys of this namespace over that of the host, in this mount namespace alone; the
# reason in $why where it cannot be.
mount_sys() {
    why=$(mount -t sysfs sysfs /sys 2>&1) && return 0
    why="no /sys of the namespace: ${why//$'\n'/ }"
    return 1
}

inside() {
    local step=$1 failed=0 why
    shift
    if [ "$(readlink /proc/self/ns/net)" = "$RECORDER_OUTSIDE_NETNS" ]; then
        echo "test-recorder-netns: still in the network namespace of the host" >&2
        exit 1
    fi
    case $step in
    probe)
        make_pair
        ;;
    groups)
        tests=$1 results=$2 scratch=$3
        run_group socket || failed=1
        if mount_sys; then
            run_group files || failed=1
            run_group recording || failed=1
        else
            not_run files "$why"
            not_run recording "$why"
        fi
        ;;
    steering)
        tests=$1 results=$2 scratch=$3
        if ! mount_sys; then
            not_run refusal "$why"
            not_run change "$why"
            exit 0
        fi
        run_group change || failed=1
        make_pair
        echo 1 >/sys/class/net/cap0/queues/rx-0/rps_cpus
        echo 32 >/sys/class/net/cap0/queues/rx-0/rps_flow_cnt
        if why=$(unshare --user --map-root-user true 2>&1); then
            unshare --user --map-root-user "$0" --inside refusal "$@" || failed=1
        else
            not_run refusal "no user namespace: ${why//$'\n'/ }"
        fi
        ;;
    refusal)
        tests=$1 results=$2 scratch=$3
        run_group refusal || failed=1
        ;;
    esac
    exit "$failed"
}

if [ "${1:-}" = --inside ]; then
    shift
    inside "$@"
fi
if [ $# -ne 0 ]; then
    echo "usage: tools/test-recorder-netns.sh" >&2
    exit 2
fi

read -r -a required <<<"${REQUIRE_NETNS:-}"
for group in ${required[@]+"${required[@]}"}; do
    if [[ " ${groups[*]} " != *" $group "* ]]; then
        echo "test-recorder-netns: REQUIRE_NETNS names no group: $group (there are: ${groups[*]})" >&2
        exit 2
    fi
done

# skip REASON: no group can run.
skip() {
    local line
    echo "test-recorder-netns: skipped: $1"
    line=$(printf ', %s not run' "${groups[@]}")
    if [ "${#required[@]}" -gt 0 ]; then
        echo "test-recorder-netns: FAILED: required and not run: ${required[*]}" >&2
        echo "test-recorder-netns: groups: ${line#, }"
        exit 1
    fi
    echo "test-recorder-netns: groups: ${line#, }"
    exit 0
}

[ "$(uname -s)" = Linux ] || skip "this is no Linux"
for program in unshare mount ip timeout; do
    command -v "$program" >/dev/null 2>&1 || skip "there is no $program"
done

root=$(cd "$(dirname "$0")/.." && pwd)
self=$root/tools/$(basename "$0")
cd "$root"
RECORDER_OUTSIDE_NETNS=$(readlink /proc/self/ns/net)
export RECORDER_OUTSIDE_NETNS

# The rights: a user namespace, or those of the superuser.
as_user=(unshare --user --map-root-user --net --mount)
as_root=(unshare --net --mount)
if why=$(timeout -k 5 30 "${as_user[@]}" "$self" --inside probe 2>&1); then
    rights=("${as_user[@]}")
    echo "test-recorder-netns: rights: a user namespace"
else
    echo "test-recorder-netns: a user namespace does not do: ${why//$'\n'/ }"
    [ "$(id -u)" -eq 0 ] || skip "no right to make a network namespace"
    if why=$(timeout -k 5 30 "${as_root[@]}" "$self" --inside probe 2>&1); then
        rights=("${as_root[@]}")
        echo "test-recorder-netns: rights: those of the superuser"
    else
        skip "no right to make a network namespace: ${why//$'\n'/ }"
    fi
fi

# is_superuser_of_the_host: root outside every user namespace, with CAP_NET_ADMIN (bit 12).
is_superuser_of_the_host() {
    local capabilities
    [ "$(id -u)" -eq 0 ] || return 1
    [ "$(tr -s ' ' </proc/self/uid_map)" = " 0 0 4294967295" ] || return 1
    capabilities=$(sed -n 's/^CapEff:[[:space:]]*//p' /proc/self/status)
    [ $((16#$capabilities >> 12 & 1)) -eq 1 ]
}

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
results=$scratch/results
: >"$results"

cargo test -p "$crate" --test netns --no-run --message-format=json >"$scratch/build.json"
tests=$(sed -n 's/.*"executable":"\([^"]*\/netns-[^"]*\)".*/\1/p' "$scratch/build.json")
if [ ! -x "$tests" ]; then
    echo "test-recorder-netns: FAILED: cargo names no test program: '$tests'" >&2
    exit 1
fi

failed=0
# A test that no group has would never run.
while IFS= read -r name; do
    for group in "${groups[@]}"; do
        [[ $name != "$(filter_of "$group")"* ]] || continue 2
    done
    echo "test-recorder-netns: FAILED: the test $name belongs to no group" >&2
    failed=1
done < <("$tests" --list --ignored | sed -n 's/: test$//p')
# run STEP RIGHTS...: the groups of STEP with these rights, under the deadline.
run() {
    local step=$1 status=0
    shift
    timeout -k 5 "$deadline" "$@" "$self" --inside "$step" "$tests" "$results" "$scratch" ||
        status=$?
    [ "$status" -eq 0 ] && return
    failed=1
    [ "$status" -ne 124 ] && [ "$status" -ne 137 ] ||
        echo "test-recorder-netns: FAILED: $step: not done after $deadline s" >&2
}
run groups "${rights[@]}"
if is_superuser_of_the_host; then
    run steering "${as_root[@]}"
else
    not_run refusal "needs the superuser of the host"
    not_run change "needs the superuser of the host"
fi

line=
for group in "${groups[@]}"; do
    result=$(grep "^$group " "$results" | tail -n 1) || result="$group FAILED (no result)"
    case $result in *FAILED*) failed=1 ;; esac
    if [[ " ${required[*]-} " == *" $group "* && $result == "$group not run"* ]]; then
        echo "test-recorder-netns: FAILED: the group $group is required" >&2
        failed=1
    fi
    line="$line, $result"
done
[ "$failed" -eq 0 ] || echo "test-recorder-netns: FAILED" >&2
echo "test-recorder-netns: groups: ${line#, }"
exit "$failed"
