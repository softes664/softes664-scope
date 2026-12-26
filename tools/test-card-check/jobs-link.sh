# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Jobs of tools/test-card-check.sh: the cases in which the link is lost, the commands that cut it
# and what is done when one of them fails or the run ends meanwhile; and which measured rate counts.
# shellcheck shell=bash disable=SC2016,SC2034,SC2154 # sourced by job.sh; conditions of `check`

# only STEP...: a machine on which every step of state 1 has passed but for these and the probe.
only() {
    local name
    new_world
    folder=$world/data/state-1
    for name in case-link-lost case-link-down-stop CC-100 CC-LONG case-busy-stop CC-10 line \
        case-second-recorder case-other-port case-other-port-lost case-ring refusals; do
        [[ " $* " != *" $name "* ]] || continue
        mkdir -p "$folder/$name" && : >"$folder/$name/passed"
    done
    echo "card=8086:1521 mode=adapter stamp_acc_ns=812 timebase_ppb=1500 evidence=a" \
        >"$folder/line/state.conf"
    sha256sum <"$here/SHA256SUMS" >"$folder/fingerprint"
}
# told STEP TEXT: the result of STEP says so.
told() {
    grep -qE -- "$2" "$folder/$1/result.txt" || { cat "$folder/$1/result.txt" >&2 && return 1; }
}
# seal: the list of the programs after one of them was changed.
seal() {
    (cd "$1" && awk '{ print $2 }' SHA256SUMS | xargs sha256sum >new && mv new SHA256SUMS)
}
# without KEY...: the ports file without these keys.
without() {
    local name
    for name in "$@"; do
        sed "/^$name = /d" "$here/ports.toml" >"$tmp/ports" && cp "$tmp/ports" "$here/ports.toml"
    done
    seal "$here"
}
# in_order REGEX...: the lines of the log match these one after the other.
in_order() {
    local text
    text=$(printf '%s\n' "$@")
    REGEXES=$text awk 'BEGIN { n = split(ENVIRON["REGEXES"], want, "\n"); at = 1 }
        at <= n && $0 ~ want[at] { at++ }
        END { if (at <= n) print "not logged in this order: " want[at]; exit(at <= n) }' \
        "$world/log" >&2
}
# from_cut FILE: the lines of FILE from the first command for a cut to the last.
from_cut() {
    awk '/cable-switch prepare/ { on = 1 } on { all = all $0 "\n" }
        /cable-switch release/ { kept = all } END { printf "%s", kept }' "$@"
}
losses_wanted() { grep -E "/$1/.*--losses $2 --mark 2" "$world/checks" >/dev/null; }

job_link_cut() {
    only case-link-lost case-link-down-stop
    card_check 1
    check "the link cut and closed: both cases pass, everything as before" eval \
        '[ "$status" -eq 0 ] && put_back && losses_wanted case-link-lost 1'
    check "the link cut and closed: no port is switched off for it" eval \
        '[ "$(from_cut "$world"/data/logs/*/commands.txt | grep -c "cable-switch open")" -eq 2 ] &&
            ! { from_cut "$world"/data/logs/*/commands.txt; from_cut "$world/log"; } |
                grep -E "link set .* down|setup.sh cut" >&2'
    check "the link cut and closed: the sending clock at TAI and followed before more is sent" \
        in_order '^cable-switch prepare' '^recorder begins cap1' '^txs tx1' '^cable-switch open 2' \
        '^cable-switch close 2' '^phc_ctl tx1 freq 0 set adj 37' '^phc2sys .*-s tx0 -c tx1' \
        '^txs tx1' '^recorder ends cap1 0' '^cable-switch release' '^cable-switch prepare' \
        '^cable-switch open 2' '^recorder ends cap1 1' '^cable-switch close 2' '^cable-switch release'
    check "the two cases come straight after the probe" eval \
        '[ "$(sed -nE "s/^(probe|CC-[A-Z0-9]+|case-[a-z-]+): .*/\1/p" "$out" | head -n 4 |
            tr "\n" " ")" == "probe case-link-lost case-link-down-stop CC-100 " ]'
}

