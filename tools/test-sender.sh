#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Offline tests of the sender tools in tools/sender/:
# 1. the schedule file reader, built natively into sch_check (cc, warnings as errors): on FS-02's
#    and FS-26's schedule files from gen_scenario it prints their networks, the record counts that
#    gen_scenario reported, and every record (time, length, flags, bytes) as a reader in perl,
#    written from the format's description, reads it; the same on two hand-written records;
# 2. on broken files (truncated header, wrong magic, wrong version, unknown network, truncated
#    record, record of length 0) sch_check exits 2 naming the error, and a header alone is an
#    empty schedule; sch_latest_t0 leaves room for the latest frame, also one at the end of the
#    range; a time that is not plain decimal digits within 64 bits (a sign, a space) is refused;
# 3. txs.c builds for Linux with zig cc, warnings as errors, and a copy with a deliberate warning
#    does not build, so the check is live; on x86_64 Linux the built txs is run where it needs no
#    port and no root: --tai-offset, the refusals that come before anything is sent, and one of them
#    with the reader of its stderr gone, which must not end it by SIGPIPE;
# 4. setup.sh against stand-ins for ethtool, ip, tc, sysctl, systemctl and phc2sys (each records its
#    arguments; phc2sys prints offsets) with its /sys and run folder in the temp dir: start sets up
#    both ports and starts two phc2sys; stop undoes it, puts the queue limits back and starts
#    chrony, also when run twice, and exits 1 when a step of it fails; start refuses a TAI offset of
#    0 without a command; a second start exits 3 and changes nothing, and of two at once exactly one
#    sets up; a stop for another OWNER leaves the set-up alone; a start that fails half-way (either
#    clock not settled, phc2sys ending, tc failing, a port without queues, a signal) is undone and
#    exits 1; a stop during a start leaves nothing of it; a stop that failed or was killed is done
#    again by the next one; of two stops at once the second waits and leaves a later start alone; a
#    start whose OWNER has been stopped already is refused, also when that stop came while the start
#    had not taken its lock yet; a port name with a dot reaches sysctl whole; a port with one queue
#    gets its queues and receive offloads back before all else, once, and one that cannot have two
#    queues, or does not get them, is named (`look` tells it too, and changes nothing); a port with a
#    qdisc of somebody else is refused in the same way, and stop removes only what start has set;
#    IPv6 and ARP come back as they were, on a port that start got to and on no other, and on for a
#    set-up of a setup.sh that did not keep them;
# 5. setup.sh's arguments for a machine that others use too, with stand-ins for hwstamp_ctl, phc_ctl,
#    clocks and txs as well: chrony or systemd-timesyncd, whichever runs, stopped and started again;
#    the kernel's TAI offset and the transmit stamps set and put back, or left alone when they are
#    right; the cards' clocks set to TAI before the system clock follows one, and a clock at UTC
#    refused before phc2sys starts; the rate of the system clock put back by stop and free, after a
#    start that failed or was killed, and a failure when it does not come back; speed 10; one
#    sending port; the second port's link cut and joined; every program called in the C locale,
#    whatever the caller's; wrong arguments. The cases before show
#    that a start without them does what it did.
# clocks.c builds for Linux without a warning and refuses wrong arguments.
# Needs cc, zig, cargo (gen_scenario) and perl; without zig it exits 1 with the install hint. Each
# setup.sh and txs run has a deadline, and no host is contacted.
# What it does not reach: clocks reading a clock, txs setting the TAI offset or the rate of the
# system clock, dropping the slew, and leaving stamps that are on alone; txs on a real port (launch
# times, stamps and the log's match of stamps to frames, dropped frames, SO_NOFCS, the stamping
# setting put back, also after a lost stderr), and setup.sh with the real commands (whether the
# driver accepts the settings), which only the bench run shows. Off x86_64 Linux txs is only built.
set -euo pipefail
export LC_ALL=C

root=$(cd "$(dirname "$0")/.." && pwd)
sender=$root/tools/sender
if ! command -v zig >/dev/null 2>&1; then
    echo "zig not found; install it with: brew install zig" >&2
    exit 1
fi
tmp=$(mktemp -d)
# Kills any phc2sys stand-in still running (each records its pid), then removes the temp dir.
cleanup() {
    local pid
    if [ -f "$tmp/phc2sys.pids" ]; then
        while read -r pid; do kill "$pid" 2>/dev/null || true; done <"$tmp/phc2sys.pids"
    fi
    rm -rf "$tmp"
}
trap cleanup EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

# Builds txs from SOURCE into OUT for the sender (x86_64 Linux); output in $out, status in $status.
build_txs() {
    set +e
    out=$(zig cc -target x86_64-linux-gnu -std=gnu11 -O2 -Wall -Wextra -Werror -I"$sender" \
        -o "$2" "$1" "$sender/sch.c" 2>&1)
    status=$?
    set -e
}

# 1. sch_check on gen_scenario's files and on a hand-written one
"${CC:-cc}" -std=c11 -Wall -Wextra -Werror -o "$tmp/sch_check" "$sender/sch_check.c" "$sender/sch.c"
# The records of FILE as sch_check prints them, by a reader of its own (docs/fault-scenarios.md,
# "Schedule file"): a 12-byte header, then per record u64 time, u16 length, u8 flags, the bytes.
records() {
    perl -e 'local $/; open(my $f, "<:raw", $ARGV[0]) or die; my $d = <$f>; my $at = 12;
        for (my $i = 0; $at < length $d; $i++) {
            my ($t, $len, $flags) = unpack("Q< v C", substr($d, $at, 11));
            print "$i $t $len $flags ", unpack("H*", substr($d, $at + 11, $len)), "\n";
            $at += 11 + $len;
        }' "$1"
}
for id in FS-02 FS-26; do
    counts=$(cd "$root" && cargo run -q -p scope-file --example gen_scenario -- \
        tests/data/scenarios.toml "$id" "$tmp/$id")
    if ! [[ $counts =~ A\ ([0-9]+)\ frames,\ B\ ([0-9]+)\ frames ]]; then
        fail "$id: gen_scenario printed no frame counts: $counts"
        continue
    fi
    frames_a=${BASH_REMATCH[1]} frames_b=${BASH_REMATCH[2]}
    for net in A B; do
        n=$frames_a
        [ "$net" == A ] || n=$frames_b
        "$tmp/sch_check" "$tmp/$id/$id.$net.sch" >"$tmp/got"
        records "$tmp/$id/$id.$net.sch" >"$tmp/want"
        times="first_ns=$(head -n 1 "$tmp/want" | cut -d' ' -f2)"
        times="$times last_ns=$(tail -n 1 "$tmp/want" | cut -d' ' -f2)"
        if [ "$(head -n 1 "$tmp/got")" == "network=$net records=$n $times" ] &&
            [ "$(wc -l <"$tmp/want")" -eq "$n" ] && tail -n +2 "$tmp/got" | cmp -s - "$tmp/want"; then
            pass "$id $net: $n records, $times, every record as the perl reader has it"
        else
            fail "$id $net: expected network=$net records=$n $times, got: $(head -n 1 "$tmp/got")"
        fi
    done
done
own_fcs=$("$tmp/sch_check" "$tmp/FS-26/FS-26.A.sch" | awk 'NR > 1 && $4 == 1' | wc -l)
if [ "$own_fcs" -eq 1 ]; then
    pass "FS-26 A: one record with its own FCS"
else
    fail "FS-26 A: $own_fcs records with their own FCS"
fi
# Two records: 1000 ns, 2 bytes "ab"; 0x0102030405060708 ns, 3 bytes 00 ff 80 with its own FCS.
printf '%b' 'SCOPESCH\001\000\001\000' '\350\003\000\000\000\000\000\000\002\000\000ab' \
    '\010\007\006\005\004\003\002\001\003\000\001\000\377\200' >"$tmp/two.sch"
