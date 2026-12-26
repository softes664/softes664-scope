# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# The single cases of tools/card-check/root.sh: what the recorder does when it is stopped early,
# when the link goes, when something changes beside it, and what it refuses. Sourced, not run.
#
# The link is only ever taken from the second cable. The system clock follows the clock of the first
# sending port, and igb sets a card's clock back to UTC when its port is switched off, or when the
# link goes while a frame waits to be sent. So each case with a lost link goes in this order:
#   1. every txs has ended: no frame waits on either sending port;
#   2. the link goes: cut_link (link.sh), which changes no port. From here the clock of the second
#      sending port is not trusted;
#   3. link_back, then setup.sh join, which serves a port that was never switched off as well: the
#      link awaited, its clock set to TAI and looked at, its phc2sys started anew, settled;
#   4. the next txs starts only after sender_good has read both clocks at TAI.
# The first sending port is on, linked and without a waiting frame all the time. The case that
# restarts the second recording port takes the link from the second sending port from outside, with
# no frame waiting; it goes through step 3 all the same. case_other_port_lost alone switches the
# second sending port off (setup.sh cut), on purpose; its clock shows UTC then, and nothing follows
# it until step 3.
# shellcheck shell=bash disable=SC2034,SC2154 # sourced; variables of root.sh

second=1
loss_late='a loss of the link was found [0-9]+ ns after the read before, too late to mark it'

# begin_case: readings of the clock the system clock follows, and the recorder of the second cable.
begin_case() {
    at_speed 100 && links || return 1
    start_clocks "${send[0]}"
    start_recorder "$second" && links
}

# Stopped 5 s after the first frames, with frames arriving: every frame launched up to 1 s before
# the stop is there, and of the later ones the first without a gap.
case_busy_stop() {
    begin_case && play run CC-S "$second" || return 1
    pause 8
    stop_recorder "$second"
    played run CC-S "$second"
    sent "$second" run CC-S
    judge "$second" --until $((rec_stop[second] - 1000000000))
}

# gave_up CAUSE: whether the recorder of the second cable, which has ended, gave up with status 1
# and the line CAUSE, a regular expression.
gave_up() {
    local port=${record[second]} status=${rec_status[second]} line
    line=$(tail -n 1 "$dir/$port.err")
    tell "$port: status $status, ${line:-no word}"
    [ "$status" -ne 1 ] || ! grep -qE "aborted: $1\$" <<<"$line" || return 0
    fault "the recorder of $port ended with $status, ${line:-no word}; wanted: 1, $1"
    return 1
}

# Stopped while the link is cut: the recorder gives up, and for this cause alone.
case_link_down_stop() {
    prepare_cut && begin_case && play run CC-S "$second" || return 1
    played run CC-S "$second"
    cut_link || return 1
    stop_recorder "$second" 0
    gave_up 'the carrier is absent at the end read'
    link_back && setup join && [ -z "$reason" ] || return 1
    sent "$second" run CC-S
    judge "$second" --want-status 1
}

# The link cut and closed between two sendings: the recording goes on, and the first frame of the
# second has the mark with every loss that the kernel counted.
case_link_lost() {
    local port=${record[second]}
    prepare_cut && begin_case && play first CC-S "$second" || return 1
    played first CC-S "$second"
    cut_link && link_back && setup join && links || return 1
    if gone "${rec_pid[second]}"; then
        stop_recorder "$second"
        fault "the recorder of $port gave up at the lost link: $(tail -n 1 "$dir/$port.err")"
        return 1
    fi
    play second CC-S "$second" || return 1
    played second CC-S "$second"
    stop_recorder "$second"
    sent "$second" first CC-S
    add_sent "$second" second CC-S
    judge "$second" --losses "$losses" --mark 2
}

# The recorder of the second cable starts 5 s after the first and ends 5 s before it, frames on both
# cables all the time.
case_second_recorder() {
    local from
    at_speed 100 && links || return 1
    start_clocks "${send[0]}"
    start_recorder 0 && links && play run CC-S 0 1 || return 1
    pause 5
    start_recorder 1 || return 1
    from=$(tai_now)
    pause 3
    stop_recorder 1
    pause 5
    played run CC-S 0 1
    stop_recorder 0
    sent 0 run CC-S
    judge 0
    sent 1 run CC-S
    judge 1 --from "$from" --until $((rec_stop[1] - 1000000000))
}

# change_other: another speed for the port nobody uses, 10 and 100 Mb/s in turn; notes how long
# that took.
change_other() {
    local began
    other_speed=$((other_speed == 10 ? 100 : 10))
    began=$(date +%s%N)
    run ethtool -s "$other" speed "$other_speed" duplex full autoneg off ||
        fault "the speed of $other cannot be set"
    echo "$((($(date +%s%N) - began) / 1000)) us" >>"$dir/changes.txt"
}

case_other_port() {
    local i
    other_speed=100
    begin_case && play run CC-S "$second" || return 1
    for ((i = 0; i < 10; i++)); do
        pause 1
        change_other
    done
    played run CC-S "$second"
    stop_recorder "$second"
    sent "$second" run CC-S
    judge "$second"
}

