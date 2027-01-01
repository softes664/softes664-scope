# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Jobs of tools/test-card-check.sh: what goes wrong in a run, the signals, what is lost or killed,
# what is not put back, sudo with a terminal of its own, the password.
# shellcheck shell=bash disable=SC2016,SC2034,SC2154 # sourced by job.sh; conditions of `check`

# digests_agree FOLDER [GONE]: every file of a step is as its SHA256SUMS says, but for those whose
# names end with GONE, which are not there.
digests_agree() {
    (cd "$1" && awk -v gone="${2:-/}" 'substr($0, length($0) - length(gone) + 1) != gone' \
        SHA256SUMS | sha256sum -c --quiet -) >&2 &&
        { [ -z "${2:-}" ] || [ -z "$(find "$1" -name "*$2")" ]; }
}

job_run_fails() {
    new_world "tx0 tx1"
    echo "/CC-100/" >"$world/check-fails"
    card_check 3
    check "a run that fails: exit 1, named, the others made, no line" eval \
        '[ "$status" -eq 1 ] &&
            last_is "State 3 FAILED: CC-100 (tx1: fail 3 frames are missing)*" &&
            put_back && [ -f "$world/data/state-3/CC-10/passed" ] &&
            [ ! -d "$world/data/state-3/line" ]'
    check "the digests of a step agree with its files, in one that failed and in one that passed" \
        eval 'digests_agree "$world/data/state-3/CC-100" &&
            digests_agree "$world/data/state-3/CC-10" .pcapng'
    rm "$world/check-fails"
    : >"$world/log"
    card_check 3
    check "the same command again: CC-10 is kept, the state passes" eval \
        '[ "$status" -eq 0 ] && put_back && grep -q "^CC-10: passed before" "$out"'
}

job_error_rises() {
    new_world "tx0 tx1"
    echo "/line/" >"$world/errors-rise"
    card_check 3
    check "an error that rises in every repeat: failed after two raises" eval \
        '[ "$status" -eq 1 ] && last_is "*three repeats*" && put_back'
}

job_late() {
    new_world "tx0 tx1"
    echo 1 >"$world/late"
    card_check 3
    check "frames late at the sender once: the run is repeated, the state passes" eval \
        '[ "$status" -eq 0 ] && put_back && [ -d "$world/data/state-3/probe.1" ]'
    echo 1000 >"$world/late"
    card_check 3
    check "frames late at the sender always: failed, by the sender" eval \
        '[ "$status" -eq 1 ] && last_is "*the sender tx0: txs tx0: *late=2 *" && put_back'
}

job_cable() {
    new_world "tx0 cap0 tx1 cap2"
    card_check 1
    check "a cable in the wrong port: ended at once, the port named" eval \
        '[ "$status" -eq 1 ] && last_is "State 1 FAILED at once: *no link between tx1 and cap1*" &&
            put_back && [ ! -d "$world/data/state-1/CC-100" ]'
}

job_silent() {
    new_world
    echo cap1 >"$world/silent"
    card_check 1
    check "a port without a frame: ended at once, the port named" eval \
        '[ "$status" -eq 1 ] && last_is "State 1 FAILED at once: no frame arrived at cap1: *" &&
            put_back && [ ! -d "$world/data/state-1/CC-100" ]'
}

job_clock_stuck() {
    new_world "tx0 tx1"
    : >"$world/clock-stuck"
    card_check 3
    check "a sending clock at UTC: phc2sys is never started, all put back" eval \
        '[ "$status" -eq 1 ] && last_is "*not at TAI*" && not_logged "^phc2sys" && put_back'
}

job_unsettled() {
    new_world "tx0 tx1"
    : >"$world/unsettled"
    SCOPE_SETTLE_WAIT=5 card_check 3
    check "a system clock that does not settle: ended by the limit of setup.sh, put back" eval \
        '[ "$status" -eq 1 ] && last_is "*not settled within 5 s*" && put_back'
}

