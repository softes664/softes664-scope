#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Checks network cards for the capture recorder (docs/capture-recorder.md): frames sent at known
# times are recorded and compared, and the line of each card model for the recorder's configuration
# file is written from the largest error seen. One Linux machine holds sender (tools/sender/) and
# receiver; a person types the sudo password at the start of a command and moves cables between two.
#
# On the machine that builds:
#   tools/card-check.sh pack DIR [PORTS]   puts all programs and the ports file PORTS (default
#       bench/card-check.toml, form: bench/card-check.example.toml) into the new folder DIR, with
#       their SHA-256. Copy DIR to the machine with the cards.
#
# On the machine with the cards, in DIR, as an ordinary user who may use sudo, inside tmux or
# screen (the checks take hours; a lost connection then ends nothing). This is the way to start:
#   ./card-check.sh [OPTIONS] first [HOURS]   the rate of the cards' clocks over HOURS (3, or more),
#       then state 1 of the cables, in one go: 4 h 30 min with nobody there. A wrong cable is told
#       in the first minutes.
# Then, after the cables were moved as it says:
#   ./card-check.sh [OPTIONS] 2            a state of the cables: 1, 2 or 3, as in the ports file
#   ./card-check.sh [OPTIONS] conf FILE    the configuration file from all states; no password
# Besides:
#   ./card-check.sh [OPTIONS] rate HOURS   the rate alone; state 1 is then the command `1`
#   ./card-check.sh [--data DIR] [--keep] agent   the capture agent of the pack, with its
#       recorder and configuration file, before they are installed: about 15 min, on the cables of
#       state 1. It captures at 100 and at 10 Mb/s and once more until the link is cut; recordings
#       and pcaps are compared, and what the viewer counts in them. The installed agent only holds
#       the reservation. No result of a state or of the rate is needed or changed. Everything is
#       made anew each time.
#   ./card-check.sh [OPTIONS] restore      puts back what a killed run left
# Options:
#   --data DIR   the folder of results and schedules (default ~/card-check; 6 GB for the state
#                of the single cases, 2 GB for another, as long as it runs): a new or an empty
#                one, or one of this check, and one in which nobody else may write, as the folder
#                of this script
#   --again      a state from its first run, also where runs are kept; `first`: the rate too. The
#                results of before stay beside the new ones (state-1.1), and are back in their place
#                when the command ends before a new run has passed
#   --keep       removes nothing (see below), neither now nor at a later command what this one made
#
# At the end of every command the large files of each run that has passed are removed, also in the
# results put aside: recordings, pcaps and the sender's logs of the long run. The verdict, the
# figures, the logs and SHA256SUMS, made before that, stay: the line, `conf` and a later command
# need no more. The schedules of a state that has passed are removed too, their SHA-256 are in its
# schedules.sha256; the pack makes them again. A run that failed keeps all its files until you
# remove its folder.
#
# The first line says how long it takes, the last ones whether it passed, what comes next and how
# much the results take on the disk.
#
# A state that failed is started again with the same command: the runs that passed are kept while
# programs and ports file are the same, all but the probe of the cables, and no other state has to
# be repeated. The rate counts longer: until the program that reads the clocks, the one that judges
# the readings, the way they are taken, the kernel, or a port of rate_ports or its card changes. A
# new one takes the place of the one before only when it has passed. After another measurement of
# the rate the line of a state alone is made again, by the command of that state, and `conf` leaves
# the state out until then.
#
# The line of a card has the largest error of all runs of its state that passed, those of the
# results beside it (state-1.1) too. It is a measured value and no bound: in the repeats with it an
# error up to 2000 ns above it counts as steady, and the line gets that error.
#
# `first` keeps in the same way what has passed: the rate too, unless HOURS is more than it was
# measured over; then it is measured anew. Only the hours count in which the system clock was
# synchronised and not set. With fewer than HOURS (3 at least) the rate is kept and used, but the
# command ends with 1. If the rate fails, the runs of state 1 are made all the
# same, with a provisional value in the recorder's file, and only the line waits for the next
# `first`.
#
# The root part runs copies of the programs in a folder of root's, checked against their SHA-256,
# inside `softes664-scope reserve --all` of the installed capture agent. It touches the ports of the
# state only, and refuses one with an address, a route (IPv4 or IPv6, in any table), virtual
# functions in use or another driver than igb, and a sending one with a qdisc that somebody has set.
# The commands of the ports file that cut and close the link of a cable run as root. A port on which
# another program has a packet socket, as for a recording, is refused as well. In the folder of the
# results only what the check has made there gets the calling user as its owner; there and in the
# pack nobody else may write, or nothing starts. The time service is stopped in a state and the
# system clock follows a sending card meanwhile, without a step. At
# every end (passed, failed, a signal, the reservation or the terminal lost) all processes are
# stopped and all is put back, the rate of the system clock too, but: speed, pause, EEE and ring of
# the sending ports; queues and receive offloads of the recording ports, which the recorder changes;
# and those of a sending port that had recorded before, which gets them back, as after power-on, to
# send (`queues of PORT` in the summary has the values before and after); the hardware stamps of
# the recording ports, which the recorder leaves on for all frames; and the rate of the ports'
# clocks, which is 0 afterwards. Only SIGKILL of the process that does the work leaves things as
# they are: the next command, or `restore`, puts them back, and ends the programs of that run alone.
# After Ctrl-C the command that runs is let end first. A lost reservation is seen after about 10 s,
# or within a minute when the agent does not answer; until all is put back, as a rule half a minute
# more, the agent may give a port to somebody else, whose recording then ends with an error.
#
# Needs: ethtool, iproute2, linuxptp, a C compiler, perl, procps, findutils, util-linux, systemd
# with chrony or systemd-timesyncd, and the agent running. SCOPE_* variables are for
# tools/test-card-check.sh.
# Exit status: 0 passed, 1 failed, 2 wrong use, 3 refused, nothing was changed.
set -euo pipefail
# awk reads and writes numbers by the locale: with a comma in it, mawk takes 1.5 for 1.
export LC_ALL=C
# Nobody else may write in what this makes, which root runs or writes to.
umask 022

