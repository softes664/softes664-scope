# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# The helpers of the jobs of tools/test-card-check.sh: the machine made of files, `check`, card-
# check.sh started and waited for, what has to hold at its end. Sourced by job.sh.
# shellcheck shell=bash disable=SC2016,SC2034,SC2154 # sourced by job.sh; conditions of `check`

failed=0
fail() {
    echo "FAIL: $*"
    failed=1
}
pass() { echo "ok: $*"; }
# check NAME CONDITION...: a condition is a command.
check() {
    local name=$1
    shift
    echo "$name" >>"$tmp/names"
    if "$@"; then
        pass "$name"
    else
        fail "$name ($*); its output:"
        sed 's/^/    /' "$out" || true
    fi
}

# new_port NAME PCI_DEVICE FLAGS SPEED: a port of the machine; SPEED `auto` or Mb/s.
new_port() {
    local dir=$world/sys/class/net/$1
    mkdir -p "$dir/device/power" "$dir/device/ptp/ptp-$1" "$dir/queues/rx-0" \
        "$dir/queues/tx-0/byte_queue_limits" "$world/proc/sys/net/ipv6/conf/$1" "$world/dev"
    echo 0x8086 >"$dir/device/vendor"
    echo "0x$2" >"$dir/device/device"
    ln -s ../../drivers/igb "$dir/device/driver"
    echo auto >"$dir/device/power/control"
    echo "$3" >"$dir/flags"
    echo 0 >"$dir/device/sriov_numvfs"
    echo 0 >"$dir/carrier"
    echo 3 >"$dir/carrier_down_count"
    echo 3 >"$dir/carrier_up_count"
    ports=$((ports + 1))
    echo "$ports" >"$dir/ifindex"
    echo "02:00:00:00:00:$(printf %02x "${#1}$(tr -dc 0-9 <<<"$1")")" >"$dir/address"
    echo 0 >"$dir/queues/rx-0/rps_cpus"
    echo 0 >"$dir/queues/tx-0/byte_queue_limits/limit_min"
    echo 0 >"$world/proc/sys/net/ipv6/conf/$1/disable_ipv6"
    echo "$4" >"$world/speed/$1"
    echo 256 >"$world/ring/$1"
    echo 4 >"$world/queues/$1"
    echo "on on" >"$world/offloads/$1"
    echo utc >"$world/clock/$1"
    echo "0 0" >"$world/stamps/$1"
    : >"$world/dev/ptp-$1"
    : >"$world/address/$1"
    : >"$world/route/$1"
}

# new_world [CABLES]: a machine with seven ports, and an empty folder of results but for the rate.
new_world() {
    local ports=1
    rm -rf "${world:?}"
    mkdir -p "$world"/{speed,ring,queues,offloads,clock,stamps,address,route,route6} \
        "$world"/{recorders,steering} \
        "$world"/{cut,qdiscs} "$world/data/rate"
    new_port eth0 1521 0x1003 auto
    new_port tx0 1533 0x1003 auto
    new_port tx1 1533 0x1002 auto
    new_port cap0 1521 0x1003 100
    new_port cap1 1521 0x1002 auto
    new_port cap2 150e 0x1083 auto
    new_port cap3 150e 0x1002 auto
    echo f >"$world/sys/class/net/cap0/queues/rx-0/rps_cpus"
    echo "2: eth0 inet 192.0.2.7/24 scope global eth0" >"$world/address/eth0"
    echo "4: cap0 inet6 fe80::1/64 scope link" >"$world/address/cap0"
    printf '%s\n' "${1:-tx0 cap0 tx1 cap1}" >"$world/cables"
    echo "MemAvailable: 9000000 kB" >"$world/proc/meminfo"
    mkdir -p "$world/proc/net"
    echo "sk               RefCnt Type Proto  Iface R Rmem   User   Inode" \
        >"$world/proc/net/packet"
    echo 0 >"$world/tai"
    echo "10000 812345" >"$world/rate"
    echo 1000 >"$world/step"
    echo systemd-timesyncd >"$world/service"
    echo "8086:1521 1200 cap0
8086:1521 1500 cap1
8086:150e 900 cap2
8086:1533 700 tx1" >"$world/data/rate/result"
    echo 3 >"$world/data/rate/hours"
    now_measured >"$world/data/rate/identity"
    : >"$world/data/.card-check"
    echo "people 1000" >"$world/group"
    : >"$world/pids"
    : >"$world/log"
    : >"$world/violations"
    before=$(snapshot)
}

# group_of_user NAME: the user's group, `people`, which others are in too, or `tester`, the user's
# own. Either is the group of the test's files, whatever that is on this machine.
group_of_user() {
    echo "$1 $(perl -e 'print((stat $ARGV[0])[5])' "$world/data")" >"$world/group"
}

# now_measured: what a rate measured on this machine with the programs of the job depends on.
now_measured() {
    (
        config=$here/ports.toml data=$world/data
        # shellcheck source=tools/card-check/common.sh
        . "$here/card-check/common.sh"
        rate_identity
    )
}

# What has to be the same at the end; the speed of the sending ports is not put back.
snapshot() {
    (
        cd "$world"
        grep -r . sys/class/net/*/{flags,device/power,queues} proc/sys stamps ring tai rate \
            service qdiscs
        grep . speed/cap* speed/eth0
    ) 2>/dev/null
}

no_process() {
    local left
    left=$(left_of "$tmp" "$world/pids")
    [ -z "$left" ] || { echo "$left" >&2 && return 1; }
}

# put_back: all as before, no process, no violation, no copy of the programs, no saved state.
put_back() {
    local after
    after=$(snapshot)
    if [ "$after" != "$before" ]; then
        diff <(echo "$before") <(echo "$after") >&2 || true
        return 1
    fi
    no_process || { echo "a process is left" >&2 && return 1; }
    [ ! -s "$world/violations" ] || { cat "$world/violations" >&2 && return 1; }
    [ -z "$(ls "$world/cut")" ] || { echo "the cable is cut" >&2 && return 1; }
    [ -z "$(ls "$world/root-copies" 2>/dev/null)" ] || { echo "a copy is left" >&2 && return 1; }
    ! pgrep -x phc2sys >/dev/null || { echo "a phc2sys is left" >&2 && return 1; }
    [ -z "$(find "$world/run-state" -mindepth 1 ! -name lock 2>/dev/null)" ] ||
        { echo "saved state is left" >&2 && return 1; }
}

first() { head -n 1 "$out"; }
# last: the last line but that with the size of the results, which `size_told` looks at.
last() { sed '/^The results in .* take [0-9]* MB\.$/d' "$out" | tail -n 1; }
size_told() {
    [[ $(tail -n 1 "$out") == "The results in ${results:-$world/data} take "[0-9]*" MB." ]]
}
# last_is PATTERN
# shellcheck disable=SC2053 # a pattern
last_is() { [[ $(last) == $1 ]] || { last >&2 && return 1; }; }
logged() { grep -qE -- "$1" "$world/log"; }
not_logged() { ! grep -E -- "$1" "$world/log" >&2; }
nothing_changed() { [ ! -s "$world/log" ] && [ "$(snapshot)" == "$before" ]; }

# trouble: where the run is: the processes of this job, and the last lines of what was said, of what
# the stand-ins noted and of the run's own logs.
trouble() {
    local file
    echo "    the processes of the job (PID PPID PGID STATE TIME COMMAND):"
    ps -A -ww -o pid= -o ppid= -o pgid= -o stat= -o etime= -o args= |
        awk -v folder="$tmp/" 'index($0, folder) && !/awk -v folder/ {
            print "        " substr($0, 1, 400) }'
    for file in "$out" "$world/log" "$world/violations" "$world"/data/logs/*/*.txt \
        "$world"/data/logs/*/*.log "$world/run-state/children" "$world"/run-sender/*.log; do
        [ -s "$file" ] || continue
        echo "    the end of ${file#"$tmp/"}:"
        tail -n 25 "$file" | sed 's/^/        /'
    done
}
# give_up REASON: ends the job with a FAIL that says why and where the run is.
give_up() {
    fail "$1"
    trouble
    exit 1
}

# start ARGS...: card-check.sh in the background, in a process group of its own, as in a terminal.
# Its results are in `results`, the folder data of the machine without it.
start() {
    set -m
    "$here/card-check.sh" --data "${results:-$world/data}" "$@" >"$out" 2>&1 </dev/null &
    job=$!
    set +m
    echo "$job" >>"$tmp/pids"
    echo "$job" >"$world/terminal"
}
# finish [SECONDS]: waits for it; `status` gets its exit status, `late` after SECONDS (120).
finish() {
    local i
    for ((i = 0; i < ${1:-120} * 10; i++)); do
        if ! kill -0 "$job" 2>/dev/null; then
            status=0
            wait "$job" || status=$?
            return
        fi
        sleep 0.1
    done
    status=late
    echo "card-check.sh has not ended after ${1:-120} s"
    trouble
    kill -9 -- "-$job" 2>/dev/null || true
}
card_check() {
    start "$@"
    finish 240
}
# comma_locale: a locale of this machine whose numbers have a comma, nothing without one.
comma_locale() {
    local name
    while read -r name; do
        [ "$(LC_ALL=$name locale decimal_point 2>/dev/null)" == , ] || continue
        echo "$name"
        return 0
    done < <(locale -a 2>/dev/null | grep -iE '^[a-z]{2}_[a-z]{2}\.utf-?8$')
}
# wait_log REGEX [N]: until the N-th line of the log matches. Ends the job when card-check.sh has
# ended without it, or after 3 min.
wait_log() {
    local until=$((SECONDS + 180)) ended=
    while [ "$(grep -cE -- "$1" "$world/log")" -lt "${2:-1}" ]; do
        [ -z "$ended" ] || give_up "card-check.sh has ended before the line ${2:-1} of: $1"
        [ "$SECONDS" -lt "$until" ] || give_up "not logged in 3 min: line ${2:-1} of: $1"
        # Once more after its end: the line may have come just before.
        kill -0 "$job" 2>/dev/null || ended=1
        sleep 0.05
    done
}
# is_ours PID: the process is there, and its command line names the folder of this job.
is_ours() { [[ $(ps -p "$1" -o args= 2>/dev/null) == *"$tmp/"* ]]; }
# root_pid: the first process of the root part, which takes the signals; work_pid: the one that does
# the work.
root_pid() { cat "$world/root-pid"; }
work_pid() { cat "$world/run-state/lock"; }
# signal_to NAME SIGNAL: SIGNAL to the root part, `root` or `work`, or to `sudo`.
signal_to() {
    local pid
    if [ "$1" == work ]; then pid=$(work_pid); else pid=$(cat "$world/$1-pid"); fi
    is_ours "$pid" || give_up "process $pid is no longer the $1 of this job"
    kill "-$2" "$pid"
}

# fresh_first [CABLES]: a machine on which nothing has been measured yet.
fresh_first() {
    new_world "$@"
    rm -r "$world/data"
}
says() { grep -qE -- "$1" "$out" || { echo "not said: $1" >&2 && return 1; }; }
never_said() { ! grep -E -- "$1" "$out" >&2; }

# The readings of `rate`, which name all its ports, and nothing of a state: first while the links
# come to rest, then the measurement.
rate_clocks='^clocks cap0 cap1 cap2 tx1 cap3$'
times_logged() { grep -cE -- "$1" "$world/log" || true; }
place() { grep -nm 1 -E -- "$1" "$world/log" | cut -d: -f1; }
conf_now() {
    status=0
    rm -f "$tmp/conf"
    "$here/card-check.sh" --data "$world/data" conf "$tmp/conf" >"$out" || status=$?
}
# holds PORT PID NAME [USER]: a line of the list of the packet sockets for the program NAME on PORT.
holds() {
    local index=0
    [ "$1" == - ] || index=$(cat "$world/sys/class/net/$1/ifindex")
    printf '%s 3      3    0003   %-5s 1 0      %-6s %s\n' 0000000000000000 "$index" "${4:-0}" \
        "77$2"
    mkdir -p "$world/proc/$2/fd"
    ln -sf "socket:[77$2]" "$world/proc/$2/fd/3"
    echo "$3" >"$world/proc/$2/comm"
}
listing() { find "$world/data" -type f -exec ls -ld {} + | sort; }

# ended PID [SECONDS]: waits until the process is gone; false after SECONDS (20).
ended() {
    local i
    for ((i = 0; i < ${2:-20} * 20; i++)); do
        kill -0 "$1" 2>/dev/null || return 0
        sleep 0.05
    done
    echo "process $1 has not ended" >&2
    return 1
}
# refresher_gone: the process that kept sudo's time stamp fresh was there and has ended.
refresher_gone() {
    [ -s "$world/refresher" ] || { echo "nothing refreshed sudo" >&2 && return 1; }
    ended "$(cat "$world/refresher")"
}