job_half_start() {
    new_world "tx0 tx1"
    echo 'ip link set dev tx1 .*up' >"$world/fails"
    card_check 3
    check "a start that fails half way: put back" eval \
        '[ "$status" -eq 1 ] && last_is "*FAILED*" && put_back'
}

job_queues() {
    local port n queues dead
    new_world "tx0 tx1"
    for port in tx0 tx1; do
        queues=$world/sys/class/net/$port/queues
        for n in 1 2 3 4 5 6 7; do cp -R "$queues/tx-0" "$queues/tx-$n"; done
    done
    # What goes is not put back.
    before=$(snapshot | grep -v '/tx-[4-7]/')
    : >"$world/loses-queues"
    card_check 3
    check "sending queues that go when the port is switched on: passed, put back" eval \
        '[ "$status" -eq 0 ] && put_back && [ ! -d "$world/sys/class/net/tx0/queues/tx-4" ]'

    # What a stop left that gave up at the limits of such queues, and the run above it.
    new_world "tx0 tx1"
    sleep 0 &
    dead=$!
    wait "$dead"
    mkdir -p "$world/run-sender/bql" "$world/run-state/ports"
    echo "$dead c1-1-1" >"$world/run-sender/lock"
    echo systemd-timesyncd >"$world/run-sender/service"
    for n in 4 5 6 7; do
        printf '%s\n0\n' "$world/sys/class/net/tx0/queues/tx-$n/byte_queue_limits/limit_min" \
            >"$world/run-sender/bql/tx0.$n"
    done
    echo "tx0 - c1-1-1" >"$world/run-state/sender"
    echo "$dead setup 1" >"$world/run-state/children"
    echo 1000 >"$world/run-state/step"
    card_check restore
    check "limits kept of queues that are gone: restore puts back the rest, nothing is left" eval \
        '[ "$status" -eq 0 ] && last_is "Everything is put back." && put_back &&
            [ -z "$(find "$world/run-sender" -type f ! -path "*/ended/*" ! -name "*.log")" ]'
}

# In a run: another program restarts the first sending port.
job_clock_leaves_tai() {
    new_world "tx0 tx1"
    echo 30 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    echo utc >"$world/clock/tx0"
    finish
    check "the clock that is followed leaves TAI: let go at once, put back" eval \
        '[ "$status" -eq 1 ] && last_is "*left TAI*" && put_back'
    check "why a run ended is in its own log too" eval \
        'grep -q "FAILED: .*left TAI" "$world"/data/logs/*/log.txt'
}

# The program that reads the clocks ends, or hangs: nobody would see the clock leave TAI.
job_clock_unread() {
    local how
    for how in TERM STOP; do
        new_world "tx0 tx1"
        echo 30 >"$world/txs-seconds"
        export SCOPE_TEST_STALE=2
        start 3
        wait_log '^txs tx0'
        is_ours "$(cat "$world/clocks-pid")" || give_up "the reader of the clocks does not run"
        kill "-$how" "$(cat "$world/clocks-pid")"
        finish
        check "the clocks are not read any more ($how): the system clock is let go, put back" eval \
            '[ "$status" -eq 1 ] && last_is "*the clock of tx0 is not read any more*" && put_back'
    done
}

# What is signalled is a child of the root part, never a process that has got its number.
job_other_process() {
    local other
    bash -c 'sleep 60' "$tmp/other" &
    other=$!
    echo "$other" >>"$tmp/pids"
    (
        set +e
        here=$root/tools data=$tmp config=/dev/null log_dir=$tmp dir=$tmp state_dir=$tmp
        tai=37 record=(cap0) rec_status=() reason='' readings=''
        for part in common ports runs; do
            # shellcheck source=/dev/null
            . "$root/tools/card-check/$part.sh"
        done
        # Nobody signals here, and the process is not a child of this shell.
        # shellcheck disable=SC2329 # called by what is tested
        tick() { :; }
        clocks_pid=$other rec_pid=("$other")
        # shellcheck disable=SC2329
        look() {
            state_of=S parent=1 started=1
            kill -0 "$1" 2>/dev/null
        }
        stop_clocks
        net=$tmp
        stop_recorder 0
    ) >/dev/null 2>&1 || true
    check "a number that another process has got: not signalled, not waited for" \
        kill -0 "$other"
    kill "$other" 2>/dev/null || true
    wait "$other" 2>/dev/null || true
    # Its number goes to another process after the first signal.
    (
        set +e
        here=$root/tools config=/dev/null state_dir=$tmp looks=0
        for part in common ports; do
            # shellcheck source=/dev/null
            . "$root/tools/card-check/$part.sh"
        done
        state_dir=$tmp
        echo "4711 txs 1" >"$tmp/children"
        # shellcheck disable=SC2329 # called by what is tested
        say() { :; }
        # shellcheck disable=SC2329
        kill() { echo "$*" >>"$tmp/kills"; }
        # shellcheck disable=SC2329
        look() {
            looks=$((looks + 1)) state_of=S parent=1 started=2
            [ "$looks" -gt 1 ] || started=1
        }
        end_children txs TERM 1
    ) >/dev/null 2>&1 || true
    check "a number that another process gets while its end is awaited: not killed" \
        [ "$(cat "$tmp/kills")" == "-TERM 4711" ]
}

# A process that not even SIGKILL ends, as one that waits for a disk.
job_unkillable() {
    local held
    bash -c 'sleep 60' "$tmp/held" &
    held=$!
    echo "$held" >>"$tmp/pids"
    perl -e 'alarm 20; exec @ARGV or die' bash -c '
        root=$1 tmp=$2 held=$3
        here=$root/tools data=$tmp config=/dev/null log_dir=$tmp state_dir=$tmp
        for part in common ports runs; do . "$root/tools/card-check/$part.sh"; done
        state_dir=$tmp
        tick() { :; }
        kill() { echo "$*" >>"$tmp/kills"; }
        look() { state_of=D parent=$$ started=1; }
        die() { echo "died: $1" && exit 1; }
        wait_child "$held" 1
        echo "went on with $?"' unkillable "$root" "$tmp" "$held" >"$out" 2>&1 || true
    check "a process that SIGKILL does not end: not waited for for ever, the run ends" eval \
        'grep -q "^died: process $held .*SIGKILL" "$out" && grep -qx -- "-KILL $held" "$tmp/kills"'
    kill "$held" 2>/dev/null || true
    wait "$held" 2>/dev/null || true
}

job_clock_jumped() {
    new_world "tx0 tx1"
    echo 2 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    echo 37000001000 >"$world/step"
    finish
    check "a system clock that jumped: said, exit 1" eval \
        '[ "$status" -eq 1 ] && grep -q "JUMPED by 37000000000 ns" "$out" &&
            last_is "*NOT everything*"'
}

job_signal() {
    case $1 in
    sending) signalled "sending" '^txs tx0' 1 "$2" ;;
    settling) signalled "settling" '^phc2sys -m -s tx0 -c CLOCK_REALTIME' 1 "$2" ;;
    ready) signalled "ports are made ready" '^phc_ctl tx1 freq 0$' 1 "$2" ;;
    esac
}
# signalled NAME REGEX N SIGNAL: SIGNAL to the root part when the N-th line of the log matches.
signalled() {
    local signal=$4
    new_world "tx0 tx1"
    echo 30 >"$world/txs-seconds"
    [ "$1" != settling ] || : >"$world/unsettled"
    start 3
    wait_log "$2" "$3"
    signal_to root "$signal"
    finish
    check "$signal while $1: exit 1, put back" eval \
        '[ "$status" -eq 1 ] && put_back &&
            last_is "FAILED: ended by SIG$signal. Everything is put back."'
}

