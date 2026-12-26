# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# The part of tools/card-check/root.sh that sends, records and compares: the sender switched on and
# off, one recorder per port, the readings of the clocks, a run of a schedule. Every wait here looks
# at the reservation and at the clock the system clock follows (tick). Sourced, not run.
# shellcheck shell=bash disable=SC2034,SC2154 # sourced; variables of root.sh

# fault TEXT: adds TEXT to what is wrong with the step.
fault() { reason="${reason:+$reason; }$1"; }

# tick: ends the run for a signal, when the reservation, the terminal or the process that notes the
# signals (pass_on) is gone, or when the clock that the system clock follows is no longer at TAI
# (its port was restarted) or is not read any more, so that nobody would see it: the steering is
# then stopped first.
tick() {
    local line offset
    heed
    if gone "$watch" || [ "$started" != "$watch_started" ]; then
        # Ctrl-C ends the watch too; it is noted a moment later.
        sleep 0.3
        heed
        die "the reservation or the terminal was lost"
    fi
    ! gone "$$" && [ "$parent" == "$passer" ] || die "the first process of root.sh was killed"
    if [ -z "$steering" ] || [ ! -f "$readings" ]; then return 0; fi
    line=$(tail -n 8 "$readings" | grep "^${send[0]} " | tail -n 1)
    if [ "$line" != "$last_reading" ]; then
        last_reading=$line read_at=$SECONDS
    elif gone "$clocks_pid" || [ $((SECONDS - read_at)) -gt "${SCOPE_TEST_STALE:-10}" ]; then
        let_go_and_die "the clock of ${send[0]} is not read any more"
    fi
    read -r _ _ offset _ <<<"$line"
    [[ $offset =~ ^-?[0-9]+$ ]] || return 0
    offset=$((offset - tai * 1000000000))
    if [ "${offset#-}" -gt 10000000 ]; then
        let_go_and_die "the clock of ${send[0]} left TAI ($offset ns)"
    fi
}

# let_go_and_die REASON: the system clock follows nobody any more, then the end.
let_go_and_die() {
    setup_now free
    steering=
    die "$1, so the system clock was let go"
}

# wait_child PID SECONDS: waits for a process of spawn and gives its exit status; kills it after
# SECONDS and gives 124. One that not even that ends, since it waits for a disk, ends the run: the
# rest is put back without it. Another process that has its number by now is not waited for.
wait_child() {
    local until=$((SECONDS + $2)) looks=0 i
    until gone "$1" || [ "$parent" != "$$" ]; do
        tick
        if [ "$SECONDS" -ge "$until" ]; then
            signal_child KILL "$1"
            for ((i = 0; i < 50; i++)); do
                gone "$1" && return 124
                sleep 0.1
            done
            die "process $1 did not end in $2 s, and SIGKILL does not end it"
        fi
        # A long run is not looked at more often than needed.
        looks=$((looks + 1))
        sleep "$([ "$looks" -lt 30 ] && echo 0.1 || echo 0.5)"
    done
    wait "$1" 2>/dev/null
}

# pause SECONDS: sleeps, and looks at the reservation and the clock every second.
pause() {
    local i
    for ((i = 0; i < $1; i++)); do
        nap 1
        tick
    done
}

# setup VERB [ARGS...]: tools/sender/setup.sh for the set-up that is kept, stopped by a signal at
# once; its messages go to tools.log, its last one to the reason of a failure.
setup() {
    local a b owner verb=$1 said=$log_dir/setup.err code=0
    shift
    read -r a b owner <"$state_dir/sender"
    case $verb in
    start) set -- "$@" "$a" "$b" "$tai" "$owner" ;;
    join) set -- "$a" "$b" "$tai" "$owner" ;;
    *) set -- "$a" "$b" "$owner" ;;
    esac
    spawn setup "$log_dir/setup.out" "$said" bash "$here/sender/setup.sh" "$verb" "$@"
    # Its own limit comes first: the settling, 15 s for the link, the commands and the undoing.
    wait_child "$child" $((SCOPE_SETTLE_WAIT + 90)) || code=$?
    cat "$log_dir/setup.out" "$said" >>"$log_dir/tools.log"
    # The cause comes before what it says of its own end.
    [ "$code" -eq 0 ] ||
        fault "$(grep -vE 'start failed|not all be undone|not finish cleanly' "$said" |
            tail -n 1)"
    return "$code"
}

