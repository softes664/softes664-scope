#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Writes the stand-ins of tools/test-card-check.sh.
#
# Usage: stand-ins.sh BIN PACKED
# BIN: the folder first in PATH: the programs of the system. PACKED: those that `pack` gathers. All
# work on the machine in the folder SCOPE_TEST_WORLD, which the test makes, and write their command
# lines to its file `log`. Files of that folder that change what they do: agent-status, running,
# synchronised, no-sudo, refuse-reservation, fails (a regular expression: a command that matches
# fails), check-fails and errors (part of a path: that run fails, has that error), errors-rise, late
# (so many sendings are late), silent (a port that records nothing), clock-stuck, unsettled,
# signal-in-spawn (that signal comes while txs is started), kill-after (setup.sh is killed when it
# has removed this file, or with `start` when it asks for the time service),
# loses-queues (the queues tx-4 to tx-7 of a port go when it is switched on),
# locale (that of the user, which sudo gives its command; no program may run in it),
# clock-readable (every user may read the clocks), rate-fails, rate-ppb (the rate that card_check
# finds), rate-hours (how many hours of it count, 3 without the file), bounces (so many losses more
# each time the cable is cut or closed), bounces-on (the same when a port is switched on),
# cut-does-nothing,
# agent-stalls (the installed agent does not answer), viewer-statistics (what the statistics of the
# viewer file say), route6 (a folder with IPv6 routes, as route has those of IPv4),
# stays-away (the link stays cut when it is closed), losses (what a recorder does at a lost link,
# see there), wrong-mark (part of the path of a recording whose mark is wrong), sudo-pty (sudo
# gives its command a terminal of its own, see pty-sudo below; the file has the seconds it waits
# before SIGKILL), txs-seconds, slow-back (the time service takes so many seconds to start),
# gen-seconds (how long a schedule takes to make), sudo-lasts (so many seconds a typed password is
# good for), agent-refuses, viewer-misses (a frame), cards-stay (as the capture set them): for the
# packed capture agent, one-queue (a port whose card has no more), queues-stay (`ethtool -L` says
# nothing and changes nothing), late-socket (the list of the packet sockets from the moment on when
# the root part starts), no-reading (a port whose clock cannot be read), recorder-rights (CapEff of
# the recorders), recorder-unseen (a port whose recorder is not in the list of the processes).
# `running` has programs of others by their names, phc2sys-pids every phc2sys by its number; chowned
# gets every path whose owner is changed.
set -euo pipefail

bin=$1 packed=$2
mkdir -p "$bin" "$packed"

# stand_in FOLDER NAME: writes the program NAME, its text on standard input, after what all share.
stand_in() {
    {
        cat <<'SHARED'
#!/usr/bin/env bash
w=$SCOPE_TEST_WORLD
name=${0##*/}
# The numbers of all of them, for the end of the job.
echo "$$" >>"${w%/*}/pids"
log() { echo "$*" >>"$w/log"; }
violation() { echo "$*" >>"$w/violations"; }
[ ! -f "$w/locale" ] || [ "${LC_ALL:-}" == C ] || violation "$name runs in ${LC_ALL:-no locale}"
# fails: true when the test wants this command to fail.
fails() { [ -f "$w/fails" ] && grep -qE -- "$(cat "$w/fails")" <<<"$1"; }
# take NAME FILE: the first line of FILE to the variable NAME, without a process: thousands of these
# programs start in a test, and a process is most of what each costs.
take() { read -r "$1" 2>/dev/null <"$2"; }
alive() {
    local pid
    [ -f "$1" ] && take pid "$1" && kill -0 "$pid" 2>/dev/null
}
# strike: sends the signal in the file signal-in-spawn, once, to everything in the terminal.
strike() {
    ! mv "$w/signal-in-spawn" "$w/struck" 2>/dev/null ||
        kill "-$(cat "$w/struck")" -- "-$(cat "$w/terminal")"
}
# utc PORT: the driver has restarted the port.
utc() {
    echo utc >"$w/clock/$1"
    if alive "$w/steering/$1"; then violation "$1 restarted while the system clock follows it"; fi
}
is_up() {
    local flags
    take flags "$w/sys/class/net/$1/flags"
    [ $((flags & 1)) -eq 1 ]
}
# carrier PORT ON [MORE]: the carrier of PORT and the counts of its changes, bounced MORE times.
carrier() {
    local dir=$w/sys/class/net/$1 now downs ups more=${3:-0}
    take now "$dir/carrier"
    [ "$now" != "$2" ] || return 0
    echo "$2" >"$dir/carrier"
    take downs "$dir/carrier_down_count" && take ups "$dir/carrier_up_count"
    # Whole for every reader; the losses last, so that none is seen to be back too early.
    echo $((ups + more + $2)) >"$dir/ups.new" && mv "$dir/ups.new" "$dir/carrier_up_count"
    echo $((downs + more + 1 - $2)) >"$dir/downs.new"
    mv "$dir/downs.new" "$dir/carrier_down_count"
}
# links [MORE]: the carrier of every port, from the cables; a file in `cut` cuts the one of tx1.
links() {
    local a b on more=${1:-0}
    take a "$w/cables"
    set -- $a
    while [ $# -ge 2 ]; do
        a=$1 b=$2 on=0
        if is_up "$a" && is_up "$b"; then on=1; fi
        [ "$a" != tx1 ] || [ -z "$(ls "$w/cut")" ] || on=0
        carrier "$a" "$on" "$more"
        carrier "$b" "$on" "$more"
        shift 2
    done
}
SHARED
        cat
    } >"$1/$2"
    chmod +x "$1/$2"
}

stand_in "$bin" uname <<'STANDIN'
case $1 in -s) echo Linux ;; -m) echo x86_64 ;; *) echo test-kernel ;; esac
STANDIN
stand_in "$bin" id <<'STANDIN'
# The user `tester`; the file `group` has the name and the number of the user's group.
[ ! -f "$w/group" ] || read -r group gid <"$w/group"
case $1 in
-G) echo "1000 20" ;;
-g) echo "${gid:-1000}" ;;
-gn) echo "${group:-people}" ;;
-un) echo tester ;;
*) echo 1000 ;;
esac
STANDIN
# Writes down what the real one would give another owner: with -h a link itself, without it what the
# link leads to.
stand_in "$bin" chown <<'STANDIN'
links='' deep=
while [[ $1 == -* ]]; do
    [[ $1 != *h* ]] || links=1
    [[ $1 != *R* ]] || deep=1
    shift
