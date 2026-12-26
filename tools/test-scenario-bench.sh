#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Offline tests of tools/scenario-bench.sh, run on a copy of it in a temp root against stand-ins:
# ssh, scp and softes664-scope through SCOPE_SSH, SCOPE_SCP and SCOPE_BIN; cargo (gen_scenario),
# python3 (magic packets), and on the sender sudo, timeout, cc, date and a txs, first in PATH.
# Each records its arguments in one call log. The ssh stand-in answers the bench host's commands
# itself and runs the sender's commands in a temp folder standing for the sender's home, so the
# sender's play script really runs (with the txs stand-in), and the scp stand-in copies to and from
# that folder. ssh and scp on PATH are stand-ins that fail, so no host is ever contacted.
#
# Checked:
# - one scenario played in order (wake, busy check, copy, build, set-up, capture with --periods and
#   --seconds, the two senders with one T0, logs fetched, set-up stopped); --all and swap_ports
#   (A's file out of the B port); --all skips a synthetic only scenario and lists it;
# - refused before any host is woken: a synthetic only scenario named, an unknown ID, an existing
#   OUT_DIR/ID, a missing configuration value (naming both sources), a malformed pair of ports, a
#   port or End System name with shell characters, a host that ssh would take as an option;
# - refused before any set-up: a bench host that is busy or whose busy command does not say (any
#   exit code but 1), a host that never answers ssh, a TAI offset that stays 0;
# - the whole configuration read from a file in the form of bench/bench.example.toml;
# - the sender waits for the link of both its ports, which comes late or, for one scenario, never;
#   a line ssh prints on stderr beside their state does not count, but is in the failure's reason;
# - a scenario that fails alone, with its reason, while the next one is played and setup.sh stop
#   still runs: no link, a t0 line later than 5 s, a capture
#   that never starts, that fails, that does not end when it is stopped, or that lost a
#   port or frames (a frame planned with a wrong FCS has to be a drop on the port it was sent to, with
#   swapped ports too, and there alone), either txs failing, txs logs not fetched;
# - setup.sh itself with a sender's port that has recorded, and one that does not get its queues;
# - setup.sh start or stop failing; a sender another run has set up, which is left alone; SIGINT to
#   the script's process group, also when the reader of its output ends with it, and SIGHUP the same
#   way: the txs are ended, then setup.sh stop runs over a fresh ssh;
# - the output of the real gen_scenario (its --list, --bench-args and file forms) and the magic
#   packets of the real python3, sent to a socket on 127.0.0.1.
# Every run has a 60 s deadline; no stand-in is left running at the end. Needs cargo and
# perl; without python3 the magic packets are not checked, and it says so.
# What it does not reach: the real ssh, scp and sudo, the sender's date and timeout, and txs and
# setup.sh on the sender (tools/test-sender.sh covers what can be checked of them offline).
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
# Ends any stand-in still running (each records its pid), then removes the temp dir.
cleanup() {
    local pid
    if [ -f "$tmp/pids" ]; then
        while read -r pid; do kill "$pid" 2>/dev/null || true; done <"$tmp/pids"
    fi
    rm -rf "$tmp"
}
trap cleanup EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

fake=$tmp/root
mkdir -p "$fake/tools/sender" "$fake/tests" "$fake/bench" "$tmp/bin"
cp "$root/tools/scenario-bench.sh" "$root/tools/bench-lib.sh" "$root/tools/bench-target.sh" \
    "$fake/tools/"
cp "$root/tools/sender/sch.c" "$root/tools/sender/sch.h" "$root/tools/sender/txs.c" \
    "$root/tools/sender/setup.sh" "$fake/tools/sender/"
ln -s "$root/tests/data" "$fake/tests/data"
real_cargo=$(command -v cargo) || { echo "cargo not found" >&2 && exit 1; }
# Built now: the stand-in cc below cannot link it, and the runs have a deadline.
"$real_cargo" build -q --manifest-path "$root/Cargo.toml" -p scope-file --example gen_scenario
real_python=$(command -v python3 || true)
log=$tmp/calls.log
: >"$tmp/pids"

# Plain ssh and scp must never run.
for tool in ssh scp; do
    printf '#!/usr/bin/env bash\necho "REAL %s $*" >>"%s"\nexit 1\n' "$tool" "$log" \
        >"$tmp/bin/$tool"
done
# python3: records the last two arguments (MAC, broadcast:port), not the code; runs the real one
# when SCOPE_TEST_REAL_PYTHON names it.
cat >"$tmp/bin/python3" <<'STANDIN'
#!/usr/bin/env bash
echo "python3 ${*: -2}" >>"$SCOPE_TEST_LOG"
[ -z "${SCOPE_TEST_REAL_PYTHON:-}" ] || exec "$SCOPE_TEST_REAL_PYTHON" "$@"
STANDIN
# cargo: gen_scenario's three forms; FS-14 swaps the ports, and every scenario sends a frame with a
# wrong FCS on the networks SCOPE_TEST_BAD_FCS (default none). The real one, on this checkout, when
# SCOPE_TEST_REAL_CARGO names it.
cat >"$tmp/bin/cargo" <<'STANDIN'
#!/usr/bin/env bash
echo "cargo $*" >>"$SCOPE_TEST_LOG"
if [ -n "${SCOPE_TEST_REAL_CARGO:-}" ]; then
    PATH=$SCOPE_TEST_REAL_PATH exec "$SCOPE_TEST_REAL_CARGO" "${@/$SCOPE_TEST_FAKE\/Cargo.toml/$SCOPE_TEST_ROOT/Cargo.toml}"
fi
while [ $# -gt 0 ] && [ "$1" != -- ]; do shift; done
shift
case $1 in
--list)
    printf 'FS-01\tv1\tfirst\nFS-14\tv1\tswapped\n'
    printf 'FS-25\tv2\tshort\tsynthetic only: the card pads it\n'
    ;;
--bench-args)
    case $3 in
    FS-25)
        echo "FS-25 v2: synthetic only, the bench cannot play it: the card pads it" >&2
        exit 1
        ;;
    FS-99)
        echo "scenarios.toml: no scenario FS-99" >&2
        exit 1
        ;;
    esac
    swap=0
    [ "$3" != FS-14 ] || swap=1
    echo "version=1 periods=4 swap_ports=$swap bad_fcs=${SCOPE_TEST_BAD_FCS:--}"
    ;;
*)
    mkdir -p "$3"
    for f in A.sch B.sch table.bin scope.pcapng; do echo "$2" >"$3/$2.$f"; done
    echo "$2 v1: A 10 frames, B 9 frames -> $3"
    ;;
