#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# The half of tools/card-check.sh that runs as root, from a folder of root's with copies of all the
# programs; card-check.sh makes both and starts it inside a reservation of the capture agent. Not
# to be started by hand.
#
# Usage: root.sh UID GID GROUPS WATCH DATA AGAIN KEEP (state N | rate HOURS | first HOURS | agent |
# restore)
# UID, GID, GROUPS (with commas): the calling user, as whom the recorder runs. WATCH: a process that
# ends when the reservation or the terminal is lost. DATA: the folder of the results, the user's.
# AGAIN, KEEP: not empty when --again and --keep were given.
#
# Two processes: the one that is started only waits and writes down the signals it gets (pass_on);
# the other does all the work in a process group of its own and looks at them where it may end
# (heed). So Ctrl-C, which goes to everything in the terminal, never ends a command of the work half
# way, and nothing here depends on when bash carries out a trap.
#
# Whatever way this ends, on_exit puts everything back that ports.sh has a file for (SIGKILL aside:
# then the next start, or `restore`, does it first) and writes DATA/last-line, one sentence, for
# `first` three.
# Exit status: 0 passed and put back, 1 not.
set -u
# Here too: sudo gives the environment it is set up for. awk reads and writes numbers by the
# locale: with a comma in it, mawk takes 1.5 for 1.
export LC_ALL=C

here=$(cd "$(dirname "$0")/.." && pwd)
# The names of the signals that came, a line each.
signal_file=$here/signal

# note_signal NAME: writes it down, and says at the first one what happens now: the command that
# runs may take some seconds yet.
note_signal() {
    if [ ! -s "$signal_file" ]; then
        { echo "$1" >>"$signal_file"; } 2>/dev/null
        echo "SIG$1: this ends in a moment, then everything is put back; please wait" 2>/dev/null
    else
        { echo "$1" >>"$signal_file"; } 2>/dev/null
    fi
}

# pass_on ARGS...: starts this script once more for the work, in a process group of its own, waits
# for it and ends with its status. In the background of a terminal neither may be stopped by it.
pass_on() {
    local name main
    trap '' TSTP TTIN TTOU
    # shellcheck disable=SC2064 # the name now
    for name in HUP INT TERM PIPE; do trap "note_signal $name" "$name"; done
    set -m
    bash "$0" --work "$$" "$@" </dev/null &
    main=$!
    set +m
    # A signal ends `wait` too.
    while kill -0 "$main" 2>/dev/null; do wait "$main" 2>/dev/null; done
    wait "$main" 2>/dev/null
    exit "$?"
}
if [ "${1:-}" != --work ]; then pass_on "$@"; fi
passer=$2
shift 2

config=$here/ports.toml
# How long phc2sys may take to settle: the system clock is slewed, never stepped, and the kernel may
# still be slewing out an offset that the time service gave it, an eighth of it per second.
export SCOPE_SETTLE_WAIT=${SCOPE_SETTLE_WAIT:-180}

for part in common ports link runs cases state agent; do
    # shellcheck source=/dev/null
    . "$here/card-check/$part.sh" || exit 1
done

# What the parts share.
reason='' steering='' readings='' noted='' putting_back='' speed='' single='' cable=''
sender_late='' child='' last='' conf='' run_id='' result_file=/dev/null
outcome='' part='' first='' again='' keep_all='' setups=0
rate_said="The rate of the clocks was not measured." state_said="State 1 was not made."
send=() record=() other=''
watch_started='' started='' state_of='' parent=''
clocks_pid='' last_reading='' read_at=0
rec_pid=() rec_stop=() rec_status=() txs_pid=() sent_args=() went=() lost=() held=() went_now=0
socket='' agent_pid='' capture_pid=''
said='' downs=0 ups=0 downs_before=0 ups_before=0 losses=0

# nap SECONDS: a pause; the tests shorten it.
nap() { sleep "${SCOPE_TEST_NAP:-$1}"; }