# Ctrl-C and the like at the worst moment: txs has started, and a command of the root part that asks
# for its start time would end with it.
job_in_spawn() {
    local signal=$1
    new_world "tx0 tx1"
    echo 30 >"$world/txs-seconds"
    mv "$tmp/bin/ps-in-spawn" "$tmp/bin/ps"
    echo "$signal" >"$world/signal-in-spawn"
    start 3
    finish
    check "$signal to everything in the terminal while txs starts: said at once, put back" eval \
        '[ -f "$world/struck" ] && [ "$status" -eq 1 ] && put_back && logged "^txs tx0" &&
            last_is "FAILED: *Everything is put back." &&
            says "^SIG$signal: this ends in a moment"'
}

# setup.sh killed at a moment when one of its files is there and another is not.
job_between() {
    new_world "tx0 tx1"
    mv "$tmp/bin/rm-and-kill" "$tmp/bin/rm"
    echo "$1" >"$world/kill-after"
    card_check 3
    [ "$1" == start ] || card_check restore
    check "setup.sh killed in the middle of its files ($1): put back, the right time service" eval \
        '[ ! -f "$world/kill-after" ] && put_back'
    rm -f "$world/kill-after"
    card_check 3
    check "the next start after it ($1): passed, put back" eval '[ "$status" -eq 0 ] && put_back'
}