# Ten recordings in which the rule is broken that nobody changes a port meanwhile: the link goes
# because the port at its other end, on this machine, is switched off, and another port is changed
# at that moment. Both may hold the recorder up, so each may end in two ways: it gives up, since it
# found the loss too late to mark it, or it goes on and marks that one loss rightly. Anything else
# fails. This says nothing before a loss that no port of this machine causes was marked.
case_other_port_lost() {
    local round top=$dir late=0 marked=0 before
    if ! step_passed "$folder" case-link-lost; then
        fault "not judged, since case-link-lost has not passed"
        return 1
    fi
    other_speed=100
    for round in 1 2 3 4 5 6 7 8 9 10; do
        dir=$top/$round before=$reason
        new_folder "$dir"
        one_other_port_lost || { dir=$top && return 1; }
        if [ "$reason" != "$before" ]; then
            # The first one that went wrong is named; all are counted.
            reason=${before:-"recording $round of 10: $reason"}
        elif [ "${rec_status[second]}" -eq 1 ]; then
            late=$((late + 1))
        else
            marked=$((marked + 1))
        fi
        stop_clocks
    done
    dir=$top
    tell "of 10 recordings $late gave up, having found the loss too late, $marked marked it\
 rightly, $((10 - late - marked)) ended otherwise"
    [ -z "$reason" ]
}

one_other_port_lost() {
    local port=${record[second]} cutting until carrier=1 code=0 a b owner
    begin_case && play first CC-S "$second" || return 1
    played first CC-S "$second"
    read -r a b owner <"$state_dir/sender"
    spawn setup "$dir/cut.out" "$dir/cut.err" bash "$here/sender/setup.sh" cut "$a" "$b" "$owner"
    cutting=$child
    # No process in this loop: the change has to come within milliseconds.
    until=$((SECONDS + 10))
    while [ "$carrier" != 0 ] && [ "$SECONDS" -lt "$until" ]; do
        heed
        read -r carrier 2>/dev/null <"$net/$port/carrier" || carrier=0
    done
    change_other
    wait_child "$cutting" 20 || code=$?
    [ "$code" -eq 0 ] || fault "setup.sh cut: $(tail -n 1 "$dir/cut.err")"
    [ "$carrier" == 0 ] || fault "the link of $port did not go"
    setup join && links || return 1
    if gone "${rec_pid[second]}"; then
        stop_recorder "$second"
        gave_up "$loss_late" || return 0
        sent "$second" first CC-S
        judge "$second" --want-status 1
    else
        play second CC-S "$second" || return 1
        played second CC-S "$second"
        stop_recorder "$second"
        sent "$second" first CC-S
        add_sent "$second" second CC-S
        judge "$second" --losses 1 --mark 2
    fi
}

# The ring of the recorded port changed under the recorder: it gives up by itself.
case_ring() {
    local port=${record[second]} ring code=0
    begin_case || return 1
    ring=$(ethtool -g "$port" | awk '$1 == "RX:" { v = $2 } END { print v }')
    if ! [[ $ring =~ ^[0-9]+$ ]]; then
        fault "the ring of $port cannot be read"
        return 1
    fi
    keep_first "ports/$port/ring" "$ring" || return 1
    run ethtool -G "$port" rx $((ring == 256 ? 512 : 256)) || fault "the ring cannot be changed"
    wait_child "${rec_pid[second]}" 20 || code=$?
    tell "$port: $(tail -n 1 "$dir/$port.err")"
    if [ "$code" -ne 1 ] ||
        ! grep -qE 'the clock of the card|restarted the port' "$dir/$port.err"; then
        fault "the recorder of $port ended with $code, not with 1 and the restart named"
    fi
    ring_back "$port" || fault "the ring of $port cannot be put back"
    setup join && links
    [ -z "$reason" ]
}

# refused NAME CAUSE INTERFACE CONFIG COMMAND...: the recorder, run by COMMAND (setpriv with its
# arguments), refuses with status 2 and a line that CAUSE matches, and leaves no new file.
refused() {
    local name=$1 cause=$2 port=$3 config_file=$4 code=0 before
    local out=$dir/$name.pcapng
    shift 4
    before=$(cat "$out" 2>/dev/null)
    spawn recorder "$dir/$name.out" "$dir/$name.err" "$@" "$here/bin/softes664-capture-agent" \
        --interface "$port" --config "$config_file" --output "$out" --mode adapter
    wait_child "$child" 15 || code=$?
    tell "$name: status $code, $(tail -n 1 "$dir/$name.err")"
    if [ "$code" -ne 2 ] || ! grep -qE "refused: .*($cause)" "$dir/$name.err"; then
        fault "$name: status $code, not a refusal that names its cause"
    fi
    [ "$(cat "$out" 2>/dev/null)" == "$before" ] || fault "$name: the file at --output changed"
    [ -n "$before" ] || [ ! -e "$out" ] || fault "$name: a file was left"
}

# The refusals, made with the sender off: one of them switches the recording port off, and no clock
# may follow another then. No permission of the machine is changed: the recorder itself is started
# with fewer rights.
refusals() {
    local port=${record[second]} user=(setpriv --reuid "$uid" --regid "$gid" --no-new-privs)
    local clock
    sender_off || return 1
    sed 's/^card=[^ ]*/card=ffff:ffff/' "$conf" >"$dir/other-card.conf"
    refused no-line 'no line of card' "$port" "$dir/other-card.conf" "${as_user[@]}"
    refused lo 'lo ' lo "$conf" "${as_user[@]}"
    echo "an old file" >"$dir/exists.pcapng"
    refused exists 'exists already' "$port" "$conf" "${as_user[@]}"
    refused no-capabilities 'Operation not permitted' "$port" "$conf" "${user[@]}" \
        --groups "$groups" --inh-caps=-all --ambient-caps=-all --bounding-set=-all
    clock=$(clock_device "$port")
    if "${user[@]}" --clear-groups --inh-caps=-all test -r "$clock"; then
        note "case not made: every user may read $clock"
    else
        refused no-clock 'Permission denied' "$port" "$conf" \
            "${user[@]}" --clear-groups "${rights[@]}"
    fi
    run ip link set dev "$port" down || fault "$port cannot be switched off"
    refused down 'is not up' "$port" "$conf" "${as_user[@]}"
    run ip link set dev "$port" up || fault "$port cannot be switched on"
    [ -z "$reason" ]
}