esac
STANDIN
# ssh: answers the bench host itself; runs the sender's commands in its home. A play of the
# scenario SCOPE_TEST_T0_LATE hangs 7 s and is killed before that; its command still starts on
# the sender, right after the script that ends the txs there. SCOPE_TEST_DOWN: a host that never
# answers. SCOPE_TEST_SSH_SAYS: a line ssh itself prints on stderr with every command. The sender's
# port txb gets its link at the second look of each scenario, at none of the scenario
# SCOPE_TEST_NO_LINK.
cat >"$tmp/bin/fake-ssh" <<'STANDIN'
#!/usr/bin/env bash
echo "$$" >>"$SCOPE_TEST_PIDS"
while [ "${1:-}" == -o ]; do shift 2; done
host=$1
shift
cmd="$*"
echo "ssh $host $cmd" >>"$SCOPE_TEST_LOG"
[ -z "${SCOPE_TEST_SSH_SAYS:-}" ] || echo "$SCOPE_TEST_SSH_SAYS" >&2
[ "$host" != "${SCOPE_TEST_DOWN:-}" ] || exit 255
case $cmd in
true) exit 0 ;;
busy-check | false) exit "${SCOPE_TEST_BUSY:-1}" ;;
uptime)
    echo " 10:00:00 up 1 day, load average: 0.10, 0.20, 0.30"
    exit 0
    ;;
esac
if [ "$host" != tester@sender-host ]; then
    echo "unexpected command for $host: $cmd" >&2
    exit 99
fi
if [ -n "${SCOPE_TEST_T0_LATE:-}" ] && [[ $cmd == *"play/$SCOPE_TEST_T0_LATE.A.sch"* ]]; then
    cat >"$SCOPE_TEST_HOME/late.in"
    echo "$cmd" >"$SCOPE_TEST_HOME/late.cmd"
    trap 'kill $! 2>/dev/null; exit 143' TERM
    sleep 7 &
    wait $!
fi
if [[ $cmd == "cat /sys/class/net/"* ]]; then
    playing=$(grep '^scope capture ' "$SCOPE_TEST_LOG" | tail -n 1)
    if [[ $playing == *"/${SCOPE_TEST_NO_LINK:-none}.bench."* ]] ||
        [ "$(tail -n 2 "$SCOPE_TEST_LOG" | grep -c ' cat /sys/class/net/')" -lt 2 ]; then
        printf '1\n0\n'
    else
        printf '1\n1\n'
    fi
    exit 0
fi
# A SIGHUP of the terminal here reaches no process on the sender.
trap '' HUP
cd "$SCOPE_TEST_HOME" || exit 99
if [ -f late.cmd ] && [[ $cmd == "sudo -n bash -s -- "* ]]; then
    bash -c "$cmd"
    status=$?
    bash -c "$(cat late.cmd)" <late.in >late.out 2>&1
    rm late.cmd
    exit "$status"
fi
exec bash -c "$cmd"
STANDIN
# scp: host:path is the sender's home. SCOPE_TEST_FETCH_FAIL: copies from it fail.
cat >"$tmp/bin/fake-scp" <<'STANDIN'
#!/usr/bin/env bash
while [ "${1:-}" == -o ]; do shift 2; done
echo "scp $*" >>"$SCOPE_TEST_LOG"
map() { case $1 in *@*:*) echo "$SCOPE_TEST_HOME/${1#*:}" ;; *) echo "$1" ;; esac; }
if [ -n "${SCOPE_TEST_FETCH_FAIL:-}" ] && [[ $1 == *@*:* ]]; then exit 1; fi
dest=$(map "${!#}")
while [ $# -gt 1 ]; do
    cp "$(map "$1")" "$dest" || exit 1
    shift
done
STANDIN
# softes664-scope: capture (never starts for the scenario SCOPE_TEST_NO_START; runs
# SCOPE_TEST_CAPTURE_TIME s, default 1; then fails for SCOPE_TEST_CAPTURE_FAIL, and has lost a port
# for SCOPE_TEST_PORT_FAIL) and info (drops of SCOPE_TEST_DROPS, default none; for the scenario
# SCOPE_TEST_DROPS_OF alone when that is set); with SCOPE_TEST_STUCK the capture does not end when it
# is told to. Like the real one, the capture ends at SIGINT, also when it was started with SIGINT ignored; it records that.
cat >"$tmp/bin/fake-scope" <<'STANDIN'
#!/usr/bin/env bash
if [ "$1" == capture ] && [ -z "${FAKE_SCOPE_INT:-}" ]; then
    FAKE_SCOPE_INT=1 exec perl -e '$SIG{INT} = "DEFAULT"; exec @ARGV or die' "$0" "$@"
fi
echo "$$" >>"$SCOPE_TEST_PIDS"
trap 'kill $! 2>/dev/null; exit 143' TERM
trap 'echo "scope stopped by SIGINT" >>"$SCOPE_TEST_LOG"; kill $! 2>/dev/null; exit 1' INT
case $1 in
capture)
    echo "scope $*" >>"$SCOPE_TEST_LOG"
    out=
    while [ $# -gt 0 ]; do
        [ "$1" != -o ] || out=$2
        shift
    done
    if [[ $out == */"${SCOPE_TEST_NO_START:-none}".bench.scope.pcapng ]]; then
        sleep 20 &
        wait $!
        exit 1
    fi
    echo "agent ssh://tester@bench-host: softes664-scope 0.0.0" >&2
    echo "started capture.scope.pcapng; stopping after N s (Ctrl-C stops earlier)" >&2
    if [ -n "${SCOPE_TEST_STUCK:-}" ]; then
        # As the real one: a SIGTERM after the SIGINT changes nothing.
        trap '' TERM
        trap 'echo "scope stopped by SIGINT" >>"$SCOPE_TEST_LOG"' INT
        while :; do sleep 0.2; done
    fi
    sleep "${SCOPE_TEST_CAPTURE_TIME:-1}" &
    wait $!
    if [[ $out == */"${SCOPE_TEST_PORT_FAIL:-none}".bench.scope.pcapng ]]; then
        echo "agent: port capb: link down" >&2
    fi
    [[ $out != */"${SCOPE_TEST_CAPTURE_FAIL:-none}".bench.scope.pcapng ]] || exit 1
    echo capture >"$out"
    echo "wrote $out: 19 frames, 8 bytes, sha256 00"
    ;;
info)
    echo "file: $2"
    drops=${SCOPE_TEST_DROPS:-A 0, B 0}
    [ -z "${SCOPE_TEST_DROPS_OF:-}" ] || [[ $2 == */"$SCOPE_TEST_DROPS_OF".bench.* ]] ||
        drops="A 0, B 0"
    [ "$drops" == - ] || echo "drops: $drops"
    echo "channel A (capa): 10 frames"
    echo "channel B (capb): 9 frames"
    ;;
esac
STANDIN
# On the sender: sudo runs its command (setup.sh only recorded; its SCOPE_TEST_SETUP_FAIL, start or
# stop, fails with SCOPE_TEST_SETUP_EXIT, default 1; with SCOPE_TEST_SETUP_RUNS, a folder of
# programs, it runs with these), timeout runs its command, cc builds the txs
# stand-in, date +%s%N gives a fixed time.
cat >"$tmp/bin/sudo" <<'STANDIN'
#!/usr/bin/env bash
[ "$1" != -n ] || shift
echo "sudo $*" >>"$SCOPE_TEST_LOG"
[[ " $* " != *" setup.sh ${SCOPE_TEST_SETUP_FAIL:-none} "* ]] || exit "${SCOPE_TEST_SETUP_EXIT:-1}"
if [[ " $* " == *" setup.sh "* ]]; then
    [ -n "${SCOPE_TEST_SETUP_RUNS:-}" ] || exit 0
    PATH=$SCOPE_TEST_SETUP_RUNS:$PATH
