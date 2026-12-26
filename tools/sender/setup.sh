#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Sets up the sender's two ports and clocks for txs, and gives them back.
#
# Usage (as root on the sender):
#   setup.sh start [--speed 10|100] [--shared] [--tx-stamps] A_IF B_IF TAI_OFFSET [OWNER]
#   setup.sh stop A_IF B_IF [OWNER]
#   setup.sh look A_IF B_IF
#   setup.sh free A_IF B_IF OWNER
#   setup.sh cut A_IF B_IF OWNER
#   setup.sh join A_IF B_IF TAI_OFFSET OWNER
# OWNER: a word of letters, digits, _, . and - that names who sets up (the run script's run).
# B_IF may be `-` in start, stop, look and free: one sending port, and no other is touched.
#
# start: a port with a single queue, as a recording by softes664-capture-agent leaves it, first gets
# all that its card has, and GRO and rxvlan on, as after power-on: mqprio needs two transmit queues.
# A line `queues of PORT: ...` on stderr says what it had and has. That restarts the port, so it
# comes before any clock is set or followed; a port with two queues or more keeps all three as they
# are. A port that cannot have two ends the start, before its first change where `look` tells it; so
# does one with a qdisc that somebody has set, which the set-up would replace.
# Then both ports 100 Mb/s full duplex without auto-negotiation, pause and EEE off, TX ring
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
# stops the two phc2sys, removes the qdiscs that start has set and no other, puts the byte queue
# limits, IPv6 and ARP back as they were, on the ports that start got to, starts chrony (after
# --shared: the service that ran). Safe to run twice and after a half-done start. A stop in which a
# step failed does the others, keeps the lock and what it could not put back, and exits 1: run it
# again.
# One stop at a time: another waits for it, at most 60 s, then exits 1. A stop leaves alone what has
# been set up since it was called. Speed, pause, EEE, ring sizes, and the queues, GRO and rxvlan
# that a port was given, stay as start set them.
#
# look: exit 0 when each port has two transmit queues or its card can have them, and no qdisc but
# those the kernel gives it itself or a set-up of this script; else 1 with the port and what is in
# the way. It changes nothing and needs no root.
#
# The options of start:
# --speed: the speed of both ports, Mb/s (100 without it).
# --shared: for a machine that others use too, whose clock must not jump. igb sets a card's clock to
# the system time, UTC, whenever it restarts the port (speed, pause, EEE, ring, switched off); a
# system clock steered from it then would go back by TAI_OFFSET seconds. So, after the last of these
# changes: the time service that runs (chrony or systemd-timesyncd, not chrony in any case) is
# stopped; a TAI offset of the kernel other than TAI_OFFSET is set to it; the cards' clocks are
# set to TAI, and compared with the system clock once more: 10 ms off or more and start fails
# before any phc2sys has started. The one that steers CLOCK_REALTIME never steps it (-S 0 -F 0),
# whatever A_IF's clock does later: it only slews, but by up to 10 %, and it leaves the system clock
# at the rate it gave it last. So start saves that rate (tick and frequency) before it steers, and
# stop and free write it back as soon as the phc2sys has ended, and look whether it is there. Start
# also drops what the kernel has yet to slew out for the time service, which would hold up the
# settling. stop puts the offset back and starts that service. Needs txs and clocks (tools/sender/)
# in PATH.
# --tx-stamps: hardware stamps of sent frames on, before the clocks are set; stop puts the setting
# back. txs then changes nothing on the port.
#
# While a set-up of start --shared stands, its OWNER may:
# free: stop both phc2sys, so that no clock follows another any more, and give the system clock its
# rate back; the rest stays.
# cut: take B_IF's link away: stop the phc2sys of its clock, then switch it off. A_IF, which steers
# the system clock, has no such command.
# join: give it back, also after the link was lost at the other end: B_IF on, wait for the link
# (15 s), its clock to TAI and compared as above, its phc2sys, wait until it has settled.
#
# Every command is a plain name looked up in PATH. Files: SCOPE_SYS_ROOT (default /sys) and
# SCOPE_RUN_DIR (default /run/scope-sender: the lock with the pid of its start and the OWNER, the
# lock of a running stop, pid, start time and log of each phc2sys, saved queue limits, quiet/PORT
# with IPv6 and ARP of each port as they were, qdisc/PORT for each port that start gives qdiscs,
# ended/OWNER of each stop; of --shared and --tx-stamps the service, the rate, the TAI offset and
# the stamps to put back).
# Exit codes: 0 done, 1 failed or refused, 2 wrong arguments, 3 start refused: set up already, or
# another start runs.
set -euo pipefail
# Numbers, ranges like [a-z] and the messages of programs are the same on every machine.
export LC_ALL=C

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
# How far a card's clock may be from TAI before a clock is steered from it or to it.
clock_near_ns=10000000
# The transmit queues that setup_port gives to the traffic classes, one to each.
queues_needed=2
speed=100
shared=
tx_stamps=
# What a signal does. The second line is for bash 5.2: when a command has two `$( )` and the signal
# comes during the first, it reads a trap as the inside of the second, up to a `)`, and without one
# loses it. Else the first line has ended the script before the second is read.
ending=$'exit 1\n)'