here=$(cd "$(dirname "$0")" && pwd)
config=$here/ports.toml
data=${HOME:-}/card-check
again='' keep_all='' sudo_keeper=''
PATH=$PATH:/usr/sbin:/sbin
# shellcheck source=tools/card-check/common.sh
. "$here/card-check/common.sh"

usage() {
    echo "usage: card-check.sh pack DIR [PORTS]" >&2
    echo "       card-check.sh [--data DIR] [--again] [--keep]" \
        "(first [HOURS] | rate HOURS | 1 | 2 | 3 | conf FILE | restore)" >&2
    echo "       card-check.sh [--data DIR] [--keep] agent" >&2
    exit 2
}

refuse() {
    echo "REFUSED: $1. Nothing was changed."
    exit 3
}

# What the root part begins with: copies of the listed programs in a new folder of root's, checked.
# shellcheck disable=SC2016 # expanded by root's shell
root_boot='
set -eu
umask 022
from=$1 list=$2 base=${SCOPE_CARD_CHECK_HOME:-/var/lib/card-check}
shift 2
mkdir -p "$base"
to=$(mktemp -d "$base/run.XXXXXX")
trap "rm -rf \"${to:?}\"" EXIT
chmod 755 "$to"
cp "$from/SHA256SUMS" "$to/SHA256SUMS"
echo "$list  $to/SHA256SUMS" | sha256sum -c --quiet -
while read -r _ name; do
    case $name in /* | *..*) exit 1 ;; esac
    mkdir -p "$to/$(dirname "$name")"
    cp "$from/$name" "$to/$name"
done <"$to/SHA256SUMS"
cd "$to"
sha256sum -c --quiet SHA256SUMS
cd /
trap - EXIT
exec bash "$to/card-check/root.sh" "$@"
'

pack() {
    local to=$1 ports=${2:-$here/../bench/card-check.toml} root program built file
    root=$(cd "$here/.." && pwd)
    if [ ! -f "$ports" ]; then
        echo "no ports file $ports; its form is in bench/card-check.example.toml" >&2
        exit 1
    fi
    if [ -e "$to" ]; then
        echo "$to exists already" >&2
        exit 1
    fi
    mkdir -p "$to/bin" "$to/sender" "$to/card-check"
    for program in softes664-scope softes664-capture-agent card_check gen_scenario; do
        built=$("$root/tools/build-agent.sh" "$program")
        cp "$built" "$to/bin/$program"
    done
    cp "$here/card-check.sh" "$to/"
    cp "$here/card-check/"*.sh "$to/card-check/"
    for file in txs.c clocks.c sch.c sch.h setup.sh card-check.toml; do
        cp "$here/sender/$file" "$to/sender/"
    done
    cp "$root/packaging/capture-recorder.conf" "$to/"
    cp "$ports" "$to/ports.toml"
    chmod 755 "$to/bin/"* "$to/card-check.sh"
    (cd "$to" && find . -type f ! -name SHA256SUMS | sed 's|^\./||' | sort | xargs sha256sum) \
        >"$to.sums"
    mv "$to.sums" "$to/SHA256SUMS"
    echo "packed: $to"
}

# write_conf FILE: the lines of all states that passed; the larger number when a model was in two.
write_conf() {
    local state states=() missing='' old=''
    for state in 1 2 3; do
        [ -n "$(key "state_$state")" ] || continue
        if [ -f "$data/state-$state/passed" ] && ! line_current "$data/state-$state"; then
            old="$old $state"
        elif [ -f "$data/state-$state/passed" ]; then
            states+=("$data/state-$state/line/state.conf")
        else
            missing="$missing $state"
        fi
    done
    if [ -n "$old" ]; then
        echo "The rate of the clocks was measured again after these states had passed, or is no" \
            "longer there: give the command of each once more, it makes the line anew:$old"
    fi
    if [ "${#states[@]}" -eq 0 ]; then
        echo "FAILED: no state has passed in $data${old:+ with the present rate}."
        exit 1
    fi
    # The later evidence of a model wins: the files come in the order of the states.
    awk '{
        for (i = 1; i <= NF; i++) {
            at = index($i, "=")
            v[substr($i, 1, at - 1)] = substr($i, at + 1)
        }
        id = v["card"]
        if (!(id in stamp)) order[++n] = id
        if (v["stamp_acc_ns"] + 0 >= stamp[id] + 0) stamp[id] = v["stamp_acc_ns"]
        if (v["timebase_ppb"] + 0 >= rate[id] + 0) rate[id] = v["timebase_ppb"]
        evidence[id] = v["evidence"]
    } END {
        for (i = 1; i <= n; i++) {
            id = order[i]
            printf "card=%s mode=adapter stamp_acc_ns=%s timebase_ppb=%s evidence=%s\n",
                id, stamp[id], rate[id], evidence[id]
        }
    }' "${states[@]}" >"$1"
    cat "$1"
    if [ -n "$missing$old" ]; then
        echo "Written to $1, but NOT whole: state$missing$old has not passed."
        exit 1
    fi
    echo "Done: $1 holds the lines of all cards of all states."
}

# first_line WHAT ARG: how long it takes.
first_line() {
    local left folder
    case $1 in
    first)
        if [ -n "$again" ]; then
            # As if nothing had been measured yet.
            left=$(data=/nowhere && time_first "$2")
        else
            left=$(time_first "$2")
        fi
        if [ -z "$again" ] && rate_passed "$2"; then
            echo "State 1; the rate of the clocks is measured: this takes about" \
                "$(in_words "$left"); nothing to do meanwhile."
        else
            echo "The rate of the clocks and state 1: this takes about $(in_words "$left")." \
                "Stay until it says that the cables are right; nothing to do after that."
        fi
        ;;
    rate)
        left=$(in_words $(($2 * 3600 + 900)))
        echo "The rate of the clocks: this takes $left; nothing to do meanwhile."
        ;;
    agent)
        left=$(time_left agent /nowhere)
        echo "The new agent: this takes about $(in_words "$left"); nothing to do meanwhile." \
            "It needs the cables of state 1: $(cables_of 1). Ctrl-C ends it and puts everything" \
            "back, within a minute or two."
        ;;
    restore) echo "Putting back what a killed run left: this takes 1 min." ;;
    state)
        folder=$(state_folder "$2")
        [ -z "$again" ] || folder=/nowhere
        left=$(time_left "$2" "$folder")
        echo "State $2: this takes about $(in_words "$left"); nothing to do meanwhile."
        ;;
    esac
}

# cables_of N: the cables of state N in words.
cables_of() {
    local cable text=''
    for cable in $(key "state_$1"); do text="${text:+$text, }${cable%%>*} in ${cable#*>}"; done
    echo "$text"
}

# shared_folder PATH: names the folder at PATH, or one above it, in which others than root and the
# calling user may write: they could exchange what root writes or runs there. Nothing without one. A
# user's own group, which is called like the user, has nobody else in it; and in a folder with the
# sticky bit, as /tmp, nobody touches a folder of another user.
shared_folder() {
    local at=$1 sticky=() group=()
    [ "$(id -gn)" != "$(id -un)" ] || group=(! -group "$(id -g)")
    while [ ! -d "$at" ]; do at=$(dirname "$at") sticky=(! -perm -1000); done
    at=$(cd "$at" && pwd -P) || return 0
    while :; do
        if [ -n "$(find "$at" -prune \( ! -user 0 ! -user "$EUID" -o \
            \( -perm -002 -o -perm -020 ${group[@]+"${group[@]}"} \) \
            ${sticky[@]+"${sticky[@]}"} \) -print)" ]; then
            echo "$at"
            return 0
        fi
        [ "$at" != / ] || return 0
        at=$(dirname "$at") sticky=(! -perm -1000)
    done
}

# shared_file PATH...: names the first file or folder, from each PATH down, that others than root
# and the calling user may write, by the rule of shared_folder, or that is a link. Nothing without
# one.
shared_file() {
    local group=()
    [ "$(id -gn)" != "$(id -un)" ] || group=(! -group "$(id -g)")
    find "$@" \( -type l -o ! -user 0 ! -user "$EUID" -o -perm -002 -o \
        -perm -020 ${group[@]+"${group[@]}"} \) -print 2>/dev/null | sed -n 1p || true
}

# no_shared_file WHAT PATH...: refuses when there is one.
no_shared_file() {
    local what=$1 found
    shift
    found=$(shared_file "$@")
    [ -n "$found" ] || return 0
    [ ! -L "$found" ] || refuse "$found is a link, in $what"
    refuse "others may write $found, in $what: look at it, then take that right away"
}

check_machine() {
    local program missing='' shared
    [ "$(id -u)" -ne 0 ] || refuse "start this as an ordinary user; it asks for the sudo password"
    [ "$(uname -s) $(uname -m)" == "Linux x86_64" ] || refuse "this runs on Linux, x86_64, only"
    for program in awk cc chown ethtool find flock hwstamp_ctl ip perl pgrep phc2sys phc_ctl ps \
        setpriv sha256sum softes664-scope sudo sysctl systemctl tc timedatectl timeout; do
        command -v "$program" >/dev/null || missing="$missing $program"
    done
    [ -z "$missing" ] || refuse "missing programs:$missing"
    (cd "$here" && sha256sum -c --quiet SHA256SUMS >/dev/null 2>&1) ||
        refuse "the files in $here are not those that were packed (sha256sum -c SHA256SUMS)"
    shared=$(shared_folder "$here")
    [ -z "$shared" ] || refuse "others may write in $shared, so in the programs that root is to\
 run"
    no_shared_file "the programs that root is to run" "$here/SHA256SUMS" "$here/card-check.sh" \
        "$here/ports.toml" "$here/capture-recorder.conf" "$here"/{bin,sender,card-check}
}

# check_data: the folder of the results is a new one, an empty one of the calling user, or one of
# this check, which has its mark, or the log of a run from before there was one; and the check's
# own folders in it are no links. Nobody else may write there, since root does: neither in the
# folder nor in what the check has made there and goes on with.
check_data() {
    local name file own='' shared made=()
    shared=$(shared_folder "$data")
    [ -z "$shared" ] || refuse "others may write in $shared, so in the results, which root writes:\
 take that right away, or give --data a folder of yours alone"
    [ -e "$data" ] || return 0
    if [ ! -d "$data" ] || [ ! -O "$data" ]; then refuse "$data is no folder of yours"; fi
    for file in "$data/.card-check" "$data"/logs/c[0-9]*/commands.txt; do
        [ ! -f "$file" ] || own=1
    done
    [ -n "$own" ] || [ -z "$(ls -A "$data")" ] ||
        refuse "$data has files of others: give --data a new folder, or one of this check"
    for name in logs schedules rate rate.new agent state-1 state-2 state-3 last-line .card-check; do
        [ ! -L "$data/$name" ] || refuse "$data/$name is a link, where the check has its own folder"
        [ ! -e "$data/$name" ] || made+=("$data/$name")
    done
    [ "${#made[@]}" -eq 0 ] || no_shared_file "the results, which root writes" "${made[@]}"
}

