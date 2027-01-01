# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Jobs of tools/test-card-check.sh: every state, `conf`, `rate` and `first` to the end, and what
# ends or repeats `first`.
# shellcheck shell=bash disable=SC2016,SC2034,SC2154 # sourced by job.sh; conditions of `check`

# takes FILE: the real card_check takes every command line in FILE. Its files are gone, which is no
# wrong use.
takes() {
    local args said
    while read -ra args; do
        said=$("$SCOPE_TEST_EXAMPLES/card_check" "${args[@]}" 2>&1) || true
        [[ $said != *usage* ]] || { echo "refused: ${args[*]}: $said" >&2 && return 1; }
    done < <(sort -u "$1")
    [ -n "$said" ]
}

job_states() {
    new_world
    card_check 1
    check "state 1: passed" eval '[ "$status" -eq 0 ]'
    check "state 1: the first line says how long" eval \
        '[[ $(first) == "State 1: this takes about 1 h "* ]]'
    check "state 1: the last line says what comes next" last_is \
        "State 1 PASSED. Now move the cable of tx1 from cap1 to cap2. Then: ./card-check.sh 2"
    check "state 1: everything as before, no violation" put_back
    check "state 1: no other port touched" not_logged ' (eth0|cap2)( |$)'
    check "state 1: the password first, then the reservation" eval \
        '[ "$(head -n 1 "$world/log")" == "sudo -v" ] &&
            [ "$(grep -c "^reserve" "$world/log")" -eq 1 ]'
    two='=-all,\+net_raw,\+net_admin'
    as_user='^setpriv --reuid 1000 --regid 1000 --groups 1000,20 --no-new-privs'
    check "state 1: the recorder has its two rights and no more" logged \
        "$as_user --inh-caps$two --ambient-caps$two --bounding-set$two "
    check "state 1: the first recorder starts before a clock is steered" eval \
        '[ "$(grep -nm 1 "^recorder begins" "$world/log" | cut -d: -f1)" -lt \
            "$(grep -nm 1 "^phc2sys" "$world/log" | cut -d: -f1)" ]'
    check "state 1: transmit stamps on before the first frames" eval \
        '[ "$(grep -nm 1 "^hwstamp_ctl -i tx0 -t 1" "$world/log" | cut -d: -f1)" -lt \
            "$(grep -nm 1 "^txs tx0" "$world/log" | cut -d: -f1)" ]'
    check "state 1: the time service is started again after the last recorder" eval \
        '[ "$(grep -n "^recorder ends" "$world/log" | tail -n 1 | cut -d: -f1)" -lt \
            "$(grep -n "^systemctl start systemd-timesyncd" "$world/log" |
                tail -n 1 | cut -d: -f1)" ]'
    check "state 1: the free port was changed twenty times" eval \
        '[ "$(grep -cE "^ethtool -s cap3 speed (10|100) duplex" "$world/log")" -eq 20 ]'
    line="card=8086:1521 mode=adapter stamp_acc_ns=812 timebase_ppb=1500 "
    line="${line}evidence=engineering/$(date +%Y%m%d)-i350"
    check "state 1: the line of the card, one for both ports" eval \
        '[ "$(cat "$world/data/state-1/line/state.conf")" == "$line" ]'
    check "state 1: the summary has every step and its result" eval \
        '[ "$(grep -c "^  passed$" "$world/data/state-1/summary.txt")" -eq 13 ]'
    check "state 1: the logs of the sender stay, but for those of the long run" eval \
        '[ -s "$world/data/state-1/CC-100/tx0.run.txs.log" ] && [ -z "$(large state-1)" ] &&
            summed state-1/CC-LONG tx0.run.txs.log cap0.pcapng &&
            [ -z "$(find "$world/data/state-1/CC-LONG" -name "*.txs.log")" ]'
    cp "$world/checks" "$tmp/checks"
    cp -R "$world/data" "$tmp/data"
    echo 0 >"$world/gen-seconds"
    card_check 1
    check "state 1 once more: only the probe is made, and its time said" eval \
        '[ "$status" -eq 0 ] && [[ $(first) == "State 1: this takes about 1 min;"* ]] && put_back'
    check "state 1 once more: the schedule of the long run is not made again" eval \
        'logged "^gen_scenario CC-S" && not_logged "^gen_scenario CC-LONG"'

    new_world "tx0 cap0 tx1 cap2"
    rm -r "$world/data" && cp -R "$tmp/data" "$world/data"
    # The repeats are worse than the runs once.
    echo "/line/0/CC-100/ 3990" >"$world/errors"
    card_check 2
    check "state 2: a repeat above the line raises it, the next is within" eval \
        '[ "$status" -eq 0 ] && put_back &&
            [ "$(grep -c "stamp_acc_ns=3990" "$world/data/state-2/line/state.conf")" -eq 2 ] &&
            [ -d "$world/data/state-2/line/1/CC-10" ] && [ ! -d "$world/data/state-2/line/2" ]'
    rm -r "$tmp/data" && cp -R "$world/data" "$tmp/data"
    status=0
    "$here/card-check.sh" --data "$world/data" conf "$tmp/conf" >"$out" || status=$?
    check "conf with a state missing: exit 1, says so" eval \
        '[ "$status" -eq 1 ] && last_is "*NOT whole: state 3 has not passed."'
    new_world "tx0 tx1"
    rm -r "$world/data" && cp -R "$tmp/data" "$world/data"
    card_check 3
    check "state 3: one cable, between two sending cards" eval \
        '[ "$status" -eq 0 ] && last_is "State 3 PASSED. Done: *" && put_back &&
            not_logged " cap[0-9]"'
    status=0
    "$here/card-check.sh" --data "$world/data" conf "$tmp/conf" >"$out" || status=$?
    check "conf: a line per card, the worst value of the model that was in two states" eval \
        '[ "$status" -eq 0 ] && [ "$(wc -l <"$tmp/conf")" -eq 3 ] &&
            [ "$(sort -u "$tmp/conf" | wc -l)" -eq 3 ] &&
            grep -q "^card=8086:1521 mode=adapter stamp_acc_ns=3990 " "$tmp/conf" &&
            last_is "Done: *"'
    check "the real card_check takes every command line" takes "$tmp/checks"
}