# A sender that is not in the list of the processes started.
job_left() {
    new_world "tx0 tx1"
    echo 30 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    sleep 1
    sed '/ txs /d' "$world/run-state/children" >"$tmp/children"
    cp "$tmp/children" "$world/run-state/children"
    signal_to root TERM
    finish
    check "a process of the run is left at the end: said, exit 1" eval \
        '[ "$status" -eq 1 ] && last_is "*NOT everything was put back*restore"'
    card_check restore
    check "a process of the run is left at the end: restore ends it" eval \
        '[ "$status" -eq 0 ] && last_is "Everything is put back." && put_back'
}

job_first_process_killed() {
    new_world "tx0 tx1"
    echo 30 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    signal_to root KILL
    finish
    ended "$(work_pid)" || give_up "the root part goes on"
    check "the process that takes the signals killed: put back" eval \
        '[ "$status" -eq 1 ] && put_back'
}

job_ctrl_z() {
    new_world "tx0 tx1"
    echo 2 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    kill -TSTP -- "-$job"
    finish
    check "Ctrl-Z to everything in the terminal: nothing stops, passed, put back" eval \
        '[ "$status" -eq 0 ] && put_back'
}

# The whole test, started with signals ignored, for one of the jobs above.
job_ignored() {
    status=0
    env -u SCOPE_TEST_SIGNALS TMPDIR="$tmp" PATH="${PATH#"$tmp/bin:"}" \
        perl -e '$SIG{$_} = "IGNORE" for qw(HUP PIPE); exec { $ARGV[0] } @ARGV' \
        bash "$root/tools/test-card-check.sh" '^PIPE while sending' >"$out" 2>&1 || status=$?
    check "started with SIGHUP and SIGPIPE ignored: the test passes a case of SIGPIPE" eval \
        '[ "$status" -eq 0 ] && says "^ok: PIPE while sending"'
}

# While it puts back, a signal changes nothing.
job_two_signals() {
    new_world "tx0 tx1"
    echo 30 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    # So long that both signals come before the end.
    echo 3 >"$world/slow-back"
    signal_to root TERM
    wait_log '^tc qdisc del'
    signal_to root INT
    signal_to root HUP
    finish
    check "signals while it puts back: it goes on" eval \
        '[ "$status" -eq 1 ] && last_is "FAILED: ended by SIGTERM. Everything is put back." &&
            put_back'
}

# Ctrl-C, and the terminal gone: the signal goes to the whole process group.
job_group() {
    local signal=$1
    new_world "tx0 tx1"
    echo 30 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    kill "-$signal" -- "-$job"
    finish
    check "$signal to everything in the terminal: put back" eval '[ "$status" -ne 0 ] && put_back'
}

job_unreserved() {
    new_world "tx0 tx1"
    echo 30 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    rm "$world/reserved"
    finish
    check "the reservation lost: ended, put back" eval \
        '[ "$status" -eq 1 ] && last_is "*reservation or the terminal was lost*" && put_back'
}