# check_ports PORT...: every port may be touched and has a clock.
check_ports() {
    local port problem
    for port in "$@"; do
        [[ $port =~ ^$port_name$ ]] || refuse "$port is not the name of a port"
        problem=$(port_problem "$port" "${SSH_CONNECTION:-} ")
        [ -z "$problem" ] || refuse "$problem"
        card_id "$port" >/dev/null || refuse "port $port has no PCI card"
        clock_device "$port" >/dev/null || refuse "port $port has no clock"
    done
    # The recorders of a killed run may still run: the root part ends them, then it looks too.
    problem=$(is_left || recorded_port "$@")
    [ -z "$problem" ] || refuse "$problem"
}

# check_sending PORT...: each has the transmit queues it needs to send, or can be given them later;
# this changes nothing.
check_sending() {
    local said
    said=$(bash "$here/sender/setup.sh" look "$1" "${2:--}" 2>&1) && return 0
    said=${said%%$'\n'*}
    refuse "${said#setup.sh: }"
}

# rated_cards [HOURS]: the ids of the cards whose rate is measured, or will be by `first HOURS`.
rated_cards() {
    local port ports
    if [ -z "${1:-}" ] || { [ -z "$again" ] && rate_passed "$1"; }; then
        awk '{ print $1 }' "$data/rate/result"
    else
        read -r -a ports <<<"$(key rate_ports)"
        for port in "${ports[@]}"; do card_id "$port"; done
    fi
}