done
shift
for path in "$@"; do
    if [ -n "$deep" ]; then
        find "$path"
    elif [ -L "$path" ] && [ -z "$links" ]; then
        readlink "$path"
    else
        echo "$path"
    fi
done >>"$w/chowned"
STANDIN
stand_in "$bin" timedatectl <<'STANDIN'
case $1 in
show) cat "$w/synchronised" 2>/dev/null || echo yes ;;
timesync-status)
    [ "$(cat "$w/service")" == systemd-timesyncd ] || exit 1
    printf '       Server: 192.0.2.1\n       Offset: -1.068ms\n        Delay: 2ms\n'
    ;;
esac
STANDIN
stand_in "$bin" chronyc <<'STANDIN'
echo "C0000201,192.0.2.1,3,1767225600.5,-0.000001068,2.5e-7,0.5,1.5,0.1,0.2,0.001,0.002,64.5,Normal"
STANDIN
stand_in "$bin" pgrep <<'STANDIN'
[ "$1" == -x ] || violation "pgrep $*"
code=1
if [ "$2" == phc2sys ] && [ -f "$w/phc2sys-pids" ]; then
    while read -r pid; do
        ! kill -0 "$pid" 2>/dev/null || { echo "$pid" && code=0; }
    done <"$w/phc2sys-pids"
fi
! grep -qx "$2" "$w/running" 2>/dev/null || { echo 1 && code=0; }
exit "$code"
STANDIN
# For a job that gives them the names ps and rm. The first is a signal that comes while the root
# part asks for the start time of txs, the second a SIGKILL of setup.sh when it has removed a file.
stand_in "$bin" ps-in-spawn <<'STANDIN'
if [[ " $* " == *lstart=* ]] && [ -f "$w/signal-in-spawn" ] &&
    [[ $(tail -qn 1 "$w"/data/logs/*/commands.txt) == *" txs tx"* ]]; then
    strike
fi
exec /bin/ps "$@"
STANDIN
stand_in "$bin" rm-and-kill <<'STANDIN'
/bin/rm "$@"
if [ -f "$w/kill-after" ] && [[ $* == *"/run-sender/$(cat "$w/kill-after")" ]]; then
    /bin/rm "$w/kill-after"
    kill -KILL "$PPID"
fi
STANDIN
stand_in "$bin" flock <<'STANDIN'
exec perl -e 'use Fcntl ":flock"; open(F, ">&=", 9) or exit 1;
    exit(flock(F, LOCK_EX | LOCK_NB) ? 0 : 1)'
STANDIN
stand_in "$bin" sudo <<'STANDIN'
[ ! -f "$w/no-sudo" ] || exit 1
if [ "$1 ${2:-}" == "-n -v" ] || [ "$1" == -v ]; then
    # Before the line of the log, for which the test waits.
    [ "$1" == -v ] || echo "$PPID" >"$w/refresher"
    log "sudo $*"
    now=$(date +%s)
    if [ -f "$w/sudo-lasts" ] &&
        [ $((now - $(cat "$w/typed" 2>/dev/null || echo 0))) -gt "$(cat "$w/sudo-lasts")" ]; then
        [ "$1" == -v ] || exit 1
        echo "a password is typed" >>"$w/passwords"
    fi
    echo "$now" >"$w/typed"
    exit
fi
log "sudo ${1##*/}"
# It asks as well when it has forgotten the password.
[ ! -f "$w/sudo-lasts" ] ||
    [ $(($(date +%s) - $(cat "$w/typed"))) -le "$(cat "$w/sudo-lasts")" ] ||
    echo "a password is typed" >>"$w/passwords"
echo "$$" >"$w/root-pid"
echo "$$" >"$w/sudo-pid"
[ ! -f "$w/locale" ] || export LC_ALL="$(cat "$w/locale")"
[ ! -f "$w/late-socket" ] || mv "$w/late-socket" "$w/proc/net/packet"
[ ! -f "$w/sudo-pty" ] || exec python3 -I "${0%/*}/pty-sudo" "$w" "$@"
exec "$@"
STANDIN
# What sudo with `use_pty` does when its standard input is no terminal and it does not lead its
# process group (exec_pty and exec_monitor of sudo 1.9): the command runs in a session and a
# terminal of its own, as a background process group there. Signals of the parent go to that group.
# At SIGHUP the terminal is gone, so that each write of the command fails. A monitor whose parent is
# gone sends the group SIGHUP, SIGTERM and then SIGKILL.
cat >"$bin/pty-sudo" <<'STANDIN'
import fcntl, os, select, signal, sys, termios, time

world, command = sys.argv[1], sys.argv[2:]
leader, follower = os.openpty()
from_parent, to_monitor = os.pipe()
from_monitor, to_parent = os.pipe()
monitor = os.fork()
if monitor == 0:
    for fd in (leader, to_monitor, from_monitor):
        os.close(fd)
    os.setsid()
    fcntl.ioctl(follower, termios.TIOCSCTTY, 0)
    for number in (signal.SIGHUP, signal.SIGINT, signal.SIGTERM):
        signal.signal(number, signal.SIG_IGN)
    with open(os.path.dirname(world) + "/pids", "a") as file:
        print(os.getpid(), file=file)
    child = os.fork()
    if child == 0:
        os.setpgid(0, 0)
        for number in (signal.SIGHUP, signal.SIGINT, signal.SIGTERM):
            signal.signal(number, signal.SIG_DFL)
        os.dup2(follower, 1)
        os.dup2(follower, 2)
        for fd in (follower, from_parent, to_parent):
            os.close(fd)
        with open(world + "/root-pid", "w") as file:
            print(os.getpid(), file=file)
        with open(os.path.dirname(world) + "/pids", "a") as file:
            print(os.getpid(), file=file)
        os.execvp(command[0], command)
    try:
        os.setpgid(child, child)
    except OSError:
        pass  # It has done so itself.
    while True:
        pid, status = os.waitpid(child, os.WNOHANG | os.WUNTRACED)
        if pid and os.WIFSTOPPED(status):
            with open(world + "/violations", "a") as file:
                print("the root part was stopped by its terminal", file=file)
            os.killpg(child, signal.SIGKILL)
        elif pid:
            os.write(to_parent, bytes([os.waitstatus_to_exitcode(status) & 255]))
            os._exit(0)
        if not select.select([from_parent], [], [], 0.05)[0]:
            continue
        number = os.read(from_parent, 1)
        if number:
            os.killpg(child, number[0])
            continue
        with open(world + "/sudo-pty") as file:
            grace = float(file.read())
        os.killpg(child, signal.SIGHUP)
        os.killpg(child, signal.SIGTERM)
        time.sleep(grace)
        os.killpg(child, signal.SIGKILL)
        os._exit(1)

for fd in (follower, from_parent, to_parent):
    os.close(fd)
gone = []


def forward(number, _frame):
    if number == signal.SIGHUP:
        gone.append(number)
    os.write(to_monitor, bytes([number]))


for number in (signal.SIGHUP, signal.SIGINT, signal.SIGTERM):
    signal.signal(number, forward)
while True:
    if gone and leader is not None:
        os.close(leader)
        leader = None
    ready = select.select([from_monitor] + [leader] * (leader is not None), [], [], 0.05)[0]
    if leader in ready:
        try:
            text = os.read(leader, 4096)
        except OSError:
            text = b""
        if text:
            os.write(1, text)
            continue
        # Nobody has the other end open any more.
        os.close(leader)
        leader = None
    if from_monitor in ready:
        status = os.read(from_monitor, 1)
        sys.exit(status[0] if status else 1)
STANDIN
stand_in "$bin" softes664-scope <<'STANDIN'
if [ "$1" == status ]; then
    # An agent that does nothing meanwhile.
    [ ! -f "$w/agent-stalls" ] || exec sleep 100
    [ ! -f "$w/reserved" ] || { take line "$w/reserved" && echo "$line"; }
    [ -f "$w/agent-status" ] && take code "$w/agent-status"
    exit "${code:-0}"
fi
log "$1"
[ ! -f "$w/refuse-reservation" ] || exit 125
who=
while [ "$1" != -- ]; do
    [ "$1" != --who ] || who=$2
    shift
done
shift
echo "all: reserved by $who: a test (1, 2 s)" >"$w/reserved"
trap : HUP INT TERM
# As in reserve: Ctrl-C has its meaning for the command, which is waited for whatever comes.
perl -e '$SIG{INT} = "DEFAULT"; exec { $ARGV[0] } @ARGV' "$@" &
child=$!
while :; do
    code=0
    wait "$child" || code=$?
    kill -0 "$child" 2>/dev/null || break
done
rm -f "$w/reserved"
exit "$code"
STANDIN
stand_in "$bin" setpriv <<'STANDIN'
[ "$1" != --version ] || exec echo "setpriv, a stand-in"
log "setpriv $*"
rights=yes clocks=yes
while [[ $1 == --* ]]; do
    case $1 in
    --reuid | --regid | --groups) shift ;;
    --clear-groups) clocks=no ;;
    --ambient-caps=-all) rights=no ;;
    esac
    shift
