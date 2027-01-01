# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Jobs of tools/test-card-check.sh: the command `agent`: the packed capture agent and recorder on the
# cables of state 1, beside the results of an earlier pack.
# shellcheck shell=bash disable=SC2016,SC2034,SC2154 # sourced by job.sh; conditions of `check`

# earlier_pack: the results of a pack with other scripts and another card_check: all its states have
# passed, and its rate does not count for the programs of now.
earlier_pack() {
    local state
    for state in 1 2 3; do
        mkdir -p "$world/data/state-$state/line"
        : >"$world/data/state-$state/passed"
        echo "of another pack" >"$world/data/state-$state/fingerprint"
    done
    echo "card=8086:1521 mode=adapter stamp_acc_ns=812 timebase_ppb=1500 evidence=a" |
        tee "$world/data/state-1/line/state.conf" >"$world/data/state-2/line/state.conf"
    echo "card=8086:1533 mode=adapter stamp_acc_ns=700 timebase_ppb=700 evidence=b" \
        >"$world/data/state-3/line/state.conf"
    sed 's|^program bin/card_check .*|program bin/card_check 0123|' "$world/data/rate/identity" \
        >"$tmp/identity"
    cp "$tmp/identity" "$world/data/rate/identity"
}
# times_told: every step has the times of start and stop of its capture.
times_told() {
    local step
    for step in agent-100 agent-10 agent-link-down; do
        result "$step" "the capture started after [0-9]+ ms" &&
            result "$step" "the capture stopped after [0-9]+ ms" || return 1
    done
}
# kept: the results of states and rate, whole.
kept() { (cd "$world/data" && find rate state-* -type f -exec sha256sum {} + | sort); }
# result STEP REGEX: the result of STEP says so.
result() {
    grep -qE -- "$2" "$world/data/agent/$1/result.txt" ||
        { cat "$world/data/agent/$1/result.txt" >&2 && return 1; }
}

job_agent() {
    local old
    new_world
    earlier_pack
    old=$(kept)
    card_check agent
    check "agent: passed" eval '[ "$status" -eq 0 ] && last_is "The new agent PASSED *"'
    check "agent: the first line has the time, the cables and what Ctrl-C does" eval \
        '[[ $(first) == *"about 1"?" min"*"tx0 in cap0, tx1 in cap1"*"Ctrl-C"*"put"*"back"* ]]'
    check "agent: everything as before, no violation" put_back
    check "agent: no other port touched" not_logged ' (eth0|cap2|cap3)( |$)'
    check "agent: one reservation of the installed agent around it" eval \
        '[ "$(times_logged "^reserve")" -eq 1 ] && [ "$(place "^reserve")" -lt \
            "$(place "^agent begins")" ]'
    check "agent: agent, recorder and configuration file of the pack" eval \
        'grep -qE "^recorder = .*/root-copies/run\..*/bin/softes664-capture-agent\"" \
            "$world/agent.toml" &&
            grep -qE "^recorder_config = .*/run\..*/capture-recorder.conf\"" "$world/agent.toml"'
    two='=-all,\+net_raw,\+net_admin'
    check "agent: it has the two rights and no more, its client none" eval \
        'logged "^setpriv .*--inh-caps$two --ambient-caps$two --bounding-set$two .* agent " &&
            logged "^setpriv .*--ambient-caps=-all --bounding-set=-all .* capture "'
    check "agent: 100 and 10 Mb/s, then a stop with the link cut" eval \
        '[ "$(grep -oE "^capture begins (10|100)" "$world/log" | tr "\n" " ")" == \
            "capture begins 100 capture begins 10 capture begins 100 " ]'
    check "agent: no clock is followed while the agent sets its cards" \
        in_order '^capture begins 100' '^phc2sys .*-c CLOCK_REALTIME' '^txs tx0' \
        '^txs --set-clock-rate' '^recorder ends cap0 0' '^capture ends 0' '^agent ends' \
        '^systemctl start'
    check "agent: both recordings compared, the times too" eval \
        '[ "$(grep -cE "agent-10+/cap[01].pcapng .*--clocks" "$world/checks")" -eq 4 ]'
    check "agent: recording and pcap hold the same frames" eval \
        'result agent-100 "cap0: .* the same 3 frames" &&
            result agent-10 "cap1: .* the same 3 frames"'
    check "agent: the viewer counts them, and no drops where a recorder gave up" eval \
        'result agent-10 "counts cap0: frames 3, drops 0, cap1: frames 3, drops 0$" &&
            result agent-link-down "counts cap0: frames 3, drops 0, cap1: frames 3, drops null$"'
    check "agent: the rights of the recorder and the times are noted" eval \
        'result agent-100 "recorder: CapEff 0000000000003000" && times_told'
    check "agent: the clock that is followed is watched, also with the link cut" \
        in_order '^capture begins 10$' '^clocks tx0 tx1 cap0 cap1' '^capture ends' \
        '^capture begins 100' '^clocks tx0$' '^txs tx0' '^capture ends 1'
    check "agent: the stop with the link cut: its cause named, the frames kept" eval \
        'result agent-link-down "carrier is absent at the end read" &&
            grep -qE "agent-link-down/cap1.pcapng --status 1 .*--want-status 1" "$world/checks" &&
            [ "$(times_logged "^cable-switch close")" -ge 2 ]'
    check "agent: the summary has every step and its result" eval \
        '[ "$(grep -c "^  passed$" "$world/data/agent/summary.txt")" -eq 4 ]'
    check "agent: passed: no recording, pcap or schedule stays, their SHA-256 do" eval \
        '[ -z "$(large agent)" ] && [ ! -e "$world/data/schedules" ] && size_told &&
            summed agent/agent-10 cap0.pcapng capture-A.pcapng capture-A.pcap &&
            summed agent/agent-link-down capture-B.pcapng.failed &&
            grep -q " CC-10/CC-10.table.bin" "$world/data/agent/schedules.sha256"'
    check "agent: the results of the earlier pack are untouched" eval '[ "$(kept)" == "$old" ]'
    conf_now
    check "conf with a new pack: the lines of the states of the earlier one" eval \
        '[ "$status" -eq 0 ] && [ "$(wc -l <"$tmp/conf")" -eq 2 ]'
    : >"$world/pcap-misses"
    card_check agent
    check "agent: a frame that the pcap lacks: failed, named, put back" eval \
        '[ "$status" -eq 1 ] && put_back &&
            last_is "The new agent FAILED: agent-100 (cap1: * the pcap 2 frames*" &&
            [ -d "$world/data/agent.1" ]'
    # The pcap lacks it in all three captures.
    check "agent: the steps that failed keep their files, the probe and agent.1 have none" eval \
        '[ -s "$world/data/agent/agent-100/capture-B.pcap" ] &&
            [ -s "$world/data/agent/agent-10/cap1.pcapng" ] &&
            [ -f "$world/data/agent/probe/passed" ] && [ -z "$(large agent/probe agent.1)" ]'
}