# check_state N [HOURS]: HOURS when `first` measures the rate before it, or has.
check_state() {
    local port id free missing void
    missing=$(! is_single "$1" || missing_commands)
    [ -z "$missing" ] || refuse "the ports file has no $missing, which the single cases need;\
 without a device that cuts the link of a cable, leave out single_cases too"
    read_state "$1" >/dev/null || refuse "$(read_state "$1")"
    check_ports "${send[@]}" "${record[@]}" ${other:+"$other"}
    check_sending "${send[@]}"
    void=$([ -n "${2:-}" ] || rate_void)
    [ -z "$void" ] || refuse "the rate of the clocks $void. First: card-check.sh rate HOURS"
    for port in "${record[@]}"; do
        id=$(card_id "$port")
        rated_cards "${2:-}" | grep -x "$id" >/dev/null ||
            refuse "\`rate\` did not measure a card $id (port $port): add it to rate_ports"
    done
    free=$(df -Pk "$data" | awk 'NR == 2 { print $4 }')
    if [ "$free" -lt "$(is_single "$1" && echo 6000000 || echo 2000000)" ]; then
        refuse "too little space in $data ($((free / 1000)) MB)"
    fi
    if is_single "$1" && needs_schedule CC-LONG "$1"; then
        free=$(awk '$1 == "MemAvailable:" { print $2 }' "$proc/meminfo")
        [ "$free" -ge 4500000 ] ||
            refuse "too little free memory for the long schedule: $((free / 1000)) of 4500 MB"
    fi
}

