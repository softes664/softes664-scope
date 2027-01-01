# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Jobs of tools/test-card-check.sh: the folder of the results, what is removed of them, which are
# put aside and which come back, which figures make the line of a state, what a rate has to have
# been measured with.
# shellcheck shell=bash disable=SC2016,SC2034,SC2154 # sourced by job.sh; conditions of `check`

job_folder() {
    local name
    for name in "of others" "with a link"; do
        new_world
        rm -r "$world/data"
        mkdir -p "$world/data" "$tmp/elsewhere"
        if [ "$name" == "of others" ]; then
            echo "not ours" >"$world/data/notes"
        else
            : >"$world/data/.card-check"
            ln -s "$tmp/elsewhere" "$world/data/logs"
        fi
        files=$(find "$world/data" "$tmp/elsewhere")
        refused "a folder $name for the results" "$world/data" restore
        check "a folder $name for the results: nothing is put into it" eval \
            '[ "$(find "$world/data" "$tmp/elsewhere")" == "$files" ]'
    done
    # As earlier versions left it.
    new_world
    rm "$world/data/.card-check"
    mkdir -p "$world/data/logs/c20260102-030405-6"
    echo "2026-01-02 03:04:05 state 1" >"$world/data/logs/c20260102-030405-6/commands.txt"
    card_check restore
    check "a folder of results without the mark of the check: taken, and marked" eval \
        '[ "$status" -eq 0 ] && [ -f "$world/data/.card-check" ]'
}

job_shared_folder() {
    new_world
    group_of_user people
    chmod 775 "$world/data"
    refused "a folder of the results in which a group may write" "others may write in *data, *" \
        restore
    group_of_user tester
    card_check restore
    check "a folder of the results in which the user's own group may write: taken" \
        [ "$status" -eq 0 ]
    mkdir "$world/shared"
    mv "$world/data" "$world/shared/data"
    chmod 755 "$world/shared/data" && chmod 777 "$world/shared"
    results=$world/shared/data
    : >"$world/log"
    refused "a folder of the results in one that is everybody's" "others may write in *shared, *" \
        restore
    chmod 1777 "$world/shared"
    card_check restore
    check "a folder of the results in one like /tmp: taken" [ "$status" -eq 0 ]
    rm -r "$world/shared/data"
    chmod 777 "$world/shared"
    : >"$world/log"
    refused "a new folder of the results in one that is everybody's" \
        "others may write in *shared, *" rate 3
    check "a new folder of the results in one that is everybody's: not made" [ ! -e "$results" ]
    results=
    new_world
    chmod 777 "$here"
    refused "programs in a folder that is everybody's" "others may write in *pack, *" 1
    chmod 755 "$here"
}

