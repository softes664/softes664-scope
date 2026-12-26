# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Jobs of tools/test-card-check.sh: a sending port that has recorded before, so that it has one
# queue, GRO and rxvlan off; and one that cannot get the two transmit queues it needs.
# shellcheck shell=bash disable=SC2016,SC2034,SC2154 # sourced by job.sh; conditions of `check`

# recorded PORT: the port as a recording leaves it.
recorded() {
    echo 1 >"$world/queues/$1"
    echo "off off" >"$world/offloads/$1"
}
# as_powered_on PORT: the port has its queues and its receive offloads.
as_powered_on() {
    [ "$(cat "$world/queues/$1" "$world/offloads/$1" | tr '\n' ' ')" == "4 on on " ]
}
# queues_told PORT FILE: FILE has the values of PORT before and after, once.
queues_told() {
    [ "$(grep -cE "queues of $1: 1 \(GRO off, rxvlan off\).* 4 \(GRO on, rxvlan on\)" "$2")" -eq 1 ]
}
# before_clocks PORT: its queues came once, before its clock was set to TAI or any was followed.
before_clocks() {
    [ "$(times_logged "^ethtool -L $1 combined 4\$")" -eq 1 ] &&
        in_order "^ethtool -L $1 " "^phc_ctl $1 freq 0 set adj" "^phc2sys" &&
        [ "$(place "^ethtool -L $1 ")" -lt "$(place "^phc2sys")" ]
}

job_sends_state() {
    local summary=$world/data/state-2/summary.txt
    new_world "tx0 tx1"
    card_check 3
    [ "$status $(cat "$world/queues/tx1")" == "0 1" ] || give_up "tx1 has not recorded"
    echo "tx0 cap0 tx1 cap2" >"$world/cables"
    : >"$world/log"
    before=$(snapshot)
    card_check 2
    check "state 2 after state 3, whose recording port sends now: passed, put back" eval \
        '[ "$status" -eq 0 ] && put_back'
    check "state 2 after state 3: its queues and offloads come back once, and stay" eval \
        '[ "$(times_logged "^ethtool -[LK] tx1 ")" -eq 2 ] && as_powered_on tx1'
    check "state 2 after state 3: its queues before any clock" before_clocks tx1
    check "state 2 after state 3: the sending port that has its queues is not touched" \
        not_logged '^ethtool -[LK] tx0 '
    check "state 2 after state 3: the summary has the values before and after" \
        queues_told tx1 "$summary"
    check "the summary asks no program for what it does not have" \
        eval '[ -s "$summary" ] && ! grep -E "refused|^recorder *$" "$summary" >&2'
}

job_sends_first() {
    # Nothing happens in the rate here: a short one.
    export SCOPE_TEST_MINUTES=1
    fresh_first
    recorded tx0
    recorded tx1
    card_check first
    check "first, both sending ports have recorded: rate, state 1 and its cases pass, put back" \
        eval '[ "$status" -eq 0 ] && put_back && before_clocks tx0 && before_clocks tx1'
    check "first: they have their queues before the rate begins, and are not touched again" eval \
        'as_powered_on tx0 && as_powered_on tx1 &&
            [ "$(place "^ethtool -L tx1 ")" -lt "$(place "$rate_clocks")" ]'
}

job_sends_agent() {
    new_world
    recorded tx1
    card_check agent
    check "agent, a sending port has recorded: passed, put back" eval \
        '[ "$status" -eq 0 ] && put_back && before_clocks tx1 && as_powered_on tx1 &&
            queues_told tx1 "$world/data/agent/summary.txt"'
}

job_sends_ended() {
    new_world "tx0 tx1"
    recorded tx0
    echo "/CC-100/" >"$world/check-fails"
    card_check 3
    check "state 3 fails, its sending port had recorded: put back but for the queues, said" eval \
        '[ "$status" -eq 1 ] && last_is "State 3 FAILED: CC-100 *" && put_back &&
            as_powered_on tx0 && says "queues of tx0: .*stays"'
    new_world "tx0 tx1"
    recorded tx0
    echo 30 >"$world/txs-seconds"
    start 3
    wait_log '^txs tx0'
    kill -INT -- "-$job"
    finish
    check "Ctrl-C while a port sends that had recorded: put back but for the queues" eval \
        '[ "$status" -eq 1 ] && put_back && as_powered_on tx0'
}

job_no_queues() {
    local what port
    for what in 1 2 3 agent first; do
        port=tx1
        [ "$what" != 3 ] || port=tx0
        if [ "$what" == first ]; then fresh_first; else new_world; fi
        recorded "$port"
        echo "$port" >"$world/one-queue"
        refused "$what, a sending port whose card has one queue" \
            "port $port has 1 transmit queue and needs 2 to send: its card has no more" "$what"
    done
    fresh_first
    echo '^ethtool -l tx1' >"$world/fails"
    refused "first, a sending port whose queues cannot be read" "port tx1 has an unknown number" \
        first
}

job_queues_refused() {
    fresh_first
    recorded tx1
    echo '^ethtool -L tx1' >"$world/fails"
    card_check first
    check "first, ethtool refuses the queues: ended before the rate, the port named, put back" \
        eval '[ "$status" -eq 1 ] && put_back && not_logged "$rate_clocks" &&
            not_logged "^(txs tx|phc2sys)" &&
            says "^State 1 .*port tx1 has 1 transmit queue and needs 2 to send: ethtool -L "'
    new_world "tx0 tx1"
    recorded tx0
    : >"$world/queues-stay"
    card_check 3
    check "3, still one queue after ethtool: ended at once, the port named, put back" eval \
        '[ "$status" -eq 1 ] && put_back && not_logged "^(txs tx|phc2sys)" &&
            last_is "FAILED: *port tx0 has 1 transmit queue and needs 2 to send: *still*" &&
            [ ! -d "$world/data/state-3/CC-100" ]'
}