# check_agent: `agent` has what it needs: two cables whose second can be cut, clocks that the
# calling user, as whom the agent runs, may read, and a line for each card in the packed file.
check_agent() {
    local port id clock missing free
    read_state 1 >/dev/null || refuse "$(read_state 1)"
    [ "${#send[@]}" -eq 2 ] || refuse "the command agent needs two cables in state_1"
    check_ports "${send[@]}" "${record[@]}"
    check_sending "${send[@]}"
    missing=$(missing_commands)
    [ -z "$missing" ] || refuse "the ports file has no $missing"
    for port in "${record[@]}"; do
        id=$(card_id "$port") clock=$(clock_device "$port")
        grep -q "^card=$id mode=adapter " "$here/capture-recorder.conf" ||
            refuse "capture-recorder.conf of this pack has no line of the card $id (port $port)"
        [ -r "$clock" ] || refuse "you may not read $clock, the clock of $port, as the agent has to"
    done
    free=$(df -Pk "$data" | awk 'NR == 2 { print $4 }')
    [ "$free" -ge 3000000 ] || refuse "too little space in $data ($((free / 1000)) MB)"
}

check_rate() {
    local ports
    read -r -a ports <<<"$(key rate_ports)"
    [ -n "$(key rate_ports)" ] || refuse "no rate_ports in $config"
    check_ports "${ports[@]}"
    [ "$(timedatectl show -p NTPSynchronized --value)" == yes ] ||
        refuse "the system clock is not synchronised: the rate is measured against it"
    [[ $(time_service_line) == *" 1 "* ]] ||
        refuse "neither chrony nor systemd-timesyncd tells how far the system clock is off: the\
 rate is measured against it"
}