# sender_on SPEED: the sending ports on at SPEED, their clocks at TAI, the system clock following
# the first, the time service off. A port that has recorded gets its queues back before that
# (setup.sh start), and keeps them; what it had and has goes to the result of the step.
sender_on() {
    local line
    setups=$((setups + 1))
    keep sender "${send[0]} ${send[1]:--} $run_id-$setups" || return 1
    readings=
    setup start --speed "$1" --shared --tx-stamps ||
        die "the sender cannot be set up: ${reason:-setup.sh failed}"
    while read -r line; do tell "${line#setup.sh: }"; done < <(
        grep '^setup.sh: queues of ' "$log_dir/setup.err"
    )
    steering=1
}

sender_off() {
    [ -f "$state_dir/sender" ] || return 0
    steering=
    setup stop || return 1
    rm -f "$state_dir/sender"
}

# at_speed SPEED: sender and recording ports at SPEED. Called only while no recorder runs, and the
# recording ports change only while no clock is steered.
at_speed() {
    local port
    [ "$speed" != "$1" ] || [ -z "$steering" ] || return 0
    sender_off || return 1
    for port in "${record[@]}"; do fix_speed "$port" "$1" || return 1; done
    speed=$1
    sender_on "$1"
}

fix_speed() {
    run ethtool -s "$1" speed "$2" duplex full autoneg off && return 0
    fault "the speed of $1 cannot be set"
    return 1
}

# with_link PORT WANT SECONDS: waits until the carrier of PORT is WANT.
with_link() {
    local until=$((SECONDS + $3))
    while [ "$(cat "$net/$1/carrier" 2>/dev/null)" != "$2" ]; do
        [ "$SECONDS" -lt "$until" ] || return 1
        tick
        sleep 0.1
    done
}

# links: waits for the link of every cable of the state.
links() {
    local i
    for i in "${!send[@]}"; do
        if ! with_link "${record[i]}" 1 15 || ! with_link "${send[i]}" 1 5; then
            fault "no link between ${send[i]} and ${record[i]}$([ ! -f "$state_dir/close_link" ] ||
                echo ", which was cut and could not be closed again")"
            return 1
        fi
    done
}

# start_clocks PORT...: reads their clocks once a second into $dir/clocks.txt.
start_clocks() {
    readings='' last_reading='' read_at=$SECONDS
    spawn clocks "$dir/clocks.txt" "$dir/clocks.err" clocks "$@"
    clocks_pid=$child
    readings=$dir/clocks.txt
}

stop_clocks() {
    readings=
    signal_child TERM "$clocks_pid"
    wait_child "$clocks_pid" 5
}

# sender_good: every sending clock is at TAI, by a reading made now: only then may txs start.
sender_good() {
    local port offset
    for port in "${send[@]}"; do
        read -r _ _ offset _ <<<"$(clocks -n 1 "$port" 2>>"$log_dir/tools.log")"
        if [[ $offset =~ ^-?[0-9]+$ ]]; then
            offset=$((offset - tai * 1000000000))
            [ "${offset#-}" -gt 1000000 ] || continue
        fi
        fault "the clock of $port is not at TAI (${offset:-no reading})"
        return 1
    done
}

# start_recorder I [CONFIG]: the recorder of cable I, as the calling user with its two rights; waits
# until its file is no longer empty and notes how long that took.
start_recorder() {
    local port=${record[$1]} began now
    began=$(date +%s%N)
    spawn recorder "$dir/$port.out" "$dir/$port.err" "${as_user[@]}" \
        "$here/bin/softes664-capture-agent" --interface "$port" --config "${2:-$conf}" \
        --output "$dir/$port.pcapng" --mode adapter
    rec_pid[$1]=$child
    until [ -s "$dir/$port.pcapng" ]; do
        now=$(date +%s%N)
        if gone "${rec_pid[$1]}" || [ $((now - began)) -gt 15000000000 ]; then
            fault "the recorder of $port did not start: $(tail -n 1 "$dir/$port.err")"
            return 1
        fi
        tick
        sleep 0.05
    done
    echo "$((($(date +%s%N) - began) / 1000000))" >"$dir/$port.start_ms"
    grep '^Cap' "$proc/$child/status" >"$dir/$port.rights" 2>/dev/null
    return 0
}

# stop_recorder I [CARRIER]: stops the recorder of cable I and waits for its end; `rec_status` gets
# its exit status, `rec_stop` the TAI time of the signal. The link must be CARRIER (1) then.
stop_recorder() {
    local port=${record[$1]} code=0
    [ "$(cat "$net/$port/carrier" 2>/dev/null)" == "${2:-1}" ] ||
        fault "the link of $port was not as it has to be at the stop"
    rec_stop[$1]=$(tai_now)
    signal_child INT "${rec_pid[$1]}"
    wait_child "${rec_pid[$1]}" 40 || code=$?
    rec_status[$1]=$code
    echo "$code" >"$dir/$port.status"
}