done
[ "$1 $clocks" != "test no" ] || [ -f "$w/clock-readable" ] || exit 1
RIGHTS=$rights CLOCKS=$clocks exec "$@"
STANDIN
stand_in "$bin" systemctl <<'STANDIN'
take now "$w/service"
case $1 in
is-active)
    if [ "$(cat "$w/kill-after" 2>/dev/null)" == start ] && rm "$w/kill-after"; then
        read -r pid _ <"$w/run-sender/lock"
        kill -KILL "$pid"
    fi
    # Active when one of those named is.
    shift 2
    [[ " $* " == *" $now "* ]] && exit 0 || exit 3
    ;;
esac
log "systemctl $*"
if fails "systemctl $*"; then exit 1; fi
[ "$1" != start ] || [ ! -f "$w/slow-back" ] || sleep "$(cat "$w/slow-back")"
[ "$1" != stop ] || echo none >"$w/service"
if [ "$1" == start ] && grep -q "^11000 " "$w/rate"; then
    violation "the time service starts while the system clock runs 10 % wrong"
fi
[ "$1" != start ] || echo "$2" >"$w/service"
STANDIN
stand_in "$bin" sysctl <<'STANDIN'
[ "$1" != -n ] || exec cat "$w/proc/sys/$2"
[ "$1 $2" == "-q -w" ] || violation "sysctl $*"
log "sysctl $*"
path=${3%%=*}
echo "${3#*=}" >"$w/proc/sys/$path"
STANDIN
# The file qdiscs/PORT has what somebody has set there; without it the port has the kernel's own.
stand_in "$bin" tc <<'STANDIN'
[ "$1 $3" == "qdisc dev" ] || violation "tc $*"
file=$w/qdiscs/$4
if [ "$2" == show ]; then
    cat "$file" 2>/dev/null ||
        printf 'qdisc mq 0: root\nqdisc fq_codel 0: parent :1 limit 10240p flows 1024\n'
    exit 0
fi
log "tc $*"
case " $* " in
*" mqprio "*)
    if [ "$(cat "$w/queues/$4")" -lt 2 ]; then
        echo "Error: sch_mqprio_lib: Queues 1:1 for TC 1 exceed the 1 TX queues available." >&2
        exit 2
    fi
    printf 'qdisc mqprio 100: root tc 2 map 1 1 1 0\n             queues:(0:0) (1:1)\n' >"$file"
    ;;