job_agent_counts() {
    new_world
    # Recordings and pcaps are whole in all of them.
    printf '%s\n' "agent-100/ cap1 2 0" "agent-10/ cap1 3 2" "agent-link-down/ cap1 3 0" \
        >"$world/info-counts"
    : >"$world/no-note"
    card_check agent
    check "agent: no note: failed, named" eval '[ "$status" -eq 1 ] && put_back &&
        last_is "The new agent FAILED: agent-100 (there is no note of the agent*"'
    check "agent: the viewer counts a frame less: failed, the numbers named" \
        last_is "*the viewer counts *cap1: frames 2, drops 0, not *cap1: frames 3, drops 0)*"
    check "agent: the viewer counts drops: failed, the numbers named" \
        last_is "*agent-10 (*the viewer counts *cap1: frames 3, drops 2, not *"
    check "agent: the link cut, and no word that drops are not known: failed" \
        last_is "*agent-link-down (*cap1: frames 3, drops 0, not *cap1: frames 3, drops null*"
}

job_agent_rights() {
    new_world
    echo 0000000000203000 >"$world/recorder-rights"
    card_check agent
    check "agent: a recorder with a right more: failed, the rights named" eval \
        '[ "$status" -eq 1 ] && put_back &&
            last_is "*FAILED: agent-100 (a recorder has the rights 0000000000203000*"'
    new_world
    echo cap1 >"$world/recorder-unseen"
    card_check agent
    check "agent: a recorder that is not found among the processes: failed, counted" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "*FAILED: agent-100 (1 recorders run, not 2*"'
}

job_agent_fails() {
    new_world
    : >"$world/agent-refuses"
    card_check agent
    check "agent: one that does not start: its words, put back" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "*FAILED*rights of the agent*"'
    new_world
    : >"$world/cards-stay"
    card_check agent
    check "agent: cards it did not put back: failed, put back all the same" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "*FAILED*the agent left cap1 at*"'
    new_world "tx0 cap0 tx1 cap2"
    card_check agent
    check "agent: a wrong cable: ended at once, the agent not started" eval \
        '[ "$status" -eq 1 ] && put_back && not_logged "^agent begins" &&
            last_is "The new agent FAILED at once: *no link between tx1 and cap1*"'
}

job_agent_signal() {
    new_world
    echo 30 >"$world/txs-seconds"
    earlier_pack
    start agent
    wait_log '^txs tx0' 1
    signal_to root INT
    finish
    check "agent, INT in the probe: ended, put back" eval \
        '[ "$status" -eq 1 ] && put_back && last_is "FAILED: ended by SIGINT. Everything*"'
    new_world
    echo 3 >"$world/txs-seconds"
    start agent
    wait_log '^capture begins 100'
    wait_log '^txs tx0' 2
    kill -INT -- "-$job"
    finish
    check "agent, Ctrl-C while it captures: ended, all put back" eval \
        '[ "$status" -eq 1 ] && put_back && says "^SIGINT: this ends in a moment" &&
            in_order "^capture begins" "^recorder ends cap0 0" "^capture ends" "^agent ends" \
                "^systemctl start"'
    new_world
    echo 3 >"$world/txs-seconds"
    start agent
    wait_log '^txs tx0' 2
    signal_to work KILL
    finish
    check "agent, the root part killed while it captures: the last line names restore" \
        last_is "*card-check.sh restore"
    card_check restore
    check "agent, the root part killed: restore puts all back" eval \
        '[ "$status" -eq 0 ] && last_is "Everything is put back." && put_back'
}