usage() {
    echo "usage: setup.sh start [--speed 10|100] [--shared] [--tx-stamps] A_IF B_IF TAI_OFFSET" \
        "[OWNER] | stop A_IF B_IF [OWNER] | look A_IF B_IF | free|cut A_IF B_IF OWNER |" \
        "join A_IF B_IF TAI_OFFSET OWNER" >&2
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

# started_at PID: its start time, which tells it from a later process with its number: the 22nd word
# of /proc/PID/stat (proc(5)); `ps` on a system without. Nothing when there is no such process.
started_at() {
    local line='' words=()
    if [ -r /proc/self/stat ]; then
        { read -r line <"/proc/$1/stat"; } 2>/dev/null || true
        # Behind the name, which may hold blanks and brackets.
        read -r -a words <<<"${line##*) }"
        echo "${words[19]:-}"
    else
        read -r -a words <<<"$(ps -p "$1" -o lstart= 2>/dev/null || true)"
        echo "${words[*]:-}"
    fi
}

# running NAME: prints the pid in the file NAME.pid of the run folder while that phc2sys still runs;
# false when it has ended, also when another process has its number now.
running() {
    local pid start
    read -r pid start 2>/dev/null <"$run_dir/$1.pid" || return 1
    [[ $pid =~ ^[0-9]+$ ]] && [ -n "$start" ] && [ "$(started_at "$pid")" == "$start" ] || return 1
    echo "$pid"
}

# kill_phc2sys NAME: ends the phc2sys of the file NAME.pid, if it still runs.
kill_phc2sys() {
    local signal pid i
    for signal in TERM KILL; do
        for ((i = 0; i < 50; i++)); do
            pid=$(running "$1") || break 2
            [ "$i" -gt 0 ] || kill "-$signal" "$pid" 2>/dev/null || true
            sleep 0.1
        done
    done
    rm -f "$run_dir/$1.pid"
}

# end_steering: ends the phc2sys that steers the system clock, then gives that clock the saved rate
# back. The file stays: only stop removes it. False when the clock does not have that rate then.
end_steering() {
    local tick frequency
    kill_phc2sys phc2sys-rt
    [ -f "$run_dir/rate" ] || return 0
    read -r tick frequency <"$run_dir/rate" || true
    if txs --set-clock-rate "$tick" "$frequency" &&
        [ "$(txs --clock-rate)" == "$tick $frequency" ]; then
        return 0
    fi
    say "could not put back the rate of the system clock ($tick $frequency)"
    return 1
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

# set_ipv6 PORT DISABLED: 0 or 1. Slashes, not dots: sysctl would split a port name that has a dot.
set_ipv6() { sysctl -q -w "net/ipv6/conf/$1/disable_ipv6=$2"; }

# make_quiet PORT: IPv6 off, the port on without ARP; both as they were are kept first.
make_quiet() {
    local ipv6 flags arp=on
    ipv6=$(sysctl -n "net/ipv6/conf/$1/disable_ipv6") || true
    flags=$(cat "$sys_root/class/net/$1/flags") || true
    if ! [[ "$ipv6 $flags" =~ ^[0-9]+\ 0x[0-9a-fA-F]+$ ]]; then
        say "cannot read IPv6 and ARP of $1"
        return 1
    fi
    # IFF_NOARP
    [ $((flags & 0x80)) -eq 0 ] || arp=off
    # As in stamps_on.
    save quiet.saved "$ipv6 $arp"
    mv "$run_dir/quiet.saved" "$run_dir/quiet/$1"
    set_ipv6 "$1" 1
    ip link set dev "$1" arp off up
}

# end_quiet: puts IPv6 and ARP back on the ports that make_quiet got to. A set-up without the folder
# is of a setup.sh that kept neither: both on, for each port.
end_quiet() {
    local status=0 saved port ipv6 arp
    if [ ! -d "$run_dir/quiet" ]; then
        for port in "${ports[@]}"; do
            set_ipv6 "$port" 0 || status=1
            ip link set dev "$port" arp on || status=1
        done
        return "$status"
    fi
    for saved in "$run_dir/quiet"/*; do
        [ -f "$saved" ] || continue
        port=${saved##*/}
        read -r ipv6 arp <"$saved" || true
        if set_ipv6 "$port" "$ipv6" && ip link set dev "$port" arp "$arp"; then
            rm -f "$saved"
        else
            say "could not put back IPv6 and ARP of $port"
            status=1
        fi
    done
    return "$status"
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
        runs "$pid" start || return 0
        sleep 0.1
    done
    kill -9 "$pid" 2>/dev/null || true
}

# Undoes the set-up, whoever made it; the lock is the caller's to remove.
undo() {
    local status=0 port saved file value
    if end_steering; then rm -f "$run_dir/rate"; else status=1; fi
    kill_phc2sys phc2sys-b
    for saved in "$run_dir/qdisc"/*; do
        [ -f "$saved" ] || continue
        port=${saved##*/}
        # Not there when start ended before it, or somebody has set another in its place since.
        if ! has_our_qdisc "$port" || tc qdisc del dev "$port" root; then
            rm -f "$saved"
        else
            say "could not remove the qdisc of $port"
            status=1
        fi
    done
    for saved in "$run_dir/bql"/*; do
        [ -f "$saved" ] || continue
        # A saved limit: the file's path on the first line, its old value on the second.
        { read -r file && read -r value; } <"$saved" || file=
        # igb may leave fewer queues when it opens the port: the files of the others are gone.
        if [ -n "$file" ] && [ -n "$value" ] &&
            { [ ! -e "$file" ] || echo "$value" >"$file"; }; then
            rm -f "$saved"
        else
            say "could not put back the byte queue limit saved in $saved"
            status=1
        fi
    done
    end_quiet || status=1
    undo_shared || status=1
    # Kept after any failure, and gone before the lock is: so a file found by a start or a stop is
    # always that of the set-up that has the lock.
    if [ "$status" -eq 0 ]; then
        rm -f "$run_dir/service"
        rm -rf "${run_dir:?}/quiet"
    fi
    return "$status"
}

# Puts back what --tx-stamps and --shared changed, the time service last; what fails stays saved.
undo_shared() {
    local status=0 saved tx rx service=chrony
    for saved in "$run_dir/stamps"/*; do
        [ -f "$saved" ] || continue
        read -r tx rx <"$saved" || true
        if hwstamp_ctl -i "${saved##*/}" -t "$tx" -r "$rx" >/dev/null; then
            rm -f "$saved"
        else
            say "could not put back the stamps of ${saved##*/}"
            status=1
        fi
    done
    if [ -f "$run_dir/tai" ]; then
        if txs --set-tai-offset "$(cat "$run_dir/tai")"; then
            rm -f "$run_dir/tai"
        else
            say "could not put back the kernel's TAI offset"
            status=1
        fi
    fi
    # Without the file: a start without --shared, which stops chrony; or a start killed before it
    # stopped any service, or a stop killed when all was put back: then the right one runs.
    if [ -f "$run_dir/service" ]; then
        service=$(cat "$run_dir/service")
    elif [ "$(time_service)" == systemd-timesyncd ]; then
        service=none
    fi
    if [ "$service" != none ] && ! systemctl start "$service"; then
        say "could not start $service"
        status=1
    fi
    return "$status"
}