got=$("$tmp/sch_check" "$tmp/two.sch")
if [ "$got" == "network=B records=2 first_ns=1000 last_ns=72623859790382856
0 1000 2 0 6162
1 72623859790382856 3 1 00ff80" ]; then
    pass "two hand-written records: time, length, flags and bytes of each"
else
    fail "two hand-written records: $got"
fi

# 2. broken files: broken LABEL EXPECTED BYTES (a printf format of the file's bytes)
broken() {
    # shellcheck disable=SC2059 # the argument is the file's bytes as a printf format
    printf "$3" >"$tmp/bad.sch"
    set +e
    out=$("$tmp/sch_check" "$tmp/bad.sch" 2>&1)
    status=$?
    set -e
    if [ "$status" -eq 2 ] && [[ $out == *"$2"* ]]; then
        pass "$1: exit 2, $out"
    else
        fail "$1: status $status, output: $out"
    fi
}
header='SCOPESCH\001\000\000\000'
# A record: planned time 1000 ns, length 2, flags 0, two bytes.
record='\350\003\000\000\000\000\000\000\002\000\000ab'
broken "truncated header" "truncated header" 'SCOPESCH\001\000\000'
broken "wrong magic" "wrong magic" 'SCOPESCX\001\000\000\000'
broken "wrong version" "wrong format version" 'SCOPESCH\002\000\000\000'
broken "unknown network" "unknown network" 'SCOPESCH\001\000\002\000'
broken "truncated record head" "record 1: truncated record" "$header$record"'\000\000\000'
broken "truncated record bytes" "record 1: truncated record" \
    "$header$record"'\000\000\000\000\000\000\000\000\012\000\000abc'
broken "zero length" "record 0: record of length 0" \
    "$header"'\000\000\000\000\000\000\000\000\000\000\000'
printf 'SCOPESCH\001\000\001\000' >"$tmp/empty.sch"
got=$("$tmp/sch_check" "$tmp/empty.sch")
if [ "$got" == "network=B records=0 first_ns=- last_ns=-" ]; then
    pass "header alone: an empty schedule"
else
    fail "header alone: $got"
fi

# 2b. the latest T0, with 1000 ns after the last frame: latest_t0 LABEL EXPECTED PLANNED_BYTES...
# (per frame its 8-byte planned time)
latest_t0() {
    local label=$1 want=$2 planned
    shift 2
    {
        printf '%b' "$header"
        for planned in "$@"; do printf '%b' "$planned"'\002\000\000ab'; done
    } >"$tmp/late.sch"
    got=$("$tmp/sch_check" "$tmp/late.sch" 1000)
    if [ "$got" == "latest_t0=$want" ]; then
        pass "$label: $got"
    else
        fail "$label: $got, expected latest_t0=$want"
    fi
}
end='\377\377\377\377\377\377\377\377'
latest_t0 "latest T0 of an empty schedule" 18446744073709550615
latest_t0 "latest T0, last frame at 1000 ns" 18446744073709549615 '\350\003\000\000\000\000\000\000'
latest_t0 "latest T0, a frame at UINT64_MAX" 0 "$end"
latest_t0 "latest T0, that frame not the last" 0 "$end" '\000\000\000\000\000\000\000\000'
latest_t0 "latest T0, a frame 1000 ns before UINT64_MAX" 0 '\027\374\377\377\377\377\377\377'
latest_t0 "latest T0, a frame 1001 ns before UINT64_MAX" 1 '\026\374\377\377\377\377\377\377'
# 2c. a time argument, read as txs reads its T0: digits only, within 64 bits
for ns in -10000000000 -1 +1000 ' 1000' '1000 ' '' 12x 0x10 18446744073709551616 \
    99999999999999999999; do
    set +e
    out=$("$tmp/sch_check" "$tmp/empty.sch" "$ns" 2>&1)
    status=$?
    set -e
    if [ "$status" -eq 2 ] && [[ $out == *"not a time"* ]]; then
        pass "time '$ns': exit 2, $out"
    else
        fail "time '$ns': status $status, output: $out"
    fi
done
got=$("$tmp/sch_check" "$tmp/empty.sch" 18446744073709551615)
if [ "$got" == "latest_t0=0" ]; then
    pass "time 18446744073709551615, the largest: taken"
else
    fail "the largest time: $got"
fi

# 3. txs builds for Linux; a deliberate warning fails the build
build_txs "$sender/txs.c" "$tmp/txs"
if [ "$status" -eq 0 ] && [ -s "$tmp/txs" ]; then
    pass "txs builds for x86_64 Linux with warnings as errors"
else
    fail "txs build: status $status, output: $out"
fi
mkdir "$tmp/warn"
cp "$sender/txs.c" "$tmp/warn/txs.c"
printf '\nint txs_warn(void);\nint txs_warn(void)\n{\n    int unused;\n    return 0;\n}\n' \
    >>"$tmp/warn/txs.c"
build_txs "$tmp/warn/txs.c" "$tmp/warn/txs"
if [ "$status" -ne 0 ] && [[ $out == *unused* ]]; then
    pass "a warning in txs.c fails its build"
else
    fail "a warning in txs.c did not fail its build: status $status, output: $out"
fi

# 3a. clocks.c builds for Linux the same way, glibc and musl; its command line is checked with a native
# build, whose part that reads the clocks is left out off Linux
for target in gnu musl; do
    if out=$(zig cc -target "x86_64-linux-$target" -std=gnu11 -O2 -Wall -Wextra -Werror \
        -o "$tmp/clocks.$target" "$sender/clocks.c" 2>&1); then
        pass "clocks builds for x86_64 Linux ($target) with warnings as errors"
    else
        fail "clocks build ($target): $out"
    fi
done
"${CC:-cc}" -std=gnu11 -Wall -Wextra -Werror -o "$tmp/clocks" "$sender/clocks.c"
for args in "" "-n" "-n 0 eth0" "-n x eth0" "-n -1 eth0" "-n 5" "-x eth0" "a/b" "name-of-16-chars" \
    "eth0 eth0" "1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17"; do
    set +e
    # shellcheck disable=SC2086 # the arguments are split on purpose
    out=$(perl -e 'alarm 10; exec @ARGV or die' "$tmp/clocks" $args 2>&1)
    status=$?
    set -e
    if [ "$status" -eq 2 ] && [[ $out == *"usage: clocks"* ]]; then
        pass "clocks $args: exit 2"
    else
        fail "clocks $args: status $status, output: $out"
    fi
done
set +e
out=$(perl -e 'alarm 10; exec @ARGV or die' "$tmp/clocks" -n 1 no-such-if 2>&1)
status=$?
set -e
if [ "$status" -eq 3 ]; then
    pass "clocks of an interface that is not there: exit 3, $out"
else
    fail "clocks of an interface that is not there: status $status, output: $out"
fi

# Runs the command ARGS... with the reader of its stderr gone and SIGPIPE at its default, under a
# 10 s deadline; its exit status in $status (141: ended by SIGPIPE).
without_reader() {
    set +e
    perl -e 'alarm 10; $SIG{PIPE} = "DEFAULT"; pipe(my $r, my $w) or die; close $r;
        open(STDERR, ">&", $w) or die; exec @ARGV or die' "$@"
    status=$?
    set -e
}
# sch_check does not handle SIGPIPE: it shows that the helper takes the reader away.
without_reader "$tmp/sch_check" "$tmp/no-such.sch"
if [ "$status" -eq 141 ]; then
    pass "a program without SIGPIPE handling ends by it when the reader of its stderr is gone"
else
    fail "sch_check without a reader of its stderr: status $status, expected 141"
fi

# 3b. the built txs, where it needs no port and no root (x86_64 Linux only)
# txs_exits LABEL STATUS REGEX ARGS...: runs txs under a 10 s deadline.
txs_exits() {
    local label=$1 want=$2 re=$3
    shift 3
    set +e
    out=$(perl -e 'alarm 10; exec @ARGV or die' "$tmp/txs" "$@" 2>&1)
    status=$?
    set -e
    if [ "$status" -eq "$want" ] && [[ $out =~ $re ]]; then
        pass "txs $label: exit $want, $out"
    else
        fail "txs $label: status $status, expected $want, output: $out"
    fi
}
if [ "$(uname -s) $(uname -m)" == "Linux x86_64" ] && [ -x "$tmp/txs" ]; then
    sched=$tmp/FS-02/FS-02.A.sch future=$(($(date +%s) + 3600))000000000
    txs_exits "--tai-offset" 0 '^-?[0-9]+$' --tai-offset
    txs_exits "without arguments" 2 '^usage: '
    for offset in -1 +37 x '' 100001; do
        txs_exits "--set-tai-offset '$offset'" 2 'not an offset' --set-tai-offset "$offset"
    done
    txs_exits "--clock-rate" 0 '^[0-9]+ -?[0-9]+$' --clock-rate
    # Outside of what the kernel takes, or no numbers.
    for rate in "8999 0" "11001 0" "10000 32768001" "10000 -32768001" "10000 x" "x 0" "10000 "; do
        txs_exits "--set-clock-rate '$rate'" 2 'not a rate' \
            --set-clock-rate "${rate% *}" "${rate#* }"
    done
    txs_exits "--set-clock-rate with one number" 2 '^usage: ' --set-clock-rate 10000
    printf 'SCOPESCX\001\000\000\000' >"$tmp/bad.sch"
    txs_exits "on a broken schedule" 2 'wrong magic' no-such-if "$tmp/bad.sch" "$future" "$tmp/log"
    txs_exits "with a T0 in the past" 2 'has passed' no-such-if "$sched" 1000 "$tmp/log"
    txs_exits "with a T0 that is no number" 2 'not a time' no-such-if "$sched" 12x "$tmp/log"
    for t0 in -10000000000 "+$future" " $future"; do
        txs_exits "with T0 '$t0'" 2 'not a time' no-such-if "$sched" "$t0" "$tmp/log"
    done
    txs_exits "with a T0 past the range" 2 'not a time' no-such-if "$sched" \
        18446744073709551615 "$tmp/log"
    printf '%b' "$header$end"'\002\000\000ab' >"$tmp/late.sch"
    txs_exits "with a frame at the end of the range" 2 'not a time' no-such-if "$tmp/late.sch" \
        "$future" "$tmp/log"
    txs_exits "with a LOG it cannot write" 2 'No such file' no-such-if "$sched" "$future" \
        "$tmp/no-such-dir/log"
    txs_exits "with an unknown interface" 3 'no such interface' no-such-if "$sched" "$future" \
        "$tmp/log"
    without_reader "$tmp/txs" no-such-if "$sched" "$future" "$tmp/log"
    if [ "$status" -eq 3 ]; then
        pass "txs with the reader of its stderr gone: goes on to its exit 3"
    else
        fail "txs with the reader of its stderr gone: status $status, expected 3"
    fi
else
    echo "skipped: txs is not run here ($(uname -s) $(uname -m), not Linux x86_64)"
fi

# 4. setup.sh against stand-ins
mkdir "$tmp/bin"
# A command that starts with SCOPE_TEST_FAIL fails; SCOPE_TEST_SLOW takes 0.4 s. The file ports/PORT
# beside the call log has the queues of a port, the most its card can have, GRO and rxvlan, or
# `unreadable`; without it 4 4 on on. With SCOPE_TEST_STAYS a change of the queues changes nothing.
# qdiscs/PORT there has what `tc qdisc show` prints once somebody has set one, `unreadable` for a tc
# that fails; without it the port has those of the kernel, whose handle is 0. ipv6/PORT there has its
# disable_ipv6; ARP is a bit of its flags in /sys, as with the kernel.
# A port with a file `carrier` loses its link when it is taken down, and has it again a second after
# it is up, as a card; with SCOPE_TEST_NO_LINK it stays without one.
for tool in ethtool ip tc sysctl systemctl; do
    cat >"$tmp/bin/$tool" <<'STANDIN'
#!/usr/bin/env bash
name=$(basename "$0")
# A question, which changes nothing: no service runs.
[ "$name $1" != "systemctl is-active" ] || exit 3
port=
case "$name $1" in
"ethtool "*) port=$2 ;;
"tc qdisc") port=$4 ;;
esac
file=${SCOPE_TEST_LOG%/*}/ports/$port
now=4 most=4 gro=on rxvlan=on
[ -z "$port" ] || [ ! -f "$file" ] || read -r now most gro rxvlan <"$file"
case "$name $1" in
"ethtool -l")
    [ "$now" != unreadable ] || { echo "netlink error: Operation not supported" >&2 && exit 1; }
    printf 'Channel parameters for %s:\nPre-set maximums:\nRX:\t\tn/a\nTX:\t\tn/a\n' "$port"
    printf 'Other:\t\t1\nCombined:\t%s\nCurrent hardware settings:\nRX:\t\tn/a\n' "$most"
    printf 'TX:\t\tn/a\nOther:\t\t1\nCombined:\t%s\n' "$now"
    exit 0
    ;;
"ethtool -k")
    printf 'Features for %s:\ngeneric-receive-offload: %s\nrx-vlan-offload: %s\n' "$port" \
        "$gro" "$rxvlan"
    exit 0
    ;;
"sysctl -n")
    port=${2#net/ipv6/conf/}
    exec cat "${SCOPE_TEST_LOG%/*}/ipv6/${port%/disable_ipv6}"
    ;;
"tc qdisc")
    qdiscs=${SCOPE_TEST_LOG%/*}/qdiscs/$port
    if [ "$2" == show ]; then
        if [ ! -f "$qdiscs" ]; then
            echo "qdisc mq 0: root"
            echo "qdisc fq_codel 0: parent :1 limit 10240p flows 1024 quantum 1514"
        elif ! grep -v unreadable "$qdiscs"; then
            echo "Cannot talk to rtnetlink" >&2
            exit 1
        fi
        exit 0
    fi
    ;;
esac
echo "$name $*" >>"$SCOPE_TEST_LOG"
[ "$name" != "${SCOPE_TEST_SLOW:-}" ] || sleep 0.4
# As igb does at the first opening of a port.
if [ -n "${SCOPE_TEST_LOSES:-}" ] && [[ "$name $*" == "ip link set dev "*" up" ]]; then
    rm -rf "$SCOPE_SYS_ROOT/class/net/$4/queues"/tx-[4-7]
fi
# A piece of shell for the first call.
if [ -f "${SCOPE_TEST_HOOK:-}" ]; then . "$SCOPE_TEST_HOOK" && rm "$SCOPE_TEST_HOOK"; fi
if [ -n "${SCOPE_TEST_FAIL:-}" ] && [[ "$name $*" == "$SCOPE_TEST_FAIL"* ]]; then exit 1; fi
carrier=$SCOPE_SYS_ROOT/class/net/${4:-none}/carrier
if [[ "$name $*" == "ip link set dev "* ]] && [ -f "$carrier" ]; then
    case $5 in
    down) echo 0 >"$carrier" ;;
    up)
        [ -n "${SCOPE_TEST_NO_LINK:-}" ] || [ "$(cat "$carrier")" == 1 ] ||
            (sleep 1 && echo "carrier $4" >>"$SCOPE_TEST_LOG" && echo 1 >"$carrier") \
                </dev/null >/dev/null 2>&1 &
        ;;
    esac
fi
case "$name $*" in
"sysctl -q -w net/ipv6/conf/"*/disable_ipv6=[01])
    port=${3#net/ipv6/conf/}
    echo "${3#*=}" >"${SCOPE_TEST_LOG%/*}/ipv6/${port%/disable_ipv6=?}"
    ;;
"sysctl "*) exit 1 ;;
"ip link set dev "*" arp "*)
    flags=$SCOPE_SYS_ROOT/class/net/$4/flags
    was=$(cat "$flags")
    [ "$6" == on ] && was=$((was & ~0x80)) || was=$((was | 0x80))
    printf '0x%x\n' "$was" >"$flags"
    ;;