tai_now() { echo $(($(date +%s%N) + tai * 1000000000)); }

# schedule ID I: the schedule file of cable I: the first is network A.
schedule() {
    local net_letter=A
    [ "$2" -eq 0 ] || net_letter=B
    echo "$schedules/$1/$1.$net_letter.sch"
}

# play LABEL ID I...: sends schedule ID out of the cables I, all with one start time: 2 s ahead and
# more for a long file, which txs reads first, up to a 128 ms boundary of TAI.
play() {
    local label=$1 id=$2 i t0 step=128000000 lead file
    shift 2
    sender_good || return 1
    lead=$((2 + $(wc -c <"$(schedule "$id" 0)") / 50000000))
    t0=$((($(tai_now) + lead * 1000000000 + step - 1) / step * step))
    for i in "$@"; do
        file=$dir/${send[i]}.$label
        spawn txs "$file.txs.out" "$file.txs.err" \
            txs "${send[i]}" "$(schedule "$id" "$i")" "$t0" "$file.txs.log"
        txs_pid[i]=$child
    done
}

# played LABEL ID I...: waits until that is sent. `txs` ends with 0 also when frames were late, so
# its counts are looked at; a frame late or dropped sets `sender_late`, for the run is then no test
# of the card.
played() {
    local label=$1 id=$2 i code line file
    shift 2
    for i in "$@"; do
        code=0 file=$dir/${send[i]}.$label
        wait_child "${txs_pid[i]}" $(($(schedule_time "$id") + 60)) || code=$?
        line=$(grep '^txs ' "$file.txs.out")
        [ "$code" -ne 0 ] || is_clean "$line" || code=1
        if [ "$code" -ne 0 ]; then
            sender_late=1
            fault "the sender ${send[i]}: ${line:-$(tail -n 1 "$file.txs.err")}"
        fi
    done
}

# is_clean LINE: every frame was handed over, none late, dropped or refused.
is_clean() {
    local form='^txs [^ ]+: frames=([0-9]+) sent=([0-9]+) send_errors=0 late=0 '
    form="${form}dropped_missed=0 dropped_invalid=0 .* own_fcs_unsupported=0\$"
    [[ $1 =~ $form ]] && [ "${BASH_REMATCH[1]}" -gt 0 ] &&
        [ "${BASH_REMATCH[1]}" == "${BASH_REMATCH[2]}" ]
}

# sent I LABEL ID: sets `sent_args`, the arguments of card_check for what was sent; add_sent adds.
sent() {
    sent_args=()
    add_sent "$@"
}
add_sent() { sent_args+=(--sent "$(schedule "$3" "$1")" "$dir/${send[$1]}.$2.txs.log"); }

# with_clocks I: adds the comparison of the times to `sent_args`.
with_clocks() {
    sent_args+=(--clocks "$dir/clocks.txt" --tx-clock "${send[$1]}" --rx-clock "${record[$1]}")
}

# figure FILE KEY: the value of KEY in an output of card_check.
figure() { sed -n "s/^$2 //p" "$1" | head -n 1; }

# judge I ARGS...: compares the recording of cable I with `sent_args`; ARGS are further arguments of
# card_check. The recorder must have been silent when it was to end with 0.
judge() {
    local port=${record[$1]} status=${rec_status[$1]} out
    shift
    out=$dir/$port.check
    log_command card_check run --recording "$dir/$port.pcapng" --status "$status" \
        --config "$conf" "${sent_args[@]}" "$@"
    if ! card_check run --recording "$dir/$port.pcapng" --status "$status" --config "$conf" \
        "${sent_args[@]}" "$@" >"$out" 2>&1; then
        fault "$port: $(grep -m 1 -E '^(fail|card_check:)' "$out")"
    fi
    if [[ " $* " != *" --want-status 1 "* ]] && [ -s "$dir/$port.err" ]; then
        fault "the recorder of $port said: $(tail -n 1 "$dir/$port.err")"
    fi
    tell "$(figures "$port" "$out")"
}

# link_went I: `went_now` gets how often the link of cable I has gone, as the kernel counts it for
# its recording port: what a recording has to have is never taken from the recording.
link_went() {
    read -r went_now 2>/dev/null <"$net/${record[$1]}/carrier_down_count" &&
        [[ $went_now =~ ^[0-9]+$ ]] && return 0
    fault "the losses of the link of ${record[$1]} cannot be read"
    return 1
}

# count_from: the losses of the links count from now on: every recorder runs, and no link is there.
count_from() {
    local i
    for i in "${!record[@]}"; do
        link_went "$i" || return 1
        went[i]=$went_now
    done
}