# Prints the time service that runs, or none.
time_service() {
    local s
    for s in chrony chronyd systemd-timesyncd; do
        if systemctl is-active --quiet "$s"; then
            echo "$s"
            return 0
        fi
    done
    echo none
}

# save NAME TEXT: keeps TEXT in the run folder's file NAME, whole or not at all.
save() {
    printf '%s\n' "$2" >"$run_dir/$1.new"
    mv "$run_dir/$1.new" "$run_dir/$1"
}

# Turns the hardware stamps of the frames PORT sends on, keeping its receive filter.
stamps_on() {
    local set tx rx
    set=$(hwstamp_ctl -i "$1")
    tx=$(sed -n 's/^tx_type //p' <<<"$set") rx=$(sed -n 's/^rx_filter //p' <<<"$set")
    [ "$tx" != 1 ] || return 0
    if ! [[ "$tx $rx" =~ ^[0-9]+\ [0-9]+$ ]]; then
        say "cannot read the stamps of $1: $set"
        return 1
    fi
    mkdir -p "$run_dir/stamps"
    # Not through save: undo_shared takes every file of the folder for a port.
    save stamps.saved "$tx $rx"
    mv "$run_dir/stamps.saved" "$run_dir/stamps/$1"
    hwstamp_ctl -i "$1" -t 1 -r "$rx" >/dev/null
    set=$(hwstamp_ctl -i "$1")
    if ! grep -qx 'tx_type 1' <<<"$set"; then
        say "$1 refuses stamps of sent frames"
        return 1
    fi
}