*" etf "*) echo "qdisc etf 8001: parent 100:1 clockid TAI delta 500000 offload on" >>"$file" ;;
*" del "*)
    if [ ! -f "$file" ]; then
        echo "Error: Cannot delete qdisc with handle of zero." >&2
        exit 2
    fi
    rm "$file"
    ;;
esac
STANDIN
stand_in "$bin" ip <<'STANDIN'
case "$1 $2" in
"-o addr") cat "$w/address/$5" ;;
"-o -4" | "-o -6")
    # Of all tables, and those of the kernel among them, in the words of iproute2.
    if [ "$3 $4 $5 $6" != "route show table all" ] || [ $# -ne 6 ]; then
        violation "ip $*"
        exit 255
    fi
    if fails "ip $*"; then exit 1; fi
    if [ "$2" == -4 ]; then
        echo "192.0.2.0/24 dev eth0 proto kernel scope link src 192.0.2.7"
        echo "local 192.0.2.7 dev eth0 table local proto kernel scope host src 192.0.2.7"
        cat "$w/route"/*
        exit
    fi
    for file in "$w/sys/class/net"/*; do
        port=${file##*/}
        is_up "$port" && [ "$(cat "$w/proc/sys/net/ipv6/conf/$port/disable_ipv6")" == 0 ] ||
            continue
        echo "fe80::/64 dev $port proto kernel metric 256 pref medium"
        echo "local fe80::1 dev $port table local proto kernel metric 0 pref medium"
        # An older kernel does not say who made this one.
        [ "$port" == cap0 ] && made= || made="proto kernel "
        echo "multicast ff00::/8 dev $port table local ${made}metric 256 pref medium"
    done
    cat "$w/route6"/* 2>/dev/null
    exit 0
    ;;
"-o "*) violation "ip $*" && exit 255 ;;
"link set")
    port=$4
    log "ip $*"
    if fails "ip $*"; then exit 1; fi
    file=$w/sys/class/net/$port/flags
    take flags "$file"
    flags=$((flags))
    shift 4
    while [ $# -gt 0 ]; do
        case "$1 ${2:-}" in
        "arp on") flags=$((flags & ~0x80)) && shift ;;
        "arp off") flags=$((flags | 0x80)) && shift ;;
        "multicast on") flags=$((flags | 0x1000)) && shift ;;
        "multicast off") flags=$((flags & ~0x1000)) && shift ;;
        up*)
            flags=$((flags | 1))
            # igb keeps fewer queues when it opens a port for the first time.
            [ ! -f "$w/loses-queues" ] || rm -rf "$w/sys/class/net/$port/queues"/tx-[4-7]
            ;;
        down*)
            [ $((flags & 1)) -eq 0 ] || utc "$port"
            flags=$((flags & ~1))
            ;;
        esac
        shift
    done
    printf '0x%x\n' "$flags" >"$file"
    more=0
    [ ! -f "$w/bounces-on" ] || take more "$w/bounces-on"
    links "$more"
    ;;
esac
exit 0
STANDIN
# The device of card-check.example.toml in the cable of tx1: `open N` and `close N` a contact, which
# works only between `prepare` and `release`.
stand_in "$bin" cable-switch <<'STANDIN'
log "cable-switch $*"
if fails "cable-switch $*"; then
    echo "trying" && echo "cable-switch: $* got no answer" >&2
    exit 1
fi
for file in "$w/recorders"/*; do
    if [[ $1 == prepare || $1 == release ]] && alive "$file"; then
        violation "cable-switch $1 while a recorder runs"
    fi
done
case $1 in
prepare) : >"$w/prepared" ;;
release) rm -f "$w/prepared" ;;
open)
    [ -f "$w/prepared" ] || violation "cable-switch $* without prepare"
    [ -f "$w/cut-does-nothing" ] || : >"$w/cut/$2"
    ;;
close) [ -f "$w/stays-away" ] || rm -f "$w/cut/$2" ;;
esac
links "$(cat "$w/bounces" 2>/dev/null || echo 0)"
STANDIN
stand_in "$bin" timeout <<'STANDIN'
seconds=$3
[ "$1 $2 $3" == "-k 5 30" ] || [[ "$1 $2 $4 $5" == "-k 1 softes664-scope status" ]] ||
    violation "timeout $*"
shift 3
[ "$1" == softes664-scope ] || exec "$@"
"$@" &
child=$!
for ((i = 0; i < seconds * 20; i++)); do
    sleep 0.05
    kill -0 "$child" 2>/dev/null && continue
    wait "$child"
    exit "$?"
done
kill "$child"
exit 124
STANDIN
stand_in "$bin" ethtool <<'STANDIN'
port=${2:-$1}
restarts() {
    log "ethtool $*"
    if fails "ethtool $*"; then exit 1; fi
    utc "$port"
}
quiet() {
    if alive "$w/recorders/$port"; then violation "ethtool $* while a recorder runs on it"; fi
}
case $1 in
--version | -i | -a | -T) echo "ethtool $*" ;;
-k)
    read -r gro rxvlan <"$w/offloads/$port"
    printf 'Features for %s:\ngeneric-receive-offload: %s\nrx-vlan-offload: %s\n' "$port" \
        "$gro" "$rxvlan"
    ;;
-s)
    # What is set already restarts nothing.
    shift 2
    set -- "$port" "$@"
    case $3 in on) new=auto ;; *) new=$3 ;; esac
    take now "$w/speed/$port"
    if [ "$now" == "$new" ]; then
        log "ethtool -s $*"
    else
        quiet -s "$@"
        restarts -s "$@"
        echo "$new" >"$w/speed/$port"
    fi
    ;;
-A | --set-eee) restarts "$@" ;;
-K)
    [ "$3 $5" == "gro rxvlan" ] || violation "ethtool $*"
    quiet "$@"
    log "ethtool $*"
    echo "$4 $6" >"$w/offloads/$port"
    ;;
-L)
    quiet "$@"
    restarts "$@"
    [ -f "$w/queues-stay" ] || echo "$4" >"$w/queues/$port"
    ;;
-G)
    if [ "$3" == rx ]; then
        restarts "$@"
        echo "$4" >"$w/ring/$port"
        if alive "$w/recorders/$port"; then : >"$w/recorders/$port.restarted"; fi
    else
        log "ethtool $*"
        utc "$port"
    fi
    ;;
-l)
    if fails "ethtool $*"; then exit 1; fi
    take now "$w/queues/$port"
    most=4
    [ "$(cat "$w/one-queue" 2>/dev/null)" != "$port" ] || most=1 now=1
    printf 'Channel parameters for %s:\nPre-set maximums:\nRX:\t\tn/a\nCombined:\t%s\n' \
        "$port" "$most"
    printf 'Current hardware settings:\nRX:\t\tn/a\nCombined:\t%s\n' "$now"
    ;;
-g)
    take now "$w/ring/$port"
    printf 'Ring parameters:\nMaximums:\nRX:\t\t4096\nTX:\t\t4096\nCurrent:\nRX:\t\t%s\n' "$now"
    ;;
*)
    take speed "$w/speed/$port"
    printf 'Settings for %s:\n\tAdvertised link modes:  10baseT/Half 10baseT/Full\n' "$port"
    printf '\t                        100baseT/Half 100baseT/Full\n'
    printf '\tAdvertised pause frame use: Symmetric\n'
    if [ "$speed" == auto ]; then
        printf '\tSpeed: 1000Mb/s\n\tDuplex: Full\n\tAuto-negotiation: on\n'
    else
        printf '\tSpeed: %sMb/s\n\tDuplex: Full\n\tAuto-negotiation: off\n' "$speed"
    fi
    ;;
esac
STANDIN
stand_in "$bin" hwstamp_ctl <<'STANDIN'
file=$w/stamps/$2
if [ $# -gt 2 ]; then
    log "hwstamp_ctl $*"
    echo "$4 $6" >"$file"
fi
read -r tx rx <"$file"
printf 'current settings:\ntx_type %s\nrx_filter %s\n' "$tx" "$rx"
STANDIN
stand_in "$bin" phc_ctl <<'STANDIN'
log "phc_ctl $*"
if [ "${4:-}" == set ] && [ ! -f "$w/clock-stuck" ]; then echo tai >"$w/clock/$1"; fi
STANDIN
stand_in "$bin" phc2sys <<'STANDIN'
[ "$1" != -v ] || exec echo "phc2sys, a stand-in"
log "phc2sys $*"
echo "$$" >>"$w/phc2sys-pids"
take clock "$w/clock/$3"
if [ "$clock" != tai ]; then violation "phc2sys follows $3, which is not at TAI"; fi
if [ "$5" == CLOCK_REALTIME ]; then
    for file in "$w/steering"/*; do
        ! alive "$file" || violation "two programs steer the system clock"
    done
    echo "$$" >"$w/steering/$3"
    [[ " $* " == *" -S 0.0 -F 0.0 "* ]] || violation "phc2sys may step the system clock"
    # The most it can do, and leaves behind.
    echo "11000 -32000000" >"$w/rate"
fi
offset=12
[ ! -f "$w/unsettled" ] || offset=5000
# One process, with phc2sys in its command line, by which setup.sh knows it.
exec perl -e '
    my ($world, $offset) = @ARGV;
    $| = 1;
    while (-d $world) {
        print "phc2sys[2.000]: CLOCK_REALTIME phc offset $offset s2 freq +100 delay 500\n";
        select(undef, undef, undef, 0.02);
    }' "$w" "$offset"
STANDIN
stand_in "$bin" cc <<'STANDIN'
while [ "$1" != -o ]; do shift; done
cp "${0%/*}/built-${2##*/}" "$2"
STANDIN
stand_in "$bin" built-clocks <<'STANDIN'
[ "$1" != --step ] || exec cat "$w/step"
count=0
if [ "$1" == -n ]; then
    count=$2
    shift 2
