#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Sets up the sender's two ports and clocks for txs, and gives them back.
#
# Usage (as root on the sender):
#   setup.sh start A_IF B_IF TAI_OFFSET [OWNER]
#   setup.sh stop A_IF B_IF [OWNER]
# OWNER: a word of letters, digits, _, . and - that names who sets up (the run script's run).
#
# start: both ports 100 Mb/s full duplex without auto-negotiation, pause and EEE off, TX ring
# 4096, byte queue limit raised, IPv6 and ARP off; mqprio maps socket priority 3 (txs's) to queue 0,
# which gets an ETF qdisc (offload, delta 500 us); chrony stopped; phc2sys steers CLOCK_REALTIME
# and B_IF's clock from A_IF's clock (TAI). It returns once the last 5 offsets of each phc2sys are
# under 1000 ns. TAI_OFFSET is CLOCK_TAI - CLOCK_REALTIME in seconds (txs --tai-offset); 0 means
# the kernel does not know it, and start refuses before touching anything. A start that fails or
# does not settle within SCOPE_SETTLE_WAIT seconds (default 30), or is ended by a signal, undoes
# what it did as stop does and exits 1. One set-up at a time: from its first step until it is undone
# without an error, a start holds a lock, and any other start exits 3 without changing anything. A
# start that was killed, or could not undo itself, leaves the lock for a stop. A start for an OWNER
# that has been stopped already exits 1 and changes nothing.
#
# stop: with OWNER, undoes nothing (exit 0) unless the set-up there is OWNER's; without, undoes any.
# With OWNER it also marks OWNER as stopped, for good: the start of a caller that has gone away may
# only now begin. So an OWNER sets up once, and each run needs a name of its own; the mark, an empty
# file, stops no other start, also none without OWNER, and goes with SCOPE_RUN_DIR at a reboot.
# It ends a start that still runs (its caller may be gone) and waits until it has undone itself;
# stops the two phc2sys, removes the qdiscs, puts the byte queue limits back, turns IPv6 and ARP
# back on, starts chrony. Safe to run twice and after a half-done start. A stop in which a step
# failed does the others, keeps the lock and what it could not put back, and exits 1: run it again.
# One stop at a time: another waits for it, at most 60 s, then exits 1. A stop leaves alone what has
# been set up since it was called. Speed, pause, EEE and ring sizes stay as start set them.
#
# Every command is a plain name looked up in PATH. Files: SCOPE_SYS_ROOT (default /sys) and
# SCOPE_RUN_DIR (default /run/scope-sender: the lock with the pid of its start and the OWNER, the
# lock of a running stop, phc2sys pids and logs, saved queue limits, ended/OWNER of each stop).
# Exit codes: 0 done, 1 failed or refused, 2 wrong arguments, 3 start refused: set up already, or
# another start runs.
set -euo pipefail

sys_root=${SCOPE_SYS_ROOT:-/sys}
run_dir=${SCOPE_RUN_DIR:-/run/scope-sender}
settle_wait=${SCOPE_SETTLE_WAIT:-30}
# More than a full TX ring of the largest frames (4096 x 1522 bytes), so the byte queue limit
# never holds back frames waiting in the ring for their launch time.
bql_min=6291456
settled_ns=1000
# TXS_ETF_DELTA_NS in txs.c must match, or its count of late frames is wrong. Under 1 ms: igb
# stamps one frame in flight; a longer delta leaves frames 1 ms apart unstamped.
etf_delta_ns=500000

usage() {
    echo "usage: setup.sh start A_IF B_IF TAI_OFFSET [OWNER] | setup.sh stop A_IF B_IF [OWNER]" >&2
    exit 2
}

# Never fails: the reader of stderr may be gone (a dropped ssh), and stop must go on without it.
say() { echo "setup.sh: $*" >&2 || true; }

# Prints the byte queue limit files (limit_min) of every TX queue of the port IF.
bql_files() {
    local f
    for f in "$sys_root/class/net/$1/queues"/tx-*/byte_queue_limits/limit_min; do
        [ -f "$f" ] && echo "$f"
    done
    return 0
}