esac
case "$name $1 $*" in
"ethtool -K "*" gro on rxvlan on") echo "$now $most on on" >"$file" ;;
"ethtool -L "*" combined "*)
    [ -n "${SCOPE_TEST_STAYS:-}" ] || echo "$4 $most $gro $rxvlan" >"$file"
    ;;
"tc qdisc "*" mqprio "*)
    # The words of the real one.
    if [ "$now" == 1 ]; then
        echo "Error: sch_mqprio_lib: Queues 1:1 for TC 1 exceed the 1 TX queues available." >&2
        exit 2
    fi
    printf 'qdisc mqprio 100: root tc 2 map 1 1 1 0 1 1 1 1 1 1 1 1 1 1 1 1\n%s\n%s\n' \
        '             queues:(0:0) (1:1)' 'qdisc fq_codel 0: parent 100:2 limit 10240p' >"$qdiscs"
    ;;
"tc qdisc "*" etf "*) echo "qdisc etf 8001: parent 100:1 clockid TAI delta 500000" >>"$qdiscs" ;;
"tc qdisc qdisc del "*)
    if [ ! -f "$qdiscs" ]; then
        echo "Error: Cannot delete qdisc with handle of zero." >&2
        exit 2
    fi
    rm "$qdiscs"
    ;;
esac
exit 0
STANDIN
done
# phc2sys: one unsettled line, then an offset every 0.1 s, SCOPE_TEST_RT for the one that steers
# CLOCK_REALTIME and SCOPE_TEST_B for the other (12 each when unset); ends by itself after 30 s, or
# after the first line when SCOPE_TEST_DIES is set.
cat >"$tmp/bin/phc2sys" <<'STANDIN'
#!/usr/bin/env bash
echo "phc2sys $*" >>"$SCOPE_TEST_LOG"
echo "$$" >>"$SCOPE_TEST_PIDS"
offset=${SCOPE_TEST_B:-12}
[[ " $* " != *" -c CLOCK_REALTIME "* ]] || offset=${SCOPE_TEST_RT:-12}
echo "phc2sys[1.000]: CLOCK_REALTIME phc offset   -900000 s0 freq      +0 delay    500"
[ -z "${SCOPE_TEST_DIES:-}" ] || exit 1
for ((i = 0; i < 300; i++)); do
    echo "phc2sys[2.000]: CLOCK_REALTIME phc offset $offset s2 freq +100 delay 500"
    sleep 0.1