else
    log "clocks $*"
    echo "$$" | tee -a "$w/pids" >"$w/clocks-pid"
fi
exec perl -MTime::HiRes=time -e '
    my ($world, $count, @ports) = @ARGV;
    # A file that is being written has no line for a moment.
    sub clock {
        my $line;
        until (defined $line || !-d $world) {
            open(my $file, "<", "$world/clock/$_[0]") or next;
            $line = <$file>;
        }
        return $line // "";
    }
    $| = 1;
    my $mute = "";
    if (open(my $file, "<", "$world/no-reading")) { chomp($mute = <$file>) }
    for (my $n = 1; -d $world; $n++) {
        for my $port (@ports) {
            next if $port eq $mute;
            my $offset = clock($port) eq "utc\n" ? 0 : 37000000040;
            printf "%s %d000 %d 900 1000\n", $port, time * 1000000, $offset;
        }
        exit 0 if $n == $count;
        select(undef, undef, undef, 0.1);
    }' "$w" "$count" "$@"
STANDIN
stand_in "$bin" built-txs <<'STANDIN'
case $1 in
--tai-offset) exec cat "$w/tai" ;;
--set-tai-offset)
    log "txs $*"
    echo "$2" >"$w/tai"
    exit
    ;;
--clock-rate) exec cat "$w/rate" ;;
--set-clock-rate)
    log "txs $*"
    if fails "txs $*"; then exit 3; fi
    for file in "$w/steering"/*; do
        if alive "$file"; then violation "the rate is set while phc2sys still steers"; fi
    done
    echo "$2 $3" >"$w/rate"
    exit
    ;;
--drop-slew) log "txs $*" && exit ;;
esac
log "txs $1 $2"
# Where the start time is not asked for by a command: as soon as it is written down.
if [ -f "$w/signal-in-spawn" ]; then sleep 0.5 && strike; fi
echo "$$" >>"$w/pids"
take clock "$w/clock/$1"
[ "$clock" == tai ] || violation "txs on $1, whose clock is not at TAI"
take carrier "$w/sys/class/net/$1/carrier"
[ "$carrier" == 1 ] || violation "txs on $1, which has no link"
[ -s "$2" ] || violation "txs without a schedule: $2"
[ -f "$w/txs-seconds" ] && take seconds "$w/txs-seconds"
trap 'kill "$!"; exit 1' TERM INT HUP
sleep "${seconds:-0.1}" &
wait $!
late=0 left=0
[ -f "$w/late" ] && take left "$w/late"
if [ "$left" -gt 0 ]; then
    late=2
    echo $((left - 1)) >"$w/late"
fi
echo "a log" >"$4"
echo "txs $1: frames=5600 sent=5600 send_errors=0 late=$late dropped_missed=0 dropped_invalid=0" \
    "worst_wakeup_ns=20000 no_stamp=0 own_fcs_unsupported=0"
STANDIN

stand_in "$packed" softes664-capture-agent <<'STANDIN'
port=$2 config=$4 output=$6
end() {
    log "recorder ends $port $1"
    echo "softes664-capture-agent 0.1.0: $2" >&2
    exit "$1"
}
for word in "$1" "$3" "$5" "$7"; do
    case $word in
    --interface | --config | --output | --mode | '') ;;
    *) end 2 "refused: \"$word\" is no option" ;;
    esac
done
echo "$$" >>"$w/pids"
[ "$port" != lo ] || end 2 "refused: interface lo has no PCI device"
dir=$w/sys/class/net/$port
[ ! -e "$output" ] || end 2 "refused: output path \"$output\" exists already"
is_up "$port" || end 2 "refused: interface $port is not up"
take vendor "$dir/device/vendor" && take device "$dir/device/device"
id=${vendor#0x}:${device#0x}
grep -q "^card=$id " "$config" || end 2 "refused: configuration file: no line of card $id"
[ "$RIGHTS" == yes ] || end 2 "refused: set-up failed: packet socket: Operation not permitted"
[ "$CLOCKS" == yes ] || end 2 "refused: start read failed: Permission denied"
take queues "$w/queues/$port"
if [ "$queues" != 1 ]; then
    utc "$port"
    echo 1 >"$w/queues/$port"
fi
echo "off off" >"$w/offloads/$port"
# The recording ports as the check has to make them.
take flags "$dir/flags" && [ $((flags & 0x1080)) -eq 128 ] ||
    violation "ARP or multicast is on at $port"
take ipv6 "$w/proc/sys/net/ipv6/conf/$port/disable_ipv6" && [ "$ipv6" == 1 ] ||
    violation "IPv6 is on at $port"
take power "$dir/device/power/control" && [ "$power" == on ] || violation "$port may go to sleep"
take steering "$dir/queues/rx-0/rps_cpus" && [ "$steering" == 0 ] ||
    violation "packet steering is on at $port"
take speed "$w/speed/$port" && [[ $speed =~ ^(10|100)$ ]] ||
    violation "the speed of $port is not fixed"
echo "$$" >"$w/recorders/$port"
rm -f "$w/recorders/$port.restarted"
if [ "$(cat "$w/recorder-unseen" 2>/dev/null)" != "$port" ]; then
    mkdir -p "$w/proc/$$"
    ln -s "$0" "$w/proc/$$/exe"
    printf 'CapEff:\t%s\n' "$(cat "$w/recorder-rights" 2>/dev/null || echo 0000000000003000)" \
        >"$w/proc/$$/status"
fi
exec perl -e '
    my ($world, $port, $output) = @ARGV;
    my $stop;
    $SIG{INT} = $SIG{TERM} = sub { $stop = 1 };
    sub add {
        open(my $file, ">>", $_[0]) or exit 1;
        print $file $_[1];
    }
    # The list of the packet sockets, as long as this runs with a line of its own.
    sub sockets {
        my ($line) = @_;
        my $file = "$world/proc/net/packet";
        open(my $lock, ">", "$world/sockets") or exit 1;
        flock($lock, 2) or exit 1;
        open(my $in, "<", $file) or exit 1;
        my $own = $$;
        my @lines = grep { !/ $own$/ } <$in>;
        open(my $out, ">", "$file.new") or exit 1;
        print $out @lines, $line;
        close($out) && rename("$file.new", $file) or exit 1;
    }
    sub end {
        my ($status, $cause) = @_;
        sockets("");
        add("$world/log", "recorder ends $port $status\n");
        unlink "$world/recorders/$port", "$world/proc/$$/exe";
        print STDERR "softes664-capture-agent 0.1.0: $cause\n" if $cause;
        exit $status;
    }
    sub first {
        open(my $file, "<", $_[0]) or return "";
        return <$file> // "";
    }
    # At a loss of the link it goes on, or does what the last line REGEX WORD of the file losses
    # says whose REGEX matches the path of the recording.
    my $what = "";
    if (open(my $file, "<", "$world/losses")) {
        while (<$file>) {
            my ($where, $word) = split;
            $what = $word if $output =~ /$where/;
        }
    }
    my $count = "$world/sys/class/net/$port/carrier_down_count";
    my $lost = first($count);
    sub link_lost {
        my $now = first($count);
        return if $now eq "" || $now == $lost;
        end(1, "aborted: a loss of the link was found 29395651 ns after the read before, "
            . "too late to mark it") if $what eq "late";
        end(1, "aborted: the driver restarted the port") if $what eq "other";
        add($output, "loss\n" x ($now - $lost)) if $what ne "hides";
        $lost = $now;
    }
    chomp(my $index = first("$world/sys/class/net/$port/ifindex"));
    sockets("0000000000000000 3      3    0003   $index     1 0      1000   $$\n");
    add("$world/log", "recorder begins $port\n");
    add($output, "blocks\n");
    while (-d $world) {
        my $stopped = $stop;
        link_lost();
        if ($stopped) {
            open(my $file, "<", "$world/sys/class/net/$port/carrier");
            end(1, "aborted: the carrier is absent at the end read") if <$file> != 1;
            end(0);
        }
        end(1, "aborted: the clock of the card moved by 9 ns")
            if -e "$world/recorders/$port.restarted";
        select(undef, undef, undef, 0.05);
    }' "$w" "$port" "$output"
STANDIN
stand_in "$packed" card_check <<'STANDIN'
log "card_check $1"
echo "$*" >>"$w/checks"
if [ "$1" == rate ]; then
    if [ -f "$w/rate-fails" ]; then
        printf 'fail clock cap0: no figure: 2 hours count, 3 are needed\nresult FAIL\n'
        exit 1
    fi
    # Each clock that is asked for has to be in the readings.
    readings=$3 && shift 5
    while [ $# -gt 0 ]; do
        if [ "$1" != --clock ] || ! grep -q "^$2 " "$readings"; then
            printf 'fail clock %s: no reading\nresult FAIL\n' "$2"
            exit 1
        fi
        shift 2
    done
    set -- rate --clocks "$readings"
    # A clock whose offset is not the same in all readings was set.
    moved=$(awk 'seen[$1] != "" && seen[$1] != $3 { print $1; exit } { seen[$1] = $3 }' "$3")
    if [ -n "$moved" ]; then
        printf 'fail clock %s: no figure: it moved\nresult FAIL\n' "$moved"
        exit 1
    fi
    ppb=$(cat "$w/rate-ppb" 2>/dev/null || echo 1234)
    hours=$(cat "$w/rate-hours" 2>/dev/null || echo 3)
    awk '{ print $1 }' "$3" | sort -u | while read -r port; do
        printf '%s\n' "hours $port $hours" "timebase_ppb $port $ppb"
        # The other clocks have one more.
        hours=$((${hours%% *} + 1))
    done
    echo "result PASS"
    exit
fi
recording=$3 status=$5 want=0 losses=0 mark=
while [ $# -gt 0 ]; do
    [ "$1" != --want-status ] || want=$2
    [ "$1" != --losses ] || losses=$2
    [ "$1" != --mark ] || mark=$2
    shift
done
port=${recording##*/} && port=${port%.pcapng}
error=812 frames=5600 bad=
[ -s "$recording" ] || bad="no recording"
if [ -f "$w/errors" ]; then
    read -r where value <"$w/errors"
    [[ $recording != *"$where"* ]] || error=$value