job_link_bounces() {
    only case-link-lost case-link-down-stop
    echo 1 >"$world/bounces"
    card_check 1
    check "contacts that bounce: every loss that was counted is wanted in the mark" eval \
        '[ "$status" -eq 0 ] && put_back && losses_wanted case-link-lost 3'
}

# The links bounce when the sending ports are switched on, while the recorders run.
job_losses_judged() {
    new_world "tx0 tx1"
    echo 2 >"$world/bounces-on"
    card_check 3
    check "a link that bounces as it comes up: the losses of the kernel are wanted" eval \
        '[ "$status" -eq 0 ] && put_back &&
            grep -E "/probe/.*--losses 2 --mark 1" "$world/checks" >/dev/null'
    new_world "tx0 tx1"
    echo 2 >"$world/bounces-on"
    echo "/probe/ hides" >"$world/losses"
    card_check 3
    check "a recorder that hides a loss of the link in the probe: failed" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "*probe *link_losses is 0, not 2*"'
    new_world
    echo 1 >"$world/bounces-on"
    card_check agent
    check "agent, links that bounce: the losses of the kernel are wanted, up to the stop" eval \
        '[ "$status" -eq 0 ] && put_back &&
            [ "$(grep -cE "/agent-.*--losses 1 --mark 1" "$world/checks")" -eq 6 ]'
    new_world
    echo 1 >"$world/bounces-on"
    echo "/agent-10/ hides" >"$world/losses"
    card_check agent
    check "agent, a recorder that hides a loss of the link: failed" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "*link_losses is 0, not 1*"'
}

job_link_fails() {
    export SCOPE_TEST_LINK=2
    case $1 in
    before)
        only case-link-lost
        echo 'cable-switch prepare' >"$world/fails"
        card_check 1
        check "before_cut fails: its last words, no recorder started, undone" eval \
            '[ "$status" -eq 1 ] && put_back && logged "^cable-switch release" &&
                last_is "*(before_cut failed: cable-switch: prepare got no answer)*" &&
                [ "$(times_logged "^recorder begins")" -eq 2 ]'
        ;;
    cut)
        only case-link-lost case-link-down-stop
        echo 'cable-switch open 2' >"$world/fails"
        card_check 1
        check "cut_link fails half way: its last words, closed again" eval \
            '[ "$status" -eq 1 ] && put_back && says "FAILED: cut_link failed: .*open 2 got no" &&
                [ "$(grep -c "FAILED: cut_link" "$out")" -eq 2 ] && logged "^cable-switch close 1"'
        ;;
    nothing)
        only case-link-lost case-link-down-stop
        : >"$world/cut-does-nothing"
        card_check 1
        check "cut_link works, but no loss is counted: a fault of the cut, in both cases" eval \
            '[ "$status" -eq 1 ] && put_back &&
                [ "$(grep -c "FAILED: a fault of the cut, not of the rec.* 0 times" "$out")" -eq 2 ]'
        ;;
    away)
        only case-link-lost
        : >"$world/stays-away"
        card_check 1
        check "the link does not come back after close_link: said, what closes it is kept" eval \
            '[ "$status" -eq 1 ] && says "FAILED: .*after close_link the link of cap1 did not" &&
                last_is "*NOT everything was put back*close_link failed: cable-switch close 1*" &&
                [ -s "$world/run-state/close_link" ]'
        rm "$world/stays-away"
        card_check restore
        check "the link does not come back after close_link: restore closes it" eval \
            '[ "$status" -eq 0 ] && last_is "Everything is put back." && put_back'
        ;;
    esac
}