job_rate() {
    new_world
    rm -r "$world/data"
    card_check rate 3
    check "rate: passed, its time in the first line" eval \
        '[ "$status" -eq 0 ] && [[ $(first) == *"this takes 3 h 15 min;"* ]] &&
            last_is "The rate of the clocks is measured. Next: ./card-check.sh 1" && put_back'
    check "rate: a line per port, the log of the time service in its form" eval \
        '[ "$(wc -l <"$world/data/rate/result")" -eq 5 ] &&
            [ "$(grep -cE "^[0-9]{19} 1 -1068000$" "$world/data/rate/ntp.txt")" -eq 6 ]'
    check "rate: no link and no speed changed, the time service left alone" not_logged \
        '^(ethtool -s|systemctl st|phc2sys|txs )'
    check "rate: the real card_check takes its command line" takes "$world/checks"
}

# The user's locale writes numbers with a comma, and sudo gives the root part one too.
job_comma() {
    local name service wanted whole=1
    name=$(comma_locale)
    new_world "tx0 tx1"
    echo "${name:-de_DE.UTF-8}" >"$world/locale"
    LC_ALL=$(cat "$world/locale") card_check 3
    check "a locale with a comma, state 3: every program runs in the C locale, passed, put back" \
        eval '[ "$status" -eq 0 ] && put_back'
    if [ -z "$name" ]; then
        echo "skipped: numbers in a locale with a comma (locale -a has none)"
        return 0
    fi
    while read -r service wanted; do
        new_world
        rm -r "$world/data"
        echo "$service" >"$world/service"
        echo "$name" >"$world/locale"
        LC_ALL=$name SCOPE_TEST_MINUTES=1 card_check rate 3
        # A line each minute, the first at the start.
        [ "$status" -eq 0 ] && [ ! -s "$world/violations" ] &&
            [ "$(grep -cE "^[0-9]{19} 1 $wanted\$" "$world/data/rate/ntp.txt")" -eq 2 ] ||
            { whole='' && cat "$out" "$world/violations" "$world/data/rate/ntp.txt"; }
    done <<<"systemd-timesyncd -1068000
chrony -1068"
    check "a locale with a comma, rate: the offsets of both time services are whole" [ -n "$whole" ]
}