done
STANDIN
chmod +x "$tmp/bin"/*
export PATH="$tmp/bin:$PATH" SCOPE_TEST_PIDS="$tmp/phc2sys.pids"

# The /sys files with their contents, IPv6 of the ports and the run folder's files other than the
# phc2sys logs and the marks of stopped owners, which stay.
snapshot() {
    local f
    grep -r . "${SCOPE_TEST_LOG%/*}/ipv6" | sort
    (cd "$SCOPE_SYS_ROOT" && find . -type f | sort | while read -r f; do echo "$f $(cat "$f")"; done)
    if [ -d "$SCOPE_RUN_DIR" ]; then
        (cd "$SCOPE_RUN_DIR" && find . -type f ! -name '*.log' ! -path './ended/*' | sort)
    fi
}
# Fresh /sys and run folder for case NAME, kept as a snapshot in $original; each TX queue's
# limit_min holds its own number.
use_case() {
    local port q
    export SCOPE_SYS_ROOT="$tmp/$1/sys" SCOPE_RUN_DIR="$tmp/$1/run" SCOPE_TEST_LOG="$tmp/$1/calls"
    mkdir -p "$tmp/$1/ipv6"
    for port in porta portb; do
        mkdir -p "$SCOPE_SYS_ROOT/class/net/$port"
        echo 0x1003 >"$SCOPE_SYS_ROOT/class/net/$port/flags"
        echo 0 >"$tmp/$1/ipv6/$port"
        for q in 0 1 2 3; do
            mkdir -p "$SCOPE_SYS_ROOT/class/net/$port/queues/tx-$q/byte_queue_limits"
            echo "$q" >"$SCOPE_SYS_ROOT/class/net/$port/queues/tx-$q/byte_queue_limits/limit_min"
        done
    done
    mkdir "$tmp/$1/ports" "$tmp/$1/qdiscs"
    : >"$SCOPE_TEST_LOG"
    original=$(snapshot)
}
# setup.sh ARGS... with a 60 s deadline; output in $out, status in $status.
run_setup() {
    set +e
    out=$(perl -e 'alarm 60; exec @ARGV or die' "$sender/setup.sh" "$@" 2>&1)
    status=$?
    set -e
}
# Prints the pids of phc2sys stand-ins still running.
alive_phc2sys() {
    local pid
    [ -f "$SCOPE_TEST_PIDS" ] || return 0
    while read -r pid; do
        if kill -0 "$pid" 2>/dev/null; then echo "$pid"; fi
    done <"$SCOPE_TEST_PIDS"
}
# The ETF delta txs counts late frames by; start must set the same one.
etf_delta=$(sed -n 's/^#define TXS_ETF_DELTA_NS \([0-9][0-9]*\)ull$/\1/p' "$sender/txs.c")
[ -n "$etf_delta" ] || fail "no TXS_ETF_DELTA_NS value found in txs.c"
# The commands start issues for one port (exact arguments: priority 3, txs's, goes to traffic
# class 0, which is queue 0 (1@0), the queue under 100:1 that gets ETF).
port_setup() {
    echo "ethtool -s $1 speed 100 duplex full autoneg off
ethtool -A $1 autoneg off rx off tx off
ethtool --set-eee $1 eee off
ethtool -G $1 tx 4096
sysctl -q -w net/ipv6/conf/$1/disable_ipv6=1
ip link set dev $1 arp off up
tc qdisc replace dev $1 parent root handle 100 mqprio num_tc 2 map 1 1 1 0 1 1 1 1 1 1 1 1 1 1 1 1 queues 1@0 1@1 hw 0
tc qdisc replace dev $1 parent 100:1 etf clockid CLOCK_TAI delta $etf_delta offload"
}
again_calls="sysctl -q -w net/ipv6/conf/porta/disable_ipv6=0
ip link set dev porta arp on
sysctl -q -w net/ipv6/conf/portb/disable_ipv6=0
ip link set dev portb arp on
systemctl start chrony"
# Those of a stop of a whole set-up.
stop_calls="tc qdisc del dev porta root
tc qdisc del dev portb root
$again_calls"
# The pid of a process that has ended.
sleep 0 &
dead_pid=$!
wait "$dead_pid"
no_qdisc() { [ -z "$(ls "${SCOPE_TEST_LOG%/*}/qdiscs")" ]; }

# 4a. start, a second start, stop, stop again
use_case ok
run_setup start porta portb 37
expected="$(port_setup porta)
$(port_setup portb)
systemctl stop chrony"
calls=$(grep -v '^phc2sys ' "$SCOPE_TEST_LOG" || true)
if [ "$status" -eq 0 ] && [ "$calls" == "$expected" ] &&
    grep -qFx 'phc2sys -m -s porta -c CLOCK_REALTIME -O -37' "$SCOPE_TEST_LOG" &&
    grep -qFx 'phc2sys -m -s porta -c portb -O 0' "$SCOPE_TEST_LOG" &&
    [ "$(alive_phc2sys | wc -l)" -eq 2 ]; then
    pass "start: both ports set up, chrony stopped, two phc2sys settled"
else
    fail "start: status $status, output: $out"$'\n'"$(diff <(echo "$expected") <(echo "$calls"))"
fi
raised=$(find "$SCOPE_SYS_ROOT" -name limit_min -exec cat {} + | sort -u)
if [ "$raised" == 6291456 ]; then
    pass "start: every TX queue's byte queue limit raised"
else
    fail "start: byte queue limits: $raised"
fi
: >"$SCOPE_TEST_LOG"
run_setup start porta portb 37
if [ "$status" -eq 3 ] && [ ! -s "$SCOPE_TEST_LOG" ] && [ "$(alive_phc2sys | wc -l)" -eq 2 ]; then
    pass "a second start exits 3 and changes nothing"
else
    fail "second start: status $status, calls: $(cat "$SCOPE_TEST_LOG"), output: $out"
fi
for round in 1 2; do
    : >"$SCOPE_TEST_LOG"
    run_setup stop porta portb
    # The second finds nothing of a set-up on a port.
    [ "$round" -eq 1 ] && wanted=$stop_calls || wanted="systemctl start chrony"
    if [ "$status" -eq 0 ] && [ "$(cat "$SCOPE_TEST_LOG")" == "$wanted" ] && no_qdisc &&
        [ -z "$(alive_phc2sys)" ] && [ "$(snapshot)" == "$original" ]; then
        pass "stop $round: phc2sys gone, qdiscs removed, limits put back, chrony started"
    else
        fail "stop $round: status $status, output: $out, alive: $(alive_phc2sys)"$'\n'"$(
            diff <(echo "$wanted") "$SCOPE_TEST_LOG")"$'\n'"$(
            diff <(echo "$original") <(snapshot))"
    fi
done

# 4b. TAI offset 0 and wrong arguments: refused before any command
use_case tai0
run_setup start porta portb 0
if [ "$status" -eq 1 ] && [ ! -s "$SCOPE_TEST_LOG" ] && [ "$(snapshot)" == "$original" ]; then
    pass "start with TAI offset 0: exit 1, no command (chrony left running)"
else
    fail "start with TAI offset 0: status $status, calls: $(cat "$SCOPE_TEST_LOG"), output: $out"
fi
for args in "start porta portb" "start porta portb x37" "start porta portb 37 a;b" \
    "start \$(id) portb 37" "start porta -x 37" "start porta portb 37 run1 x" "stop porta" \
    "look porta" "look porta portb run1" \
    "stop porta portb -x" "restart porta portb"; do
    # shellcheck disable=SC2086 # the arguments are split on purpose
    run_setup $args
    if [ "$status" -eq 2 ] && [ ! -s "$SCOPE_TEST_LOG" ]; then
        pass "setup.sh $args: exit 2, no command"
    else
        fail "setup.sh $args: status $status, output: $out"
    fi
done

# True when nothing of a start is left: chrony was started last, no phc2sys runs, /sys, IPv6 and the
# run folder are as before it.
undone() {
    [ "$(tail -n 1 "$SCOPE_TEST_LOG")" == "systemctl start chrony" ] && no_qdisc &&
        [ -z "$(alive_phc2sys)" ] && [ "$(snapshot)" == "$original" ]
}
show() {
    echo "status $status, alive: $(alive_phc2sys), output: $out"
    diff <(echo "$original") <(snapshot) || true
    tail -n 8 "$SCOPE_TEST_LOG"
}

# 4c. a clock that never settles, either one and on either side of 0: undone, exit 1
for offsets in "5000 12" "12 5000" "-5000 12" "12 -5000"; do
    use_case "unsettled $offsets"
    began=$SECONDS
    SCOPE_TEST_RT=${offsets% *} SCOPE_TEST_B=${offsets#* } SCOPE_SETTLE_WAIT=1 \
        run_setup start porta portb 37
    took=$((SECONDS - began))
    if [ "$status" -eq 1 ] && [ "$took" -le 10 ] && [[ $out == *"not settled"* ]] && undone; then
        pass "offsets $offsets (realtime, B port) not settled within 1 s: undone, exit 1"
    else
        fail "offsets $offsets not settled, $took s: $(show)"
    fi
done
use_case negative
SCOPE_TEST_RT=-900 SCOPE_TEST_B=-12 run_setup start porta portb 37
if [ "$status" -eq 0 ]; then
    pass "negative offsets under 1000 ns are settled"
else
    fail "negative offsets: $(show)"
fi
run_setup stop porta portb

# 4d. a start that fails half-way: undone, exit 1
use_case tcfail
SCOPE_TEST_FAIL="tc " run_setup start porta portb 37
if [ "$status" -eq 1 ] && ! grep -qE '^(phc2sys |systemctl stop)' "$SCOPE_TEST_LOG" && undone; then
    pass "tc fails: undone, exit 1"
else
    fail "tc fails: $(show)"
fi
use_case dies
SCOPE_TEST_DIES=1 run_setup start porta portb 37
if [ "$status" -eq 1 ] && [[ $out == *"phc2sys-"*" ended: "* ]] && undone; then
    pass "phc2sys ends by itself: undone, exit 1"
else
    fail "phc2sys ends: $(show)"
fi
use_case noqueues
rm -r "$SCOPE_SYS_ROOT/class/net/portb"
original=$(snapshot)
run_setup start porta portb 37
if [ "$status" -eq 1 ] && [[ $out == *"no TX queues of portb"* ]] && undone; then
    pass "a port without TX queues: undone, exit 1"
else
    fail "no TX queues: $(show)"
fi

# 4e. a stop that cannot undo everything exits 1, does the rest and keeps the set-up's lock: a start
# is refused, and the next stop does it again
# kept_until_retry LABEL STOP_ARGS...: checks that a start is refused and that a stop then succeeds.
kept_until_retry() {
    local label=$1 refused
    shift
    run_setup start porta portb 37 run2
    refused=$status
    run_setup stop porta portb "$@"
    if [ "$refused" -eq 3 ] && [ "$status" -eq 0 ] && undone; then
        pass "$label: a start is refused until the next stop has undone it"
    else
        fail "$label: start exit $refused, the next stop: $(show)"
        run_setup stop porta portb
    fi
}
use_case chronyfail
run_setup start porta portb 37 run1
SCOPE_TEST_FAIL="systemctl start" run_setup stop porta portb run1
if [ "$status" -eq 1 ] && [[ $out == *"did not finish cleanly"* ]] && [ -z "$(alive_phc2sys)" ] &&
    [ "$(tail -n 7 "$SCOPE_TEST_LOG")" == "$stop_calls" ]; then
    pass "stop: chrony does not start: exit 1"
else
    fail "stop, chrony does not start: $(show)"
fi
kept_until_retry "chrony did not start" run1
use_case limitfail
run_setup start porta portb 37 run1
# There, but not to be written, by root neither.
limit=$SCOPE_SYS_ROOT/class/net/porta/queues/tx-0/byte_queue_limits/limit_min
mv "$limit" "$tmp/limit"
mkdir "$limit"
run_setup stop porta portb run1
if [ "$status" -eq 1 ] && [[ $out == *"could not put back the byte queue limit"* ]] &&
    [ -f "$SCOPE_RUN_DIR/bql/porta.0" ] && [ ! -f "$SCOPE_RUN_DIR/bql/porta.1" ] &&
    [ -z "$(alive_phc2sys)" ] && [ "$(tail -n 1 "$SCOPE_TEST_LOG")" == "systemctl start chrony" ]; then
    pass "stop: a queue limit cannot be put back: exit 1, chrony started"
else
    fail "stop, a queue limit cannot be put back: $(show)"
fi
rmdir "$limit"
mv "$tmp/limit" "$limit"
kept_until_retry "a queue limit was not put back"
use_case fewer-queues
for port in porta portb; do
    for q in 4 5 6 7; do
        cp -R "$SCOPE_SYS_ROOT/class/net/$port/queues/tx-0" "$SCOPE_SYS_ROOT/class/net/$port/queues/tx-$q"
    done
done
SCOPE_TEST_LOSES=1 run_setup start porta portb 37 run1
code1=$status saved=$(find "$SCOPE_RUN_DIR/bql" -type f | wc -l)
run_setup stop porta portb run1
# `original` is that of four queues.
if [ "$code1 $status" == "0 0" ] && [ "$saved" -eq 16 ] && undone; then
    pass "a port that loses queues when it is opened: the limits of the others back, nothing kept"
else
    fail "a port that loses queues: start $code1, $saved saved, $(show)"
fi
use_case reused
mkdir -p "$SCOPE_RUN_DIR"
sleep 30 &
other=$!
for name in phc2sys-rt.pid phc2sys-b.pid lock; do echo "$other" >"$SCOPE_RUN_DIR/$name"; done
run_setup stop porta portb
if [ "$status" -eq 0 ] && kill -0 "$other" 2>/dev/null && undone; then
    pass "stop: a pid that another program has now is left alone"
else
    fail "stop, a reused pid: $(show)"
fi
kill "$other" 2>/dev/null || true
# A phc2sys of somebody else, which has the number of ours now: only its start time tells it.
use_case reused-phc2sys
mkdir -p "$SCOPE_RUN_DIR"
SCOPE_TEST_PIDS="$tmp/reused-phc2sys/pids" "$tmp/bin/phc2sys" -s portx >/dev/null &
other=$!
echo "$other" >"$SCOPE_RUN_DIR/phc2sys-rt.pid"
echo "$other 4711" >"$SCOPE_RUN_DIR/phc2sys-b.pid"
sleep 0.3
run_setup stop porta portb
if [ "$status" -eq 0 ] && kill -0 "$other" 2>/dev/null && undone; then
    pass "stop: another phc2sys that has the pid of ours now is left alone"
else
    fail "stop, a phc2sys with a reused pid: $(show)"
fi
kill "$other" 2>/dev/null || true

# 4e2. the qdiscs of others: a port with one is refused before anything is changed, by `look` too; a
# set-up removes only what it has put there, and exits 1 when that stays
theirs="qdisc fq 8002: root refcnt 2 limit 10000p"
for port in porta portb; do
    use_case "their-qdisc $port"
    echo "$theirs" >"$tmp/their-qdisc $port/qdiscs/$port"
    run_setup look porta portb
    code1=$status
    run_setup start porta portb 37
    if [ "$code1 $status" == "1 1" ] && [[ $out == *"port $port has a qdisc "*"fq 8002:"* ]] &&
        [ ! -s "$SCOPE_TEST_LOG" ] && [ "$(snapshot)" == "$original" ]; then
        pass "a qdisc that somebody has set on $port: refused, named, nothing changed"
    else
        fail "a qdisc on $port: look $code1, $(show)"
    fi
done
use_case clsact-qdisc
printf 'qdisc mq 0: root\nqdisc clsact ffff: parent ffff:fff1\n' >"$tmp/clsact-qdisc/qdiscs/porta"
run_setup look porta -
code1=$status
echo unreadable >"$tmp/clsact-qdisc/qdiscs/porta"
run_setup look porta -
if [ "$code1 $status" == "1 1" ] && [[ $out == *"porta"*"tc qdisc show"* ]]; then
    pass "a qdisc beside the kernel's own, or a tc that does not tell: refused"
else
    fail "a clsact qdisc: look $code1, unreadable: $(show)"
fi
# Set after the look, on a port that the start did not get to.
use_case late-qdisc
# shellcheck disable=SC2016 # expanded by the stand-in
echo 'echo "$SCOPE_TEST_THEIRS" >"${SCOPE_TEST_LOG%/*}/qdiscs/portb"' >"$tmp/late-qdisc/hook"
SCOPE_TEST_THEIRS=$theirs SCOPE_TEST_HOOK="$tmp/late-qdisc/hook" SCOPE_TEST_FAIL="ethtool -G" \
    run_setup start porta portb 37
if [ "$status" -eq 1 ] && ! grep -q '^tc ' "$SCOPE_TEST_LOG" &&
    [ "$(cat "$tmp/late-qdisc/qdiscs/portb")" == "$theirs" ]; then
    pass "a start that fails before it has set a qdisc removes none"
else
    fail "a start that fails before its qdiscs: $(show)"
fi
use_case replaced-qdisc
run_setup start porta portb 37
echo "$theirs" >"$tmp/replaced-qdisc/qdiscs/portb"
run_setup stop porta portb
if [ "$status" -eq 0 ] && [ "$(cat "$tmp/replaced-qdisc/qdiscs/portb")" == "$theirs" ] &&
    [ ! -f "$tmp/replaced-qdisc/qdiscs/porta" ] && [ "$(snapshot)" == "$original" ]; then
    pass "stop: a qdisc that somebody has put in the place of ours stays"
else
    fail "stop, a replaced qdisc: $(show)"
fi
use_case stuck-qdisc
run_setup start porta portb 37 run1
SCOPE_TEST_FAIL="tc qdisc del dev porta" run_setup stop porta portb run1
if [ "$status" -eq 1 ] && [[ $out == *"could not remove the qdisc of porta"* ]] &&
    [ ! -f "$tmp/stuck-qdisc/qdiscs/portb" ]; then
    pass "stop: a qdisc that cannot be removed: exit 1, the rest undone"
else
    fail "stop, a qdisc that cannot be removed: $(show)"
fi
kept_until_retry "a qdisc was not removed" run1

# 4e3. IPv6 and ARP: as they were, on the ports that start got to
use_case were-off
echo 1 >"$tmp/were-off/ipv6/porta"
echo 0x1083 >"$SCOPE_SYS_ROOT/class/net/portb/flags"
original=$(snapshot)
run_setup start porta portb 37 run1
code1=$status now=$(cat "$tmp/were-off/ipv6"/* "$SCOPE_SYS_ROOT/class/net"/*/flags | tr '\n' ' ')
run_setup stop porta portb run1
if [ "$code1 $status" == "0 0" ] && [ "$now" == "1 1 0x1083 0x1083 " ] && undone; then
    pass "IPv6 of one port and ARP of the other were off before: both are off again after the stop"
