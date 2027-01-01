#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Plays fault scenarios out of the network cards of this machine and records them
# (docs/fault-scenarios.md, "Playing a scenario on the bench"). It does not judge a recording: that is
# for the bench check.
#
# Usage: tools/scenario-bench.sh DIR PORT_A PORT_B END_SYSTEM [ID...]
#   DIR          the folder made by `gen_scenario --traffic`
#   PORT_A       the port that sends to channel A of END_SYSTEM
#   PORT_B       the port that sends to its channel B
#   END_SYSTEM   the End System that records, as the agent names it
#   ID           a scenario of DIR (default: every one there)
#
# Needs softes664-scope (SCOPE_BIN names another than that of the PATH), the capture agent at its usual
# address and the installed traffic sender. END_SYSTEM is reserved once, for the whole run.
#
# A scenario is played once, also when it failed. Its folder DIR/ID then also holds
#   port-A.sent.txt, port-B.sent.txt                 the sender's record of each port
#   ID.bench-A.pcapng, ID.bench-B.pcapng             the recordings
#   ID.bench.capture.json, ID.bench.table.bin        the agent's note and the table
#   send.out, send.err, capture.out, capture.err     what the two programs printed
#
# Prints `ID: ok` or `ID: FAILED: WHY` for each scenario, then `played N, failed M`. Exit status: 0 all
# were played and none failed, 1 one failed, 2 nothing to play (wrong arguments, no prepared folder, no
# softes664-scope), 125 END_SYSTEM could not be reserved, 130 ended by a signal.
#
# A signal ends the run: the capture under way is stopped and its files are fetched. The sender puts its
# ports back then too, also when this script is killed.

# No `set -e`: in a function called behind `||` it does nothing, so each status that counts is asked for.
set -u

refuse() {
    echo "scenario-bench: $*" >&2
    exit 2
}

# The script starts itself with --reserved inside the reservation.
reserved=
if [ "${1-}" == --reserved ]; then
    reserved=yes
    shift