# Kills the phc2sys whose pid is in the file NAME.pid of the run folder, if it still runs.
kill_phc2sys() {
    local file=$run_dir/$1.pid pid i
    [ -f "$file" ] || return 0
    pid=$(cat "$file")
    # Only a process that is still phc2sys: the pid may have been reused since.
    if [[ $pid =~ ^[0-9]+$ ]] && [[ $(ps -p "$pid" -o args= 2>/dev/null || true) == *phc2sys* ]]; then
        kill "$pid" 2>/dev/null || true
        for ((i = 0; i < 50; i++)); do
            kill -0 "$pid" 2>/dev/null || break
            sleep 0.1
        done
        if kill -0 "$pid" 2>/dev/null; then kill -9 "$pid" 2>/dev/null || true; fi
    fi
    rm -f "$file"
}

# take_lock LOCK OWNER: takes LOCK (`lock` is the set-up's) for this process; false when it is held.
# A hard link: it appears at once with its content, `PID OWNER`, and never over another.
take_lock() {
    local mine=$run_dir/$1.$$ status=0
    echo "$$ $2" >"$mine"
    ln "$mine" "$run_dir/$1" 2>/dev/null || status=1
    rm -f "$mine"
    return "$status"
}

# lock_holder LOCK: prints LOCK's content, nothing when no one holds it.
lock_holder() { cat "$run_dir/$1" 2>/dev/null || true; }

# runs PID VERB: true when PID is a running `setup.sh VERB`, not a program that has the pid now.
runs() {
    [[ $1 =~ ^[0-9]+$ ]] || return 1
    [[ $(ps -p "$1" -o args= 2>/dev/null || true) == *"setup.sh $2 "* ]]
}

# set_ipv6 PORT off|on. Slashes, not dots: sysctl would split a port name that has a dot.
set_ipv6() {
    local disable=0
    [ "$2" == on ] || disable=1
    sysctl -q -w "net/ipv6/conf/$1/disable_ipv6=$disable"
}

# mark_ended OWNER: marks OWNER as stopped; its start, should it come later, refuses.
mark_ended() { mkdir -p "$run_dir/ended" && : >"$run_dir/ended/$1"; }

# Removes stop.lock when the stop that holds it was killed. Only under the lock stop.stale: without
# it, two stops could both find the lock dead and one remove what the other has taken since.
clear_dead_stop() {
    local holder
    trap '' INT TERM
    if take_lock stop.stale stop; then
        holder=$(lock_holder stop.lock)
        if [ -n "$holder" ] && ! runs "${holder%% *}" stop; then rm -f "$run_dir/stop.lock"; fi
        rm -f "$run_dir/stop.stale"
    fi
    trap - INT TERM
}

# Takes stop.lock, the lock of the one stop that runs; false when another still has it after 60 s
# (a stop waits up to 30 s for a start and 10 s for the phc2sys).
take_stop_lock() {
    local holder i
    for ((i = 0; i < 600; i++)); do
        if take_lock stop.lock stop; then return 0; fi
        holder=$(lock_holder stop.lock)
        if [ -z "$holder" ]; then
            : # given back just now
        elif ! runs "${holder%% *}" stop; then
            clear_dead_stop
        elif [ "$i" -eq 0 ]; then
            say "another stop runs (pid ${holder%% *}); waiting for it"
        fi
        sleep 0.1
    done
    say "another stop (pid ${holder%% *}) still has $run_dir/stop.lock; nothing changed"
    return 1
}

# end_start PID: ends the start PID if it still runs: TERM makes it undo itself; KILL when it has
# not ended after 30 s.
end_start() {
    local pid=$1 i
    runs "$pid" start || return 0
    say "a start still runs (pid $pid); ending it first"
    kill "$pid" 2>/dev/null || true
    for ((i = 0; i < 300; i++)); do
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.1
    done
    if kill -0 "$pid" 2>/dev/null; then kill -9 "$pid" 2>/dev/null || true; fi
}