# What lies in a folder that others may not write in, but may enter.
job_shared_files() {
    new_world "tx0 tx1"
    group_of_user people
    chmod 664 "$here/SHA256SUMS"
    refused "a file of the pack in which a group may write" \
        "others may write *pack/SHA256SUMS*" restore
    chmod 644 "$here/SHA256SUMS" && chmod 775 "$here/card-check"
    refused "a folder of the pack in which a group may write" \
        "others may write *pack/card-check*" restore
    chmod 755 "$here/card-check"
    mkdir "$world/data/state-3" "$world/data/notes"
    : >"$world/data/state-3/fingerprint"
    chmod 775 "$world/data/state-3"
    refused "a folder of a state in which a group may write" \
        "others may write *data/state-3*" restore
    chmod 755 "$world/data/state-3" && chmod 666 "$world/data/rate/result"
    refused "a result in which everybody may write" "others may write *data/rate/result*" restore
    chmod 644 "$world/data/rate/result"
    echo "of the user" >"$tmp/elsewhere"
    ln -sf "$tmp/elsewhere" "$world/data/state-3/fingerprint"
    refused "a link among the results of a state" "*data/state-3/fingerprint is a link*" restore
    rm -r "$world/data/state-3"
    # The user's own group may write, and what root never writes to is no business of this.
    group_of_user tester
    chmod -R g+w "$here" "$world/data"
    chmod 777 "$world/data/notes" && ln -s "$tmp/elsewhere" "$world/data/notes/link"
    ln -s "$tmp/elsewhere" "$here/link"
    umask 002
    card_check --keep 3
    umask 022
    check "files in which the user's own group may write: taken" eval \
        '[ "$status" -eq 0 ] && put_back && [ "$(cat "$tmp/elsewhere")" == "of the user" ]'
    check "nobody else may write in what the check makes, whatever the umask" eval \
        '[ -d "$world/data/state-3/CC-10" ] && [ -d "$world/data/schedules/CC-10" ] && [ -z "$(
            find "$world/data"/{state-3,logs,schedules,last-line} -perm -020)" ]'
    # So the next command takes them, also of a user in a group with others.
    group_of_user people
    chmod -R g-w "$here" && chmod 755 "$world/data" "$world/data/rate"
    chmod 644 "$world/data"/rate/* "$world/data/.card-check"
    card_check restore
    check "what the check makes is taken by its next command" [ "$status" -eq 0 ]
}

# given FILE...: the calling user got each of these.
given() {
    local file
    for file in "$@"; do
        grep -qx "$world/data/$file" "$world/chowned" || { echo "not $file" >&2 && return 1; }
    done
}
job_owner() {
    new_world "tx0 tx1"
    mkdir "$world/data/others" "$tmp/elsewhere"
    echo "of somebody else" | tee "$world/data/others/file" >"$tmp/elsewhere/file"
    # A run of before, in which somebody has put a link.
    mkdir "$world/data/state-3.7"
    ln -s "$tmp/elsewhere" "$world/data/state-3.7/link"
    ln -s "$tmp/elsewhere/file" "$world/data/state-3.7/file"
    # Names that the check does not make.
    mkdir "$world/data/"{state-1.others,state-9,rate.others,agent.1.others,logs,logs/c1-others}
    card_check 3
    check "the caller gets what the check made" eval \
        '[ "$status" -eq 0 ] && given last-line state-3/passed state-3/CC-10/result.txt \
            state-3/line/state.conf && grep -q "^$world/data/logs/c.*/log.txt" "$world/chowned"'
    check "no other file in the folder of the results gets another owner, and nothing by a link" \
        eval '! grep -E "others|/elsewhere|/data\$|/data/schedules|state-9" "$world/chowned" >&2'
}

# kept_as NAME: notes what the folder NAME of the results has.
kept_as() { (cd "$world/data/$1" && find . -type f -exec sha256sum {} + | sort) >"$tmp/kept-$1"; }
# as_before NAME: the folder NAME of the results is as `kept_as` noted it.
as_before() {
    diff "$tmp/kept-$1" <(cd "$world/data/$1" && find . -type f -exec sha256sum {} + | sort) >&2
}
# state_3_passed: a machine on which state 3 has passed.
state_3_passed() {
    new_world "tx0 tx1"
    card_check 3
    [ "$status" -eq 0 ] || give_up "state 3 did not pass"
    kept_as state-3
    kept_as rate
    : >"$world/log"
}

# large FOLDER...: the recordings and pcaps in these folders of the results.
large() { (cd "$world/data" && find "$@" -name '*.pcap*'); }
# summed FOLDER NAME...: the SHA256SUMS in FOLDER has these files.
summed() {
    local name folder=$1
    shift
    for name in "$@"; do
        grep -q "^[0-9a-f]\{64\} .*/$name\$" "$world/data/$folder/SHA256SUMS" ||
            { echo "no sum of $folder/$name" >&2 && return 1; }
    done
}