fi
exec "$@"
STANDIN
cat >"$tmp/bin/timeout" <<'STANDIN'
#!/usr/bin/env bash
shift
exec "$@"
STANDIN
cat >"$tmp/bin/cc" <<'STANDIN'
#!/usr/bin/env bash
echo "cc $*" >>"$SCOPE_TEST_LOG"
while [ "$1" != -o ]; do shift; done
cp "$SCOPE_TEST_TXS" "$2"
chmod +x "$2"
STANDIN
cat >"$tmp/bin/date" <<'STANDIN'
#!/usr/bin/env bash
if [ "${1:-}" == +%s%N ]; then echo 1767225600123456789; else exec /bin/date "$@"; fi
STANDIN
# txs: exit 2, sending nothing, without its schedule file; fails for the schedule file
# SCOPE_TEST_TXS_FAIL, without a log for SCOPE_TEST_TXS_NO_LOG; sends for SCOPE_TEST_TXS_TIME s
# (default 0), a TERM ends it and is recorded.
cat >"$tmp/txs" <<'STANDIN'
#!/usr/bin/env bash
echo "$$" >>"$SCOPE_TEST_PIDS"
if [ "$1" == --tai-offset ]; then
    # SCOPE_TEST_TAI_ZERO: the first N calls print 0, as a sender whose clock is not synchronised.
    echo x >>"$SCOPE_TEST_HOME/tai-calls"
    n=$(($(wc -l <"$SCOPE_TEST_HOME/tai-calls") - 1))
    if [ "$n" -lt "${SCOPE_TEST_TAI_ZERO:-0}" ]; then echo 0; else echo 37; fi
    exit 0
fi
[ -f "$2" ] || exit 2
echo "txs $*" >>"$SCOPE_TEST_LOG"
[ "$2" != "play/${SCOPE_TEST_TXS_NO_LOG:-none}" ] || exit 2
if [ -n "${SCOPE_TEST_TXS_TIME:-}" ]; then
    trap 'kill $! 2>/dev/null; sleep 0.5; echo "ended txs $1" >>"$SCOPE_TEST_LOG"; exit 1' TERM
    sleep "$SCOPE_TEST_TXS_TIME" &
    wait $!
fi
echo "0 $3 $3" >"$4"
echo "txs $1: frames=3 sent=3 send_errors=0 late=0 dropped_missed=0 dropped_invalid=0" \
    "worst_wakeup_ns=1000 no_stamp=0 own_fcs_unsupported=0"
[ "$2" != "play/${SCOPE_TEST_TXS_FAIL:-none}" ] || exit 1
STANDIN
chmod +x "$tmp/bin"/* "$tmp/txs"

export SCOPE_TEST_REAL_PATH=$PATH PATH="$tmp/bin:$PATH"
export SCOPE_TEST_LOG=$log SCOPE_TEST_PIDS=$tmp/pids SCOPE_TEST_TXS=$tmp/txs
export SCOPE_SSH=$tmp/bin/fake-ssh SCOPE_SCP=$tmp/bin/fake-scp SCOPE_BIN=$tmp/bin/fake-scope
export SCOPE_TEST_ROOT=$root SCOPE_TEST_FAKE=$fake
for var in $(compgen -v SCOPE_TEST_); do
    case $var in *_LOG | *_PIDS | *_TXS | *_ROOT | *_FAKE | *_REAL_PATH) ;; *) unset "$var" ;; esac
done
# The configuration: complete, all from variables (1) or none set (0); no bench/bench.toml.
configure() {
    rm -f "$fake/bench/bench.toml"
    export SCOPE_BIN=$tmp/bin/fake-scope SCOPE_WAKE_WAIT=2 SCOPE_START_WAIT=2
    unset SCOPE_LINK_WAIT
    unset SCOPE_SENDER SCOPE_SENDER_PORTS SCOPE_SENDER_WOL SCOPE_BENCH SCOPE_BENCH_WOL \
        SCOPE_CAPTURE_HOST SCOPE_CAPTURE_END_SYSTEM SCOPE_BENCH_BUSY
    [ "$1" == 1 ] || return 0
    export SCOPE_SENDER=tester@sender-host SCOPE_SENDER_PORTS=txa,txb \
        SCOPE_SENDER_WOL="00:00:5e:00:53:02 192.0.2.255:9" SCOPE_BENCH=tester@bench-host \
        SCOPE_BENCH_WOL="00:00:5e:00:53:01 192.0.2.255:9" SCOPE_CAPTURE_END_SYSTEM=es-1 \
        SCOPE_CAPTURE_HOST=ssh://tester@bench-host SCOPE_BENCH_BUSY=busy-check
}

# Fresh call log, sender home, OUT_DIR ($out_dir) and complete configuration for case NAME.
use_case() {
    : >"$log"
    export SCOPE_TEST_HOME=$tmp/$1/home
    mkdir -p "$SCOPE_TEST_HOME"
    out_dir=$tmp/$1/out
    configure 1
}
# The script with ARGS under a 60 s deadline; output in $out, status in $status, seconds in $took.
run_bench() {
    local began=$SECONDS
    set +e
    out=$(perl -e 'alarm 60; exec @ARGV or die' "$fake/tools/scenario-bench.sh" "$@" 2>&1)
    status=$?
    set -e
    took=$((SECONDS - began))
}
# First line of the call log matching the extended regex, as a line number (0 when none).
at() {
    local n
    n=$(grep -nE -m 1 "$1" "$log" | cut -d: -f1)
    echo "${n:-0}"
}
# True when every regex matches a line of the call log, each after the one before.
in_order() {
    local prev=0 n re
    for re in "$@"; do
        n=$(at "$re")
        if [ "$n" -le "$prev" ]; then
            echo "out of order or missing: $re" >&2
            return 1
        fi
        prev=$n
    done
}
# The T0 of each txs line, one per line.
t0s() { grep '^txs ' "$log" | awk '{ print $4 }'; }
# Lines of the call log that touch the sender's set-up or the bench host beyond its checks.
setup_calls() { grep -E 'mkdir|^scp |^cc |setup\.sh|^scope |^txs ' "$log" || true; }
# A run's name and its folder on the sender, as regexes.
run_re='[0-9]{8}-[0-9]{6}-[0-9]+'
dir_re="work/scope-sender/$run_re"
# True when the call log ends with setup.sh stop on the sender and, unless it failed, the removal of
# the run's folder.
stopped_last() {
    grep -qE "^ssh tester@sender-host rm -rf $dir_re\$" <<<"$(tail -n 1 "$log")" &&
        grep -qE "^sudo bash setup\\.sh stop txa txb $run_re\$" <<<"$(tail -n 2 "$log")"
}
# True when nothing ran but gen_scenario.
nothing_run() { ! grep -qv '^cargo ' "$log"; }
show() { echo "status $status after $took s, output:"$'\n'"$out"$'\n'"calls:"$'\n'"$(cat "$log")"; }

# 1. One scenario, in order
use_case one
run_bench "$out_dir" FS-01
sender='^ssh tester@sender-host'
remote=tester@sender-host:$dir_re
capture='^scope capture --host ssh://tester@bench-host --end-system=es-1 --channel A --channel B --table .*/FS-01/FS-01\.table\.bin'
capture+=' --periods 4 --seconds 26 -o .*/FS-01/FS-01\.bench\.scope\.pcapng$'
if [ "$status" -eq 0 ] && in_order \
    '^cargo .*--bench-args .* FS-01$' '^python3 00:00:5e:00:53:02 192\.0\.2\.255:9$' '^python3 00:00:5e:00:53:01 ' \
    "$sender true$" '^ssh tester@bench-host true$' '^ssh tester@bench-host busy-check$' \
    "$sender mkdir -p $dir_re/play$" "^scp .*/tools/sender/txs\\.c .*$remote/$" \
    '^cc .*-o txs txs\.c sch\.c$' "$sender $dir_re/txs --tai-offset$" \
    "^sudo bash setup\\.sh start txa txb 37 $run_re$" '^cargo .*/scenarios\.toml FS-01 ' \
    "^scp .*/FS-01\\.A\\.sch .*/FS-01\\.B\\.sch $remote/play/$" \
    '^ssh tester@bench-host uptime$' "$capture" \
    "$sender cat /sys/class/net/txa/carrier /sys/class/net/txb/carrier$" \
    "$sender sudo -n timeout 26 bash -s -- $dir_re 37 txa play/FS-01\\.A\\.sch" \
    '^txs txa play/FS-01\.A\.sch [0-9]+ play/FS-01\.A\.txs\.log$' \
    "^scp $remote/play/FS-01\\.A\\.txs\\.log $remote/play/FS-01\\.B\\.txs\\.log " \
    "^sudo bash setup\\.sh stop txa txb $run_re$" "$sender rm -rf $dir_re$" && stopped_last; then
    pass "one scenario: wake, busy check, copy, build, set-up, capture, senders, logs, stop"