job_link_close_fails() {
    only case-link-lost case-other-port
    echo 'cable-switch close' >"$world/fails"
    card_check 1
    check "close_link fails: said at the end with the command, exit 1, the note kept" eval \
        '[ "$status" -eq 1 ] && last_is "*NOT everything was put back*close_link failed: \
cable-switch close 1; cable-switch close 2*" && [ -s "$world/run-state/close_link" ] &&
            [ -n "$(ls "$world/cut")" ] && no_process'
    check "close_link fails: the next case names it" told case-other-port \
        "no link between tx1 and cap1, which was cut and could not be closed again"
    rm "$world/fails"
    card_check restore
    check "close_link fails: restore closes the link" eval \
        '[ "$status" -eq 0 ] && last_is "Everything is put back." && put_back'

    only case-link-lost
    echo 'cable-switch release' >"$world/fails"
    card_check 1
    check "after_cut fails: said at the end with the command, exit 1" eval \
        '[ "$status" -eq 1 ] && last_is "*NOT everything*after_cut failed: *release*" &&
            [ -z "$(ls "$world/cut")" ]'
    rm "$world/fails"
    card_check restore
    check "after_cut fails: restore does it" eval \
        '[ "$status" -eq 0 ] && put_back && [ ! -e "$world/prepared" ]'
}

job_link_signal() {
    only case-link-lost
    # Some seconds in every wait for the link.
    export SCOPE_TEST_NAP=1
    start 1
    wait_log '^cable-switch open 2'
    signal_to root INT
    finish
    check "INT while the link is cut: closed, put back" eval \
        '[ "$status" -eq 1 ] && last_is "FAILED: ended by SIGINT. Everything is put back." &&
            put_back && [ "$(times_logged "^txs tx1")" -eq 2 ] && [ ! -e "$world/prepared" ]'
    only case-link-lost
    : >"$world/stays-away"
    export SCOPE_TEST_LINK=100
    start 1
    wait_log '^cable-switch close 2'
    rm "$world/stays-away"
    signal_to root INT
    finish
    check "INT while the link is awaited: closed, put back" eval \
        '[ "$status" -eq 1 ] && last_is "FAILED: ended by SIGINT. Everything is put back." &&
            put_back && [ "$(times_logged "^txs tx1")" -eq 2 ]'
}

job_link_killed() {
    only case-link-lost
    export SCOPE_TEST_NAP=1
    start 1
    wait_log '^cable-switch open 2'
    signal_to work KILL
    finish
    [ -n "$(ls "$world/cut")" ] || give_up "the link is not cut"
    without before_cut cut_link close_link after_cut
    # The pause that ran has the lock until its end.
    sleep 1.5
    export SCOPE_TEST_NAP=0.02
    card_check restore
    check "killed while the link is cut: restore closes it, by the commands of that run" eval \
        '[ "$status" -eq 0 ] && last_is "Everything is put back." && put_back &&
            [ ! -e "$world/prepared" ]'
}

job_link_no_keys() {
    new_world
    before=$(snapshot)
    cp "$here/ports.toml" "$tmp/kept"
    without cut_link after_cut
    refused "the state of the single cases without the commands that cut a link" \
        "no cut_link, after_cut*single_cases" 1
    without before_cut close_link single_cases free_port
    card_check 1
    check "without single_cases and these commands: the state passes and has its line" eval \
        '[ "$status" -eq 0 ] && put_back && [ -s "$world/data/state-1/line/state.conf" ] &&
            not_logged "^cable-switch"'
}

job_link_down_cause() {
    only case-link-down-stop
    echo "/case-link-down-stop/ late" >"$world/losses"
    card_check 1
    check "a recorder that gives up for the late loss, not for the absent carrier: failed" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "*too late to mark it; wanted: 1, the carrier*"'
}

job_link_not_passed() {
    only case-link-lost case-other-port-lost
    echo "/case-link-lost/ late" >"$world/losses"
    card_check 1
    check "case-link-lost fails: its cause is named" eval \
        '[ "$status" -eq 1 ] && put_back && says "FAILED: the rec.* gave up at .* too late"'
    check "case-link-lost fails: the other port is not judged, and has not passed" eval \
        'told case-other-port-lost "FAILED: not judged, since case-link-lost has not passed" &&
            [ ! -e "$folder/case-other-port-lost/passed" ] && [ ! -e "$folder/passed" ]'
    rm "$world/losses"
    card_check 1
    check "the same command again: both are made and pass" eval \
        '[ "$status" -eq 0 ] && put_back && [ -e "$folder/case-other-port-lost/passed" ] &&
            [ -e "$folder/case-link-lost/passed" ] && never_said "^CC-100: about"'
}

