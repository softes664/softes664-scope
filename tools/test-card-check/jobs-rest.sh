# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Jobs of tools/test-card-check.sh: the wait of `rate` until the links rest, and the steps of the
# clocks in it and in the measurement.
# shellcheck shell=bash disable=SC2016,SC2034,SC2154 # sourced by job.sh; conditions of `check`

# play: from here on, each look of `rate` at the links and, after them, each second of the
# measurement carries out the next line of its standard input first. So what happens to a card
# happens at a known look, however slow the machine is.
play() {
    cat >"$world/play"
    cat >"$tmp/bin/sleep" <<'STANDIN'
#!/usr/bin/env bash
w=$SCOPE_TEST_WORLD
[ "$1" == play ] || exec /bin/sleep "$@"
[ -f "$w/data/rate.new/links.txt" ] || exec /bin/sleep 0.01
# link PORT CARRIER SPEED
link() { echo "$2" >"$w/sys/class/net/$1/carrier" && echo "$3" >"$w/sys/class/net/$1/speed"; }
readings() {
    cat "$w/data/rate.new/settling.txt" "$w/data/rate.new/clocks.txt" 2>/dev/null | wc -l
}
# read_all: waits until every clock has been read twice more, so once wholly after now.
read_all() {
    local until=$(($(readings) + 10))
    while [ "$(readings)" -lt "$until" ]; do /bin/sleep 0.02; done
}
n=$(($(cat "$w/played" 2>/dev/null || echo 0) + 1))
echo "$n" >"$w/played"
eval "$(sed -n "${n}p" "$w/play")"
exec /bin/sleep 0.01
STANDIN
    chmod +x "$tmp/bin/sleep"
}

# rate_with REST: `rate` with the looks REST: at least, at most, without a change.
rate_with() { SCOPE_TEST_REST=$1 SCOPE_TEST_NAP=play SCOPE_TEST_MINUTES=1 card_check rate 3; }
# noted TEXT [FOLDER]: the result of the rate says so; one that failed is in rate.new.
noted() {
    grep -qE -- "$1" "$world/data/${2:-rate}/result.txt" || { echo "not noted: $1" && return 1; }
}

job_rest_late() {
    new_world
    play <<'PLAY'

read_all; link cap2 1 100
link cap2 1 1000; echo tai >"$w/clock/cap2"; read_all
PLAY
    rate_with "3 40 3"
    check "rate, a link that changes its speed late: measured after its clock's step, passed" eval \
        '[ "$status" -eq 0 ] && put_back && [ "$(wc -l <"$world/data/rate/links.txt")" -eq 2 ] &&
            [ "$(grep "^cap2" "$world/data/rate/clocks.txt" | cut -d" " -f3 | sort -u)" \
                == 37000000040 ]'
    check "rate: the step in the wait is noted, with its size and the changes of the link" eval \
        'noted "cap2: in the wait 1 steps of its clock, the largest 37000000040 ns at 20" &&
            noted "cap2: .* 2 changes of its link; in the measurement 0 steps of its clock$" &&
            noted "cap1: in the wait 0 steps of its clock, 0 changes of its link; .* 0 steps"'
}

job_rest_never() {
    new_world
    for speed in 10 100 10 100 10 100; do echo "link cap3 1 $speed"; done | play
    rate_with "2 6 2"
    check "rate, a link that never rests: noted, measured all the same" eval \
        '[ "$status" -eq 0 ] && put_back && noted "NOTE: cap3: the link still changed after 6 s" &&
            noted "cap3: .* 6 changes of its link"'
}

job_rest_step() {
    new_world
    play <<'PLAY'



read_all; echo tai >"$w/clock/cap2"; read_all
PLAY
    rate_with "2 6 2"
    check "rate, a clock that steps in the measurement: failed, the step noted" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "*rate: fail clock cap2*" &&
            noted "cap2: in the wait 0 steps .* measurement 1 steps of its clock, the largest 370" \
            rate.new'
}

job_rest_signal() {
    new_world
    export SCOPE_TEST_REST="100000 100000 2"
    start rate 3
    wait_log "$rate_clocks"
    signal_to root TERM
    finish
    check "TERM while the links come to rest: ended, put back, nothing measured" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "FAILED: ended by SIGTERM. *" &&
            not_logged "^card_check" && [ ! -e "$world/data/rate.new/clocks.txt" ]'
    start rate 3
    wait_log "$rate_clocks" 2
    rm "$world/reserved"
    finish
    check "the reservation lost while the links come to rest: ended, put back" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "*reservation or the terminal was lost*"'
}

# The rule of card_check, on readings one second apart: 100 us and both widths are allowed.
job_rest_steps() {
    local at=1790000000 steps
    (
        # shellcheck source=tools/card-check/state.sh
        . "$root/tools/card-check/state.sh"
        while read -r offset step; do
            echo "a ${at}000000000 $offset 900 $step"
            echo "b ${at}000000000 7 900 $step"
            at=$((at + 1))
        done >"$tmp/readings" <<'READINGS'
0 1000
101800 1000
203601 1000
0 1000
-37000000000 37000001000
-37000000000 37000001000
-37000102000 37000002000
READINGS
        clock_steps "$tmp/readings" a >"$tmp/steps"
        echo >>"$tmp/steps"
        clock_steps "$tmp/readings" b >>"$tmp/steps"
    )
    steps=$(date -r 1790000003 '+%F %T' 2>/dev/null || date -d @1790000003 '+%F %T')
    printf '%s\n' "2 steps of its clock, the largest -203601 ns at $steps" >"$tmp/wanted"
    printf '0 steps of its clock' >>"$tmp/wanted"
    out=$tmp/steps
    check "rate: the steps of a clock are counted by the rule of card_check" \
        diff "$tmp/wanted" "$tmp/steps"
}