else
    fail "one scenario in order: $(show)"
fi
if [ "$(grep -c ' cat /sys/class/net/' "$log")" -eq 2 ]; then
    pass "the sender's ports are looked at until both have a link"
else
    fail "the wait for the link: $(show)"
fi
if [ "$(grep -oE "$run_re" "$log" | sort -u | wc -l)" -eq 1 ] &&
    [ -z "$(ls "$SCOPE_TEST_HOME/work/scope-sender")" ]; then
    pass "one name for the run's folder and the set-up's owner; the folder is removed at the end"
else
    fail "run name or folder: $(ls "$SCOPE_TEST_HOME/work/scope-sender"), $(show)"
fi
t0=$(sed -n 's/^t0 //p' "$out_dir/FS-01/sender.out" 2>/dev/null || true)
# 1767225600123456789 ns + 37 s + 1 s, up to the next 128 ms boundary.
if [ "$(t0s | sort -u)" == 1767225638144000000 ] && [ "$t0" == 1767225638144000000 ] &&
    grep -q '^txs txb play/FS-01\.B\.sch ' "$log" && [ "$(t0s | wc -l)" -eq 2 ]; then
    pass "both senders get the one T0 the sender printed, on a 128 ms boundary"
else
    fail "T0: t0 line $t0, txs: $(grep '^txs ' "$log")"
fi
files=(version FS-01.A.sch FS-01.B.sch FS-01.table.bin FS-01.bench.scope.pcapng FS-01.A.txs.log
    FS-01.B.txs.log)
missing=
for f in "${files[@]}"; do [ -f "$out_dir/FS-01/$f" ] || missing="$missing $f"; done
summary=$(cat "$out_dir/run.log" 2>/dev/null || true)
if [ -z "$missing" ] && [ "$(cat "$out_dir/FS-01/version")" == 1 ] &&
    grep -qx '== FS-01 v1: 4 periods' <<<"$summary" &&
    grep -qx 'FS-01: ok' <<<"$summary" && grep -q '^bench host: .*load average' <<<"$summary" &&
    grep -q '^capture: channel A (capa): 10 frames' <<<"$summary" &&
    grep -q '^txs txa: frames=3 sent=3 ' <<<"$summary" &&
    grep -q '^planned: A 10 frames, B 9 frames$' <<<"$summary" && [[ $out == *"FS-01: ok"* ]]; then
    pass "OUT_DIR/FS-01 holds the files, the capture and the txs logs; run.log the summary"
else
    fail "files or summary: missing:$missing, run.log: $summary"
fi
if ! grep -q '^REAL ' "$log"; then
    pass "plain ssh and scp never ran"
else
    fail "plain ssh or scp ran: $(grep '^REAL ' "$log")"
fi

# 1b. a TAI offset of 0 (the sender's clock not synchronised yet): waited for, else refused
use_case tai
SCOPE_TEST_TAI_ZERO=1 run_bench "$out_dir" FS-01
if [ "$status" -eq 0 ] && [ "$(grep -c -- '--tai-offset$' "$log")" -eq 2 ] &&
    grep -qE "^sudo bash setup\\.sh start txa txb 37 $run_re$" "$log"; then
    pass "a TAI offset of 0 is read again until it is set"
else
    fail "TAI offset 0 then 37: $(show)"
fi
use_case tai0
SCOPE_TEST_TAI_ZERO=100 SCOPE_WAKE_WAIT=1 run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && [[ $out == *"TAI offset is still 0 after 1 s"* ]] &&
    ! grep -q '^sudo bash setup\.sh' "$log"; then
    pass "a TAI offset that stays 0: exit 1 after SCOPE_WAKE_WAIT, no set-up"
else
    fail "TAI offset stays 0: $(show)"
fi

# 2. --all, swap_ports, a synthetic only scenario skipped
use_case all
run_bench "$out_dir" --all
if [ "$status" -eq 0 ] && grep -q '^txs txb play/FS-14\.A\.sch ' "$log" &&
    grep -q '^txs txa play/FS-14\.B\.sch ' "$log" &&
    grep -q '^txs txa play/FS-01\.A\.sch ' "$log" && grep -qx 'played 2 of 2' "$out_dir/run.log" &&
    [ "$(grep -c '^sudo bash setup\.sh stop' "$log")" -eq 1 ]; then
    pass "--all plays both; swap_ports sends A's file out of the B port"
else
    fail "--all and swap_ports: $(show)"
fi
if grep -qx 'skipped, synthetic only: FS-25: the card pads it' "$out_dir/run.log" &&
    ! grep -q 'FS-25' "$log" && [ ! -e "$out_dir/FS-25" ]; then
    pass "--all skips a synthetic only scenario and lists it with its reason"
else
    fail "--all and a synthetic only scenario: $(show)"$'\n'"run.log: $(cat "$out_dir/run.log")"
fi

# 2b. refused before anything runs: a synthetic only scenario named, with its reason; an unknown ID
use_case only
run_bench "$out_dir" FS-01 FS-25
if [ "$status" -eq 1 ] && nothing_run && [ ! -e "$out_dir" ] &&
    [[ $out == *"FS-25 v2: synthetic only, the bench cannot play it: the card pads it"* ]]; then
    pass "a synthetic only scenario named: exit 1 naming its reason, nothing run"
else
    fail "synthetic only scenario named: $(show)"