job_clean() {
    local folder=$world/data/state-3
    new_world "tx0 tx1"
    card_check 3
    check "a state that passed: its recordings are gone, figures and SHA-256 are there" eval \
        '[ "$status" -eq 0 ] && put_back && [ -z "$(large state-3)" ] &&
            summed state-3/CC-10 tx1.pcapng && summed state-3/line 0/CC-100/tx1.pcapng &&
            [ -s "$folder/CC-10/tx1.check" ] && [ -s "$folder/CC-10/tx0.run.txs.log" ]'
    check "a state that passed: its schedules are gone, their SHA-256 are there" eval \
        '[ ! -e "$world/data/schedules" ] && [ "$(wc -l <"$folder/schedules.sha256")" -eq 9 ]'
    check "the last line says how much the results take" size_told
    # As an earlier version left it.
    echo "a recording" >"$folder/CC-100/tx1.pcapng"
    echo "/CC-10/" >"$world/check-fails"
    card_check --again 3
    check "a run that failed keeps its recording, and the state its schedules" eval \
        '[ "$status" -eq 1 ] && put_back && size_told && [ -s "$folder/CC-10/tx1.pcapng" ] &&
            [ -s "$world/data/schedules/CC-10/CC-10.A.sch" ]'
    check "a state that failed: what passed in it has no recording, nor has a result put aside" \
        eval '[ "$(large .)" == "./state-3/CC-10/tx1.pcapng" ] &&
            [ -f "$folder.1/CC-100/passed" ] && [ -f "$folder/CC-100/passed" ]'
    rm "$world/check-fails"
    # Of a long run that has passed with an earlier version.
    mkdir -p "$world/data/state-1/CC-LONG" "$world/data/schedules/CC-LONG"
    : >"$world/data/state-1/CC-LONG/passed"
    echo long | tee "$world/data/schedules/CC-LONG/CC-LONG.A.sch" \
        >"$world/data/schedules/CC-LONG/CC-LONG.table.bin"
    card_check 3
    check "the state then passes: the run that failed still has its recording, no other" eval \
        '[ "$status" -eq 0 ] && put_back && [ "$(large .)" == "./state-3/CC-10.1/tx1.pcapng" ]'
    check "the state then passes: no schedule stays, nor that of a long run that has passed" \
        [ ! -e "$world/data/schedules" ]
}

job_clean_keep() {
    local files
    new_world "tx0 tx1"
    card_check --keep 3
    files=$(large state-3/CC-100 state-3/CC-10 state-3/line | sort)
    check "--keep: a state that passed has its recordings and schedules" eval \
        '[ "$status" -eq 0 ] && put_back && size_told && [ "$(wc -l <<<"$files")" -eq 4 ] &&
            [ -s "$world/data/schedules/CC-10/CC-10.A.sch" ] &&
            [ ! -e "$world/data/schedules/CC-10/CC-10-A.pcapng" ] &&
            [ ! -e "$world/data/schedules/CC-10/CC-10-B.pcapng" ] &&
            [ ! -e "$world/data/schedules/CC-10/CC-10.capture.json" ]'
    card_check 3
    check "without --keep after it: what was made with it stays, the new probe has no recording" \
        eval '[ "$status" -eq 0 ] && put_back && [ -z "$(large state-3/probe)" ] &&
            [ "$(large state-3/CC-100 state-3/CC-10 state-3/line | sort)" == "$files" ] &&
            [ -s "$world/data/schedules/CC-10/CC-10.A.sch" ]'
    new_world
    card_check --keep agent
    check "agent --keep: recordings, pcaps and schedules stay" eval \
        '[ "$status" -eq 0 ] && put_back && [ -s "$world/data/agent/agent-10/capture-A.pcap" ] &&
            [ -s "$world/data/agent/agent-10/cap0.pcapng" ] &&
            [ -s "$world/data/schedules/CC-10/CC-10.table.bin" ]'
}