# The agent does nothing for a while, as during a stop on a disk that hangs; the limits are shorter.
job_unanswered() {
    export SCOPE_TEST_WATCH_ANSWER=1 SCOPE_TEST_WATCH_LOST=5
    new_world "tx0 tx1"
    echo 5 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    : >"$world/agent-stalls"
    sleep 3
    rm "$world/agent-stalls"
    finish
    check "an agent that does not answer for less than the limit: the run goes on" eval \
        '[ "$status" -eq 0 ] && put_back'
    new_world "tx0 tx1"
    echo 60 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    : >"$world/agent-stalls"
    finish 40
    check "an agent that does not answer any more: ended after the limit, put back" eval \
        '[ "$status" -eq 1 ] && last_is "*reservation or the terminal was lost*" && put_back'
}

job_script_killed() {
    new_world "tx0 tx1"
    echo 30 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    kill -KILL "$job"
    wait "$job" 2>/dev/null || true
    ended "$(root_pid)" 60 || give_up "the root part goes on"
    check "the script killed: the root part ends by itself, put back" put_back
}

job_step_not_back() {
    new_world "tx0 tx1"
    echo '^systemctl start' >"$world/fails"
    card_check 3
    check "a step of the putting back fails: the others are done, exit 1, said" eval \
        '[ "$status" -eq 1 ] && last_is "*NOT everything was put back*restore" && no_process &&
            [ "$(cat "$world/service")" != systemd-timesyncd ] && [ "$(cat "$world/tai")" -eq 0 ]'
    rm "$world/fails"
    card_check restore
    check "restore puts back the rest" eval \
        '[ "$status" -eq 0 ] && last_is "Everything is put back." && put_back'
}

job_root_killed() {
    new_world "tx0 tx1"
    echo 60 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    signal_to work KILL
    finish
    check "the root part killed: the last line names restore" last_is "*card-check.sh restore"
    check "the root part killed: the recorder and phc2sys still run" eval \
        'logged "^recorder begins" && pgrep -x phc2sys >/dev/null && ! no_process 2>/dev/null'
    rm "$world/txs-seconds"
    card_check 3
    check "the next start puts back first, then passes" eval \
        '[ "$status" -eq 0 ] && grep -q "an earlier start was killed" "$out" && put_back'
}

# other_phc2sys: starts a phc2sys of somebody else, whose number is in `other`.
other_phc2sys() {
    bash -c 'while :; do sleep 0.2; done' "$tmp/phc2sys" &
    other=$!
    echo "$other" | tee -a "$tmp/pids" >>"$world/phc2sys-pids"
}
job_root_killed_other() {
    local other
    new_world "tx0 tx1"
    echo 60 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    signal_to work KILL
    finish
    other_phc2sys
    rm "$world/txs-seconds"
    card_check 3
    check "the root part killed, then another's phc2sys: put back, refused, that one left alone" \
        eval '[ "$status" -eq 1 ] && last_is "FAILED: phc2sys runs already*" &&
            says "everything is put back" && kill -0 "$other" &&
            [ "$(pgrep -x phc2sys)" == "$other" ] && [ "$(snapshot)" == "$before" ]'
    card_check restore
    check "restore beside another's phc2sys: nothing to do, that one left alone" eval \
        '[ "$status" -eq 0 ] && last_is "Everything is put back." && kill -0 "$other"'
    : >"$world/log"
    refused "the next start beside another's phc2sys" "phc2sys runs already" 3
    kill "$other"
    wait "$other" 2>/dev/null || true
    card_check restore
    check "restore after it: everything as before" put_back
}

job_rate_not_back() {
    new_world "tx0 tx1"
    echo '^txs --set-clock-rate' >"$world/fails"
    card_check 3
    check "the system clock's rate is not put back: exit 1, said, the rest done" eval \
        '[ "$status" -eq 1 ] && last_is "*NOT everything was put back*restore" && no_process &&
            grep -q "rate of the system clock" "$out" && [ "$(cat "$world/tai")" -eq 0 ]'
    rm "$world/fails" "$world/violations"
    : >"$world/violations"
    card_check restore
    check "restore puts back the rate too" eval \
        '[ "$status" -eq 0 ] && last_is "Everything is put back." && put_back'
}