fi
use_case unknown
run_bench "$out_dir" FS-01 FS-99
if [ "$status" -eq 1 ] && [[ $out == *"cannot play FS-99"* ]] && nothing_run &&
    [ ! -e "$out_dir" ]; then
    pass "an unknown ID: exit 1 naming it, nothing run"
else
    fail "unknown ID: $(show)"
fi

# 2c. the real gen_scenario: FS-20 (more periods), FS-26 (version 2); FS-25 refused by its reason
# and skipped by --all (which finds FS-38's folder in the way, not FS-25's)
use_case real
export SCOPE_TEST_REAL_CARGO=$real_cargo
SCOPE_TEST_DROPS_OF=FS-26 SCOPE_TEST_DROPS="A 1, B 0" run_bench "$out_dir" FS-20 FS-26
if [ "$status" -eq 0 ] &&
    [ "$(cat "$out_dir/FS-20/version" "$out_dir/FS-26/version")" == $'2\n2' ] &&
    grep -q '^scope capture .*/FS-20\.table\.bin --periods 17 --seconds 28 ' "$log" &&
    grep -q '^scope capture .*/FS-26\.table\.bin --periods 4 --seconds 26 ' "$log" &&
    grep -qx 'planned: A 952 frames, B 952 frames' "$out_dir/run.log"; then
    pass "the real gen_scenario: version, periods and length reach the capture, FS-26's drop is planned"
else
    fail "real gen_scenario: $(show)"
fi
: >"$log"
run_bench "$tmp/real/only" FS-25
if [ "$status" -eq 1 ] && [[ $out == *"synthetic only"*"cannot play FS-25"* ]] && nothing_run; then
    pass "the real gen_scenario refuses FS-25"
else
    fail "real gen_scenario, FS-25: $(show)"
fi
mkdir -p "$tmp/real/all/FS-25" "$tmp/real/all/FS-38"
run_bench "$tmp/real/all" --all
if [ "$status" -eq 1 ] && [[ $out == *"FS-38 exists"* && $out != *FS-25* ]] && nothing_run; then
    pass "--all reads the real list and leaves FS-25 out"
else
    fail "real gen_scenario --list: $(show)"
fi
unset SCOPE_TEST_REAL_CARGO

# 3. configuration: a missing value names both sources; malformed names; the whole of it from a
# file like the example; no binary
use_case conf
unset SCOPE_SENDER_WOL
run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && [[ $out == *SCOPE_SENDER_WOL* && $out == *sender_wol* ]] &&
    [[ $out == *bench/bench.toml* ]] && [ ! -s "$log" ] && [ ! -e "$out_dir" ]; then
    pass "a missing value exits 1 naming SCOPE_SENDER_WOL and sender_wol in bench/bench.toml"
else
    fail "missing value: $(show)"
fi
# refused LABEL MESSAGE VARIABLE=VALUE: the run with it exits 1 with MESSAGE before any call.
refused() {
    use_case refused
    export "${3?}"
    run_bench "$out_dir" FS-01
    if [ "$status" -eq 1 ] && [[ $out == *"$2"* ]] && [ ! -s "$log" ]; then
        pass "$1: exit 1 naming the value, nothing run"
    else
        fail "$1: $(show)"
    fi
}
# shellcheck disable=SC2016 # the values must reach the script unexpanded
for ports in txa txa,txb,txc "txa, txb" 'txa,$(id)' '`id`,txb' 'txa;id,txb' 'txa,txb|id' \
    'txa,txb&' "txa,tx'b" 'txa,tx>b' '-x,txb' 'txa,..'; do
    refused "sender_ports '$ports'" "sender_ports must be two names" "SCOPE_SENDER_PORTS=$ports"
done
# shellcheck disable=SC2016 # as above
for name in '$(id)' 'es 1' .es a/b "$(printf 'e%.0s' {1..41})"; do
    refused "capture_end_system '$name'" "capture_end_system must be a name" \
        "SCOPE_CAPTURE_END_SYSTEM=$name"
done
refused "a sender that is an option of ssh" "sender must be user@host" \
    SCOPE_SENDER=-oProxyCommand=id
refused "a bench host that is an option of ssh" "the bench target must be user@host" \
    SCOPE_BENCH=-oProxyCommand=id
refused "a capture host that is no address" "capture_host must be" SCOPE_CAPTURE_HOST=bench
use_case file
configure 0
sed 's/"user@/"tester@/' "$root/bench/bench.example.toml" >"$fake/bench/bench.toml"
run_bench "$out_dir" FS-01
if [ "$status" -eq 0 ] && in_order '^python3 00:00:5e:00:53:02 192\.0\.2\.255:9$' \
    '^python3 00:00:5e:00:53:01 192\.0\.2\.255:9$' '^ssh tester@sender-host true$' \
    '^ssh tester@bench-host true$' '^ssh tester@bench-host false$' \
    "^sudo bash setup\\.sh start eth0 eth1 37 $run_re$" \
    '^scope capture --host ssh://user@bench-host --end-system=es-1 --channel A --channel B ' \
    "^sudo bash setup\\.sh stop eth0 eth1 $run_re$"; then
    pass "every value comes from a file in the form of bench/bench.example.toml"
else
    fail "configuration from the file: $(show)"
fi
use_case quote
unset SCOPE_SENDER_WOL
printf "sender_wol = '00:00:5e:00:53:09 192.0.2.255:9'\n" >"$fake/bench/bench.toml"
SCOPE_TEST_BUSY=0 run_bench "$out_dir" FS-01
if grep -q '^python3 00:00:5e:00:53:09 ' "$log"; then
    pass "a value in single quotes is read"
else
    fail "a value in single quotes: $(show)"
fi
use_case nobin
unset SCOPE_BIN
run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && [[ $out == *SCOPE_BIN* ]] && [ ! -s "$log" ]; then
    pass "no binary exits 1 naming SCOPE_BIN"
else
    fail "no binary: $(show)"
fi

# 4. the busy check: only exit 1 is free; every other code refuses before any set-up
for code in 0 2 126 127 255; do
    case $code in
    0) want="board is in use" ;;
    255) want="could not reach the bench host" ;;
    *) want="exited $code" ;;
    esac
    use_case "busy$code"
    SCOPE_TEST_BUSY=$code run_bench "$out_dir" FS-01
    if [ "$status" -eq 1 ] && [[ $out == *"$want"*refused* ]] && [ -z "$(setup_calls)" ]; then
        pass "busy command exiting $code: refused before any set-up, no stop"
    else
        fail "busy $code: $(show)"
    fi
done