job_again_ended() {
    state_3_passed
    : >"$world/refuse-reservation"
    card_check --again 3
    check "--again without a reservation: the old results stay where they are" eval \
        '[ "$status" -eq 1 ] && as_before state-3 && [ "$(echo "$world/data/state-3"*)" == \
            "$world/data/state-3" ]'
    rm "$world/refuse-reservation"
    echo 30 >"$world/txs-seconds"
    start --again 3
    wait_log '^txs tx0'
    signal_to root INT
    finish
    check "--again, Ctrl-C in the probe: the old results are back, those of this try beside them" \
        eval '[ "$status" -eq 1 ] && put_back && as_before state-3 &&
            [ -d "$world/data/state-3.2/probe" ]'
    start --again 3
    wait_log '^txs tx0' 2
    signal_to work KILL
    finish
    card_check restore
    check "--again, killed in the probe: restore brings the old results back" eval \
        '[ "$status" -eq 0 ] && put_back && as_before state-3'
    rm "$world/txs-seconds"
    echo "/CC-10/" >"$world/check-fails"
    card_check --again 3
    check "--again, a run that fails: the new results stay, the old ones beside them" eval \
        '[ "$status" -eq 1 ] && put_back && [ -f "$world/data/state-3/CC-100/passed" ] &&
            [ ! -e "$world/data/state-3/CC-10/passed" ] &&
            [ -f "$world/data/state-3.1/CC-10/passed" ]'
}

# The folder of the results is in one whose name begins as that of the probe's runs.
job_again_path() {
    state_3_passed
    mkdir "$world/probe-1"
    mv "$world/data" "$world/probe-1/data"
    echo 30 >"$world/txs-seconds"
    results=$world/probe-1/data
    start --again 3
    wait_log '^txs tx0'
    signal_to root INT
    finish
    results=
    mv "$world/probe-1/data" "$world/data"
    check "--again, ended in the probe, in a folder called probe-1: the old results are back" eval \
        '[ "$status" -eq 1 ] && put_back && as_before state-3 &&
            [ -d "$world/data/state-3.2/probe" ]'
}

job_rate_ended() {
    new_world
    kept_as rate
    start rate 5
    wait_log "$rate_clocks" 2
    signal_to root TERM
    finish
    check "TERM while the rate is measured anew: the old one is there and counts" eval \
        '[ "$status" -eq 1 ] && put_back && as_before rate'
    : >"$world/rate-fails"
    SCOPE_TEST_MINUTES=1 card_check rate 5
    check "a new rate that fails: the old one is there and counts" eval \
        '[ "$status" -eq 1 ] && put_back && as_before rate &&
            [ -f "$world/data/rate.new/rate.check" ]'
    rm "$world/rate-fails"
    # Killed when the new one was whole, and the old one had just been put aside.
    mv "$world/data/rate" "$world/data/rate.new.9"
    cp -R "$world/data/rate.new.9" "$world/data/rate.new.8"
    rm -r "$world/data/rate.new" && mv "$world/data/rate.new.9" "$world/data/rate.new"
    card_check restore
    check "a new rate that was not yet in its place: restore puts it there" eval \
        '[ "$status" -eq 0 ] && as_before rate && [ ! -e "$world/data/rate.new" ]'
}

job_rate_service() {
    new_world
    echo ntpd >"$world/service"
    before=$(snapshot)
    refused "rate with a time service whose offsets it cannot read" "chrony" rate 3
    new_world
    echo chronyd >"$world/service"
    before=$(snapshot)
    SCOPE_TEST_MINUTES=1 card_check rate 3
    check "rate with chrony whose unit is called chronyd: passed, its offsets read" eval \
        '[ "$status" -eq 0 ] && put_back &&
            [ "$(grep -c " 1 -1068$" "$world/data/rate/ntp.txt")" -eq 2 ]'
    # The time service runs again after the probe, but does not come to its server's time.
    export SCOPE_TEST_MINUTES=1
    fresh_first
    start first
    wait_log '^txs tx1'
    echo no >"$world/synchronised"
    finish
    check "first, no time from the server after the probe: no hour is measured, state 1 made" eval \
        '[ "$status" -eq 1 ] && put_back && [ "$(times_logged "^card_check rate")" -eq 0 ] &&
            says "^The rate of the clocks FAILED: .*time service" &&
            [ -f "$world/data/state-1/CC-100/passed" ]'
}

