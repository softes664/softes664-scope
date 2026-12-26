# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# What both halves of tools/card-check.sh use: the ports file, the steps of a state with their
# times, which rate counts, the look at a port before it is touched, the line of the time service.
# Nothing here changes the machine; compile_tools alone writes, two programs into the folder it is
# given. Sourced, not run. Who sources it sets `here` (the folder of the programs), `config` (the
# ports file) and `data`.
# shellcheck shell=bash disable=SC2034,SC2154 # sourced; variables of the two halves

sys=${SCOPE_SYS_ROOT:-/sys}
proc=${SCOPE_PROC_ROOT:-/proc}
net=$sys/class/net
port_name='[A-Za-z0-9_][A-Za-z0-9_.-]{0,14}'
# What a run has to put back, a file for each; root's.
state_dir=${SCOPE_CARD_CHECK_RUN:-/run/card-check}
restore_hint='./card-check.sh restore'

# key NAME: prints the value of NAME in the ports file, nothing when it is not there.
key() {
    sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*\"\([^\"]*\)\".*/\1/p" "$config" | head -n 1
}

# read_state N: sets `send` and `record`, the ports of state N cable by cable (network A first), and
# `other`, the port nobody uses, in the state of the single cases. Prints what is wrong with them.
read_state() {
    local cable form="^($port_name)>($port_name)\$" seen=' ' port
    send=() record=() other=
    for cable in $(key "state_$1"); do
        if ! [[ $cable =~ $form ]]; then
            echo "state_$1: $cable is not SENDING>RECORDING"
            return 1
        fi
        send+=("${BASH_REMATCH[1]}")
        record+=("${BASH_REMATCH[2]}")
    done
    if [ "${#send[@]}" -lt 1 ] || [ "${#send[@]}" -gt 2 ]; then
        echo "state_$1 in $config must name one or two cables"
        return 1
    fi
    if is_single "$1"; then
        other=$(key free_port)
        if [ "${#send[@]}" -ne 2 ] || ! [[ $other =~ ^$port_name$ ]]; then
            echo "the state of the single cases needs two cables and a free_port"
            return 1
        fi
    fi
    for port in "${send[@]}" "${record[@]}" $other; do
        if [[ $seen == *" $port "* ]]; then
            echo "port $port is named twice in state $1"
            return 1
        fi
        seen="$seen$port "
    done
}

# is_single N: true for the state in which the long run and the single cases are made.
is_single() { [ "$(key single_cases)" == "$1" ]; }

# The schedules of tools/sender/card-check.toml: their speed (Mb/s) and length (s). gen_scenario
# does not print a speed; tools/test-card-check.sh compares both with the file.
schedule_speed() { case $1 in CC-10) echo 10 ;; *) echo 100 ;; esac; }
schedule_time() {
    case $1 in
    CC-S) echo 13 ;;
    CC-LONG) echo 1805 ;;
    *) echo 301 ;;
    esac
}

# steps N: the steps of state N, or of the command `agent` with that word for N, in their order, a
# line NAME SECONDS each. The seconds are estimates.
# The cases that need the commands of link.sh come early, so that a fault of these shows soon.
steps() {
    if [ "$1" == agent ]; then
        printf '%s\n' "probe 60" "agent-100 360" "agent-10 370" "agent-link-down 80"
        return 0
    fi
    echo "probe 60"
    if is_single "$1"; then
        echo "case-link-lost 75"
        echo "case-link-down-stop 60"
    fi
    echo "CC-100 330"
    if is_single "$1"; then
        echo "CC-LONG 1870"
        echo "case-busy-stop 25"
        echo "case-second-recorder 30"
        echo "case-other-port 30"
        echo "case-other-port-lost 550"
        echo "case-ring 40"
        echo "refusals 60"
    fi
    echo "CC-10 360"
    echo "line 700"
}

# schedules_of N: the schedules that the steps of N send.
schedules_of() {
    if [ "$1" == agent ]; then
        echo "CC-S CC-100 CC-10"
    else
        echo "CC-S $(steps "$1" | awk '/^CC-/ { print $1 }')"
    fi
}

