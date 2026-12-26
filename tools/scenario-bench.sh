#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Plays fault scenarios on the bench: the timed sender transmits each scenario's two schedule
# files while the bench host captures them through the scope agent; every capture and log is kept.
#
# Usage: tools/scenario-bench.sh OUT_DIR (ID... | --all)
#   --all   every scenario of tests/data/scenarios.toml the bench can play, those with
#           pending_bench too; a scenario with `bench` (synthetic only) is skipped and listed
#   ID      an unknown ID, and a scenario with `bench` (naming its reason), is refused before
#           anything runs
#
# OUT_DIR/ID/ gets the scenario's files from gen_scenario, its version (file `version`), the bench
# capture ID.bench.scope.pcapng, the txs log of each schedule file (ID.A.txs.log, ID.B.txs.log)
# and what the capture and the sender printed; OUT_DIR/run.log gets the summary printed per
# scenario. An OUT_DIR/ID that exists is refused: a scenario played again goes into a new OUT_DIR.
# The bench check of the scenario oracle (SCOPE_BENCH_CAPTURES) compares the captures with the
# synthetic runs afterwards.
#
# Configuration, each from its variable, else from its key in bench/bench.toml (a TOML string in
# double or single quotes; copy bench/bench.example.toml):
#   SCOPE_SENDER          sender         user@host of the sender
#   SCOPE_SENDER_PORTS    sender_ports   A_IF,B_IF: the sender's ports on networks A and B
#   SCOPE_SENDER_WOL      sender_wol     "MAC broadcast:port" of the sender's magic packet
#   SCOPE_BENCH           target         user@host of the bench host (as tools/bench-target.sh)
#   SCOPE_BENCH_WOL       bench_wol      "MAC broadcast:port" of the bench host's magic packet
#   SCOPE_CAPTURE_HOST    capture_host   the address of the capture agent on the bench host, as
#                                        `capture --host` takes it (ssh://user@host)
#   SCOPE_CAPTURE_END_SYSTEM  capture_end_system
#                                        the End System to capture, channels A and B, as the agent
#                                        names it; the agent knows its ports
#   SCOPE_BENCH_BUSY      bench_busy     command run on the bench host: exit 1 means it is free,
#                                        exit 0 that a board is in use; any other exit code (the
#                                        command is broken, the host not reached) refuses too
# A port name is letters, digits, _, . and -, and begins with none of . and -; an End System name
# likewise, at most 40 characters, but may begin with -; a host must not begin with -. Any other
# is refused before a host is contacted, and so is a capture_host that begins with neither ssh://
# nor unix:///.
# Also: SCOPE_BIN (the softes664-scope binary, default target/release/softes664-scope of this
# checkout), SCOPE_SSH and SCOPE_SCP (default ssh and scp), SCOPE_WAKE_WAIT (seconds to wait for
# ssh after the magic packets, default 180), SCOPE_START_WAIT (seconds to wait for a capture to
# start, default 60), SCOPE_LINK_WAIT (seconds to wait for the link after that, default 10),
# SCOPE_STOP_WAIT (seconds a capture gets to end and fetch its file, default 420; one that fails
# says so itself sooner).
#
# Steps: gen_scenario prints the run's arguments of each scenario; wake both hosts (python3 sends
# the magic packets), wait for ssh, refuse unless the bench host is free; copy tools/sender/ to the
# sender (work/scope-sender/RUN, a folder of this run), build txs there, read the TAI offset
# (waiting, at most SCOPE_WAKE_WAIT seconds, while it is 0) and run `setup.sh start` with RUN as the
# owner: it refuses while another run has the sender set up, and that set-up is left alone. Per
# scenario: gen_scenario writes the files; the schedule files go to the sender; the capture starts
# with --periods and --seconds S (S = 15 + SCOPE_LINK_WAIT + the run's length, 128 ms a period,
# rounded up) and stops by itself. The agent sets the capture ports before it starts, which drops
# their links: the script waits until both ports of the sender, their other ends, have a link
# (`carrier` in its sysfs); without one in time the scenario fails and the capture is stopped.
# Then one ssh command on the sender (sudo, under `timeout S`) picks T0
# (1 s ahead, up to a 128 ms boundary of CLOCK_TAI), prints `t0 T0` and runs two txs with it: the A
# file out of the A port, unless the scenario swaps the ports. A `t0` line later than 5 s fails the
# scenario: its ssh is killed, what it started on the sender ended, and the capture left to end.
# Then the txs logs are fetched. A port that failed or dropped frames during the capture fails the
# scenario too; but the port that is sent a frame planned with a wrong FCS has to have a drop, for the
# capture recorder counts that frame so. How many is not judged: a further loss on that port is found
# by the bench check alone, which compares the frames. After the last scenario, on a failure and on Ctrl-C (also when the reader of the
# output is gone), a capture still running is stopped (the agent would end it by itself within
# about a minute after its client is gone, but nobody would fetch its file; a file that cannot be
# fetched stays there), the txs still sending are ended, `setup.sh stop` undoes this run's set-up on
# the sender, and the run's folder is removed there unless that failed, each over a fresh ssh.
#
# Exit codes: 0 every scenario played without a sender or capture failure; 1 a scenario failed, or
# a refusal, a missing or malformed value or a set-up failure; 2 wrong arguments; 130 interrupted
# (SIGHUP, SIGINT or SIGTERM).
# Remote commands are plain words, valid in any POSIX login shell and in fish; the sender's part
# that needs a shell runs in `bash -s`, its script sent on stdin.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=tools/bench-lib.sh
. "$root/tools/bench-lib.sh"
catalogue=$root/tests/data/scenarios.toml
# This run's name on the sender: the owner of its set-up and the folder of its files.
run=$(date +%Y%m%d-%H%M%S)-$$
remote_dir=work/scope-sender/$run
t0_wait=5