# count_to: `lost` gets for every cable the arguments of card_check for the losses since count_from.
# A link that comes up may bounce; the frames are sent when it stands, so the first one has the mark
# with all these losses.
count_to() {
    local i n
    for i in "${!record[@]}"; do
        link_went "$i" || return 1
        n=$((went_now - went[i]))
        lost[i]="--losses $n"
        [ "$n" -eq 0 ] || lost[i]="--losses $n --mark 1"
    done
}

# links_gone: waits until the recording ports have no link, the sending ones being off. One that
# keeps it has another cable: the frames show that.
links_gone() {
    local port
    for port in "${record[@]}"; do with_link "$port" 0 5 || true; done
}

# figures PORT FILE: one line of what card_check found.
figures() {
    echo "$1: $(figure "$2" frames_matched) of $(figure "$2" frames_sent) frames," \
        "largest stamp error $(figure "$2" stamp_acc_ns || true) ns" \
        "(median $(figure "$2" difference_median_ns), spread $(figure "$2" spread_ns)," \
        "readings $(figure "$2" reading_error_ns)), dropped $(figure "$2" card_drops)" \
        "and $(figure "$2" socket_drops), link losses $(figure "$2" link_losses)"
}

# table_run ID: schedule ID over every cable at once, recorded and compared, times included.
table_run() {
    local i
    at_speed "$(schedule_speed "$1")" && links || return 1
    start_clocks "${send[@]}" "${record[@]}"
    for i in "${!send[@]}"; do start_recorder "$i" || return 1; done
    links || return 1
    play run "$1" "${!send[@]}" || return 1
    played run "$1" "${!send[@]}"
    for i in "${!send[@]}"; do stop_recorder "$i"; done
    # A reading after the last frame is needed: txs waited 1 s for its stamps, the recorder ended.
    pause 1
    stop_clocks
    for i in "${!send[@]}"; do
        sent "$i" run "$1"
        with_clocks "$i"
        judge "$i"
    done
    [ -z "$reason" ]
}

# probe: the first run of a state shows whether every cable is where the state wants it. The
# recorders start with the sending ports off, so without a link and with the card's settings as
# after power-on: the first one restarts its port, which no clock follows then. The state of the
# single cases has its cold start here.
probe() {
    local i port
    if ! sender_off; then return 1; fi
    for port in "${send[@]}"; do run ip link set dev "$port" down; done
    for port in "${record[@]}"; do
        fix_speed "$port" 100 || return 1
        [ -z "$single" ] || cold "$port" || return 1
    done
    speed=100
    links_gone
    for i in "${!send[@]}"; do start_recorder "$i" || return 1; done
    count_from || return 1
    sender_on 100
    if ! links; then
        cable="there is $reason: put that cable in"
        return 1
    fi
    start_clocks "${send[@]}" "${record[@]}"
    play run CC-S "${!send[@]}" || return 1
    played run CC-S "${!send[@]}"
    for i in "${!send[@]}"; do stop_recorder "$i"; done
    count_to || return 1
    pause 1
    stop_clocks
    for i in "${!send[@]}"; do
        port=${record[i]}
        sent "$i" run CC-S
        with_clocks "$i"
        # shellcheck disable=SC2086 # several arguments
        judge "$i" ${lost[i]}
        if [ "$(figure "$dir/$port.check" frames_recorded)" == 0 ]; then
            cable="no frame arrived at $port: the cable of ${send[i]} is not in it"
        elif [ "$(figure "$dir/$port.check" frames_matched)" == 0 ]; then
            cable="other frames than those of ${send[i]} arrived at $port: the cables are mixed up"
        fi
        tell "$port: its file began after $(cat "$dir/$port.start_ms") ms"
    done
    [ -z "$reason" ]
}

# cold PORT: the settings of the card that the recorder has to change, as after power-on; the first
# time they still are, later they are made so.
cold() {
    local most now
    # The second block of `ethtool -l` is the current one.
    most=$(ethtool -l "$1" | awk '$1 == "Combined:" { print $2; exit }')
    now=$(ethtool -l "$1" | awk '$1 == "Combined:" { v = $2 } END { print v }')
    ethtool -l "$1" >"$dir/$1.before.txt" 2>&1
    ethtool -k "$1" >>"$dir/$1.before.txt" 2>&1
    if [ "$now" != 1 ]; then
        tell "$1: $now queues, as after power-on"
        return 0
    fi
    tell "$1 has recorded before: its settings are made as after power-on"
    if ! run ethtool -L "$1" combined "$most" || ! run ethtool -K "$1" gro on rxvlan on; then
        fault "the settings of $1 cannot be made as after power-on"
        return 1
    fi
}