# check_use: nobody uses the agent or the clocks, and the tools of the sender can be made. What a
# killed run has left steers the clocks too: the root part ends that and then looks itself, and
# `restore` needs nothing else.
check_use() {
    local tmp program
    program=$([ "$what" == restore ] || is_left || clock_program)
    [ -z "$program" ] || refuse "$program"
    softes664-scope status >"$data/status.txt" 2>&1 ||
        refuse "the capture agent is not free: $(tail -n 1 "$data/status.txt")"
    tmp=$(mktemp -d)
    if ! compile_tools "$tmp"; then
        rm -rf "${tmp:?}"
        refuse "txs and clocks cannot be compiled"
    fi
    rm -rf "${tmp:?}"
}

is_made() {
    [ -s "$data/schedules/$1/$1.table.bin" ] &&
        [ "$(cat "$data/schedules/$1/made" 2>/dev/null)" == "$(schedule_mark)" ]
}
schedule_mark() { sha256sum <"$here/sender/card-check.toml"; }

# needs_schedule ID N: schedule ID has to be made for state N, or for `agent`: it is not there, and
# it is not that of the long run when this has passed, which nothing else sends.
needs_schedule() {
    ! is_made "$1" || return 1
    [ "$1" != CC-LONG ] || [ -n "$again" ] || ! step_passed "$(state_folder "$2")" CC-LONG
}

# make_schedules N: the schedule files of state N, or of `agent`; the root part removes them when it
# has passed.
make_schedules() {
    local id dir
    for id in $(schedules_of "$1"); do
        dir=$data/schedules/$id
        if ! needs_schedule "$id" "$1"; then
            # The root part leaves one with this mark, also at a later command.
            [ -z "$keep_all" ] || [ ! -d "$dir" ] || : >"$dir/kept"
            continue
        fi
        rm -rf "${dir:?}"
        mkdir -p "$dir"
        echo "making the schedule $id"
        "$here/bin/gen_scenario" "$here/sender/card-check.toml" "$id" "$dir" >"$dir/log.txt" 2>&1 ||
            refuse "the schedule $id cannot be made: $(tail -n 1 "$dir/log.txt")"
        # The capture that these frames would make is not needed.
        rm -f "${dir:?}/$id-A.pcapng" "${dir:?}/$id-B.pcapng" "${dir:?}/$id.capture.json"
        [ -s "$dir/$id.A.sch" ] && [ -s "$dir/$id.B.sch" ] || refuse "no schedule $id was made"
        schedule_mark >"$dir/made"
        [ -z "$keep_all" ] || : >"$dir/kept"
    done
}