# 4b. the magic packets, sent by the real python3 to a socket here; a malformed MAC
magic_packets() {
    local listener port i
    use_case wol
    "$real_python" -I -c 'import socket, sys
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.bind(("127.0.0.1", 0))
s.settimeout(20)
print(s.getsockname()[1], flush=True)
for _ in range(2):
    print(s.recv(4096).hex(), flush=True)' >"$tmp/wol.out" 2>&1 &
    listener=$!
    echo "$listener" >>"$tmp/pids"
    for ((i = 0; i < 100; i++)); do
        [ ! -s "$tmp/wol.out" ] || break
        sleep 0.1
    done
    port=$(head -n 1 "$tmp/wol.out")
    export SCOPE_TEST_REAL_PYTHON=$real_python
    SCOPE_TEST_BUSY=0 SCOPE_SENDER_WOL="00:00:5e:00:53:02 127.0.0.1:$port" \
        SCOPE_BENCH_WOL="00-00-5E-00-53-01 127.0.0.1:$port" run_bench "$out_dir" FS-01
    wait "$listener" || true
    packet() { printf 'ffffffffffff' && for _ in {1..16}; do printf '%s' "$1"; done; }
    if [ "$(tail -n +2 "$tmp/wol.out")" == "$(packet 00005e005302)"$'\n'"$(packet 00005e005301)" ]; then
        pass "each magic packet is 6 x ff and the MAC 16 times"
    else
        fail "magic packets: $(cat "$tmp/wol.out")"$'\n'"$(show)"
    fi
    use_case badmac
    SCOPE_SENDER_WOL="00:00:5e:00:53 127.0.0.1:9" run_bench "$out_dir" FS-01
    if [ "$status" -eq 1 ] && [[ $out == *"magic packet to the sender failed"* ]] &&
        ! grep -q '^ssh ' "$log"; then
        pass "a MAC of 5 bytes: exit 1"
    else
        fail "malformed MAC: $(show)"
    fi
    unset SCOPE_TEST_REAL_PYTHON
}
if [ -n "$real_python" ]; then
    magic_packets
else
    echo "skipped: the magic packets are not checked without python3"
fi

# 5. a host that never answers ssh
use_case down
SCOPE_TEST_DOWN=tester@bench-host SCOPE_WAKE_WAIT=1 run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && [[ $out == *"does not answer ssh after 1 s"* ]] && [ "$took" -le 10 ] &&
    [ -z "$(setup_calls)" ] && ! grep -q busy-check "$log"; then
    pass "a host that never answers ssh: exit 1 after SCOPE_WAKE_WAIT, no set-up"
else
    fail "host down: $(show)"
fi

# 6. an existing OUT_DIR/ID, and wrong arguments
use_case exists
mkdir -p "$out_dir/FS-14"
run_bench "$out_dir" FS-01 FS-14
if [ "$status" -eq 1 ] && [[ $out == *"$out_dir/FS-14 exists"* ]] &&
    nothing_run && [ ! -e "$out_dir/FS-01" ]; then
    pass "an existing OUT_DIR/ID is refused before anything runs"
else
    fail "existing OUT_DIR/ID: $(show)"
fi
for args in "" "$out_dir" "$out_dir --all FS-01" "$out_dir ../x" "$out_dir --bogus"; do
    : >"$log"
    # shellcheck disable=SC2086 # the arguments are split on purpose
    run_bench $args
    if [ "$status" -eq 2 ] && [ ! -s "$log" ]; then
        pass "arguments '$args': exit 2"
    else
        fail "arguments '$args': $(show)"
    fi
done

# 7. a t0 line after 5 s: that scenario fails, its ssh is killed, the capture ends, the next runs;
# its play script, starting on the sender after all, sends nothing
use_case late
SCOPE_TEST_T0_LATE=FS-01 run_bench "$out_dir" FS-01 FS-14
summary=$(cat "$out_dir/run.log" 2>/dev/null || true)
if [ "$status" -eq 1 ] && grep -q '^FS-01: FAILED: no t0 line from the sender within 5 s' <<<"$summary" &&
    grep -qx 'FS-14: ok' <<<"$summary" && ! grep -q 'FS-01\.A\.sch [0-9]' "$log" &&
    [ -f "$out_dir/FS-01/FS-01.bench.scope.pcapng" ] && stopped_last && [ "$took" -lt 20 ]; then
    pass "t0 after 5 s: scenario failed, ssh killed, capture ended by itself, next played, stop ran"
else
    fail "late t0: $(show)"$'\n'"run.log: $summary"
fi
late=$(cat "$SCOPE_TEST_HOME/late.out" 2>/dev/null || true)
if [[ $late == "t0 "*"txs exit codes: 2 2" ]] && ! grep -q '^txs .*play/FS-01' "$log"; then
    pass "a play script that starts after it was ended sends nothing"
else
    fail "a play script that starts late: $late"$'\n'"$(show)"
fi

# 8. a capture that never starts: it is told to stop (it would go on in the agent), that
# scenario fails, the next runs, stop still runs, exit 1
use_case nostart
SCOPE_TEST_NO_START=FS-01 run_bench "$out_dir" FS-01 FS-14
summary=$(cat "$out_dir/run.log" 2>/dev/null || true)
if [ "$status" -eq 1 ] && grep -q '^FS-01: FAILED: the capture did not start within 2 s' <<<"$summary" &&
    grep -qx 'FS-14: ok' <<<"$summary" && ! grep -q 'play/FS-01' "$log" && stopped_last &&
    [ "$(grep -c '^scope stopped by SIGINT' "$log")" -eq 1 ] && [ "$took" -lt 20 ]; then
    pass "capture never started: it is stopped, scenario failed, next played, stop ran, exit 1"
else
    fail "capture never started: $(show)"$'\n'"run.log: $summary"
fi

# 8a. no link on a port of the sender: nothing is sent, the capture is stopped at once, the scenario
# fails naming the ports, the next runs
use_case nolink
SCOPE_LINK_WAIT=2 SCOPE_TEST_NO_LINK=FS-01 SCOPE_TEST_CAPTURE_TIME=4 run_bench "$out_dir" FS-01 FS-14
summary=$(cat "$out_dir/run.log" 2>/dev/null || true)
if [ "$status" -eq 1 ] &&
    grep -qx 'FS-01: FAILED: no link on the sender within 2 s (txa txb: 1 0)' <<<"$summary" &&
    grep -qx 'FS-14: ok' <<<"$summary" && ! grep -q '^txs .*play/FS-01' "$log" && stopped_last &&
    [ "$(grep -c '^scope stopped by SIGINT' "$log")" -eq 1 ] && [ "$took" -lt 20 ]; then
    pass "no link: nothing sent, capture stopped, scenario failed with its reason, next played"
else
    fail "no link: $(show)"$'\n'"run.log: $summary"
fi

# 8a1. the capture that is stopped then does not end: it is ended after SCOPE_STOP_WAIT, and the
# output says where its file is
use_case stuck
SCOPE_LINK_WAIT=2 SCOPE_STOP_WAIT=2 SCOPE_TEST_NO_LINK=FS-01 SCOPE_TEST_STUCK=1 \
    run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && [[ $out == *"the capture did not end within 2 s"*"stays with the agent"* ]] &&
    stopped_last && [ "$(grep -c '^scope stopped by SIGINT' "$log")" -eq 1 ] && [ "$took" -lt 30 ]; then
    pass "a capture that does not end when it is stopped: ended after its time, its file named"
else
    fail "a capture that does not end: $(show)"
fi

# 8a2. ssh prints a line of its own on stderr: both links are seen all the same; without a link the
# line is in the reason
use_case sshsays
SCOPE_LINK_WAIT=2 SCOPE_TEST_SSH_SAYS="a banner" run_bench "$out_dir" FS-01
if [ "$status" -eq 0 ] && grep -qx 'FS-01: ok' "$out_dir/run.log"; then
    pass "a line of ssh on stderr: the links are seen, the scenario is played"