# say TEXT: to the terminal, which may be gone, and to the log.
say() {
    echo "$1" 2>/dev/null || true
    [ -z "$log_dir" ] || echo "$(date '+%F %T') $1" >>"$log_dir/log.txt"
}

# tell TEXT: a result; it goes to the summary as well.
tell() {
    say "  $1"
    echo "  $1" >>"$result_file"
}

# note TEXT: a result that somebody has to look at, though nothing failed.
note() { tell "NOTE: $*"; }

# log_command COMMAND...: writes down what is done next, unless a signal came.
log_command() {
    heed
    echo "$(date '+%F %T') $*" >>"$log_dir/commands.txt"
}

# run COMMAND...: a short command that changes something: written down, its output kept.
run() {
    log_command "$@"
    if "$@" >>"$log_dir/tools.log" 2>&1 9>&-; then
        heed
        return 0
    fi
    say "failed: $*"
    heed
    return 1
}

# new_folder DIR: a folder that the calling user, as whom the recorder runs, may write in.
new_folder() { mkdir -p "$1" && chown -h "$uid:$gid" "$1"; }

# aside PATH [FILE]: gives an old folder another name, with the first free number. FILE of the state
# folder gets that name before, so that the folder can come back.
aside() {
    local n=1
    [ -e "$1" ] || return 0
    while [ -e "$1.$n" ]; do n=$((n + 1)); done
    [ -z "${2:-}" ] || keep "$2" "$1.$n" || return 1
    mv "$1" "$1.$n"
}