# time_left N FOLDER [RATE]: the seconds that the steps of state N take: the probe, and those that
# have not passed in FOLDER; with RATE the line too, since the rate is measured anew.
time_left() {
    local name seconds sum=0
    while read -r name seconds; do
        if [ "$name" == probe ] || [ "$name${3:+ new}" == "line new" ] ||
            ! step_passed "$2" "$name"; then
            sum=$((sum + seconds))
        fi
    done < <(steps "$1")
    echo "$sum"
}

# time_first HOURS: the seconds that `first HOURS` takes: the rate, before it a look at the cables
# and the wait for the time service, and state 1, as far as they have not passed.
time_first() {
    local rate='' sum
    rate_passed "$1" || rate=1
    sum=$(time_left 1 "$(state_folder 1)" "$rate")
    [ -z "$rate" ] || sum=$((sum + 300 + $1 * 3600 + 900))
    echo "$sum"
}

# fingerprint: what the kept runs of a state were made with: all programs and the ports file.
fingerprint() { sha256sum <"$here/SHA256SUMS"; }

# same_pack FOLDER: the results in FOLDER were made with these programs and this ports file.
same_pack() { [ "$(cat "$1/fingerprint" 2>/dev/null)" == "$(fingerprint)" ]; }

# state_folder N: the folder of state N when its runs were made with these programs and ports, else
# one that does not exist.
state_folder() {
    if same_pack "$data/state-$1"; then
        echo "$data/state-$1"
    else
        echo /nowhere
    fi
}

# rate_of ID: the largest rate that `rate` measured for the cards of model ID; nothing without one.
rate_of() {
    awk -v id="$1" '$1 == id && $2 + 0 >= w { w = $2 + 0; f = 1 } END { if (f) print w }' \
        "$data/rate/result" 2>/dev/null
}

# rate_identity: what a rate measured now with the programs in `here` depends on, a line each: the
# reader of the clocks and the program that judges the readings; the three functions that let the
# clocks run free, take the readings and write the log of the time service; the kernel; the ports
# that `rate` measures, with their cards. No other change of a script and no other line of the ports
# file makes a measured rate void.
rate_identity() {
    local port measured=()
    awk '$2 == "sender/clocks.c" || $2 == "bin/card_check" { print "program", $2, $1 }' \
        "$here/SHA256SUMS"
    echo "scripts of the rate $({
        sed -n '/^run_rate() {/,/^}/p' "$here/card-check/state.sh"
        sed -n '/^time_service_line() {/,/^}/p' "$here/card-check/common.sh"
        sed -n '/^make_ready() {/,/^}/p' "$here/card-check/ports.sh"
    } | sha256sum | cut -d' ' -f1)"
    echo "kernel $(uname -r) $(uname -v)"
    read -r -a measured <<<"$(key rate_ports)" || true
    for port in ${measured[@]+"${measured[@]}"}; do
        echo "port $port card $(card_id "$port") address $(card_address "$port")" \
            "$(cat "$net/$port/address" 2>/dev/null)"
    done
}

# card_address PORT: where its card sits, by the PCI address.
card_address() {
    local at
    at=$(readlink "$net/$1/device") || true
    echo "${at##*/}"
}

# rate_void: says why the measured rate does not count now, nothing when it does.
rate_void() {
    local made now was
    if [ ! -f "$data/rate/result" ]; then
        echo "is not measured yet"
        return 0
    elif ! made=$(cat "$data/rate/identity" 2>/dev/null); then
        echo "is void: what it was measured with is not known"
        return 0
    fi
    now=$(rate_identity)
    was=$(grep -vxF -e "$now" <<<"$made" | paste -sd ';' -) || true
    now=$(grep -vxF -e "$made" <<<"$now" | paste -sd ';' -) || true
    [ -z "$was$now" ] || echo "is void: it was measured with ${was:-less}; now: ${now:-less}"
}

# rate_passed HOURS: the rate was measured over HOURS or more, and it counts now.
rate_passed() {
    [ "$(cat "$data/rate/hours" 2>/dev/null || echo 0)" -ge "$1" ] && [ -z "$(rate_void)" ]
}