# Undoes the set-up, whoever made it; the lock is the caller's to remove.
undo() {
    local status=0 port saved file value
    kill_phc2sys phc2sys-rt
    kill_phc2sys phc2sys-b
    for port in "$a_if" "$b_if"; do
        # Fails when no qdisc was added (stop twice, a half-done start): nothing to undo then.
        tc qdisc del dev "$port" root 2>/dev/null || true
    done
    for saved in "$run_dir/bql"/*; do
        [ -f "$saved" ] || continue
        # A saved limit: the file's path on the first line, its old value on the second.
        { read -r file && read -r value; } <"$saved" || file=
        if [ -n "$file" ] && echo "$value" >"$file"; then
            rm -f "$saved"
        else
            say "could not put back the byte queue limit saved in $saved"
            status=1
        fi
    done
    for port in "$a_if" "$b_if"; do
        set_ipv6 "$port" on || status=1
        ip link set dev "$port" arp on || status=1
    done
    systemctl start chrony || status=1
    return "$status"
}

# Raises the byte queue limit of every TX queue of the port, saving the old values once (a start
# after a half-done one keeps the first saved values).
raise_bql() {
    local f n=0 saved
    mkdir -p "$run_dir/bql"
    while IFS= read -r f; do
        saved=$run_dir/bql/$1.$n
        [ -f "$saved" ] || printf '%s\n%s\n' "$f" "$(cat "$f")" >"$saved"
        echo "$bql_min" >"$f"
        n=$((n + 1))
    done < <(bql_files "$1")
    if [ "$n" -eq 0 ]; then
        say "no TX queues of $1 under $sys_root/class/net"
        return 1
    fi
}

setup_port() {
    local port=$1
    ethtool -s "$port" speed 100 duplex full autoneg off
    ethtool -A "$port" autoneg off rx off tx off
    ethtool --set-eee "$port" eee off
    ethtool -G "$port" tx 4096
    raise_bql "$port"
    set_ipv6 "$port" off
    ip link set dev "$port" arp off up
    # Priority 3 (TXS_PRIORITY in txs.c) to traffic class 0 = queue 0 with ETF; every other priority
    # to queue 1.
    tc qdisc replace dev "$port" parent root handle 100 mqprio num_tc 2 \
        map 1 1 1 0 1 1 1 1 1 1 1 1 1 1 1 1 queues 1@0 1@1 hw 0
    tc qdisc replace dev "$port" parent 100:1 etf clockid CLOCK_TAI delta "$etf_delta_ns" offload
}

# Prints the last 5 offsets of a phc2sys log, one per line.
last_offsets() {
    awk '{ for (i = 1; i < NF; i++) if ($i == "offset") print $(i + 1) }' "$1" | tail -n 5
}

# True when the log has 5 offsets and each is under settled_ns.
is_settled() {
    local v n=0
    [ -f "$1" ] || return 1
    while IFS= read -r v; do
        [[ $v =~ ^[-+]?[0-9]+$ ]] || return 1
        v=${v#[-+]}
        [ "$v" -lt "$settled_ns" ] || return 1
        n=$((n + 1))
    done < <(last_offsets "$1")
    [ "$n" -eq 5 ]
}

is_running() {
    local pid
    pid=$(cat "$run_dir/$1.pid" 2>/dev/null) || return 1
    kill -0 "$pid" 2>/dev/null
}

start_phc2sys() {
    local name=$1 signalled=
    shift
    # A signal is put off until the pid is written: stop finds a phc2sys only by its pid file.
    trap 'signalled=1' HUP INT TERM
    nohup phc2sys "$@" </dev/null >"$run_dir/$name.log" 2>&1 &
    echo "$!" >"$run_dir/$name.pid"
    trap 'exit 1' HUP INT TERM
    [ -z "$signalled" ] || exit 1
}

wait_settled() {
    local deadline=$((SECONDS + settle_wait)) name
    while :; do
        for name in phc2sys-rt phc2sys-b; do
            if ! is_running "$name"; then
                say "$name ended: $(tail -n 3 "$run_dir/$name.log" 2>/dev/null | tr '\n' ' ')"
                return 1
            fi
        done
        if is_settled "$run_dir/phc2sys-rt.log" && is_settled "$run_dir/phc2sys-b.log"; then
            return 0
        fi
        if [ "$SECONDS" -ge "$deadline" ]; then
            for name in phc2sys-rt phc2sys-b; do
                say "$name not settled within $settle_wait s, last offsets (ns):" \
                    "$(last_offsets "$run_dir/$name.log" | tr '\n' ' ')"
            done
            return 1
        fi
        sleep 0.2
    done
}

# The EXIT trap of a start that does not get to its end.
start_failed() {
    trap - EXIT
    trap '' HUP INT PIPE TERM
    say "start failed; undoing it"
    if undo; then
        rm -f "$run_dir/lock"
    else
        say "it could not all be undone; run stop"
    fi
    exit 1
}

# do_start TAI_OFFSET [OWNER]
do_start() {
    local tai=$1 owner=${2-unnamed} holder signalled=
    if [ "$tai" -eq 0 ]; then
        say "the kernel's TAI offset is 0, so CLOCK_TAI is not TAI; refused, nothing changed"
        exit 1
    fi
    mkdir -p "$run_dir"
    # A signal is put off until it is known whose the set-up is: only its own start undoes it.
    trap 'signalled=1' HUP INT PIPE TERM
    if ! take_lock lock "$owner"; then
        holder=$(lock_holder lock)
        if [ -z "$holder" ]; then
            say "cannot take the lock $run_dir/lock; nothing changed"
            exit 1
        fi
        say "already started by ${holder#* } (pid ${holder%% *}), or left half-done; stop it first"
        exit 3
    fi
    # Looked for only under the lock: a stop marks first and then looks at the lock, so either this
    # start sees the mark or that stop sees the lock.
    if [ $# -gt 1 ] && [ -e "$run_dir/ended/$owner" ]; then
        rm -f "$run_dir/lock"
        say "$owner has been stopped already; refused, nothing changed"
        exit 1
    fi
    trap start_failed EXIT
    trap 'exit 1' HUP INT PIPE TERM
    [ -z "$signalled" ] || exit 1
    setup_port "$a_if"
    setup_port "$b_if"
    systemctl stop chrony
    start_phc2sys phc2sys-rt -m -s "$a_if" -c CLOCK_REALTIME -O "-$tai"
    start_phc2sys phc2sys-b -m -s "$a_if" -c "$b_if" -O 0
    wait_settled
    trap - EXIT HUP INT PIPE TERM
    say "started; last offsets (ns): realtime $(last_offsets "$run_dir/phc2sys-rt.log" |
        tail -n 1), $b_if $(last_offsets "$run_dir/phc2sys-b.log" | tail -n 1)"
}

# do_stop [OWNER]
do_stop() {
    local holder status=0
    # Before the look at the lock (do_start says why).
    if [ $# -gt 0 ] && ! mark_ended "$1"; then
        say "could not mark $1 as stopped in $run_dir/ended: its start may still come"
        status=1
    fi
    # Read before waiting for another stop: only the set-up there now is this stop's to undo.
    holder=$(lock_holder lock)
    if [ $# -gt 0 ] && [ "${holder#* }" != "$1" ]; then
        say "nothing set up by $1${holder:+; the set-up of ${holder#* } is left alone}"
        return "$status"
    fi
    mkdir -p "$run_dir" && take_stop_lock || return 1
    trap 'rm -f "$run_dir/stop.lock"' EXIT
    trap 'exit 1' INT TERM
    # Without a set-up this stop takes its lock, which keeps a start out meanwhile.
    if [ -z "$holder" ] && take_lock lock unnamed; then holder=$(lock_holder lock); fi
    end_start "${holder%% *}"
    # Gone when its start or another stop has undone it; another start may have taken it since.
    if [ -n "$holder" ] && [ "$(lock_holder lock)" == "$holder" ]; then
        if undo; then rm -f "$run_dir/lock"; else status=1; fi
    fi
    [ "$status" -ne 0 ] || say "stopped"
    return "$status"
}

# A port or an OWNER. tools/scenario-bench.sh checks its ports by the same rule.
valid_name() { [[ $1 =~ ^[A-Za-z0-9_][A-Za-z0-9_.-]*$ ]]; }

[ $# -ge 1 ] || usage
case $1 in
start)
    [ $# -eq 4 ] || [ $# -eq 5 ] || usage
    for name in "$2" "$3" "${@:5}"; do valid_name "$name" || usage; done
    [[ $4 =~ ^[0-9]+$ ]] || usage
    a_if=$2 b_if=$3
    do_start "$4" "${@:5}"
    ;;
stop)
    [ $# -eq 3 ] || [ $# -eq 4 ] || usage
    for name in "${@:2}"; do valid_name "$name" || usage; done
    a_if=$2 b_if=$3
    # The caller's connection may go away; what was set up is put back all the same.
    trap '' HUP PIPE
    if ! do_stop "${@:4}"; then
        say "stop did not finish cleanly; run it again"
        exit 1
    fi
    ;;
*) usage ;;
esac