job_agent_refused() {
    new_world
    : >"$world/no-sudo"
    before=$(snapshot)
    cp "$here/ports.toml" "$tmp/kept"
    without cut_link
    refused "agent without the commands that cut a link" "no cut_link" agent
    cp "$tmp/kept" "$here/ports.toml"
    sed '/8086:1521/d' "$here/capture-recorder.conf" >"$tmp/c"
    cp "$here/capture-recorder.conf" "$tmp/conf-kept"
    cp "$tmp/c" "$here/capture-recorder.conf" && seal "$here"
    refused "agent, a card without a line in the packed file" "8086:1521" agent
    cp "$tmp/conf-kept" "$here/capture-recorder.conf" && seal "$here"
    chmod 000 "$world/dev/ptp-cap0"
    refused "agent, a clock that the user may not read" "ptp-cap0" agent
    chmod 644 "$world/dev/ptp-cap0"
    sed 's/^never = .*/never = "eth0 cap1"/' "$tmp/kept" >"$here/ports.toml" && seal "$here"
    refused "agent, a port on the list never" "never" agent
}

# frames FILE INTERFACE: what the script reads there.
frames() {
    (
        config=/dev/null
        # shellcheck source=tools/card-check/agent.sh
        . "$root/tools/card-check/agent.sh"
        frames_of "$@"
    )
}
job_agent_files() {
    local file=$tmp/f
    frames-files "$file" 0 0 >/dev/null
    check "agent: the frames of a file: number and sum, by interface" eval \
        '[ "$(frames "$file-A.pcapng" 0)" == "$(frames "$file-A.pcap" 0)" ] &&
            [ "$(frames "$file-B.pcapng" 0)" == "$(frames "$file-B.pcap" 0)" ] &&
            [[ $(frames "$file-A.pcapng" 1) == "0 frames "* ]] &&
            [ "$(frames "$file-A.pcap" 0)" != "$(frames "$file-B.pcap" 0)" ] &&
            [[ $(frames "$file-A.pcap" 0) == "3 frames "* ]]'
    # A stamp is in bytes 24 to 31, the first byte of the frame is byte 40.
    for at in 28 40; do
        perl -e 'my ($file, $at) = @ARGV; open(my $f, "+<", $file) or die; binmode($f);
            seek($f, $at, 0); print $f "\x07"' "$file-A.pcap" "$at"
        check "agent: a file that differs in byte $at has another sum" eval \
            '[ "$(frames "$file-A.pcapng" 0)" != "$(frames "$file-A.pcap" 0)" ]'
        frames-files "$file" 0 0 >/dev/null
    done
    check "agent: a file of another kind is refused" eval \
        '! frames "$here/ports.toml" 0 2>/dev/null'
    # The last frame, the last block without its second length, the head of a frame.
    for at in "-A.pcap 3" "-A.pcapng 4" "-B.pcap 25"; do
        frames-files "$file" 0 0 >/dev/null
        perl -e 'truncate($ARGV[0], (-s $ARGV[0]) - $ARGV[1]) or die' "$file${at% *}" "${at#* }"
        check "agent: a file that is cut (${at% *}, ${at#* } bytes): refused, the reason said" \
            eval '! frames "$file${at% *}" 0 2>&1 | grep "sha256\|frames [0-9a-f]" &&
                [[ $(frames "$file${at% *}" 0 2>&1) == "it is cut after "* ]] &&
                ! frames "$file${at% *}" 0 2>/dev/null'
    done
    frames-files "$file" 0 0 >/dev/null
    wanted=$(frames "$file-A.pcapng" 0)
    printf '\006\000\000\000\100' >>"$file-A.pcapng"
    check "agent: the recording of a recorder that gave up may end within a block" eval \
        '[ "$(frames "$file-A.pcapng" 0 1)" == "$wanted" ] &&
            ! frames "$file-A.pcapng" 0 2>/dev/null'
    # Files that nobody can read are not the same.
    (
        config=/dev/null dir=$tmp/nowhere record=(cap0) rec_status=(0)
        # shellcheck source=tools/card-check/agent.sh
        . "$root/tools/card-check/agent.sh"
        # shellcheck disable=SC2329 # called by what is tested
        fault() { echo "fault $1"; }
        # shellcheck disable=SC2329
        tell() { echo "told $1"; }
        same_frames 0
    ) >"$tmp/same" 2>&1 || true
    check "agent: files that cannot be read do not hold the same frames" eval \
        'grep -q "^fault cap0: " "$tmp/same" && ! grep -q "^told" "$tmp/same"'
}