# at_tai TAI PORT...: sets each port's clock, its rate free, to TAI, then looks at it once more.
at_tai() {
    local tai=$1 port name offset off
    shift
    for port in "$@"; do phc_ctl "$port" freq 0 set adj "$tai" >/dev/null; done
    for port in "$@"; do
        read -r name _ offset _ <<<"$(clocks -n 1 "$port")" || true
        if [ "$name" != "$port" ] || ! [[ $offset =~ ^-?[0-9]+$ ]]; then
            say "the clock of $port cannot be read; no clock is steered"
            return 1
        fi
        off=$((offset - tai * 1000000000))
        if [ "${off#-}" -ge "$clock_near_ns" ]; then
            say "the clock of $port is not at TAI ($off ns off); no clock is steered"
            return 1
        fi
    done
}

# Raises the byte queue limit of every TX queue of the port, saving the old values once (a start
# after a half-done one keeps the first saved values).
raise_bql() {
    local f n=0 saved old
    mkdir -p "$run_dir/bql"
    while IFS= read -r f; do
        saved=$run_dir/bql/$1.$n
        if [ ! -f "$saved" ]; then
            old=$(cat "$f")
            # As in stamps_on.
            save bql.saved "$f"$'\n'"$old"
            mv "$run_dir/bql.saved" "$saved"
        fi
        echo "$bql_min" >"$f"
        n=$((n + 1))
    done < <(bql_files "$1")
    if [ "$n" -eq 0 ]; then
        say "no TX queues of $1 under $sys_root/class/net"
        return 1
    fi
}