# steady_s: whole seconds of a clock that nobody sets, the time since the boot; that of perl serves
# in tests on a system without /proc.
steady_s() {
    local up
    if { read -r up _ </proc/uptime; } 2>/dev/null; then
        echo "${up%%.*}"
    else
        perl -MTime::HiRes=clock_gettime,CLOCK_MONOTONIC \
            -e 'print int(clock_gettime(CLOCK_MONOTONIC)), "\n"'
    fi
}

# watch_it SCRIPT WHO: runs while SCRIPT does and the agent has the reservation of WHO: its end
# tells the root part that one of them is gone. Two looks at which the agent has none, or is not
# there, count, one does not. An agent that does not answer may still have it: it is busy up to 43 s
# with a stop on a disk that hangs. So 50 s from the last look that found it are let pass, less than
# the 60 s of silence after which it ends a reservation.
watch_it() {
    local seen='' misses=0 line n=0 code asked confirmed
    confirmed=$(steady_s)
    while kill -0 "$1" 2>/dev/null; do
        code=0
        asked=$(steady_s)
        line=$(timeout -k 1 "${SCOPE_TEST_WATCH_ANSWER:-5}" softes664-scope status 2>/dev/null) ||
            code=$?
        line=$(grep -F "$2" <<<"$line") || true
        if [ -n "$line" ] && [[ $line != *"connection lost"* ]]; then
            seen=1 misses=0 confirmed=$asked
        elif [ -z "$seen" ] && [ "$n" -lt 12 ]; then
            confirmed=$asked
        elif [ "$code" -eq 124 ] || [ "$code" -eq 137 ]; then
            [ $(($(steady_s) - confirmed)) -lt "${SCOPE_TEST_WATCH_LOST:-50}" ] || return 0
        else
            misses=$((misses + 1))
            [ "$misses" -lt 2 ] || return 0
        fi
        n=$((n + 1))
        sleep "${SCOPE_TEST_WATCH:-5}"
    done
}

# keep_sudo: from now on sudo remembers the password, however long it takes, until forget_sudo or
# until this script has ended in any way: the process looks once a second whether it still has its
# parent. It ends at the first refusal; then the `sudo -v` of as_root asks.
keep_sudo() {
    # shellcheck disable=SC2016 # the variables are perl's
    perl -e '
        my ($parent, $every) = @ARGV;
        my $next = time + $every;
        while (getppid() == $parent) {
            if (time >= $next) {
                system("sudo", "-n", "-v") == 0 or last;
                $next = time + $every;
            }
            sleep 1;
        }' "$$" "${SCOPE_TEST_SUDO:-60}" </dev/null >/dev/null 2>&1 &
    sudo_keeper=$!
    trap forget_sudo EXIT
}

forget_sudo() {
    [ -n "$sudo_keeper" ] || return 0
    kill "$sudo_keeper" 2>/dev/null || true
    wait "$sudo_keeper" 2>/dev/null || true
    sudo_keeper=''
}

# tell_size: the last line of a command: what the results take on the disk.
tell_size() {
    local kb
    kb=$(du -sk "$data" 2>/dev/null | cut -f1) || true
    [ -z "$kb" ] || echo "The results in $data take $(((kb * 1024 + 999999) / 1000000)) MB."
}