fi
if [ -f "$w/errors-rise" ] && [[ $recording == *"$(cat "$w/errors-rise")"* ]]; then
    n=$(($(cat "$w/rise" 2>/dev/null || echo 0) + 1))
    echo "$n" >"$w/rise"
    error=$((1000 + 3000 * n))
fi
if grep -qx "$port" "$w/silent" 2>/dev/null; then frames=0 bad="5600 frames are missing"; fi
if [ -f "$w/check-fails" ] && [[ $recording == *"$(cat "$w/check-fails")"* ]]; then
    bad="3 frames are missing"
fi
found=$(grep -c '^loss$' "$recording")
[ "$status" != 0 ] || [ "$found" == "$losses" ] || bad="link_losses is $found, not $losses"
if [ -n "$mark" ] && [ -f "$w/wrong-mark" ] && [[ $recording =~ $(cat "$w/wrong-mark") ]]; then
    bad="no single mark of $losses losses at the first frame of sending $mark"
fi
[ "$status" == "$want" ] || bad="exit status $status"
printf '%s\n' "frames_sent 5600" "frames_recorded $frames" "frames_matched $frames" \
    "card_drops 0" "socket_drops 0" "link_losses $found" "stamp_acc_ns $error" \
    "difference_median_ns 500" "spread_ns 60" "reading_error_ns 200"