# line_current FOLDER: every line of the state in FOLDER was made with the rate that is measured
# now. The runs do not depend on it: another rate makes the line alone void.
line_current() {
    local word card ppb
    [ -s "$1/line/state.conf" ] || return 1
    while read -r card word word ppb word; do
        [ "${ppb#timebase_ppb=}" == "$(rate_of "${card#card=}")" ] || return 1
    done <"$1/line/state.conf"
}

# step_passed FOLDER NAME: the step has passed there and need not be made again.
step_passed() { [ -f "$1/$2/passed" ] && { [ "$2" != line ] || line_current "$1"; }; }

# state_passed N: every step of state N has.
state_passed() {
    local folder
    folder=$(state_folder "$1")
    [ -f "$folder/passed" ] && line_current "$folder"
}

# in_words SECONDS: `1 h 20 min` or `25 min`, rounded up.
in_words() {
    local minutes=$((($1 + 59) / 60))
    [ "$minutes" -lt 60 ] || printf '%d h ' $((minutes / 60))
    printf '%d min\n' $((minutes % 60))
}

# time_service_line: a line for the log of card_check: the time, 1 when the time service that runs
# says it is synchronised, and the offset it reports, ns.
time_service_line() {
    local now offset=
    now=$(date +%s%N)
    # Its unit has either name.
    if systemctl is-active --quiet chrony chronyd; then
        offset=$(chronyc -c tracking |
            awk -F, '$14 != "Not synchronised" { printf "%.0f", $5 * 1e9 }')
    elif [ "$(timedatectl show -p NTPSynchronized --value)" == yes ]; then
        offset=$(timedatectl timesync-status | awk '
            $1 == "Offset:" {
                unit["us"] = 1e3; unit["ms"] = 1e6; unit["s"] = 1e9; unit["min"] = 6e10
                sign = $2 ~ /^-/ ? -1 : 1
                for (i = 2; i <= NF; i++) {
                    word = $i; gsub(/^[+-]/, "", word)
                    n = word + 0; gsub(/^[0-9.]+/, "", word)
                    if (!(word in unit)) exit
                    sum += n * unit[word]
                }
                printf "%.0f", sign * sum
            }')
    fi
    if [ -n "$offset" ]; then echo "$now 1 $offset"; else echo "$now 0 -"; fi
}

# compile_tools FOLDER: the two programs of the sender in FOLDER; false when one cannot be made.
compile_tools() {
    cc -std=gnu11 -O2 -o "$1/txs" "$here/sender/txs.c" "$here/sender/sch.c" &&
        cc -std=gnu11 -O2 -o "$1/clocks" "$here/sender/clocks.c"
}

# missing_commands: the names of the commands for the cut of a link (link.sh) that the ports file
# does not have, nothing when it has all four.
missing_commands() {
    local name missing=''
    for name in before_cut cut_link close_link after_cut; do
        [ -n "$(key "$name")" ] || missing="${missing:+$missing, }$name"
    done
    echo "$missing"
}

# is_left: true when a killed run, whose programs may still run, has left something to put back.
is_left() {
    local name
    for name in ports sender children close_link after_cut old_results; do
        [ ! -e "$state_dir/$name" ] || return 0
    done
    return 1
}

# clock_program: names a program that runs and steers clocks, nothing without one.
clock_program() {
    local program
    for program in ptp4l phc2sys ts2phc; do
        if pgrep -x "$program" >/dev/null; then
            echo "$program runs already: somebody uses the clocks"
            return 0
        fi
    done
}

# recorded_port PORT...: names the first one that a program has a packet socket on, as whoever
# records there has, and what is known of the program: all by root, its user alone by another. The
# kernel tells it to everybody (net/packet/af_packet.c: the fifth word is the number of the port, 0
# for a socket on none, then the user and the inode). Nothing when there is none.
recorded_port() {
    local port index user inode at who
    for port in "$@"; do
        index=$(cat "$net/$port/ifindex" 2>/dev/null) || continue
        read -r user inode <<<"$(awk -v index_="$index" '
            NR > 1 && $5 == index_ { print $(NF - 1), $NF; exit }' "$proc/net/packet")" || true
        [ -n "$inode" ] || continue
        at=$(find "$proc"/[0-9]*/fd -lname "socket:\[$inode\]" 2>/dev/null | head -n 1) || true
        if [ -n "$at" ]; then
            at=${at%/fd/*}
            who="$(cat "$at/comm" 2>/dev/null) (process ${at##*/}, uid $user)"
        else
            who="a program of the user with the uid $user"
        fi
        echo "port $port is in use: $who has a packet socket on it, as for a recording"
        return 0
    done
}

# card_id PORT: the PCI ids of its card, as the recorder's configuration file has them.
card_id() {
    local vendor device
    vendor=$(cat "$net/$1/device/vendor" 2>/dev/null) || return 1
    device=$(cat "$net/$1/device/device" 2>/dev/null) || return 1
    echo "${vendor#0x}:${device#0x}"
}

# card_name ID: a short name of the card model for `evidence=`.
card_name() {
    case $1 in
    8086:150e | 8086:1516) echo i340 ;;
    8086:1521) echo i350 ;;
    8086:1533 | 8086:157b) echo i210 ;;
    *) echo "$1" ;;
    esac
}