else
    fail "IPv6 and ARP that were off: start $code1 ($now), $(show)"
fi
# never_reached LABEL: nothing was changed on portb, and all is undone.
never_reached() {
    if undone && ! grep -q portb "$SCOPE_TEST_LOG"; then
        pass "$1: a port that start did not get to is left alone"
    else
        fail "$1: $(show; cat "$SCOPE_TEST_LOG")"
    fi
}
use_case first-fails
echo 1 >"$tmp/first-fails/ipv6/portb"
echo 0x1083 >"$SCOPE_SYS_ROOT/class/net/portb/flags"
original=$(snapshot)
SCOPE_TEST_FAIL="ethtool -G porta" run_setup start porta portb 37
[ "$status" -eq 1 ] || fail "ethtool fails: status $status"
never_reached "a start that fails at its first port"
use_case first-killed
echo 1 >"$tmp/first-killed/ipv6/portb"
original=$(snapshot)
# shellcheck disable=SC2016 # expanded by the stand-in
echo '[[ "$name $*" != "sysctl -q -w "*porta* ]] && return 1 || kill -KILL "$PPID"' \
    >"$tmp/first-killed/hook"
SCOPE_TEST_HOOK="$tmp/first-killed/hook" run_setup start porta portb 37 run1
code1=$status
run_setup stop porta portb run1
[ "$code1 $status" == "137 0" ] || fail "a start killed at its first port: $code1, $(show)"
never_reached "the stop after a start that was killed at its first port"
use_case arp-fails
run_setup start porta portb 37 run1
SCOPE_TEST_FAIL="ip link set dev porta arp on" run_setup stop porta portb run1
if [ "$status" -eq 1 ] && [[ $out == *"could not put back IPv6 and ARP of porta"* ]] &&
    [ "$(cat "$SCOPE_SYS_ROOT/class/net/portb/flags")" == 0x1003 ]; then
    pass "stop: ARP of a port cannot be put back: exit 1, that of the other is back"
else
    fail "stop, ARP cannot be put back: $(show)"
fi
kept_until_retry "ARP was not put back" run1
use_case unreadable-ipv6
rm "$tmp/unreadable-ipv6/ipv6/porta"
original=$(snapshot)
run_setup start porta portb 37
if [ "$status" -eq 1 ] && [[ $out == *"cannot read IPv6 and ARP of porta"* ]] && undone; then
    pass "a port whose IPv6 setting cannot be read: undone, exit 1"
else
    fail "IPv6 cannot be read: $(show)"
fi
# As a setup.sh left it that turned both on whatever they had been.
use_case former
original=$(snapshot)
echo 1 | tee "$tmp/former/ipv6/porta" >"$tmp/former/ipv6/portb"
for port in porta portb; do echo 0x1083 >"$SCOPE_SYS_ROOT/class/net/$port/flags"; done
mkdir -p "$SCOPE_RUN_DIR"
echo "$dead_pid run1" >"$SCOPE_RUN_DIR/lock"
run_setup stop porta portb run1
if [ "$status" -eq 0 ] && undone; then
    pass "stop after a start of a setup.sh that kept neither: IPv6 and ARP are on"
else
    fail "stop after a start of a former setup.sh: $(show)"
fi

# 4f. a start ended by a stop, or by a signal, while it sets the ports up or waits for the clocks
# background_start: starts one that takes about 3 s for the ports and whose clocks never settle.
background_start() {
    SCOPE_TEST_SLOW=ethtool SCOPE_TEST_B=5000 perl -e 'alarm 60; exec @ARGV or die' \
        "$sender/setup.sh" start porta portb 37 run1 >"$tmp/start.out" 2>&1 &
    starter=$!
}
# Waits, at most 10 s, until a line of the call log matches REGEX.
wait_call() {
    local i
    for ((i = 0; i < 100; i++)); do
        ! grep -qE "$1" "$SCOPE_TEST_LOG" || return 0
        sleep 0.1
    done
}
# True when the background start ended with exit 1 and no command follows.
starter_ended() {
    local code=0 calls
    wait "$starter" || code=$?
    calls=$(cat "$SCOPE_TEST_LOG")
    sleep 0.5
    [ "$code" -eq 1 ] && [ "$(cat "$SCOPE_TEST_LOG")" == "$calls" ]
}
for call in '^ethtool -A porta' '^phc2sys .* -c portb'; do
    use_case "race $call"
    background_start
    wait_call "$call"
    run_setup start porta portb 37
    second=$status
    run_setup stop porta portb
    if [ "$status" -eq 0 ] && [ "$second" -eq 3 ] && starter_ended && undone; then
        pass "stop while start is at '$call': start ended and undone (a second start refused)"
    else
        fail "stop while start is at '$call': second start $second, $(show)"$'\n'"$(
            cat "$tmp/start.out")"
    fi
    use_case "signal $call"
    background_start
    wait_call "$call"
    kill -TERM "$starter"
    if starter_ended && undone; then
        pass "TERM while start is at '$call': undone, exit 1"
    else
        fail "TERM while start is at '$call': $(show)"$'\n'"$(cat "$tmp/start.out")"
    fi
done


# 4g. two starts at once: one sets up, the other exits 3 without a command. A slow cat (it reads,
# then waits) holds both between a look at the run folder and the next step.
mkdir "$tmp/slow"
# shellcheck disable=SC2016 # expanded by the stand-in
printf '#!/bin/sh\n/bin/cat "$@"\ncode=$?\nsleep 0.2\nexit $code\n' >"$tmp/slow/cat"
chmod +x "$tmp/slow/cat"
# start_as OWNER: a start by OWNER in the background with the slow cat; its pid in $starter.
start_as() {
    PATH="$tmp/slow:$PATH" perl -e 'alarm 60; exec @ARGV or die' \
        "$sender/setup.sh" start porta portb 37 "$1" >"$tmp/$1.out" 2>&1 &
    starter=$!
}
use_case together
start_as run1
first=$starter
start_as run2
code1=0 code2=0
wait "$first" || code1=$?
wait "$starter" || code2=$?
winner=run1 loser=run2
[ "$code1" -eq 0 ] || winner=run2 loser=run1
calls=$(grep -v '^phc2sys ' "$SCOPE_TEST_LOG" || true)
if [ "$((code1 + code2))" -eq 3 ] && [ "$((code1 * code2))" -eq 0 ] &&
    [ "$calls" == "$expected" ] && [ "$(alive_phc2sys | wc -l)" -eq 2 ]; then
    pass "two starts at once: one sets up, the other exits 3 without a command"
else
    fail "two starts at once: exit $code1 and $code2, $(show)"$'\n'"$(cat "$tmp"/run[12].out)"
fi
# 4h. a stop for an OWNER: another's set-up, finished or not, is left alone; its own is undone
: >"$SCOPE_TEST_LOG"
run_setup stop porta portb "$loser"
if [ "$status" -eq 0 ] && [[ $out == *"$winner is left alone"* ]] && [ ! -s "$SCOPE_TEST_LOG" ] &&
    [ "$(alive_phc2sys | wc -l)" -eq 2 ]; then
    pass "stop for another owner: exit 0, the set-up left alone"