# Run on the sender as root in bash: DIR TAI_OFFSET IF1 FILE1 LOG1 IF2 FILE2 LOG2. T0 is now plus
# 1 s in CLOCK_TAI (CLOCK_REALTIME plus the TAI offset), up to the next 128 ms boundary. Its pid
# is in play/play.pid while it runs; a signal ends both txs, and it ends after them.
# shellcheck disable=SC2016 # expanded on the sender, not here
play_script='set -u
cd "$1" || exit 3
a= b= stopped=
trap "stopped=1; kill \$a \$b 2>/dev/null" HUP INT TERM
echo "$$" >play/play.pid
now=$(date +%s%N) || exit 3
step=128000000
t0=$(( (now + $2 * 1000000000 + 1000000000 + step - 1) / step * step ))
echo "t0 $t0"
./txs "$3" "$4" "$t0" "$5" &
a=$!
./txs "$6" "$7" "$t0" "$8" &
b=$!
[ -z "$stopped" ] || kill "$a" "$b" 2>/dev/null
# The exit code of child $1; a signal ends a wait before its child.
join() {
    local code=0
    wait "$1" || code=$?
    while kill -0 "$1" 2>/dev/null; do
        code=0
        wait "$1" || code=$?
    done
    return "$code"
}
ra=0
rb=0
join "$a" || ra=$?
join "$b" || rb=$?
rm -f play/play.pid
echo "txs exit codes: $ra $rb"
[ "$ra" -eq 0 ] && [ "$rb" -eq 0 ]'