job_first() {
    local folder=$world/data/state-1
    # Nothing happens in the rate here: a short one.
    export SCOPE_TEST_MINUTES=1
    fresh_first
    echo 3 >"$world/sudo-lasts"
    echo 1.5 >"$world/gen-seconds"
    card_check first
    check "first: both parts pass, everything as before" eval '[ "$status" -eq 0 ] && put_back'
    check "first: the time of both parts in the first line" eval '[[ $(first) == *"4 h 30 min"* ]]'
    check "first: a line for each part, then only the cable to move" eval \
        'says "^The rate of the clocks PASSED" && says "^State 1 PASSED" &&
            never_said "card-check.sh 1$" &&
            last_is "Now move the cable of tx1 from cap1 to cap2. Then: ./card-check.sh 2"'
    check "first: one password, one root part, one reservation" eval \
        '[ "$(wc -l <"$world/passwords")" -eq 1 ] && [ "$(times_logged "^sudo bash")" -eq 1 ] &&
            [ "$(times_logged "^reserve")" -eq 1 ]'
    check "first: the cables are looked at before the rate, and again after it" eval \
        '[ "$(place "^txs tx1")" -lt "$(place "$rate_clocks")" ] &&
            [ -f "$folder/probe.1/passed" ] && [ -f "$folder/probe/passed" ]'
    check "first: the time service runs again before the rate" eval \
        '[ "$(place "^systemctl start")" -lt "$(place "$rate_clocks")" ]'
    rm "$world/sudo-lasts" "$world/gen-seconds"
    : >"$world/log"
    files=$(listing)
    card_check first
    check "first, both passed before: says so, no password, nothing touched" eval \
        '[ "$status" -eq 0 ] && says "passed already" && last_is "*./card-check.sh 2" &&
            nothing_changed && [ "$(listing)" == "$files" ]'

    conf_now
    check "conf: the rate that was measured" grep -q "timebase_ppb=1234 " "$tmp/conf"
    echo 2345 >"$world/rate-ppb"
    echo 4 >"$world/rate-hours"
    card_check first 4
    check "first with more hours than were measured: the rate, then the line alone" eval \
        '[ "$status" -eq 0 ] && put_back && [[ $(first) == *"4 h 33 min"* ]] &&
            [ -d "$world/data/rate.1" ] && [ -d "$folder/line.1" ] && [ ! -e "$folder/CC-100.1" ] &&
            [ ! -e "$folder/CC-LONG.1" ] &&
            grep -q "timebase_ppb=2345 " "$folder/line/state.conf"'
    sed 's/ 2345 / 3456 /' "$world/data/rate/result" >"$world/r"
    mv "$world/r" "$world/data/rate/result"
    conf_now
    check "conf after another rate: no line that was made with the old one, says what to do" eval \
        '[ "$status" -eq 1 ] && says "measured again.*: 1" && [ ! -e "$tmp/conf" ]'
    card_check 1
    check "a state after another rate: the probe and the line alone" eval \
        '[ "$status" -eq 0 ] && put_back &&
            [[ $(first) == "State 1: this takes about 13 min;"* ]] &&
            [ -d "$folder/line.2" ] && [ ! -e "$folder/CC-10.1" ] &&
            grep -q "timebase_ppb=3456 " "$folder/line/state.conf"'
}

job_first_again() {
    local folder=$world/data/state-1 old
    only nothing
    : >"$folder/passed"
    old=$(cat "$world/data/rate/result")
    start --again first
    wait_log "$rate_clocks" 2
    signal_to root TERM
    finish
    check "--again first: all is to be made" eval '[[ $(first) == *"4 h 30 min"* ]]'
    check "TERM in the rate: both parts end, put back" eval \
        '[ "$status" -eq 1 ] && put_back &&
            says "^The rate of the clocks FAILED: ended by SIGTERM" &&
            says "^State 1 was not made"'
    check "TERM in the rate: the old rate and the old results of the state count as before" eval \
        '[ "$(cat "$world/data/rate/result")" == "$old" ] && [ -f "$folder/CC-100/passed" ] &&
            [ -f "$folder/passed" ] && [ -f "$folder.2/probe/passed" ] &&
            last_is "Now move the cable*"'
    : >"$world/log"
    export SCOPE_TEST_MINUTES=1
    card_check --again first
    check "--again first to the end: rate and state are new, the old ones beside them" eval \
        '[ "$status" -eq 0 ] && put_back && [ "$(times_logged "^txs tx1")" -gt 6 ] &&
            [ "$(cat "$world/data/rate/result")" != "$old" ] &&
            [ "$(cat "$world/data/rate.1/result")" == "$old" ] &&
            [ -s "$folder/CC-100/cap0.check" ] && [ -d "$folder.1/line" ]'
}