else
    fail "stop for another owner: $(show)"
fi
run_setup stop porta portb "$winner"
if [ "$status" -eq 0 ] && undone; then
    pass "stop for the owner after two starts at once: nothing left"
else
    fail "stop for the owner: $(show)"
fi
: >"$SCOPE_TEST_LOG"
run_setup stop porta portb "$winner"
if [ "$status" -eq 0 ] && [ ! -s "$SCOPE_TEST_LOG" ]; then
    pass "stop for an owner with nothing set up: exit 0, no command"
else
    fail "stop for an owner, nothing set up: $(show)"
fi
use_case owner-running
background_start
wait_call '^phc2sys .* -c portb'
run_setup stop porta portb run2
other=$status
alive=$(alive_phc2sys | wc -l)
run_setup stop porta portb run1
if [ "$other" -eq 0 ] && [ "$alive" -eq 2 ] && [ "$status" -eq 0 ] && starter_ended && undone; then
    pass "a start that still runs: ended by a stop for its owner only"
else
    fail "a start that still runs, stop by owner: $other, $alive alive, $(show)"
fi
# 4i. the lock of a start that was killed: the next start exits 3, a stop clears it
use_case killed
mkdir -p "$SCOPE_RUN_DIR"
echo "$dead_pid run1" >"$SCOPE_RUN_DIR/lock"
run_setup start porta portb 37 run2
second=$status calls=$(cat "$SCOPE_TEST_LOG")
run_setup stop porta portb
if [ "$second" -eq 3 ] && [ -z "$calls" ] && [ "$status" -eq 0 ] && undone; then
    pass "the lock of a killed start: the next start exits 3, a stop clears it"
else
    fail "the lock of a killed start: second start $second, calls: $calls, $(show)"
fi
# 4j. two stops at once: the second waits for the first, and a start that came in between is left
# alone, with and without an OWNER
# stop_as NAME ARGS...: a stop in the background, its tc slow; its pid in $stopper.
stop_as() {
    local name=$1
    shift
    SCOPE_TEST_SLOW=tc perl -e 'alarm 60; exec @ARGV or die' \
        "$sender/setup.sh" stop porta portb "$@" >"$tmp/$name.out" 2>&1 &
    stopper=$!
}
for by in run1 ''; do
    use_case "stops at once ${by:-any}"
    run_setup start porta portb 37 run1
    : >"$SCOPE_TEST_LOG"
    stop_as stop1 ${by:+"$by"}
    first=$stopper
    wait_call '^tc qdisc del dev porta'
    stop_as stop2 ${by:+"$by"}
    code1=0 code2=0
    wait "$first" || code1=$?
    calls=$(cat "$SCOPE_TEST_LOG")
    run_setup start porta portb 37 run2
    wait "$stopper" || code2=$?
    if [ "$code1 $code2 $status" == "0 0 0" ] && [ "$calls" == "$stop_calls" ] &&
        [ "$(grep -c ' qdisc del ' "$SCOPE_TEST_LOG")" -eq 2 ] &&
        [ "$(alive_phc2sys | wc -l)" -eq 2 ] && [[ $(cat "$SCOPE_RUN_DIR/lock") == *" run2" ]]; then
        pass "two stops at once (${by:-no owner}): one undoes, a start after it is left alone"
    else
        fail "two stops at once (${by:-no owner}): exit $code1 and $code2, $(show)"$'\n'"$(
            cat "$tmp"/stop[12].out)"
    fi
    run_setup stop porta portb
done
# 4k. a stop killed half-way: the next one takes its place and undoes the rest
use_case stop-killed
run_setup start porta portb 37 run1
stop_as stop1 run1
wait_call '^tc qdisc del dev porta'
kill -KILL "$stopper"
wait "$stopper" 2>/dev/null || true
began=$SECONDS
run_setup stop porta portb run1
if [ "$status" -eq 0 ] && [ "$((SECONDS - began))" -le 10 ] && undone; then
    pass "a stop that was killed: the next stop undoes the rest"
else
    fail "a stop that was killed: $(show)"
fi

# 4l. a stop for an OWNER that comes before that OWNER's start: the start is refused and leaves
# nothing, any other start is not
use_case stop-first
run_setup stop porta portb run1
code1=$status
run_setup start porta portb 37 run1
if [ "$code1 $status" == "0 1" ] && [[ $out == *"run1 has been stopped"* ]] &&
    [ ! -s "$SCOPE_TEST_LOG" ] && [ "$(snapshot)" == "$original" ]; then
    pass "a start after the stop for its owner: exit 1, no command, no lock left"
else
    fail "a start after the stop for its owner: stop $code1, $(show)"
fi
run_setup stop porta portb
run_setup stop porta portb unnamed
for by in run2 ''; do
    run_setup start porta portb 37 ${by:+"$by"}
    code1=$status
    run_setup stop porta portb ${by:+"$by"}
    if [ "$code1 $status" == "0 0" ] && undone; then
        pass "a start by ${by:-no owner} after it: set up and undone"
    else
        fail "a start by ${by:-no owner} after a stop for run1: start $code1, $(show)"
    fi
done
# The start is held just before it takes the lock, and the stop comes then.
mkdir "$tmp/slow-ln"
# shellcheck disable=SC2016 # expanded by the stand-in
printf '#!/bin/sh\necho ln >>"$SCOPE_TEST_LOG"\nsleep 1\nexec /bin/ln "$@"\n' >"$tmp/slow-ln/ln"
chmod +x "$tmp/slow-ln/ln"
use_case stop-before-lock
PATH="$tmp/slow-ln:$PATH" perl -e 'alarm 60; exec @ARGV or die' \
    "$sender/setup.sh" start porta portb 37 run1 >"$tmp/start.out" 2>&1 &
starter=$!
wait_call '^ln$'
run_setup stop porta portb run1
if [ "$status" -eq 0 ] && starter_ended && [ "$(cat "$SCOPE_TEST_LOG")" == ln ] &&
    [ -z "$(alive_phc2sys)" ] && [ "$(snapshot)" == "$original" ]; then
    pass "a stop just before the start takes the lock: the start exits 1 without a command"
else
    fail "a stop just before the start takes the lock: $(show)"$'\n'"$(cat "$tmp/start.out")"
    run_setup stop porta portb
fi

# 4m. a port name with a dot: sysctl gets it whole, between slashes (with dots it would be split)
use_case dotted
cp -R "$SCOPE_SYS_ROOT/class/net/porta" "$SCOPE_SYS_ROOT/class/net/lan.a"
cp "$tmp/dotted/ipv6/porta" "$tmp/dotted/ipv6/lan.a"
original=$(snapshot)
run_setup start lan.a portb 37
code1=$status calls=$(grep -v '^phc2sys ' "$SCOPE_TEST_LOG" || true)
: >"$SCOPE_TEST_LOG"
run_setup stop lan.a portb
if [ "$code1 $status" == "0 0" ] && [ "$calls" == "${expected//porta/lan.a}" ] &&
    [ "$(cat "$SCOPE_TEST_LOG")" == "${stop_calls//porta/lan.a}" ] &&
    [ "$(snapshot)" == "$original" ]; then
    pass "a port name with a dot: set up and undone by its whole name"
else
    fail "a port name with a dot: start $code1, calls: $calls"$'\n'"$(show)"
fi

# 4n. a port that has recorded, as the capture recorder leaves it: one queue, GRO and rxvlan off
recorded() { echo "1 4 off off" >"$tmp/$1/ports/portb"; }
use_case recorded
recorded recorded
run_setup look porta portb
if [ "$status" -eq 0 ] && [ -z "$out" ] && [ ! -s "$SCOPE_TEST_LOG" ]; then
    pass "look: a port whose queues can be given back is no reason to stop; nothing is changed"
else
    fail "look at a port that has recorded: $(show)"
fi
# Without --shared.
run_setup start porta portb 37 run1
wanted="$(port_setup porta)
ethtool -K portb gro on rxvlan on
ethtool -L portb combined 4
$(port_setup portb)
systemctl stop chrony"
calls=$(grep -v '^phc2sys ' "$SCOPE_TEST_LOG" || true)
said="queues of portb: 1 (GRO off, rxvlan off), as a recording leaves them; "
said+="now 4 (GRO on, rxvlan on), which stays"
if [ "$status" -eq 0 ] && [ "$calls" == "$wanted" ] && [[ $out == *"$said"* ]] &&
    [[ $out != *"queues of porta"* ]] &&
    [ "$(tail -n 2 "$SCOPE_TEST_LOG" | grep -c '^phc2sys ')" -eq 2 ]; then
    pass "a port that has recorded: its queues and offloads first, then its set-up, then the clocks"
else
    fail "a port that has recorded: $(show)"$'\n'"$(diff <(echo "$wanted") <(echo "$calls"))"
fi
: >"$SCOPE_TEST_LOG"
run_setup start porta portb 37 run2
code1=$status calls=$(cat "$SCOPE_TEST_LOG")
run_setup stop porta portb run1
code2=$status
if [ "$code1 $code2" == "3 0" ] && [ -z "$calls" ] && undone &&
    [ "$(cat "$tmp/recorded/ports/portb")" == "4 4 on on" ]; then
    pass "it sends already: a start changes nothing; the stop leaves it its queues"
else
    fail "a port that sends already: start $code1 ($calls), $(show)"
fi
: >"$SCOPE_TEST_LOG"
run_setup start porta portb 37 run3
if [ "$status" -eq 0 ] && ! grep -qE '^ethtool -[LK] ' "$SCOPE_TEST_LOG" &&
    [[ $out != *"queues of"* ]]; then
    pass "set up once more: the queues are left alone"
else
    fail "set up once more: $(show)"
fi
run_setup stop porta portb run3
# Ended between the two changes: the next start does both.
use_case recorded-term
recorded recorded-term
background_start
wait_call '^ethtool -K portb'
kill -TERM "$starter"
code1=0
starter_ended && undone || code1=1
run_setup start porta portb 37 run2
if [ "$code1 $status" == "0 0" ] && [ "$(cat "$tmp/recorded-term/ports/portb")" == "4 4 on on" ]; then
    pass "TERM while the queues are given back: undone; the next start gives them all"
else
    fail "TERM while the queues are given back: $code1, $(show)"