# queues_of PORT: the queues it has and the most its card can have. In `ethtool -l` the second block
# is the current one; igb has combined queues alone, each with a transmit queue. False when they
# cannot be read.
queues_of() {
    local both
    both=$(ethtool -l "$1" 2>/dev/null | awk '$1 == "Combined:" { if (!n++) most = $2; now = $2 }
        END { if (n == 2) print now, most }') || true
    [[ $both =~ ^[0-9]+\ [0-9]+$ ]] || return 1
    echo "$both"
}

# offloads_of PORT: its two receive offloads that a recording switches off, in words.
offloads_of() {
    ethtool -k "$1" 2>/dev/null | awk '$1 == "generic-receive-offload:" { gro = $2 }
        $1 == "rx-vlan-offload:" { vlan = $2 }
        END { printf "GRO %s, rxvlan %s", gro ? gro : "unknown", vlan ? vlan : "unknown" }' || true
}

# set_qdiscs PORT: kind and handle of each of its qdiscs that somebody has set, a line each; those
# the kernel gives a port itself have the handle 0. False when tc does not tell them.
set_qdiscs() {
    local all
    all=$(tc qdisc show dev "$1" 2>/dev/null) || return 1
    awk '$1 == "qdisc" && $3 != "0:" { print $2, $3 }' <<<"$all"
}

# has_our_qdisc PORT: whether the qdisc of setup_port is there, or tc does not tell.
has_our_qdisc() {
    local found
    found=$(set_qdiscs "$1") || return 0
    grep -qx 'mqprio 100:' <<<"$found"
}

# may_have_qdiscs PORT: whether nobody has set a qdisc on it but a start, which leaves its mark.
may_have_qdiscs() {
    local found
    [ ! -f "$run_dir/qdisc/$1" ] || return 0
    if ! found=$(set_qdiscs "$1"); then
        say "port $1: tc qdisc show dev $1 does not tell its qdiscs"
        return 1
    fi
    [ -n "$found" ] || return 0
    say "port $1 has a qdisc that somebody has set (${found%%$'\n'*}); a set-up would replace it"
    return 1
}

# too_few PORT NUMBER REASON: says that PORT cannot send.
too_few() {
    local s=s
    [ "$2" != 1 ] || s=
    say "port $1 has $2 transmit queue$s and needs $queues_needed to send: $3"
}

# can_send PORT: whether it has the transmit queues it needs, or its card can have them.
can_send() {
    local both now most
    if ! both=$(queues_of "$1"); then
        too_few "$1" "an unknown number of" "ethtool -l $1 does not tell them"
        return 1
    fi
    read -r now most <<<"$both"
    if [ "$now" -lt "$queues_needed" ] && [ "$most" -lt "$queues_needed" ]; then
        too_few "$1" "$now" "its card has no more"
        return 1
    fi
}

# give_queues PORT: gives a port with too few queues all of them and its receive offloads back. The
# offloads first: after a start that ended in between, the next one finds the one queue and does
# both.
give_queues() {
    local both now most had
    can_send "$1" || return 1
    both=$(queues_of "$1")
    read -r now most <<<"$both"
    [ "$now" -lt "$queues_needed" ] || return 0
    had="$now ($(offloads_of "$1"))"
    ethtool -K "$1" gro on rxvlan on || say "GRO and rxvlan of $1 cannot be switched on"
    if ! ethtool -L "$1" combined "$most"; then
        too_few "$1" "$now" "ethtool -L $1 combined $most was refused"
        return 1
    fi
    both=$(queues_of "$1") || both="an unknown number of"
    if ! [[ $both =~ ^[0-9] ]] || [ "${both% *}" -lt "$queues_needed" ]; then
        [[ ! $both =~ ^[0-9] ]] || both=${both% *}
        too_few "$1" "$both" "ethtool -L $1 combined $most was accepted, but it still has no more"
        return 1
    fi
    say "queues of $1: $had, as a recording leaves them; now ${both% *} ($(offloads_of "$1"))," \
        "which stays"
}

setup_port() {
    local port=$1
    give_queues "$port"
    ethtool -s "$port" speed "$speed" duplex full autoneg off
    ethtool -A "$port" autoneg off rx off tx off
    ethtool --set-eee "$port" eee off
    ethtool -G "$port" tx 4096
    raise_bql "$port"
    make_quiet "$port"
    # Priority 3 (TXS_PRIORITY in txs.c) to traffic class 0 = queue 0 with ETF; every other priority
    # to queue 1.
    mkdir -p "$run_dir/qdisc"
    : >"$run_dir/qdisc/$port"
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

start_phc2sys() {
    local name=$1 signalled=
    shift
    # A signal is put off until the pid is written: stop finds a phc2sys only by its pid file. A
    # SIGKILL in between leaves one that a stop does not find.
    trap 'signalled=1' HUP INT TERM
    nohup phc2sys "$@" </dev/null >"$run_dir/$name.log" 2>&1 &
    echo "$! $(started_at "$!")" >"$run_dir/$name.pid"
    # shellcheck disable=SC2064 # its text now
    trap "$ending" HUP INT TERM
    [ -z "$signalled" ] || exit 1
}

# start_phc2sys_b: B_IF's clock follows A_IF's, when there is a B_IF.
start_phc2sys_b() {
    [ "$b_if" == - ] || start_phc2sys phc2sys-b -m -s "$a_if" -c "$b_if" -O 0
}

wait_settled() {
    local deadline=$((SECONDS + settle_wait)) name names=(phc2sys-rt) all
    [ "$b_if" == - ] || names+=(phc2sys-b)
    while :; do
        for name in "${names[@]}"; do
            if ! running "$name" >/dev/null; then
                say "$name ended: $(tail -n 3 "$run_dir/$name.log" 2>/dev/null | tr '\n' ' ')"
                return 1
            fi
        done
        all=1
        for name in "${names[@]}"; do is_settled "$run_dir/$name.log" || all=; done
        [ -z "$all" ] || return 0
        if [ "$SECONDS" -ge "$deadline" ]; then
            for name in "${names[@]}"; do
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

# Whether every port can have the queues it needs and has no qdisc of others; names each that is not
# so.
do_look() {
    local port status=0
    for port in "${ports[@]}"; do
        can_send "$port" && may_have_qdiscs "$port" || status=1
    done
    return "$status"
}

# do_start TAI_OFFSET [OWNER]
do_start() {
    local tai=$1 owner=${2-unnamed} holder signalled='' port old
    local steer=()
    if [ "$tai" -eq 0 ]; then
        say "the kernel's TAI offset is 0, so CLOCK_TAI is not TAI; refused, nothing changed"
        exit 1
    fi
    do_look || exit 1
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
    mkdir -p "$run_dir/quiet"
    # shellcheck disable=SC2064 # its text now
    trap "$ending" HUP INT PIPE TERM
    [ -z "$signalled" ] || exit 1
    # Saved before anything changes: stop then knows which service is to run.
    if [ -n "$shared" ]; then
        old=$(time_service)
        save service "$old"
    fi
    for port in "${ports[@]}"; do setup_port "$port"; done
    if [ -z "$shared" ]; then
        systemctl stop chrony
    elif [ "$(cat "$run_dir/service")" != none ]; then
        systemctl stop "$(cat "$run_dir/service")"
    fi
    if [ -n "$tx_stamps" ]; then
        for port in "${ports[@]}"; do stamps_on "$port"; done
    fi
    if [ -n "$shared" ]; then
        old=$(txs --tai-offset)
        if [ "$old" != "$tai" ]; then
            save tai "$old"
            txs --set-tai-offset "$tai"
        fi
        # Read after the service has ended, which may change it. A first one still there wins.
        if [ ! -f "$run_dir/rate" ]; then
            old=$(txs --clock-rate)
            save rate "$old"
        fi
        txs --drop-slew
        at_tai "$tai" "${ports[@]}"
        steer=(-S 0.0 -F 0.0)
    fi
    start_phc2sys phc2sys-rt -m -s "$a_if" -c CLOCK_REALTIME -O "-$tai" ${steer[@]+"${steer[@]}"}
    start_phc2sys_b
    wait_settled
    trap - EXIT HUP INT PIPE TERM
    say "started; last offsets (ns): realtime $(last_offsets "$run_dir/phc2sys-rt.log" |
        tail -n 1)$([ "$b_if" == - ] ||
        echo ", $b_if $(last_offsets "$run_dir/phc2sys-b.log" | tail -n 1)")"
}

# owned OWNER: fails, with a message, unless the set-up there is OWNER's.
owned() {
    local holder
    holder=$(lock_holder lock)
    [ "${holder#* }" != "$1" ] || return 0
    say "nothing set up by $1; nothing changed"
    return 1
}

do_free() {
    local status=0
    owned "$1" || return 1
    end_steering || status=1
    kill_phc2sys phc2sys-b
    return "$status"
}

do_cut() {
    owned "$1" || return 1
    kill_phc2sys phc2sys-b
    ip link set dev "$b_if" down
}

# do_join TAI_OFFSET OWNER
do_join() {
    local i carrier=$sys_root/class/net/$b_if/carrier
    owned "$2" || return 1
    kill_phc2sys phc2sys-b
    ip link set dev "$b_if" up
    for ((i = 0; i < 150; i++)); do
        [ "$(cat "$carrier" 2>/dev/null)" != 1 ] || break
        sleep 0.1
    done
    if [ "$i" -eq 150 ]; then
        say "$b_if has no link after 15 s"
        return 1
    fi
    at_tai "$1" "$b_if" || return 1
    start_phc2sys_b
    trap - HUP INT TERM
    wait_settled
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
    # shellcheck disable=SC2064 # its text now
    trap "$ending" INT TERM
    # Without a set-up this stop takes its lock, which keeps a start out meanwhile; the folder says
    # that no port was got to.
    if [ -z "$holder" ] && take_lock lock unnamed; then
        holder=$(lock_holder lock)
        mkdir -p "$run_dir/quiet"
    fi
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

# take_ports A_IF B_IF: sets a_if, b_if and ports, the list of the sending ports.
take_ports() {
    valid_name "$1" || usage
    a_if=$1 b_if=$2 ports=("$1")
    [ "$2" != - ] || return 0
    if ! valid_name "$2" || [ "$1" == "$2" ]; then usage; fi
    ports+=("$2")
}

[ $# -ge 1 ] || usage
verb=$1
shift
if [ "$verb" == start ]; then
    while [[ ${1:-} == --* ]]; do
        case $1 in
        --speed)
            [[ ${2:-} =~ ^(10|100)$ ]] || usage
            speed=$2
            shift
            ;;
        --shared) shared=1 ;;
        --tx-stamps) tx_stamps=1 ;;
        *) usage ;;
        esac
        shift
    done
fi
[ $# -ge 2 ] || usage
take_ports "$1" "$2"
shift 2
case $verb in
start | join)
    [[ ${1:-} =~ ^[0-9]+$ ]] || usage
    tai=$1
    shift
    ;;
esac
if [ $# -gt 1 ]; then usage; fi
if [ $# -eq 1 ] && ! valid_name "$1"; then usage; fi
case $verb in
start)
    do_start "$tai" "$@"
    ;;
look)
    [ $# -eq 0 ] || usage
    do_look
    ;;
free | cut | join)
    [ $# -eq 1 ] || usage
    [ "$verb" == free ] || [ "$b_if" != - ] || usage
    case $verb in
    free) do_free "$1" ;;
    cut) do_cut "$1" ;;
    join) do_join "$tai" "$1" ;;
    esac
    ;;
stop)
    # The caller's connection may go away; what was set up is put back all the same.
    trap '' HUP PIPE
    if ! do_stop "$@"; then
        say "stop did not finish cleanly; run it again"
        exit 1
    fi
    ;;
*) usage ;;
esac