fi
if [ $# -lt 4 ] || [[ $1 == -* ]]; then
    refuse "usage: tools/scenario-bench.sh DIR PORT_A PORT_B END_SYSTEM [ID...]"
fi
dir=${1%/} port_a=$2 port_b=$3 end_system=$4
shift 4
scope=${SCOPE_BIN:-softes664-scope}
agent=unix:///run/softes664-scope/agent.sock
command -v "$scope" >/dev/null || refuse "no program $scope"

# From here on the arguments are the IDs.
if [ $# -eq 0 ]; then
    for version in "$dir"/*/version; do
        [ -f "$version" ] || refuse "no prepared scenario in $dir"
        id=${version%/version}
        set -- "$@" "${id##*/}"
    done
fi
for id in "$@"; do
    [[ -n $id && $id != */* && -f $dir/$id/version ]] || refuse "no prepared scenario $dir/$id"
done

if [ -z "$reserved" ]; then
    # "$BASH": $0 has no folder after `bash scenario-bench.sh`, and would be looked for in the PATH.
    exec "$scope" reserve --host "$agent" --end-system="$end_system" --why "the fault scenarios" -- \
        "$BASH" "$0" --reserved "$dir" "$port_a" "$port_b" "$end_system" "$@"
fi

# The folder of the scenario under way, the processes of its `send` and of its `capture` while that runs.
at='' sender='' recorder=''

# has_lines N START FILE PROCESS...: waits until N lines of FILE begin with START; fails when one of the
# processes is gone without them, and after 120 s.
has_lines() {
    local n=$1 start=$2 file=$3 found process turn
    shift 3
    for ((turn = 0; turn < 1200; turn++)); do
        found=$(grep -cs "^$start" "$file")
        [ "${found:-0}" -lt "$n" ] || return 0
        for process in "$@"; do
            kill -0 "$process" 2>/dev/null || return 1
        done
        sleep 0.1
    done
    return 1
}

# Starts `send` for the scenario under way and waits for its `ready`; fails when it is gone without it.
start_send() {
    local give_up=$((SECONDS + 30))
    while true; do
        "$scope" send --speed 100 \
            --file "$port_a" "$at/port-A.traffic.pcapng" "$at/port-A.sent.txt" \
            --file "$port_b" "$at/port-B.traffic.pcapng" "$at/port-B.sent.txt" \
            <"$at/in" >"$at/send.out" 2>"$at/send.err" 3>&- &
        sender=$!
        ! has_lines 1 'ready$' "$at/send.out" "$sender" || return 0
        # The sender serves one `send` at a time and is busy a moment longer than the last one ran.
        grep -qs "another sending is under way" "$at/send.err" || return 1
        [ "$SECONDS" -lt "$give_up" ] || return 1
        wait "$sender"
        sleep 0.5
    done
}

# ended NAME STATUS FILE...: how a program ended, with the last line of each FILE that has one.
ended() {
    local said="$1: status $2" file line
    shift 2
    for file in "$@"; do
        line=$(tail -n 1 "$file" 2>/dev/null)
        said+=${line:+: $line}
    done
    echo "$said"
}

# record ID: records the scenario under way and has it sent meanwhile; what went wrong goes into `why`.
record() {
    local status=0
    "$scope" capture --host "$agent" --end-system="$end_system" --channel A --channel B \
        --table "$at/table.bin" -o "$at/$1.bench" </dev/null >"$at/capture.out" 2>"$at/capture.err" 3>&- &
    recorder=$!
    if has_lines 1 'started ' "$at/capture.err" "$recorder"; then
        echo begin >&3
        if has_lines 2 'sent ' "$at/send.out" "$sender" "$recorder"; then
            # The last frame is on its way for a moment.
            sleep 1
        else
            why="not all was sent"
        fi
        kill -TERM "$recorder" 2>/dev/null || why+="${why:+; }capture ended by itself"
    else
        kill -TERM "$recorder" 2>/dev/null
        why="no \`started\` of capture"
    fi
    wait "$recorder" || status=$?
    recorder=
    [ "$status" -eq 0 ] || why+="${why:+; }$(ended capture "$status" "$at/capture.err")"
}

# play ID: plays a scenario and prints its line; fails when it failed.
play() {
    local why=
    at=$dir/$1
    if [ -e "$at/send.out" ]; then
        echo "$1: FAILED: played already"
        return 1
    fi
    # Open for reading too, so that no write to it waits or fails. No program that lasts gets it: once
    # this script is gone, `send` hears the end of its input and has everything put back.
    if ! mkfifo "$at/in" || ! exec 3<>"$at/in"; then
        echo "$1: FAILED: no pipe in $at"
        return 1
    fi
    if start_send; then
        record "$1"
        # Not before: putting the ports back cuts the links, which have to be up until the recording ends.
        echo end >&3
    else
        why="no \`ready\` of send"
    fi
    exec 3>&-
    wait "$sender" || why="$(ended send $? "$at/send.out" "$at/send.err")${why:+; $why}"
    rm -f "$at/in"
    echo "$1: ${why:+FAILED: }${why:-ok}"
    [ -z "$why" ]
}

# Ends the run on a signal, first the capture: `end` cuts the links. Then `wait` without a process id, which
# `sender` may not have yet.
stop() {
    trap '' INT TERM HUP
    if [ -n "$recorder" ]; then
        kill -TERM "$recorder" 2>/dev/null
        wait "$recorder"
    fi
    exec 3>&-
    wait
    [ -z "$at" ] || rm -f "$at/in"
    exit 130
}
trap stop INT TERM HUP

failed=0
for id in "$@"; do
    play "$id" || failed=$((failed + 1))
done
echo "played $#, failed $failed"
[ "$failed" -eq 0 ]