# has_pty: whether this machine has the python3 for a sudo that gives a terminal.
has_pty() {
    if ! python3 -I -c 'import fcntl, os, termios; os.waitstatus_to_exitcode' 2>/dev/null; then
        echo "skipped: sudo with a terminal of its own (needs python3 3.9)"
        return 1
    fi
}
# in_pty [GRACE]: state 3 with a sudo that gives a terminal, up to the first frames.
in_pty() {
    new_world "tx0 tx1"
    echo "${1:-2}" >"$world/sudo-pty"
    echo 3 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
}

job_pty() {
    has_pty || return 0
    in_pty
    finish
    check "sudo with a terminal of its own: nothing is stopped by it, passed, put back" eval \
        '[ "$status" -eq 0 ] && last_is "State 3 PASSED.*" && put_back'
}

job_pty_int() {
    has_pty || return 0
    in_pty
    kill -INT -- "-$job"
    finish
    check "the same, Ctrl-C: put back" eval '[ "$status" -ne 0 ] && put_back'
}

job_pty_hup() {
    has_pty || return 0
    in_pty
    kill -HUP -- "-$job"
    finish
    check "the same, the terminal gone, every write to it fails: put back whole" eval \
        '[ "$status" -ne 0 ] && put_back && grep -q "everything is put back" \
            "$world"/data/logs/*/log.txt'
}

# The sudo killed: what it started gets SIGHUP and GRACE s later SIGKILL; the work goes on.
job_pty_killed() {
    local grace=$1
    has_pty || return 0
    in_pty "$grace"
    signal_to sudo KILL
    finish
    ended "$(work_pid)" || give_up "the root part goes on"
    check "the sudo killed, what it started $grace s later: put back all the same" put_back
}

job_password() {
    new_world "tx0 tx1"
    echo 2 >"$world/gen-seconds"
    echo 3 >"$world/sudo-lasts"
    start 3
    wait_log '^reserve'
    check "the schedules take longer than sudo remembers: nothing refreshes it afterwards" \
        refresher_gone
    finish 240
    check "the schedules take longer than sudo remembers: one password, the state passes" eval \
        '[ "$status" -eq 0 ] && [ "$(wc -l <"$world/passwords")" -eq 1 ] && put_back'
}

job_password_signal() {
    local signal=$1
    new_world "tx0 tx1"
    echo 4 >"$world/gen-seconds"
    start 3
    wait_log '^sudo -n -v'
    kill "-$signal" -- "-$job"
    finish
    check "$signal while the schedules are made: ended, nothing changed, no process left" eval \
        '[ "$status" -ne 0 ] && refresher_gone && put_back && not_logged "^reserve"'
}

job_password_alone() {
    new_world "tx0 tx1"
    echo 4 >"$world/gen-seconds"
    start 3
    wait_log '^sudo -n -v'
    kill -KILL "$job"
    wait "$job" 2>/dev/null || true
    check "the script alone killed while the schedules are made: sudo is not refreshed on" \
        refresher_gone
}

# Another run has the lock: here a program that takes it as root.sh does.
job_locked() {
    local holder
    new_world "tx0 tx1"
    mkdir -p "$world/run-state"
    perl -e 'use Fcntl ":flock"; use IO::Handle; my ($lock, $held) = @ARGV;
        open(my $file, ">", $lock) or exit 1;
        flock($file, LOCK_EX | LOCK_NB) or exit 1;
        print $file "$$\n"; $file->flush;
        open(my $sign, ">", $held);
        sleep 300' "$world/run-state/lock" "$world/held" &
    holder=$!
    echo "$holder" >>"$tmp/pids"
    until [ -e "$world/held" ] || ! kill -0 "$holder"; do sleep 0.05; done
    card_check 3
    kill "$holder"
    wait "$holder" 2>/dev/null || true
    check "another card check runs: exit 1, nothing changed" eval \
        '[ "$status" -eq 1 ] && last_is "FAILED: another card check runs *(process $holder)*" &&
            [ "$(snapshot)" == "$before" ] && not_logged "^(ethtool|ip|hwstamp_ctl|systemctl st)"'
}