fi
run_setup stop porta portb run2
# A port that cannot have two queues: named, by `look` too, before anything is changed.
for port in "1 1 off off" unreadable; do
    use_case "no queues $port"
    echo "$port" >"$tmp/no queues $port/ports/portb"
    run_setup look porta portb
    code1=$status text=$out
    run_setup look porta -
    code2=$status
    run_setup start porta portb 37 run1
    if [ "$code1 $code2 $status" == "1 0 1" ] && [ "$out" == "$text" ] &&
        [[ $out == "setup.sh: port portb has "*" transmit queue"*" and needs 2 to send: "* ]] &&
        [ ! -s "$SCOPE_TEST_LOG" ] && [ "$(snapshot)" == "$original" ]; then
        pass "a port that cannot have two queues ($port): refused, no command: ${out#setup.sh: }"
    else
        fail "a port that cannot have two queues ($port): look $code1, porta alone $code2, $(show)"
    fi
done
# Or it does not get them, which only the change shows.
for how in refused stays; do
    use_case "queues $how"
    recorded "queues $how"
    if [ "$how" == stays ]; then
        SCOPE_TEST_STAYS=1 run_setup start porta portb 37
    else
        SCOPE_TEST_FAIL="ethtool -L" run_setup start porta portb 37
    fi
    if [ "$status" -eq 1 ] && [[ $out == *"port portb has 1 transmit queue and needs 2 to send: "* ]] &&
        ! grep -qE '^(phc2sys |systemctl stop|tc qdisc replace dev portb)' "$SCOPE_TEST_LOG" &&
        undone; then
        pass "the queues are not given ($how): the port named, undone, exit 1"
    else
        fail "the queues are not given ($how): $(show)"
    fi
done

# 4o. the arguments for a machine that others use too (--shared): any time service, the kernel's TAI
# offset, the cards' clocks, one sending port, another speed. Further stand-ins: hwstamp_ctl keeps a
# port's setting in a file, phc_ctl and clocks a clock's distance from the system clock in s (a card
# starts at 0, UTC, as after every restart; with SCOPE_TEST_STUCK it stays there), txs the kernel's
# offset and the rate of the system clock (tick and frequency), which phc2sys makes 10 % wrong here,
# the most the real one can. systemctl answers is-active for the service SCOPE_TEST_SERVICE alone and
# notes the rate at which it starts one.
mkdir "$tmp/shared"
cat >"$tmp/shared/systemctl" <<'STANDIN'
#!/usr/bin/env bash
if [ "$1" == is-active ]; then [ "${!#}" == "${SCOPE_TEST_SERVICE:-}" ]; exit; fi
echo "systemctl $*" >>"$SCOPE_TEST_LOG"
[ "$1" != start ] || cp "$SCOPE_TEST_CLOCKS/rate" "$SCOPE_TEST_CLOCKS/rate-at-start"
[ -z "${SCOPE_TEST_FAIL:-}" ] || [[ "systemctl $*" != "$SCOPE_TEST_FAIL"* ]]
STANDIN
cat >"$tmp/shared/phc2sys" <<'STANDIN'
#!/usr/bin/env bash
if [[ " $* " == *" -c CLOCK_REALTIME "* ]]; then
    echo "$$" >"$SCOPE_TEST_CLOCKS/steerer"
    echo "11000 -32000000" >"$SCOPE_TEST_CLOCKS/rate"
fi
exec "${0%/*}/../bin/phc2sys" "$@"
STANDIN
cat >"$tmp/shared/hwstamp_ctl" <<'STANDIN'
#!/usr/bin/env bash
file=$SCOPE_TEST_CLOCKS/stamps.$2
read -r tx rx 2>/dev/null <"$file" || { tx=0 rx=0; }
printf 'current settings:\ntx_type %s\nrx_filter %s\n' "$tx" "$rx"
[ $# -gt 2 ] || exit 0
echo "hwstamp_ctl $*" >>"$SCOPE_TEST_LOG"
echo "$4 $6" >"$file"
printf 'new settings:\ntx_type %s\nrx_filter %s\n' "$4" "$6"
STANDIN
cat >"$tmp/shared/phc_ctl" <<'STANDIN'
#!/usr/bin/env bash
echo "phc_ctl $*" >>"$SCOPE_TEST_LOG"
[ -n "${SCOPE_TEST_STUCK:-}" ] || echo "${!#}" >"$SCOPE_TEST_CLOCKS/clock.$1"
STANDIN
cat >"$tmp/shared/clocks" <<'STANDIN'
#!/usr/bin/env bash
shift 2
for port in "$@"; do
    echo "$port 1767225600000000000 $(cat "$SCOPE_TEST_CLOCKS/clock.$port" 2>/dev/null ||
        echo 0)000000123 900 5"
done
STANDIN
cat >"$tmp/shared/txs" <<'STANDIN'
#!/usr/bin/env bash
echo "${LC_ALL:-}" >>"$SCOPE_TEST_CLOCKS/locales"
case $1 in
--tai-offset) cat "$SCOPE_TEST_CLOCKS/tai" ;;
--set-tai-offset)
    echo "txs $*" >>"$SCOPE_TEST_LOG"
    echo "$2" >"$SCOPE_TEST_CLOCKS/tai"
    ;;
--clock-rate) cat "$SCOPE_TEST_CLOCKS/rate" ;;
--set-clock-rate)
    echo "txs $*" >>"$SCOPE_TEST_LOG"
    if kill -0 "$(cat "$SCOPE_TEST_CLOCKS/steerer" 2>/dev/null)" 2>/dev/null; then
        echo "the rate is set while phc2sys still steers" >>"$SCOPE_TEST_LOG"
    fi
    # Refused without a word, so that only a look at the rate shows it.
    [ -n "${SCOPE_TEST_RATE_STAYS:-}" ] || echo "$2 $3" >"$SCOPE_TEST_CLOCKS/rate"
    ;;