# Run on the sender as root in bash: DIR. Ends a play script that still runs there, and with it its
# two txs; waits for it, at most 5 s, then exits 1.
# shellcheck disable=SC2016 # expanded on the sender, not here
end_script='cd "$1" || exit 0
# A play script that starts only now then finds no schedule file: its txs send nothing.
rm -f play/*.sch
pid=$(cat play/play.pid 2>/dev/null) || exit 0
case $(ps -p "$pid" -o args= 2>/dev/null) in *"bash -s"*) ;; *) exit 0 ;; esac
kill "$pid" 2>/dev/null
n=50
while kill -0 "$pid" 2>/dev/null; do
    [ "$n" -gt 0 ] || exit 1
    sleep 0.1
    n=$((n - 1))
done'

usage() {
    echo "usage: tools/scenario-bench.sh OUT_DIR (ID... | --all)" >&2
    exit 2
}

# Never fails: the reader of the output may be gone, and the clean-up must go on without it.
say() { echo "scenario-bench: $*" >&2 || true; }

die() {
    say "$*"
    exit 1
}

# pair VALUE NAME: checks that VALUE is two port names joined by one comma. The sender's reach a
# remote shell: the same rule as valid_name in tools/sender/setup.sh.
pair() {
    local name='[A-Za-z0-9_][A-Za-z0-9_.-]*'
    [[ $1 =~ ^$name,$name$ ]] ||
        die "$2 must be two names joined by a comma (letters, digits, _ . -): $1"
}

gen() {
    cargo run -q --manifest-path "$root/Cargo.toml" -p scope-file --example gen_scenario -- "$@"
}

copy() { "$scp_cmd" "${ssh_opts[@]}" "$@"; }

# Prints a summary line and adds it to OUT_DIR/run.log.
report() { echo "$*" | tee -a "$out_dir/run.log"; }

# wait_line FILE REGEX SECONDS PID: true once a line of FILE matches REGEX; false after SECONDS or
# when PID has ended without one.
wait_line() {
    local n=$(($3 * 10))
    while :; do
        if grep -qE "$2" "$1" 2>/dev/null; then return 0; fi
        if [ "$n" -le 0 ] || ! kill -0 "$4" 2>/dev/null; then
            grep -qE "$2" "$1" 2>/dev/null
            return
        fi
        sleep 0.1
        n=$((n - 1))
    done
}

# gone PID SECONDS: waits up to SECONDS for the process PID to end; false when it still runs.
gone() {
    local n=$(($2 * 10))
    while kill -0 "$1" 2>/dev/null; do
        [ "$n" -gt 0 ] || return 1
        sleep 0.1
        n=$((n - 1))
    done
}

# finish VAR SECONDS: waits up to SECONDS for the child whose pid VAR holds, then ends it (TERM,
# KILL 5 s later); clears VAR and returns the child's exit status, 124 when it had to be ended.
finish() {
    local pid=${!1} status=0
    if gone "$pid" "$2"; then
        wait "$pid" || status=$?
    else
        kill "$pid" 2>/dev/null || true
        gone "$pid" 5 || kill -9 "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
        status=124
    fi
    printf -v "$1" '%s' ''
    return "$status"
}

# capture_end SECONDS: waits up to SECONDS for the end of the capture and returns its exit status.
# One that has to be ended has not fetched its file, which is said.
capture_end() {
    local status=0
    finish capture_pid "$1" || status=$?
    [ "$status" -ne 124 ] || say "the capture did not end within $1 s and was ended: its file was" \
        "not fetched and stays with the agent, in captures/ of its data folder"
    return "$status"
}

# Ends the capture: SIGINT lets `capture` stop it in the agent, fetch its file and close its tunnel.
end_capture() {
    kill -INT "$capture_pid" 2>/dev/null || true
    capture_end "$stop_wait" || true
}

# Ends the ssh that plays a scenario, and what it started on the sender: without a terminal the
# remote command outlives its ssh.
end_sender() {
    finish sender_pid 0 || true
    remote "$sender" "sudo -n bash -s -- $remote_dir" <<<"$end_script" ||
        say "could not end the txs on the sender; they end with their schedule"
}

# Ends what still runs and gives the sender's ports and clocks back, also when the reader of the
# output is gone (a pipe ended by the same Ctrl-C, a closed terminal).
cleanup() {
    local status=$?
    set +e
    trap '' HUP
    trap 'say "interrupted again: the sender is being set back first"' INT TERM
    if [ -n "$capture_pid" ]; then end_capture; fi
    if [ -n "$sender_pid" ]; then end_sender; fi
    if [ -n "$setup_started" ]; then
        say "setup.sh stop on the sender"
        if ! remote "$sender" "cd $remote_dir && sudo -n bash setup.sh stop $a_if $b_if $run"; then
            say "setup.sh stop failed: the sender's clocks and ports may still be set up;" \
                "setup.sh is in $remote_dir there"
            folder_made=
            [ "$status" -ne 0 ] || status=1
        fi
    fi
    if [ -n "$folder_made" ]; then
        remote "$sender" "rm -rf $remote_dir" || say "could not remove $remote_dir on the sender"
    fi
    exit "$status"
}

interrupted() {
    say "interrupted"
    exit 130
}

# run_args ID: prints `VERSION PERIODS SWAP_PORTS BAD_FCS` of a scenario the bench can play; exits 1
# for any other, after gen_scenario's own message.
run_args() {
    local line form='^version=([0-9]+) periods=([0-9]+) swap_ports=([01]) bad_fcs=(-|A|B|AB)$'
    line=$(gen --bench-args "$catalogue" "$1") || die "cannot play $1"
    [[ $line =~ $form ]] || die "gen_scenario --bench-args printed for $1: $line"
    echo "${BASH_REMATCH[1]} ${BASH_REMATCH[2]} ${BASH_REMATCH[3]} ${BASH_REMATCH[4]}"
}

# wait_link ERR: waits until both ports of the sender have a link, at most $link_wait seconds;
# otherwise leaves the last `carrier` of the two in $link, with what the last look said on stderr.
# That is kept in the file ERR and never judged: ssh may print lines of its own there.
wait_link() {
    local until=$((SECONDS + link_wait)) carrier="/sys/class/net" said
    while :; do
        link=$(remote "$sender" "cat $carrier/$a_if/carrier $carrier/$b_if/carrier" 2>"$1") || true
        link=${link//$'\n'/ }
        [ "$link" != "1 1" ] || return 0
        [ "$SECONDS" -lt "$until" ] || break
        sleep 0.5
    done
    said=$(cat "$1")
    [ -z "$said" ] || link="$link; stderr: ${said//$'\n'/ }"
    return 1
}

# fault TEXT: adds TEXT to the reason the scenario failed.
fault() { reason="${reason:+$reason; }$1"; }

# check_drops LINE PORTS: judges LINE, the `drops:` line of `info`. Each port in PORTS (A, B, AB, or -
# for none) got a damaged frame, which the capture recorder counts as dropped, once or more often: it
# has to have 1 or more. Any other port has to have 0. A count that is not there is a fault.
check_drops() {
    local rest=${1#drops: } ports=$2 one name
    if ! [[ $1 =~ ^drops:\ [^\ ]+\ [0-9]+(,\ [^\ ]+\ [0-9]+)*$ ]]; then
        fault "capture $1"
        return
    fi
    while [ -n "$rest" ]; do
        one=${rest%%, *} rest=${rest#"${rest%%, *}"}
        rest=${rest#, } name=${one% *}
        if [[ $name =~ ^[AB]$ ]] && [[ $ports == *"$name"* ]]; then
            ports=${ports/"$name"/}
            [ "${one##* }" != 0 ] ||
                fault "capture $1: none on $name, the port that was sent a frame with a wrong FCS"
        elif [ "${one##* }" != 0 ]; then
            fault "capture $1"
            return
        fi
    done
    ports=${ports#-}
    [ -z "$ports" ] ||
        fault "capture $1: no count for $ports, the port that was sent a frame with a wrong FCS"
}

# check_capture DIR FILE PORTS: reports the frames and drops of the capture FILE; a port that failed
# while it ran (a line `agent: ...` in DIR/capture.err), drops other than planned (PORTS, as in
# check_drops) or no readable file is a fault.
check_capture() {
    local line
    if line=$(grep -m 1 '^agent: ' "$1/capture.err"); then fault "capture: $line"; fi
    if ! "$bin" info "$2" >"$1/info.out" 2>&1; then
        fault "the capture cannot be read (info.out)"
        return
    fi
    while IFS= read -r line; do report "capture: $line"; done \
        < <(grep -E '^(channel |drops:)' "$1/info.out")
    line=$(grep '^drops: ' "$1/info.out") || line="drops: not recorded"
    check_drops "$line" "$3"
}

# play ID VERSION PERIODS SWAP_PORTS BAD_FCS: plays one scenario into OUT_DIR/ID; on a failure sets
# $reason and returns 1. BAD_FCS are the networks with a frame that has a wrong FCS; with the ports
# swapped it reaches the port set as the other network, by which `info` names the drops.
play() {
    local id=$1 dir=$out_dir/$1 version=$2 periods=$3 swap=$4 bad_fcs=$5
    local swapped='' planned load seconds cap tx_a tx_b status
    reason=
    if ! mkdir "$dir"; then
        reason="cannot make $dir"
        return 1
    fi
    echo "$version" >"$dir/version"
    if [ "$swap" == 1 ]; then
        swapped=", ports swapped"
        case $bad_fcs in A) bad_fcs=B ;; B) bad_fcs=A ;; esac
    fi
    report "== $id v$version: $periods periods$swapped"
    if ! planned=$(gen "$catalogue" "$id" "$dir"); then
        reason="gen_scenario"
        return 1
    fi
    planned=${planned#*: }
    report "planned: ${planned% -> *}"
    if ! copy "$dir/$id.A.sch" "$dir/$id.B.sch" "$sender:$remote_dir/play/"; then
        reason="copy of the schedule files to the sender"
        return 1
    fi
    load=$(remote "$bench" uptime 2>&1) || load="uptime failed: $load"
    report "bench host: $load"

    seconds=$((15 + link_wait + (periods * 128 + 999) / 1000))
    cap=$dir/$id.bench.scope.pcapng
    # Only end_capture stops it: after a closed terminal's SIGHUP its SIGINT would be the second
    # signal, which aborts the fetch.
    (
        trap '' HUP
        exec "$bin" capture --host "$capture_host" --end-system="$end_system" \
            --channel A --channel B \
            --table "$dir/$id.table.bin" --periods "$periods" \
            --seconds "$seconds" -o "$cap"
    ) >"$dir/capture.out" 2>"$dir/capture.err" &
    capture_pid=$!
    if ! wait_line "$dir/capture.err" '^started ' "$start_wait" "$capture_pid"; then
        end_capture
        reason="the capture did not start within $start_wait s (capture.err)"
        return 1
    fi

    if ! wait_link "$dir/link.err"; then
        end_capture
        reason="no link on the sender within $link_wait s ($a_if $b_if: $link)"
        return 1
    fi

    tx_a=$a_if tx_b=$b_if
    if [ "$swap" == 1 ]; then tx_a=$b_if tx_b=$a_if; fi
    # Not through remote(): $! must be ssh's own pid, so that ending it ends ssh.
    "$ssh_cmd" "${ssh_opts[@]}" "$sender" "sudo -n timeout $seconds bash -s -- $remote_dir $tai" \
        "$tx_a play/$id.A.sch play/$id.A.txs.log $tx_b play/$id.B.sch play/$id.B.txs.log" \
        <<<"$play_script" >"$dir/sender.out" 2>"$dir/sender.err" &
    sender_pid=$!
    if wait_line "$dir/sender.out" '^t0 ' "$t0_wait" "$sender_pid"; then
        status=0
        finish sender_pid $((seconds + 30)) || status=$?
        [ "$status" -eq 0 ] || fault "sender exit $status (sender.out, sender.err)"
    else
        end_sender
        fault "no t0 line from the sender within $t0_wait s"
    fi
    grep '^txs ' "$dir/sender.out" | tee -a "$out_dir/run.log" || true

    status=0
    capture_end $((seconds + stop_wait)) || status=$?
    if [ "$status" -ne 0 ]; then
        fault "capture exit $status (capture.err)"
    else
        check_capture "$dir" "$cap" "$bad_fcs"
    fi
    if grep -q '^t0 ' "$dir/sender.out" &&
        ! copy "$sender:$remote_dir/play/$id.A.txs.log" "$sender:$remote_dir/play/$id.B.txs.log" \
            "$dir/"; then
        fault "fetch of the txs logs"
    fi
    [ -z "$reason" ]
}

[ $# -ge 2 ] || usage
out_dir=$1
shift
ids=()
if [ "$1" == --all ]; then
    [ $# -eq 1 ] || usage
else
    for id in "$@"; do
        [[ $id =~ ^[A-Za-z0-9_-]+$ ]] && [[ $id != -* ]] || usage
    done
    ids=("$@")
fi

sender=$(conf SCOPE_SENDER sender)
sender_ports=$(conf SCOPE_SENDER_PORTS sender_ports)
sender_wol=$(conf SCOPE_SENDER_WOL sender_wol)
bench=$("$root/tools/bench-target.sh")
bench_wol=$(conf SCOPE_BENCH_WOL bench_wol)
capture_host=$(conf SCOPE_CAPTURE_HOST capture_host)
end_system=$(conf SCOPE_CAPTURE_END_SYSTEM capture_end_system)
busy=$(conf SCOPE_BENCH_BUSY bench_busy)
host "$sender" sender
host "$bench" "the bench target"
agent_address "$capture_host" capture_host
pair "$sender_ports" sender_ports
[[ $end_system =~ ^[A-Za-z0-9_-][A-Za-z0-9_.-]{0,39}$ ]] ||
    die "capture_end_system must be a name (letters, digits, _ . -; at most 40): $end_system"
a_if=${sender_ports%,*} b_if=${sender_ports#*,}
ssh_cmd=${SCOPE_SSH:-ssh}
scp_cmd=${SCOPE_SCP:-scp}
wake_wait=${SCOPE_WAKE_WAIT:-180}
start_wait=${SCOPE_START_WAIT:-60}
link_wait=${SCOPE_LINK_WAIT:-10}
# Longer than `capture` waits for the answer to its stop (360 s): then it says itself what failed.
stop_wait=${SCOPE_STOP_WAIT:-420}
bin=${SCOPE_BIN:-$root/target/release/softes664-scope}
[ -x "$bin" ] ||
    die "no softes664-scope binary at $bin: build it (cargo build --release) or set SCOPE_BIN"

skipped=()
if [ ${#ids[@]} -eq 0 ]; then
    # A line: ID, version, title, and for a scenario the bench cannot play `synthetic only: REASON`,
    # tab-separated.
    list=$(gen --list "$catalogue") || die "gen_scenario --list failed"
    only=$'\t''synthetic only: '
    while IFS= read -r line; do
        if [[ $line == *"$only"* ]]; then
            skipped+=("${line%%$'\t'*}: ${line#*"$only"}")
        else
            ids+=("${line%%$'\t'*}")
        fi
    done <<<"$list"
fi
[ ${#ids[@]} -gt 0 ] || die "no scenario the bench can play in $catalogue"
for id in "${ids[@]}"; do
    [ ! -e "$out_dir/$id" ] || die "$out_dir/$id exists: play the scenario into a new OUT_DIR"
done
plays=()
for id in "${ids[@]}"; do
    line=$(run_args "$id") || exit 1
    plays+=("$id $line")
done
mkdir -p "$out_dir"

capture_pid=
sender_pid=
folder_made=
setup_started=
reason=
link=
trap cleanup EXIT
trap interrupted HUP INT TERM
# A write to a reader that is gone fails instead of killing the script before its clean-up.
trap '' PIPE

wake sender "$sender_wol"
wake "bench host" "$bench_wol"
wait_ssh sender "$sender"
wait_ssh "bench host" "$bench"
set +e
remote "$bench" "$busy" >&2
status=$?
set -e
case $status in
1) ;;
0) die "a board is in use on the bench host ($busy exited 0); refused" ;;
255) die "the busy check could not reach the bench host ($bench); refused" ;;
*) die "the busy check failed ($busy exited $status, not 0 or 1); refused" ;;
esac

say "copy tools/sender/ to $sender:$remote_dir and build txs"
folder_made=1
remote "$sender" "mkdir -p $remote_dir/play" || die "cannot make $remote_dir/play on the sender"
copy "$root/tools/sender/sch.c" "$root/tools/sender/sch.h" "$root/tools/sender/txs.c" \
    "$root/tools/sender/setup.sh" "$sender:$remote_dir/" || die "copy of tools/sender/ failed"
remote "$sender" "cd $remote_dir && cc -std=gnu11 -O2 -Wall -Wextra -Werror -o txs txs.c sch.c" ||
    die "txs did not build on the sender"
# A sender just woken has a TAI offset of 0 until chrony has synchronised and set it.
until=$((SECONDS + wake_wait))
while :; do
    tai=$(remote "$sender" "$remote_dir/txs --tai-offset") || die "txs --tai-offset failed"
    [[ $tai =~ ^-?[0-9]+$ ]] || die "txs --tai-offset printed: $tai"
    [ "$tai" == 0 ] || break
    [ "$SECONDS" -lt "$until" ] ||
        die "the sender's TAI offset is still 0 after $wake_wait s (its clock not synchronised)"
    sleep 5
done
say "setup.sh start on the sender (TAI offset $tai s)"
setup_started=1
status=0
remote "$sender" "cd $remote_dir && sudo -n bash setup.sh start $a_if $b_if $tai $run" || status=$?
if [ "$status" -eq 3 ]; then
    setup_started=
    die "the sender is in use: another run has it set up, or left it so (then end that with" \
        "setup.sh stop from its folder in work/scope-sender/ there); refused"
fi
[ "$status" -eq 0 ] || die "setup.sh start failed"

report "run $(date '+%Y-%m-%d %H:%M:%S'): ${ids[*]}"
for line in ${skipped[@]+"${skipped[@]}"}; do report "skipped, synthetic only: $line"; done
failed=()
for line in "${plays[@]}"; do
    id=${line%% *}
    # shellcheck disable=SC2086 # the scenario's arguments, split on purpose
    if play $line; then
        report "$id: ok"
    else
        report "$id: FAILED: $reason"
        failed+=("$id")
    fi
done
if [ ${#failed[@]} -gt 0 ]; then
    report "failed ${#failed[@]} of ${#ids[@]}: ${failed[*]}"
    exit 1
fi
report "played ${#ids[@]} of ${#ids[@]}"