else
    fail "a line of ssh on stderr: $(show)"
fi
use_case sshsaysnolink
SCOPE_LINK_WAIT=1 SCOPE_TEST_NO_LINK=FS-01 SCOPE_TEST_SSH_SAYS="a banner" run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && grep -qx \
    'FS-01: FAILED: no link on the sender within 1 s (txa txb: 1 0; stderr: a banner)' \
    "$out_dir/run.log"; then
    pass "no link and a line of ssh on stderr: both are in the reason"
else
    fail "no link, a line of ssh on stderr: $(show)"
fi

# 8b. each failure of the sender or the capture fails its scenario with the reason; the next runs.
# fails LABEL REASON (a regex after `FS-01: FAILED: `) VARIABLE=VALUE
fails() {
    local label=$1 want=$2
    use_case "fails-$label"
    export "${3?}"
    run_bench "$out_dir" FS-01 FS-14
    unset "${3%%=*}"
    summary=$(cat "$out_dir/run.log" 2>/dev/null || true)
    if [ "$status" -eq 1 ] && grep -qE "^FS-01: FAILED: $want" <<<"$summary" &&
        grep -qx 'failed 1 of 2: FS-01' <<<"$summary" && grep -qx 'FS-14: ok' <<<"$summary" &&
        stopped_last; then
        pass "$label: scenario failed with its reason, next played, stop ran, exit 1"
    else
        fail "$label: $(show)"$'\n'"run.log: $summary"
    fi
}
fails "txs of A fails" 'sender exit 1 ' SCOPE_TEST_TXS_FAIL=FS-01.A.sch
fails "txs of B fails" 'sender exit 1 ' SCOPE_TEST_TXS_FAIL=FS-01.B.sch
fails "txs writes no log" 'sender exit 1 .*fetch of the txs logs' SCOPE_TEST_TXS_NO_LOG=FS-01.A.sch
fails "capture fails" 'capture exit 1 ' SCOPE_TEST_CAPTURE_FAIL=FS-01
fails "a port fails during the capture" 'capture: agent: port capb' SCOPE_TEST_PORT_FAIL=FS-01
use_case drops
SCOPE_TEST_DROPS="A 0, B 30" run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && grep -qx 'FS-01: FAILED: capture drops: A 0, B 30' "$out_dir/run.log"; then
    pass "a capture with drops fails its scenario"
else
    fail "capture drops: $(show)"
fi
# A frame with a wrong FCS is a drop on the port it was sent to, and only there. drops_of LABEL ID
# BAD_FCS DROPS REASON: REASON is `ok` or what follows `FAILED: capture ` in the summary.
drops_of() {
    local want="$2: ok" code=0
    [ "$5" == ok ] || { want="$2: FAILED: capture $5" code=1; }
    use_case "$1"
    SCOPE_TEST_BAD_FCS=$3 SCOPE_TEST_DROPS=$4 run_bench "$out_dir" "$2"
    if [ "$status" -eq "$code" ] && grep -qxF "$want" "$out_dir/run.log"; then
        pass "drops $4 with a damaged frame on $3 ($2): ${want#*: }"
    else
        fail "drops $4 with a damaged frame on $3 ($2): $(show)"
    fi
}
sent="the port that was sent a frame with a wrong FCS"
drops_of damaged-1 FS-01 A "A 1, B 0" ok
drops_of damaged-2 FS-01 A "A 0, B 0" "drops: A 0, B 0: none on A, $sent"
drops_of damaged-3 FS-01 A "A 0, B 1" \
    "drops: A 0, B 1: none on A, $sent; capture drops: A 0, B 1"
drops_of damaged-4 FS-01 A "A 2, B 1" "drops: A 2, B 1"
drops_of damaged-5 FS-01 AB "A 1, B 12" ok
drops_of damaged-6 FS-01 AB "A 1, B 0" "drops: A 1, B 0: none on B, $sent"
drops_of damaged-7 FS-01 A "unknown" "drops: unknown"
drops_of damaged-8 FS-01 A - "drops: not recorded"
drops_of damaged-9 FS-01 A "B 0" "drops: B 0: no count for A, $sent"
drops_of damaged-10 FS-01 - "unknown" "drops: unknown"
drops_of damaged-11 FS-14 A "A 0, B 1" ok
drops_of damaged-12 FS-14 A "A 1, B 0" \
    "drops: A 1, B 0"
drops_of damaged-13 FS-14 B "A 1, B 0" ok
use_case fetch
SCOPE_TEST_FETCH_FAIL=1 run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && grep -qx 'FS-01: FAILED: fetch of the txs logs' "$out_dir/run.log" &&
    stopped_last; then
    pass "txs logs that cannot be fetched fail their scenario"
else
    fail "fetch of the txs logs: $(show)"
fi

# 8c. setup.sh failing: start ends the run before any scenario (stop still runs); stop, exit 1
use_case setupstart
SCOPE_TEST_SETUP_FAIL=start run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && [[ $out == *"setup.sh start failed"* ]] && stopped_last &&
    ! grep -qE '^(scope |txs )' "$log"; then
    pass "setup.sh start fails: exit 1, nothing played, stop ran"
else
    fail "setup.sh start fails: $(show)"
fi
# Another run holds the sender: its set-up is not stopped. A connection lost during start says
# nothing about whose the set-up is: stop runs, with this run's name.
use_case setupheld
SCOPE_TEST_SETUP_FAIL=start SCOPE_TEST_SETUP_EXIT=3 run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && [[ $out == *"the sender is in use"*refused* ]] &&
    ! grep -qE 'setup\.sh stop|^scope |^txs ' "$log" &&
    [ -z "$(ls "$SCOPE_TEST_HOME/work/scope-sender")" ]; then
    pass "a sender another run has set up: refused, nothing played, its set-up not stopped"
else
    fail "a sender in use: $(show)"
fi
use_case setuplost
SCOPE_TEST_SETUP_FAIL=start SCOPE_TEST_SETUP_EXIT=255 run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && [[ $out == *"setup.sh start failed"* ]] && stopped_last; then
    pass "the connection lost during setup.sh start: stop ran for this run's set-up"
else
    fail "connection lost during start: $(show)"
fi
use_case setupstop
SCOPE_TEST_SETUP_FAIL=stop run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && grep -qx 'FS-01: ok' "$out_dir/run.log" &&
    [[ $out == *"setup.sh stop failed"* ]] &&
    [ -f "$(echo "$SCOPE_TEST_HOME"/work/scope-sender/*/setup.sh)" ]; then
    pass "setup.sh stop fails: exit 1 although every scenario was played, setup.sh kept there"
else
    fail "setup.sh stop fails: $(show)"
fi

# 8d. setup.sh itself, on a sender whose port txa has recorded and has one queue: it gets its queues
# back, which the output says, and the run goes on; without them it ends before any scenario. The
# file queues has the number; tc refuses mqprio for a port with one.
mkdir "$tmp/setup-bin"
for tool in ethtool ip tc sysctl systemctl phc2sys; do
    cat >"$tmp/setup-bin/$tool" <<'STANDIN'