--drop-slew) echo "txs $*" >>"$SCOPE_TEST_LOG" ;;
esac
STANDIN
chmod +x "$tmp/shared"/*
export PATH="$tmp/shared:$PATH"
# shared_case NAME SERVICE TAI: a fresh case with the time service and the kernel's offset.
shared_case() {
    use_case "$1"
    export SCOPE_TEST_SERVICE=$2 SCOPE_TEST_CLOCKS="$tmp/$1/clocks"
    mkdir -p "$SCOPE_TEST_CLOCKS"
    echo "$3" >"$SCOPE_TEST_CLOCKS/tai"
    echo "$good_rate" >"$SCOPE_TEST_CLOCKS/rate"
}
good_rate="10001 -1234567"
# rate_is_back: the system clock has the rate it had, set while nothing steered it, and before the
# time service was started, when one was.
rate_is_back() {
    [ "$(cat "$SCOPE_TEST_CLOCKS/rate")" == "$good_rate" ] &&
        ! grep -q 'still steers' "$SCOPE_TEST_LOG" &&
        { [ ! -f "$SCOPE_TEST_CLOCKS/rate-at-start" ] ||
            [ "$(cat "$SCOPE_TEST_CLOCKS/rate-at-start")" == "$good_rate" ]; }
}
# The place of the first line of the call log that matches REGEX, 0 without one.
at() { grep -nE "$1" "$SCOPE_TEST_LOG" | head -n 1 | cut -d: -f1 | grep . || echo 0; }
# in_order REGEX...: true when each has a line and the first lines stand in this order.
in_order() {
    local last=0 re n
    for re in "$@"; do
        n=$(at "$re")
        [ "$n" -gt "$last" ] || return 1
        last=$n
    done
}
for service in chrony systemd-timesyncd; do
    shared_case "shared $service" "$service" 0
    run_setup start --speed 10 --shared --tx-stamps porta portb 37 run1
    if [ "$status" -eq 0 ] && in_order '^ethtool -s porta speed 10 ' '^ethtool -s portb speed 10 ' \
        '^tc .* dev portb parent 100:1' "^systemctl stop $service\$" '^hwstamp_ctl -i portb -t 1' \
        '^txs --set-tai-offset 37$' '^txs --drop-slew$' '^phc_ctl porta freq 0 set adj 37$' \
        '^phc_ctl portb freq 0 set adj 37$' '^phc2sys -m -s porta -c CLOCK_REALTIME -O -37 -S 0.0 -F 0.0$' &&
        ! grep -q ' speed 100 ' "$SCOPE_TEST_LOG" && [ "$(alive_phc2sys | wc -l)" -eq 2 ]; then
        pass "shared, $service: speed 10, its service stopped, TAI set, clocks at TAI before phc2sys"
    else
        fail "shared start, $service: $(show; cat "$SCOPE_TEST_LOG")"
    fi
    : >"$SCOPE_TEST_LOG"
    run_setup stop porta portb run1
    if [ "$status" -eq 0 ] && in_order '^hwstamp_ctl -i porta -t 0 -r 0$' '^txs --set-tai-offset 0$' \
        "^systemctl start $service\$" && [ "$(tail -n 1 "$SCOPE_TEST_LOG")" == "systemctl start $service" ] &&
        [ "$(grep -c '^systemctl' "$SCOPE_TEST_LOG")" -eq 1 ] && [ -z "$(alive_phc2sys)" ] &&
        rate_is_back && [ "$(snapshot)" == "$original" ]; then
        pass "shared, $service: stop puts rate, stamps and TAI offset back, then starts the service"
    else
        fail "shared stop, $service: $(show)"
    fi
done
shared_case kept systemd-timesyncd 37
echo "1 0" >"$SCOPE_TEST_CLOCKS/stamps.porta"
run_setup start --shared --tx-stamps porta portb 37 run1
run_setup stop porta portb run1
if [ "$status" -eq 0 ] && ! grep -qE '^(txs --set-tai|hwstamp_ctl -i porta)' "$SCOPE_TEST_LOG" &&
    grep -q '^hwstamp_ctl -i portb -t 0 -r 0$' "$SCOPE_TEST_LOG"; then
    pass "shared: a TAI offset and stamps that are right already are neither set nor put back"
else
    fail "shared, right already: $(show; cat "$SCOPE_TEST_LOG")"
fi
shared_case noservice none 0
run_setup start --shared porta portb 37 run1
code1=$status
run_setup stop porta portb run1
if [ "$code1 $status" == "0 0" ] && ! grep -q '^systemctl' "$SCOPE_TEST_LOG" && rate_is_back; then
    pass "shared: no time service runs: none is stopped or started"
else
    fail "shared, no time service: start $code1, $(show)"
fi
# Named here alone: it need not be there, bash hands it on all the same.
shared_case locale systemd-timesyncd 0
LC_ALL=de_DE.UTF-8 run_setup start --shared porta portb 37 run1
code1=$status
LC_ALL=de_DE.UTF-8 run_setup stop porta portb run1
if [ "$code1 $status" == "0 0" ] && [ "$(sort -u "$SCOPE_TEST_CLOCKS/locales")" == C ] && rate_is_back; then
    pass "shared, the caller's numbers with a comma: programs run in the C locale, set up and undone"
else
    fail "shared, a locale with a comma: start $code1, $(show; sort "$SCOPE_TEST_CLOCKS/locales" | uniq -c)"
fi
# The clock that would throw the system clock back by 37 s.
shared_case utc systemd-timesyncd 0
SCOPE_TEST_STUCK=1 run_setup start --shared porta portb 37 run1
if [ "$status" -eq 1 ] && [[ $out == *"porta"*"not at TAI"* ]] && ! grep -q '^phc2sys' "$SCOPE_TEST_LOG" &&
    [ "$(cat "$SCOPE_TEST_CLOCKS/tai")" == 0 ] && [ "$(snapshot)" == "$original" ] &&
    [ "$(tail -n 1 "$SCOPE_TEST_LOG")" == "systemctl start systemd-timesyncd" ]; then
    pass "a card's clock at UTC: phc2sys is never started, all undone, exit 1"
else
    fail "a card's clock at UTC: $(show; cat "$SCOPE_TEST_LOG")"
fi
shared_case failback systemd-timesyncd 0
run_setup start --shared porta portb 37 run1
SCOPE_TEST_FAIL="systemctl start" run_setup stop porta portb run1
code1=$status
: >"$SCOPE_TEST_LOG"
run_setup stop porta portb run1
if [ "$code1 $status" == "1 0" ] && [ "$(tail -n 1 "$SCOPE_TEST_LOG")" == "systemctl start systemd-timesyncd" ] &&
    [ "$(snapshot)" == "$original" ]; then
    pass "shared: a time service that does not start: exit 1, the next stop starts it"
else
    fail "shared, the service does not start: first stop $code1, $(show)"
fi
# One sending port: portb is no business of start and stop.
shared_case one systemd-timesyncd 0
run_setup start --shared --tx-stamps porta - 37 run1
code1=$status alive=$(alive_phc2sys | wc -l)
run_setup stop porta - run1
if [ "$code1 $status" == "0 0" ] && [ "$alive" -eq 1 ] && ! grep -q portb "$SCOPE_TEST_LOG" &&
    ! grep -qE '(dev|-c|-i) -( |$)' "$SCOPE_TEST_LOG" && [ "$(snapshot)" == "$original" ]; then
    pass "one sending port: set up and undone, the other port not touched"
else
    fail "one sending port: start $code1, $(show; cat "$SCOPE_TEST_LOG")"
fi
# The link of the second port taken away and given back; the system clock's source is not touched.
shared_case cut systemd-timesyncd 0
echo 1 >"$SCOPE_SYS_ROOT/class/net/portb/carrier"
original=$(snapshot)
run_setup start --shared porta portb 37 run1
: >"$SCOPE_TEST_LOG"
run_setup cut porta portb run1
code1=$status alive=$(alive_phc2sys | wc -l) calls=$(cat "$SCOPE_TEST_LOG")
echo 0 >"$SCOPE_TEST_CLOCKS/clock.portb"
: >"$SCOPE_TEST_LOG"
run_setup join porta portb 37 run1
if [ "$code1 $status" == "0 0" ] && [ "$alive" -eq 1 ] && [ "$calls" == "ip link set dev portb down" ] &&
    [ "$(cat "$SCOPE_TEST_LOG")" == "ip link set dev portb up
carrier portb
phc_ctl portb freq 0 set adj 37
phc2sys -m -s porta -c portb -O 0" ] && [ "$(alive_phc2sys | wc -l)" -eq 2 ]; then
    pass "cut and join: portb's link is waited for, then its clock at TAI, then phc2sys steers it"
else
    fail "cut and join: cut $code1 ($calls), $(show; cat "$SCOPE_TEST_LOG")"
fi
run_setup cut porta portb run1
: >"$SCOPE_TEST_LOG"
SCOPE_TEST_NO_LINK=1 run_setup join porta portb 37 run1
if [ "$status" -eq 1 ] && [[ $out == *"portb has no link"* ]] &&
    [ "$(cat "$SCOPE_TEST_LOG")" == "ip link set dev portb up" ] &&
    [ "$(alive_phc2sys | wc -l)" -eq 1 ]; then
    pass "join without a link: exit 1, portb's clock is not steered"
else
    fail "join without a link: $(show; cat "$SCOPE_TEST_LOG")"
fi
echo 1 >"$SCOPE_SYS_ROOT/class/net/portb/carrier"
echo 0 >"$SCOPE_TEST_CLOCKS/clock.portb"
: >"$SCOPE_TEST_LOG"
SCOPE_TEST_STUCK=1 run_setup join porta portb 37 run1
code1=$status
run_setup cut porta portb run2
if [ "$code1 $status" == "1 1" ] && ! grep -q '^phc2sys' "$SCOPE_TEST_LOG"; then
    pass "join with a clock at UTC, cut by another owner: exit 1"
else
    fail "join with a clock at UTC: $code1, cut by another owner: $(show)"
fi
: >"$SCOPE_TEST_LOG"
run_setup free porta portb run1
if [ "$status" -eq 0 ] && [ -z "$(alive_phc2sys)" ] && rate_is_back &&
    [ "$(cat "$SCOPE_TEST_LOG")" == "txs --set-clock-rate $good_rate" ]; then
    pass "free: no clock is steered any more, the system clock has its rate, nothing else changed"
else
    fail "free: $(show; cat "$SCOPE_TEST_LOG")"
fi
run_setup stop porta portb run1
[ "$(snapshot)" == "$original" ] || fail "stop after cut, join and free: $(show)"
# A port that has recorded: its queues, which restart it, before its clock is set and any followed.
shared_case "shared recorded" systemd-timesyncd 0
recorded "shared recorded"
run_setup start --shared --tx-stamps porta portb 37 run1
if [ "$status" -eq 0 ] && in_order '^ethtool -L portb combined 4$' '^hwstamp_ctl -i portb -t 1' \
    '^phc_ctl portb freq 0 set adj 37$' '^phc2sys .*CLOCK_REALTIME' '^phc2sys .*-c portb'; then
    pass "shared, a port that has recorded: its queues, its clock to TAI, then the steering"
else
    fail "shared, a port that has recorded: $(show; cat "$SCOPE_TEST_LOG")"
fi
run_setup stop porta portb run1
[ "$(snapshot)" == "$original" ] || fail "stop after it: $(show)"
# The rate of the system clock when a set-up ends otherwise.
shared_case unsettled systemd-timesyncd 0
SCOPE_TEST_RT=5000 SCOPE_SETTLE_WAIT=1 run_setup start --shared porta portb 37 run1
if [ "$status" -eq 1 ] && [[ $out == *"not settled"* ]] && rate_is_back &&
    [ -f "$SCOPE_TEST_CLOCKS/rate-at-start" ] && [ "$(snapshot)" == "$original" ]; then
    pass "shared: a start that does not settle puts the rate of the system clock back"
else
    fail "shared, not settled: $(show; cat "$SCOPE_TEST_LOG")"
fi
shared_case "shared killed" systemd-timesyncd 0
SCOPE_TEST_RT=5000 "$sender/setup.sh" start --shared porta portb 37 run1 2>/dev/null &
starter=$!
# Not before both pid files are written (phc2sys-b's is the last): a stop finds a phc2sys only by its file.
for ((i = 0; i < 200; i++)); do
    [ "$(cat "$SCOPE_TEST_CLOCKS/rate")" == "$good_rate" ] || [ ! -s "$SCOPE_RUN_DIR/phc2sys-b.pid" ] || break
    sleep 0.05
done
kill -KILL "$starter"
wait "$starter" 2>/dev/null || true
wrong=$(cat "$SCOPE_TEST_CLOCKS/rate")
run_setup stop porta portb run1
if [ "$wrong" != "$good_rate" ] && [ "$status" -eq 0 ] && [ -z "$(alive_phc2sys)" ] &&
    rate_is_back && [ "$(snapshot)" == "$original" ]; then
    pass "shared: the stop after a killed start puts the rate of the system clock back"
else
    fail "shared, start killed (rate $wrong): $(show; cat "$SCOPE_TEST_LOG")"
fi
shared_case stays systemd-timesyncd 0
run_setup start --shared porta portb 37 run1
SCOPE_TEST_RATE_STAYS=1 run_setup free porta portb run1
code1=$status
SCOPE_TEST_RATE_STAYS=1 run_setup stop porta portb run1
code2=$status text=$out kept=$(cat "$SCOPE_RUN_DIR/rate")
last=$(tail -n 1 "$SCOPE_TEST_LOG")
run_setup stop porta portb run1
if ! grep -q chrony "$SCOPE_TEST_LOG" && [ "$code1 $code2 $status" == "1 1 0" ] && [[ $text == *"rate of the system clock"* ]] &&
    [ "$kept" == "$good_rate" ] && [ "$last" == "systemctl start systemd-timesyncd" ] &&
    [ "$(cat "$SCOPE_TEST_CLOCKS/rate")" == "$good_rate" ] && [ "$(snapshot)" == "$original" ]; then
    pass "shared: a rate that does not come back: free and stop exit 1, the next stop does it"
else
    fail "shared, the rate stays: free $code1, stop $code2, kept '$kept', $(show)"
fi
for args in "start --speed 1000 porta portb 37" "start --speed" "start --other porta portb 37" \
    "start - portb 37" "start porta porta 37" "cut porta - run1" "join porta portb run1" "free porta portb"; do
    : >"$SCOPE_TEST_LOG"
    # shellcheck disable=SC2086 # the arguments are split on purpose
    run_setup $args
    if [ "$status" -eq 2 ] && [ ! -s "$SCOPE_TEST_LOG" ]; then
        pass "setup.sh $args: exit 2, no command"
    else
        fail "setup.sh $args: status $status, output: $out"
    fi
done

if [ "$failed" -ne 0 ]; then
    echo "test-sender: FAILED" >&2
    exit 1
fi
echo "test-sender: all passed"