# clock_device PORT: the device of its hardware clock.
clock_device() {
    local clock
    for clock in "$net/$1/device/ptp"/ptp*; do
        [ -e "$clock" ] || return 1
        echo "${SCOPE_DEV_ROOT:-/dev}/${clock##*/}"
        return 0
    done
}

# port_routes PORT: the routes of both address families that name PORT, in all tables, with those
# that only have a part over it. Without the kernel's own: it makes one for each address, and for
# the address that a port gives itself (fe80::) and its multicast (ff00::/8), which older kernels do
# not call theirs. False when they cannot be read.
port_routes() {
    local all
    all=$(ip -o -4 route show table all && ip -o -6 route show table all) || return 1
    awk -v port="$1" '/ proto kernel / || /^(multicast )?ff00::\/8 .* table local / { next }
        { for (i = 1; i < NF; i++) if ($i == "dev" && $(i + 1) == port) { print; next } }' <<<"$all"
}

# port_problem PORT SSH_CONNECTION: prints why PORT must not be touched; nothing when it may. An
# IPv6 address that the port gave itself (fe80::, scope link) is none: every port that is on has
# one.
port_problem() {
    local port=$1 driver addresses routes upper
    if [[ " $(key never) " == *" $port "* ]]; then
        echo "port $port is on the list \`never\`"
        return 0
    fi
    if [ ! -e "$net/$port" ]; then
        echo "there is no port $port"
        return 0
    fi
    driver=$(readlink "$net/$port/device/driver" 2>/dev/null) || driver=none
    if [ "${driver##*/}" != igb ]; then
        echo "port $port has the driver ${driver##*/}, not igb"
        return 0
    fi
    for upper in "$net/$port"/upper_* "$net/$port"/master; do
        if [ -e "$upper" ] || [ -L "$upper" ]; then
            echo "port $port is part of another interface (${upper##*/})"
            return 0
        fi
    done
    # Those who use these functions of the card would lose their link too.
    if [ "$(cat "$net/$port/device/sriov_numvfs" 2>/dev/null || echo 0)" != 0 ]; then
        echo "port $port has virtual functions in use (sriov_numvfs), which others may have"
        return 0
    fi
    if ! addresses=$(ip -o addr show dev "$port") || ! routes=$(port_routes "$port"); then
        echo "the addresses and routes of port $port cannot be read"
        return 0
    fi
    addresses=$(grep -vE ' inet6 fe80:.* scope link' <<<"$addresses" | grep -E ' inet6? ')
    if [ -n "$addresses" ]; then
        echo "port $port has an address: $(awk '{ print $4; exit }' <<<"$addresses")"
    elif [[ $2 == *"%$port "* ]]; then
        echo "port $port carries this ssh connection"
    elif [ -n "$routes" ]; then
        echo "port $port has a route"
    fi
}
