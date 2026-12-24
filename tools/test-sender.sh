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
#    had not taken its lock yet; a port name with a dot reaches sysctl whole.
# Needs cc, zig, cargo (gen_scenario) and perl; without zig it exits 1 with the install hint. Each
# setup.sh and txs run has a deadline, and no host is contacted.
# What it does not reach: txs on a real port (launch times, stamps and the log's match of stamps to
# frames, dropped frames, SO_NOFCS, the stamping setting put back, also after a lost stderr), and
# setup.sh with the real commands (whether the driver accepts the settings), which only the bench run
# shows. Off x86_64 Linux txs is only built.
set -euo pipefail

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
# A command that starts with SCOPE_TEST_FAIL fails; SCOPE_TEST_SLOW takes 0.4 s.
for tool in ethtool ip tc sysctl systemctl; do
    cat >"$tmp/bin/$tool" <<'STANDIN'
#!/usr/bin/env bash
name=$(basename "$0")
echo "$name $*" >>"$SCOPE_TEST_LOG"
[ "$name" != "${SCOPE_TEST_SLOW:-}" ] || sleep 0.4
if [ -n "${SCOPE_TEST_FAIL:-}" ] && [[ "$name $*" == "$SCOPE_TEST_FAIL"* ]]; then exit 1; fi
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

# The /sys files with their contents and the run folder's files other than the phc2sys logs and the
# marks of stopped owners, which stay.
snapshot() {
    local f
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
    for port in porta portb; do
        for q in 0 1 2 3; do
            mkdir -p "$SCOPE_SYS_ROOT/class/net/$port/queues/tx-$q/byte_queue_limits"
            echo "$q" >"$SCOPE_SYS_ROOT/class/net/$port/queues/tx-$q/byte_queue_limits/limit_min"
        done
    done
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
stop_calls="tc qdisc del dev porta root
tc qdisc del dev portb root
sysctl -q -w net/ipv6/conf/porta/disable_ipv6=0
ip link set dev porta arp on
sysctl -q -w net/ipv6/conf/portb/disable_ipv6=0
ip link set dev portb arp on
systemctl start chrony"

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
    if [ "$status" -eq 0 ] && [ "$(cat "$SCOPE_TEST_LOG")" == "$stop_calls" ] &&
        [ -z "$(alive_phc2sys)" ] && [ "$(snapshot)" == "$original" ]; then
        pass "stop $round: phc2sys gone, qdiscs removed, limits put back, chrony started"
    else
        fail "stop $round: status $status, output: $out, alive: $(alive_phc2sys)"$'\n'"$(
            diff <(echo "$stop_calls") "$SCOPE_TEST_LOG")"$'\n'"$(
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
    "stop porta portb -x" "restart porta portb"; do
    # shellcheck disable=SC2086 # the arguments are split on purpose
    run_setup $args
    if [ "$status" -eq 2 ] && [ ! -s "$SCOPE_TEST_LOG" ]; then
        pass "setup.sh $args: exit 2, no command"
    else
        fail "setup.sh $args: status $status, output: $out"
    fi
done

# True when nothing of a start is left: stop's commands came last, no phc2sys runs, /sys and the run
# folder are as before it.
undone() {
    [ "$(tail -n 7 "$SCOPE_TEST_LOG")" == "$stop_calls" ] && [ -z "$(alive_phc2sys)" ] &&
        [ "$(snapshot)" == "$original" ]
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
mv "$SCOPE_SYS_ROOT/class/net/porta" "$tmp/porta"
run_setup stop porta portb run1
if [ "$status" -eq 1 ] && [[ $out == *"could not put back the byte queue limit"* ]] &&
    [ -z "$(alive_phc2sys)" ] && [ "$(tail -n 1 "$SCOPE_TEST_LOG")" == "systemctl start chrony" ]; then
    pass "stop: a queue limit cannot be put back: exit 1, chrony started"
else
    fail "stop, a queue limit cannot be put back: $(show)"
fi
mv "$tmp/porta" "$SCOPE_SYS_ROOT/class/net/porta"
kept_until_retry "a queue limit was not put back"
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
sleep 0 &
dead=$!
wait "$dead"
echo "$dead run1" >"$SCOPE_RUN_DIR/lock"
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

if [ "$failed" -ne 0 ]; then
    echo "test-sender: FAILED" >&2
    exit 1
fi
echo "test-sender: all passed"