[ -n "$bad" ] || exec echo "result PASS"
echo "fail $bad"
echo "result FAIL"
exit 1
STANDIN
stand_in "$packed" gen_scenario <<'STANDIN'
if [ -f "$w/gen-seconds" ]; then
    log "gen_scenario $2"
    perl -e 'select(undef, undef, undef, $ARGV[0])' "$(cat "$w/gen-seconds")"
fi
for file in A.sch B.sch table.bin scope.pcapng; do echo "$2" >"$3/$2.$file"; done
STANDIN
# The capture agent of the pack. Its `capture` does what the service does for it: it sets the cards,
# runs the recorders and puts the cards back.
stand_in "$packed" softes664-scope <<'STANDIN'
value() { sed -n "s/^$1 = \"\(.*\)\"/\1/p" "$w/agent.toml"; }
case $1 in
--version) exec echo "softes664-scope 9.9.9" ;;
info)
    # Without a number for each network, and without statistics too, they are unknown.
    exec perl -e '
        open(my $file, "<:raw", $ARGV[0]) or die;
        local $/;
        my $text = <$file>;
        my $block = substr($text, -unpack("V", substr($text, -4)));
        my ($type, $length, $pen, $kind) = unpack("V3 v", $block);
        my $drops = "unknown";
        if ($type == 0xBAD && $kind == 3 && unpack("v", substr($block, 40)) == 2) {
            $drops = sprintf("A %d, B %d", unpack("Q<2", substr($block, 48)));
        }
        print "end system: card-check\ndrops: $drops\n";' "$2"
    ;;
status)
    alive "${3#unix://}" && exit 0
    echo "softes664-scope status: not reached" >&2
    exit 1
    ;;
agent)
    if [ -f "$w/agent-refuses" ] || [ "$RIGHTS $CLOCKS" != "yes yes" ]; then
        echo "agent: the rights of the agent are missing" >&2
        exit 2
    fi
    log "agent begins"
    cp "$3" "$w/agent.toml"
    exec perl -e '
        my ($world, $socket) = @ARGV;
        $SIG{TERM} = $SIG{INT} = sub {
            unlink $socket;
            open(my $log, ">>", "$world/log");
            print $log "agent ends\n";
            exit 0;
        };
        open(my $file, ">", $socket) or exit 1;
        print $file "$$\n";
        close $file;
        select(undef, undef, undef, 0.05) while -d $world;' "$w" "$(value socket)"
    ;;
esac
[ "$1" == capture ] || exit 1
while [ $# -gt 0 ]; do
    case $1 in
    --host) socket=${2#unix://} ;;
    --table) table=$2 ;;
    -o) stem=${2%.scope.pcapng} ;;
    esac
    shift