job_first_rate_fails() {
    local folder=$world/data/state-1
    # Nothing happens in the rate here: a short one.
    export SCOPE_TEST_MINUTES=1
    fresh_first
    : >"$world/rate-fails"
    : >"$world/clock-readable"
    card_check first
    check "first, the rate fails: the runs of state 1 are made and pass, exit 1" eval \
        '[ "$status" -eq 1 ] && put_back &&
            says "^The rate of the clocks FAILED: .*2 hours count" &&
            says "^State 1 is NOT passed: .*rate" && [ -f "$folder/CC-LONG/passed" ] &&
            [ -f "$folder/refusals/passed" ] && last_is "*Leave the cables*about 3 h 33 min."'
    check "first, the rate fails: no line, the runs marked as made with a provisional value" eval \
        '[ ! -e "$folder/line" ] && [ ! -e "$folder/passed" ] &&
            grep -q "timebase_ppb=100000 evidence=PROVISIONAL/" "$folder/first.conf" &&
            grep -q PROVISIONAL "$folder/CC-100/result.txt" &&
            grep -q "clocks: NOT MEASURED" "$folder/summary.txt"'
    check "a case that this machine does not allow is noted" \
        grep -q "NOTE: case not made: every user may read" "$folder/refusals/result.txt"
    conf_now
    check "conf takes nothing from it" eval '[ "$status" -eq 1 ] && [ ! -e "$tmp/conf" ]'
    rm "$world/rate-fails"
    card_check first
    check "first again: the rate, the probe and the line, nothing else" eval \
        '[ "$status" -eq 0 ] && put_back && [[ $(first) == *"3 h 33 min"* ]] &&
            [ ! -e "$folder/CC-100.1" ] && [ ! -e "$folder/CC-LONG.1" ] &&
            [ ! -e "$folder/refusals.1" ] && last_is "Now move the cable*" &&
            grep -q "timebase_ppb=1234 evidence=engineering/" "$folder/line/state.conf"'
}

job_first_run_fails() {
    local folder=$world/data/state-1
    # Nothing happens in the rate here: a short one.
    export SCOPE_TEST_MINUTES=1
    fresh_first
    echo "/CC-100/" >"$world/check-fails"
    card_check first
    check "first, a run of state 1 fails: the rate stands, exit 1" eval \
        '[ "$status" -eq 1 ] && put_back && says "^The rate of the clocks PASSED" &&
            says "^State 1 FAILED: CC-100 " && last_is "*Leave the cables*about 19 min."'
    rm "$world/check-fails"
    card_check first
    check "first again: no rate, what failed alone" eval \
        '[ "$status" -eq 0 ] && put_back && [ "$(times_logged "$rate_clocks")" -eq 2 ] &&
            [[ $(first) == *"19 min"* ]] && [ ! -e "$folder/CC-10.1" ] &&
            says "^The rate of the clocks PASSED"'
}

job_first_not_back() {
    fresh_first
    start first
    wait_log "$rate_clocks" 2
    echo '^ip link set dev cap2 arp off' >"$world/fails"
    finish
    check "first, not all put back after the rate: state 1 does not start" eval \
        '[ "$status" -eq 1 ] && says "^The rate of the clocks PASSED" &&
            says "^State 1 FAILED: not started, .*put back" &&
            last_is "*NOT everything was put back*restore" && no_process &&
            [ "$(times_logged "^recorder begins")" -eq 2 ]'
    rm "$world/fails"
    card_check restore
    check "restore after it" eval '[ "$status" -eq 0 ] && put_back'
}

job_first_unreserved() {
    local folder=$world/data/state-1
    fresh_first
    start first
    wait_log "$rate_clocks" 2
    rm "$world/reserved"
    finish
    check "the reservation lost in the rate: both parts end, put back" eval \
        '[ "$status" -eq 1 ] && says "^The rate of the clocks FAILED: the reservation" &&
            put_back &&
            says "^State 1 was not made" && [ ! -e "$folder/CC-100" ]'
}

job_first_between() {
    fresh_first
    echo 3 >"$world/slow-back"
    start first
    wait_log '^systemctl start'
    signal_to root INT
    finish
    check "INT while it puts back between two parts: both end, put back" eval \
        '[ "$status" -eq 1 ] && says "^The rate of the clocks FAILED: ended by SIGINT" &&
            put_back && not_logged "$rate_clocks"'
}

job_first_cable() {
    fresh_first "tx0 cap0 tx1 cap2"
    card_check first
    check "first with a wrong cable: ended before the rate, the cable named" eval \
        '[ "$status" -eq 1 ] && says "^State 1 FAILED at once: .*no link between tx1 and cap1" &&
            put_back && says "^The rate of the clocks was not measured" &&
            not_logged "$rate_clocks" && last_is "*Put that right*about 4 h 30 min."'
}