# give_files: the calling user gets what the check has made in the folder of the results, by its
# exact names; nothing else there gets another owner, and no link is followed.
give_files() {
    local path form='state-[123]|rate|rate\.new|agent'
    form="^(logs/c[0-9]{8}-[0-9]{6}-[0-9]+|($form)(\.[0-9]+)?)\$"
    chown -h "$uid:$gid" "$data/last-line" "$data/logs"
    for path in "$data/logs"/c* "$data"/*; do
        [[ ${path#"$data/"} =~ $form ]] && [ -d "$path" ] && [ ! -L "$path" ] || continue
        chown -hR "$uid:$gid" "$path"
    done
} 2>/dev/null

# remove_large: removes the recordings and pcaps of every step that has passed, and the sender's
# logs of the long run, in the results put aside too; its SHA256SUMS, which has to be there, still
# names them. A step made with --keep has the mark `kept` and is left as it is, one that failed too.
remove_large() {
    local step large form='^(state-[123]|agent)(\.[0-9]+)?/[A-Za-z0-9-]+(\.[0-9]+)?$'
    for step in "$data"/*/*/; do
        step=${step%/}
        [[ ${step#"$data/"} =~ $form ]] && [ ! -L "$step" ] && [ ! -L "${step%/*}" ] &&
            [ -f "$step/passed" ] && [ -s "$step/SHA256SUMS" ] && [ ! -e "$step/kept" ] || continue
        large=(-name '*.pcapng' -o -name '*.pcapng.failed' -o -name '*.pcap')
        [[ ${step##*/} != CC-LONG* ]] || large+=(-o -name '*.txs.log')
        find "$step" -type f \( "${large[@]}" \) -print -delete
    done >>"$log_dir/tools.log" 2>&1
}

# heed: ends the run when a signal has come, but never while it puts back.
heed() {
    local name=$noted
    [ -z "$putting_back" ] || return 0
    if [ -z "$name" ] && [ -s "$signal_file" ]; then read -r name <"$signal_file"; fi
    [ -n "$name" ] || return 0
    # Nobody may read what is said from here on.
    [ "$name" != PIPE ] || exec >/dev/null 2>&1
    die "ended by SIG$name"
}

die() {
    reason=$1
    exit 1
}

on_exit() {
    local code=$? whole=1 left
    trap '' HUP INT TERM PIPE
    trap - EXIT
    # For all that still looks for a signal.
    putting_back=1 steering=''
    if ! put_back; then
        code=1 whole=
        last="${last:-FAILED: ${reason:-see the log}.} NOT everything was put back: look into"
        last="$last $log_dir/log.txt, then run: $restore_hint"
    elif [ "$code" -ne 0 ]; then
        last=${last:-"FAILED: ${reason:-see $log_dir/log.txt}. Everything is put back."}
    fi
    [ -z "$first" ] || last=$(first_lines "$whole")
    for left in close_link after_cut; do
        [ ! -f "$state_dir/$left" ] ||
            last="$last The link may still be cut, $left failed: $(cat "$state_dir/$left")"
    done
    if [ -n "$log_dir" ]; then
        [ -n "$keep_all" ] || remove_large
        log_command "end, status $code"
        # The next run writes another last line.
        echo "$(date '+%F %T') $last" >>"$log_dir/log.txt"
    fi
    echo "$last" >"$data/last-line"
    give_files
    rm -rf "${here:?}"
    exit "$code"
}

# only_one: the lock of this script, with the number of this process in it; false when another one
# has it. Copies of the programs that a killed run left are removed.
only_one() {
    local old
    mkdir -p "$state_dir" || return 1
    # Not emptied before it is ours.
    exec 9<>"$state_dir/lock"
    if ! flock -n 9; then
        read -r old <"$state_dir/lock"
        fault "another card check runs or still puts back (process ${old:-unknown})"
        return 1
    fi
    echo "$$" >"$state_dir/lock"
    for old in "$(dirname "$here")"/run.*; do
        [ "$old" == "$here" ] || rm -rf "${old:?}"
    done
}

build() {
    compile_tools "$here/bin" && return 0
    fault "txs and clocks cannot be compiled"
    return 1
}

main() {
    uid=$1 gid=$2 groups=$3 watch=$4 data=$5 again=$6 keep_all=$7
    local what=$8 arg=${9:-} used
    schedules=$data/schedules
    run_id=c$(date +%Y%m%d-%H%M%S)-$$
    # The recorder's rights are those of its service.
    rights=(--inh-caps=-all,+net_raw,+net_admin --ambient-caps=-all,+net_raw,+net_admin
        --bounding-set=-all,+net_raw,+net_admin)
    as_user=(setpriv --reuid "$uid" --regid "$gid" --groups "$groups" --no-new-privs "${rights[@]}")
    PATH=$here/bin:$PATH:/usr/sbin:/sbin
    log_dir=
    if ! only_one; then
        # Nothing here is this run's to put back.
        echo "FAILED: $reason. Nothing was changed." >"$data/last-line"
        rm -rf "${here:?}"
        exit 1
    fi
    look "$watch" && watch_started=$started
    trap on_exit EXIT
    # What reaches this process itself: a write to a pipe without a reader, the machine shut down.
    # shellcheck disable=SC2064 # the name now
    for signal in HUP INT TERM PIPE; do trap "noted=$signal" "$signal"; done
    log_dir=$data/logs/$run_id
    new_folder "$log_dir"
    log_command "$what $arg"
    build || exit 1
    if is_left; then
        say "an earlier start was killed"
        put_back || die "what an earlier start left is not put back whole"
    fi
    rate_in_place || die "the new rate in $data/rate.new cannot get its place"
    # Now that what a killed run had left has ended, what still runs is somebody else's.
    used=$([ "$what" == restore ] || clock_program)
    [ -z "$used" ] || die "$used; nothing else was changed"
    tick
    tai=$(txs --tai-offset)
    # The kernel gets it from a time service; 0 means that none told it.
    case $tai in 0 | *[!0-9]* | '') tai=37 ;; esac
    case $what in
    state) only_state "$arg" || exit 1 ;;
    rate) only_rate "$arg" || exit 1 ;;
    first)
        first=$arg
        run_first "$arg" || exit 1
        ;;
    agent) run_agent || exit 1 ;;
    restore) last="Everything is put back." ;;
    *) die "wrong arguments" ;;
    esac
}

main "$@"
exit "$?"