#!/usr/bin/env bash
name=${0##*/}
now=4
case "$name $2 ${4:-}" in
"ethtool txa "* | "tc "*" txa") now=$(cat "$SCOPE_TEST_HOME/queues") ;;
esac
qdiscs=$SCOPE_TEST_HOME/qdiscs-${4:-}
case "$name $1 ${2:-}" in
"tc qdisc show") exec cat "$qdiscs" ;;
esac
case "$name $1" in
"ethtool -l")
    printf 'Pre-set maximums:\nCombined:\t4\nCurrent hardware settings:\nCombined:\t%s\n' "$now"
    exit
    ;;
"ethtool -k") exit ;;
"sysctl -n") echo 0 && exit ;;
esac
echo "$name $*" >>"$SCOPE_TEST_LOG"
case "$name $*" in
"ethtool -L txa "*)
    [ -z "${SCOPE_TEST_NO_QUEUES:-}" ] || exit 1
    echo "$4" >"$SCOPE_TEST_HOME/queues"
    ;;
"tc qdisc "*mqprio*)
    if [ "$now" -lt 2 ]; then
        echo "Error: sch_mqprio_lib: Queues 1:1 for TC 1 exceed the 1 TX queues available." >&2
        exit 2
    fi
    echo "qdisc mqprio 100: root tc 2 map 1 1 1 0" >"$qdiscs"
    ;;
"tc qdisc del "*) echo "qdisc mq 0: root" >"$qdiscs" ;;
phc2sys*)
    echo "$$" >>"$SCOPE_TEST_PIDS"
    for ((i = 0; i < 600; i++)); do
        echo "phc2sys[2.000]: CLOCK_REALTIME phc offset 12 s2 freq +100 delay 500"
        sleep 0.1
    done
    ;;
esac
exit 0
STANDIN
done
chmod +x "$tmp/setup-bin"/*
# recorded_sender NAME: a case whose sender has a port that has recorded.
recorded_sender() {
    local port
    use_case "$1"
    echo 1 >"$SCOPE_TEST_HOME/queues"
    for port in txa txb; do
        echo "qdisc mq 0: root" >"$SCOPE_TEST_HOME/qdiscs-$port"
        mkdir -p "$tmp/$1/sys/class/net/$port/queues/tx-0/byte_queue_limits"
        echo 0 >"$tmp/$1/sys/class/net/$port/queues/tx-0/byte_queue_limits/limit_min"
        echo 0x1003 >"$tmp/$1/sys/class/net/$port/flags"
    done
}
recorded_sender recorded
SCOPE_SYS_ROOT=$tmp/recorded/sys SCOPE_RUN_DIR=$tmp/recorded/run \
    SCOPE_TEST_SETUP_RUNS=$tmp/setup-bin run_bench "$out_dir" FS-01
if [ "$status" -eq 0 ] && [[ $out == *"queues of txa: 1 "*"; now 4 "*"which stays"* ]] &&
    in_order '^ethtool -L txa combined 4$' '^tc .* txa .*mqprio' '^phc2sys ' '^txs txa ' \
        '^tc qdisc del dev txa root$' && ! grep -q '^ethtool -[LK] txb' "$log" &&
    [ "$(cat "$SCOPE_TEST_HOME/queues")" == 4 ]; then
    pass "a port of the sender that has recorded: its queues given back and said, the run passes"
else
    fail "a port of the sender that has recorded: $(show)"
fi
recorded_sender noqueues
SCOPE_SYS_ROOT=$tmp/noqueues/sys SCOPE_RUN_DIR=$tmp/noqueues/run SCOPE_TEST_NO_QUEUES=1 \
    SCOPE_TEST_SETUP_RUNS=$tmp/setup-bin run_bench "$out_dir" FS-01
if [ "$status" -eq 1 ] && [[ $out == *"port txa has 1 transmit queue and needs 2 to send"* ]] &&
    [[ $out == *"setup.sh start failed"* ]] && stopped_last &&
    ! grep -qE '^(scope |txs |phc2sys )' "$log"; then
    pass "a port of the sender that does not get its queues: named, nothing played, stop ran"
else
    fail "a port of the sender without its queues: $(show)"
fi

# 9. SIGINT to the script's process group while the txs send: the capture is stopped (also when the
# terminal closes: it would go on in the agent), the txs are ended, then stop over a
# fresh ssh, exit 130; also when the script's output goes to a pipe whose reader the same SIGINT
# ends. (A background job of this shell starts with SIGINT ignored, as a terminal's job would not;
# perl puts the default back before it runs the command in a process group of its own.)
# interrupt LABEL STATUS (a regex) SIGNAL COMMAND: runs COMMAND (bash -c), sends SIGNAL to its
# group.
interrupt() {
    local label=$1 want=$2 pid began i
    SCOPE_TEST_CAPTURE_TIME=20 SCOPE_TEST_TXS_TIME=20 perl -e '$SIG{INT} = "DEFAULT";
        setpgrp(0, 0); alarm 60; exec @ARGV or die' bash -c "$4" bash \
        "$fake/tools/scenario-bench.sh" "$out_dir" FS-01 >"$tmp/int.out" 2>&1 &
    pid=$!
    for ((i = 0; i < 200; i++)); do
        [ "$(at '^txs txb ')" -eq 0 ] || [ "$(at '^txs txa ')" -eq 0 ] || break
        sleep 0.1
    done
    began=$SECONDS
    kill "-$3" -- "-$pid"
    set +e
    wait "$pid" 2>/dev/null
    status=$?
    set -e
    # The script may outlive a pipe's bash: wait for its last step.
    for ((i = 0; i < 100; i++)); do
        ! stopped_last || break
        sleep 0.1
    done
    took=$((SECONDS - began))
    out=$(cat "$tmp/int.out")
    if [[ $status =~ ^$want$ ]] && [ "$took" -le 10 ] && in_order '^txs txb ' '^ended txs ' \
        "^ssh tester@sender-host cd $dir_re && sudo -n bash setup\\.sh stop txa txb $run_re$" &&
        [ "$(grep -c '^ended txs ' "$log")" -eq 2 ] && stopped_last &&
        [ "$(grep -c '^scope stopped by SIGINT' "$log")" -eq 1 ]; then
        pass "$label: the capture stopped, both txs ended, then setup.sh stop over a fresh ssh, after $took s"
    else
        fail "$label: $(show)"
    fi
}
use_case int
interrupt "SIGINT, exit 130" 130 INT 'exec "$@"'
use_case intpipe
# shellcheck disable=SC2016 # expanded by the inner bash
interrupt "SIGINT with the output piped" '[0-9]+' INT '"$@" 2>&1 | cat'
use_case hup
# shellcheck disable=SC2016 # expanded by the inner bash
interrupt "SIGHUP with the output piped" '[0-9]+' HUP '"$@" 2>&1 | cat'

# No stand-in left running.
sleep 0.5
alive=
while read -r p; do
    if kill -0 "$p" 2>/dev/null; then alive="$alive $p($(ps -p "$p" -o args= || true))"; fi
done <"$tmp/pids"
if [ -z "$alive" ]; then
    pass "no stand-in left running"
else
    fail "stand-ins still running:$alive"
fi

if [ "$failed" -ne 0 ]; then
    echo "test-scenario-bench: FAILED" >&2
    exit 1
fi
echo "test-scenario-bench: all passed"