# as_root WHAT ARG: the root part inside a reservation of all ports; ends the script.
as_root() {
    local who watch child code=0 list
    # Ctrl-Z would stop the reservation and all else in the terminal, but not the work of root.
    trap '' TSTP
    list=$(sha256sum <"$here/SHA256SUMS" | cut -d' ' -f1)
    who="card-check-$$-$(date +%s)"
    rm -f "$data/last-line"
    # Asks for nothing, unless keep_sudo was refused.
    sudo -v || refuse "sudo did not let you in"
    watch_it $$ "$who" &
    watch=$!
    # Whatever ends this script ends the watch, and by it the root part, which puts back.
    # shellcheck disable=SC2064 # the number now
    trap "kill $watch 2>/dev/null || true" HUP INT TERM PIPE
    # A program started in the background by a script ignores Ctrl-C and cannot change that in a
    # shell: perl gives it its meaning back.
    perl -e '$SIG{INT} = $SIG{QUIT} = "DEFAULT"; exec { $ARGV[0] } @ARGV or exit 125' \
        softes664-scope reserve --all --who "$who" --why "card check, $1 $2" -- \
        sudo bash -c "$root_boot" card-check "$here" "$list" \
        "$(id -u)" "$(id -g)" "$(id -G | tr ' ' ',')" "$watch" "$data" "$again" \
        "$keep_all" "$1" "$2" &
    child=$!
    while :; do
        code=0
        wait "$child" || code=$?
        # A signal to this script ends `wait` too, while the root part puts back.
        kill -0 "$child" 2>/dev/null || break
    done
    kill "$watch" 2>/dev/null || true
    if [ -s "$data/last-line" ]; then
        cat "$data/last-line"
    elif [ "$code" -eq 125 ]; then
        echo "FAILED: the reservation was not given. Nothing was changed."
    else
        echo "FAILED: the root part did not say how it ended; now run: $restore_hint"
    fi
    tell_size || true
    [ "$code" -eq 0 ] || exit 1
    exit 0
}

while [ $# -gt 0 ]; do
    case $1 in
    --data)
        [ $# -ge 2 ] && [[ $2 == /?* ]] || usage
        data=${2%/}
        shift 2
        ;;
    --again) again=1 && shift ;;
    --keep) keep_all=1 && shift ;;
    *) break ;;
    esac
done
[ $# -ge 1 ] || usage
what=$1 arg=${2:-}
case $what in
pack)
    [ $# -ge 2 ] && [ $# -le 3 ] || usage
    pack "$2" ${3:+"$3"}
    exit 0
    ;;
conf)
    [ $# -eq 2 ] || usage
    write_conf "$2"
    exit 0
    ;;
rate)
    [ $# -eq 2 ] && [[ $arg =~ ^[1-9][0-9]?$ ]] && [ "$arg" -ge 3 ] || usage
    ;;
first)
    arg=${2:-3}
    [ $# -le 2 ] && [[ $arg =~ ^[1-9][0-9]?$ ]] && [ "$arg" -ge 3 ] || usage
    ;;
restore) [ $# -eq 1 ] || usage ;;
agent) [ $# -eq 1 ] && [ -z "$again" ] || usage ;;
1 | 2 | 3)
    [ $# -eq 1 ] || usage
    what=state arg=$1
    ;;
*) usage ;;
esac

case $what in
state) state=$arg ;;
first | agent) state=1 ;;
*) state='' ;;
esac
if [ -n "$state" ] && [ -z "$(key "state_$state")" ]; then refuse "no state_$state in $config"; fi
if [ "$what" == first ] && [ -z "$again" ] && rate_passed "$arg" && state_passed 1; then
    echo "The rate of the clocks and state 1 have passed already; nothing was done."
    key after_1
    tell_size
    exit 0
fi
first_line "$what" "$arg"
check_data
if [ "$what" == first ] && [ -f "$data/rate/result" ] && [ -n "$(rate_void)" ]; then
    echo "The rate of the clocks is measured again: the old one $(rate_void)."
fi
mkdir -p "$data" && : >"$data/.card-check"
check_machine
case $what in
rate) check_rate ;;
agent) check_agent ;;
state) check_state "$arg" ;;
first)
    check_rate
    check_state 1 "$arg"
    ;;
esac
check_use
if [ "$what" != restore ] && [ -z "${TMUX:-}${STY:-}" ]; then
    echo "NOTE: this is not inside tmux or screen: if the connection is lost, the run ends and" \
        "all is put back, but the run is lost. Better: Ctrl-C now, then start it inside tmux."
fi
sudo -v || refuse "sudo did not let you in"
if [ -n "$state" ]; then
    keep_sudo
    make_schedules "$([ "$what" == agent ] && echo agent || echo "$state")"
    forget_sudo
fi
as_root "$what" "$arg"