# Hours that do not count, as when the time service has lost its server.
job_rate_hours() {
    export SCOPE_TEST_MINUTES=1
    new_world
    card_check rate 8
    check "rate 8, of which three hours count: exit 1, said, the rate over three is kept" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "FAILED: *only 3 of the 8 h*same command*" &&
            [ "$(cat "$world/data/rate/hours")" == 3 ] && [ -d "$world/data/rate.1" ]'
    echo 8 >"$world/rate-hours"
    card_check first 8
    check "first 8 after it: the rate is measured again, and state 1 made" eval \
        '[ "$status" -eq 0 ] && put_back && says "PASSED: measured over 8 h" &&
            [ "$(cat "$world/data/rate/hours")" == 8 ]'
    echo 5 >"$world/rate-hours"
    card_check --again first 8
    check "first 8, of which five hours count: said, exit 1, state 1 has its line" eval \
        '[ "$status" -eq 1 ] && put_back && says "^NOT whole: .*only 5 of the 8 h" &&
            [ -f "$world/data/state-1/passed" ]'
}

job_rate_unread() {
    new_world
    echo cap2 >"$world/no-reading"
    SCOPE_TEST_MINUTES=1 card_check rate 3
    check "rate, a clock without a reading: failed, the clock named" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "*rate: fail clock cap2*"'
}

job_rate_void() {
    # The rate of before counts no more, and the new one fails.
    export SCOPE_TEST_MINUTES=1
    only nothing
    rm -r "$folder"
    sed 's/^kernel .*/kernel another/' "$world/data/rate/identity" >"$tmp/identity"
    cp "$tmp/identity" "$world/data/rate/identity"
    : >"$world/rate-fails"
    card_check first
    check "a void rate and a new one that fails: no line is made with the void one" eval \
        '[ "$status" -eq 1 ] && put_back && says "^State 1 is NOT passed: .*rate" &&
            [ ! -e "$folder/line" ] && grep -q "timebase_ppb=100000 .*PROVISIONAL/" \
                "$folder/first.conf"'
}

job_line_steady() {
    new_world "tx0 tx1"
    echo "/line/0/CC-100/ 2812" >"$world/errors"
    card_check 3
    check "a repeat 2000 ns above the line: steady, no more repeats, the line has the larger" eval \
        '[ "$status" -eq 0 ] && put_back && [ ! -e "$world/data/state-3/line/1" ] &&
            grep -q " stamp_acc_ns=2812 " "$world/data/state-3/line/state.conf" &&
            grep -q "2812 ns.*812 ns.*2000 ns" "$world/data/state-3/line/result.txt"'
    new_world "tx0 tx1"
    echo "/line/0/CC-100/ 2813" >"$world/errors"
    card_check 3
    check "a repeat further above the line: both runs are repeated" eval \
        '[ "$status" -eq 0 ] && put_back && [ -d "$world/data/state-3/line/1/CC-10" ] &&
            [ ! -e "$world/data/state-3/line/2" ]'
}

job_line_aside() {
    local old=$world/data/state-3.4/CC-10
    new_world "tx0 tx1"
    # An earlier try of the state: a run that passed, one that failed, and one of another card.
    mkdir -p "$old" "$world/data/state-3.4/CC-100" "$world/data/state-3.5/CC-10"
    echo "port tx1 card 8086:1533 address x" >"$world/data/state-3.4/system.txt"
    echo "port tx1 card 8086:1521 address x" >"$world/data/state-3.5/system.txt"
    printf '%s\n' "stamp_acc_ns 1777" "result PASS" >"$old/tx1.check"
    printf '%s\n' "stamp_acc_ns 5555" "result FAIL" >"$world/data/state-3.4/CC-100/tx1.check"
    printf '%s\n' "stamp_acc_ns 6666" "result PASS" >"$world/data/state-3.5/CC-10/tx1.check"
    card_check 3
    check "the line: the largest figure of the card in all runs that passed, old ones too" eval \
        '[ "$status" -eq 0 ] && put_back &&
            grep -q " stamp_acc_ns=1777 " "$world/data/state-3/line/state.conf" &&
            grep -q "state-3.4/CC-10" "$world/data/state-3/line/result.txt"'
}