done
alive "$socket" || exit 1
[ "$RIGHTS" == no ] || violation "capture has rights that it does not need"
[ -s "$table" ] || violation "no table $table"
speed=100
[[ $table != */CC-10.* ]] || speed=10
log "capture begins $speed"
steered() {
    local file
    for file in "$w/steering"/*; do
        ! alive "$file" || violation "the agent $1 its cards while a clock is steered"
    done
}
# Whoever speaks to it is a program of its own; what it starts here has the rights of the agent.
export RIGHTS=yes CLOCKS=yes
trap 'stop=1' INT TERM
steered sets
ports=($(value name)) nets=(A B) old=() pids=() codes=() stop=
for i in "${!ports[@]}"; do
    old[i]=$(cat "$w/speed/${ports[i]}")
    ethtool -s "${ports[i]}" speed "$speed" duplex full autoneg off
    "$(value recorder)" --interface "${ports[i]}" --config "$(value recorder_config)" \
        --output "$stem-${nets[i]}.text" --mode adapter 2>"$stem-${nets[i]}.err" &
    pids[i]=$!
    until [ -s "$stem-${nets[i]}.text" ]; do sleep 0.05; done
done
echo "started a.scope.pcapng; Ctrl-C stops" >&2
until [ -n "$stop" ]; do sleep 0.05; done
end=0 losses=()
for pid in "${pids[@]}"; do kill -INT "$pid"; done
for i in "${!ports[@]}"; do
    codes[i]=0
    wait "${pids[i]}" || codes[i]=$?
    losses[i]=$(grep -c '^loss$' "$stem-${nets[i]}.text")
done
steered "puts back"
for i in "${!ports[@]}"; do
    [ ! -f "$w/cards-stay" ] || break
    if [ "${old[i]}" == auto ]; then
        ethtool -s "${ports[i]}" autoneg on advertise 0x00f
    else
        ethtool -s "${ports[i]}" speed "${old[i]}" duplex full autoneg off
    fi
    # The link goes at that, which is no loss of the recording.
    take on "$w/sys/class/net/${ports[i]}/carrier"
    [ "$on" == 0 ] || { carrier "${ports[i]}" 0 && carrier "${ports[i]}" 1; }
done
echo "stopped a.scope.pcapng: 6 frames, 1 bytes, drops: some" >&2
# The drops of a recorder that gave up are not known, and then none are written.
[[ " ${codes[*]} " != *" 1 "* ]] && drops="0 0" || drops=
if [ -f "$w/viewer-statistics" ]; then
    # Lines REGEX WORDS: what a file whose path matches gets.
    while read -r where words; do
        [[ ! $stem =~ $where ]] || drops=$words
    done <"$w/viewer-statistics"
fi
frames-files "$stem" "${losses[0]}" "${losses[1]:-0}" "$drops"
for i in "${!ports[@]}"; do
    [ "${codes[i]}" -ne 0 ] || continue
    end=1
    echo "agent: port ${ports[i]}: the recorder stopped: $(tail -n 1 "$stem-${nets[i]}.err")" >&2
    mv "$stem-${nets[i]}.pcapng" "$stem-${nets[i]}.pcapng.failed"
done
echo "agent.toml sha256 0123"
echo "cards put back"
log "capture ends $end"
exit "$end"
STANDIN
# frames-files STEM LOSSES_A LOSSES_B DROPS: the files of a capture of 3 frames on each network, in
# the forms of the real ones; the losses in a block of the recordings that card_check above looks
# for. DROPS, for the statistics of the viewer file: two numbers, empty when they are not known,
# `none` for a file without statistics.
stand_in "$bin" frames-files <<'STANDIN'
exec perl -e '
    my ($world, $stem, @losses) = @ARGV;
    my $drops = pop @losses;
    sub block {
        my $size = length($_[1]) + 12;
        return pack("V2", $_[0], $size) . $_[1] . pack("V", $size);
    }
    sub padded { return $_[0] . "\0" x (-length($_[0]) & 3) }
    sub write_to {
        open(my $file, ">:raw", "$stem$_[0]") or die;
        print $file $_[1];
    }
    my $head = block(0x0A0D0D0A, pack("V v2 V2", 0x1A2B3C4D, 1, 0, 0xFFFFFFFF, 0xFFFFFFFF));
    my $interface = block(1, pack("v2 V v2 C x3", 1, 0, 0, 9, 1, 9) . pack("v2", 0, 0));
    my $scope = $head . block(0xBAD, padded("our own")) . $interface x 2;
    for my $n (0, 1) {
        my ($own, $pcap) = ($head . $interface, pack("V v2 V4", 0xA1B23C4D, 2, 4, 0, 0, 65535, 1));
        for my $i (0 .. 2) {
            my ($stamp, $data) = (1767225600999999998 + $i, "frame $i of $n" . "x" x $i);
            my $packet = pack("V4", $stamp >> 32, $stamp & 0xFFFFFFFF, (length $data) x 2)
                . padded($data);
            $own .= block(6, pack("V", 0) . $packet);
            $scope .= block(6, pack("V", $n) . $packet)
                unless $n + $i == 3 && -e "$world/viewer-misses";
            my $ns = $stamp % 1000000000;
            $pcap .= pack("V4", ($stamp - $ns) / 1000000000, $ns, (length $data) x 2) . $data;
        }
        $own .= block(0xBAD, padded("\n" . "loss\n" x $losses[$n]));
        write_to(("-A", "-B")[$n] . ".pcapng", $own);
        write_to(("-A", "-B")[$n] . ".pcap", $pcap);
    }
    # Tag, no flags, length and value: the frames, the drops, the time of the stop.
    my $statistics = pack("V v2 (v2 V Q<2)", 0, 3, 0, 1, 0, 16, 3, 3);
    $statistics .= pack("v2 V Q<2", 2, 0, 16, split(" ", $drops)) if $drops =~ /\d/;
    $statistics .= pack("v2 V Q<", 3, 0, 8, 1767225601000000000);
    $scope .= block(0xBAD, $statistics) if $drops ne "none";
    write_to(".scope.pcapng", $scope);' "$w" "$@"
STANDIN