# other_port LOSSES: case-other-port-lost alone, what its recorders do at the lost link.
other_port() {
    only case-other-port-lost
    printf '%s\n' "$@" >"$world/losses"
    card_check 1
}
job_other_port() {
    case $1 in
    late)
        other_port "/case-other-port-lost/ late"
        check "another port changed at the loss, all give up: passed, said, no NOTE" eval \
            '[ "$status" -eq 0 ] && put_back && never_said NOTE.*recordings &&
                told case-other-port-lost "of 10 recordings 10 gave up.* 0 marked.* 0 ended oth"'
        ;;
    mixed)
        other_port "/case-other-port-lost/[1-4]/ late"
        check "another port changed at the loss, some give up: passed, both ways counted" eval \
            '[ "$status" -eq 0 ] && put_back && losses_wanted case-other-port-lost/5 1 &&
                told case-other-port-lost "of 10 recordings 4 gave up.* 6 marked.* 0 ended oth"'
        ;;
    wrong)
        other_port "/case-other-port-lost/ late" "/case-other-port-lost/3/ other"
        check "another port changed at the loss, one gives up for another cause: failed" eval \
            '[ "$status" -eq 1 ] && put_back && last_is "*recording 3 of 10: *driver restarted*" &&
                told case-other-port-lost "9 gave up.* 1 ended otherwise"'
        ;;
    mark)
        echo "case-other-port-lost/2/" >"$tmp/mark"
        only case-other-port-lost
        cp "$tmp/mark" "$world/wrong-mark"
        card_check 1
        check "another port changed at the loss, a mark at the wrong frame: failed" eval \
            '[ "$status" -eq 1 ] && put_back && last_is "*recording 2 of 10: *no single mark*"'
        ;;
    esac
}

job_rate_proof() {
    local line name value
    # Each line of what the rate was measured with, changed.
    while IFS='|' read -r name line value; do
        only nothing
        sed "s|^$line.*|$value|" "$world/data/rate/identity" >"$tmp/identity"
        cp "$tmp/identity" "$world/data/rate/identity"
        before=$(snapshot)
        refused "a rate $name" "measured with $value*; now: $line" 1
    done <<'LINES'
by another reader of the clocks|program sender/clocks.c|program sender/clocks.c 0123
judged by another program|program bin/card_check|program bin/card_check 0123
that was taken in another way|scripts of the rate|scripts of the rate 0123
of another card|port cap3 card|port cap3 card 8086:150e address 0123
under another kernel|kernel|kernel another
LINES
    : >"$world/no-sudo"
    card_check first
    check "a rate that does not count: first says why it is measured again" \
        says "measured again: the old one is void: .*kernel another"
    only nothing
    rm "$world/data/rate/identity"
    refused "a rate that does not say what it was measured with" "is void: *not known" 1

    only nothing
    before=$(snapshot)
    sed 's/^rate_ports = .*/rate_ports = "cap0 cap1 cap2 tx1"/' "$here/ports.toml" >"$tmp/ports"
    cp "$here/ports.toml" "$tmp/kept" && cp "$tmp/ports" "$here/ports.toml" && seal "$here"
    refused "a rate of other ports" "with port cap3 *; now: less" 1
    sed 's/^after_3 = .*/after_3 = "Done"/' "$tmp/kept" >"$here/ports.toml" && seal "$here"
    echo "# more" >>"$here/card-check/cases.sh" && seal "$here"
    : >"$world/no-sudo"
    refused "the password alone, with another script and another text in the ports file" "sudo" 1
}
