# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# The part of tools/card-check/root.sh that goes through the steps of a state, writes the line of
# its cards, and measures the rate of the clocks. Sourced, not run.
# shellcheck shell=bash disable=SC2034,SC2154 # sourced; variables of root.sh

# How far above its line a repeat may be and still be steady, ns. Chosen, not derived: above the
# 1386 ns between the smallest and the largest value that the runs of one card gave.
allowance=2000

# refuse_bad_ports PORT...: ends the run, before its first change, when one must not be touched.
refuse_bad_ports() {
    local port problem
    for port in "$@"; do
        problem=$(port_problem "$port" "")
        [ -z "$problem" ] || die "$problem; nothing was changed"
    done
    problem=$(recorded_port "$@")
    [ -z "$problem" ] || die "$problem; nothing was changed"
}

# keep_clock: notes how far the system clock is from the monotonic one, for the end.
keep_clock() {
    local step
    step=$(clocks --step)
    [[ $step =~ ^-?[0-9]+$ ]] || die "the system clock cannot be read"
    keep step "$step"
}

# run_state N [STEP]: all steps of state N that have not passed yet, or STEP alone, then its
# summary; `outcome` gets how it ended. False when the state has not passed. A step that fails does
# not keep the others back, for the person is here once; only a wrong cable does, and the line needs
# every run and the rate of the clocks.
run_state() {
    local name rest failed='' unrated=''
    outcome=
    folder=$data/state-$1
    if [ -n "$again" ] || ! same_pack "$folder"; then
        aside "$folder" old_results || die "the results in $folder cannot be put aside"
    fi
    new_folder "$folder"
    fingerprint >"$folder/fingerprint"
    read_state "$1" >/dev/null || die "$(read_state "$1")"
    ! is_single "$1" || single=1
    take_ports
    [ ! -f "$folder/passed" ] || line_current "$folder" || rm "$folder/passed"
    conf=$folder/first.conf
    write_lines 1000000 >"$conf"
    describe >"$folder/system.txt" 2>&1
    while read -r -u 3 name rest; do
        if [ -n "${2:-}" ] && [ "$name" != "$2" ]; then
            continue
        elif [ "$name" != probe ] && step_passed "$folder" "$name"; then
            say "$name: passed before, kept"
        elif [ "$name" == line ] && [ -n "$failed" ]; then
            say "line: not written, since a run failed"
        elif [ "$name" == line ] && [ -n "$(rate_void)" ]; then
            say "line: not written, since the rate of the clocks $(rate_void)"
            unrated=1
        elif ! do_step "$name" "$rest"; then
            failed="$failed, $name ($reason)"
            [ -z "$cable" ] || break
        fi
    done 3< <(steps "$1")
    reason=
    [ -n "${2:-}$cable" ] || rm -f "$state_dir/old_results"
    summary "$1" >"$folder/summary.txt"
    if [ -n "$cable" ]; then
        outcome="FAILED at once: $cable"
        return 1
    elif [ -n "$failed" ]; then
        outcome="FAILED: ${failed#, }"
        return 1
    elif [ -n "$unrated" ]; then
        outcome="is NOT passed: its runs have passed, but its line needs the rate of the clocks"
        return 1
    fi
    outcome=PASSED
    [ -z "${2:-}" ] || return 0
    remove_schedules "$1"
    touch "$folder/passed"
}

# remove_schedules N: removes the schedules of state N, or of `agent`, which has passed, and that of
# the long run once this has passed, but none that --keep has marked: the pack makes them again.
# Their SHA-256 stay in its folder.
remove_schedules() {
    local id long='' sums=$folder/schedules.sha256
    [ ! -f "$data/state-$(key single_cases)/CC-LONG/passed" ] || long=CC-LONG
    for id in $(schedules_of "$1") $long; do
        [ -d "$schedules/$id" ] && [ ! -e "$schedules/$id/kept" ] || continue
        (cd "$schedules" && sha256sum "$id"/*.sch "$id/$id.table.bin") >>"$sums"
        rm -rf "${schedules:?}/$id"
    done
    # A later command of the state makes some of them again, the same.
    [ ! -f "$sums" ] || sort -u -o "$sums" "$sums"
    rmdir "$schedules" 2>/dev/null
}

# take_ports: looks at the ports of the state once more, keeps their settings and makes them ready.
take_ports() {
    local port
    refuse_bad_ports "${send[@]}" "${record[@]}" ${other:+"$other"}
    keep_clock
    for port in "${send[@]}"; do save_port "$port" sending || die "port $port cannot be read"; done
    for port in "${record[@]}" ${other:+"$other"}; do
        save_port "$port" recording && make_ready "$port" || die "port $port cannot be made ready"
    done
    for port in "${send[@]}"; do
        run sh -c "echo on >'$net/$port/device/power/control'" || die "port $port stays asleep"
    done
}

# only_state N: the command `N`: the state, and the last line.
only_state() {
    if run_state "$1"; then
        last="State $1 PASSED. $(key "after_$1")"
        return 0
    fi
    last="State $1 $outcome. Everything is put back; "
    if [ -n "$cable" ]; then
        last="${last}then the same command again."
    else
        last="${last}leave the cables and give the same command again: runs that passed are kept."
    fi
    return 1
}

# only_rate HOURS: the command `rate`. A rate over fewer hours counts, but is not what was asked
# for: false.
only_rate() {
    measure_rate "$1" || die "$reason"
    last="The rate of the clocks is measured. $(key after_rate)"
    ! rate_passed "$1" || return 0
    last="FAILED: $(fewer_hours "$1"). It is kept and counts for the lines; for $1 h give the same"
    last="$last command again. Everything is put back."
    return 1
}

# fewer_hours HOURS: how many of the HOURS that were asked for the rate was measured over.
fewer_hours() {
    echo "the rate of the clocks is measured over only $(cat "$data/rate/hours") of the $1 h:" \
        "in the others the system clock was not synchronised or was set, or readings are missing"
}

# run_first HOURS: the rate, then state 1, in this one process; what has passed is kept, unless
# --again was given. The probe of state 1 comes before the rate, while the person is still there. A
# rate that fails does not keep state 1 back, which has no line then, unless there is a rate of
# before that counts; everything else that goes wrong ends both. on_exit writes the last lines from
# `rate_said` and `state_said`.
run_first() {
    if [ -z "$again" ] && rate_passed "$1"; then
        rate_said="The rate of the clocks PASSED before."
    else
        part=state
        run_state 1 probe || return 1
        say "The cables are where they have to be. Nobody is needed from here on."
        part=rate
        between
        service_back
        if measure_rate "$1"; then
            rate_said="The rate of the clocks PASSED: measured over $1 h."
            rate_passed "$1" || rate_said="NOT whole: $(fewer_hours "$1"). It counts for the line."
        else
            rate_said="The rate of the clocks FAILED: $reason."
            say "$rate_said State 1 goes on without it."
            [ -n "$(rate_void)" ] || rate_said="$rate_said The one of before still counts."
        fi
        part=state
        between
    fi
    part=state
    run_state 1 && rate_passed "$1"
}

# between: puts everything back between two parts, as at the end of a command, and ends the run when
# that is not whole. A signal waits until it is done.
between() {
    local whole=1
    steering='' readings=''
    put_back || whole=
    heed
    [ -n "$whole" ] || die "not started, since not everything was put back after the part before it"
    speed='' single='' cable='' reason='' outcome=''
    send=() record=() other=''
}

# service_back: waits until the time service, just started again, has the time of its server, at
# most 10 min, and then until the kernel has slewed out the offset it found.
service_back() {
    local i
    say "waiting for the time service"
    for ((i = 0; i < 60; i++)); do
        [[ $(time_service_line) != *" 1 "* ]] || break
        pause 10
    done
    pause 120
}

# first_lines WHOLE: the last lines of `first`: one for each part, then what to do next. WHOLE is
# empty when not everything is put back.
first_lines() {
    local again="the same command again${again:+ without --again}"
    again="$again: about $(in_words "$(time_first "$first")")"
    [ "$part" != rate ] || rate_said="The rate of the clocks FAILED: ${reason:-see the log}."
    if [ "$part" == state ]; then
        state_said="State 1 ${outcome:-FAILED: ${reason:-see the log}}."
    fi
    echo "$rate_said"
    echo "$state_said"
    if [ -z "$1" ]; then
        echo "NOT everything was put back: look into $log_dir/log.txt, then run:" \
            "$restore_hint"
    elif rate_passed "$first" && state_passed 1; then
        key after_1
    elif [ -n "$cable" ]; then
        echo "Everything is put back. Put that right, then $again."
    else
        echo "Everything is put back. Leave the cables and give $again."
    fi
}

# do_step NAME SECONDS: one step in a folder of its own; once more when the sender was late.
do_step() {
    local try
    for try in 1 2; do
        heed
        reason='' sender_late='' cable=''
        dir=$folder/$1
        aside "$dir"
        new_folder "$dir"
        result_file=$dir/result.txt
        say "$1: about $(in_words "$2")"
        note_ports >"$dir/ports-before.txt" 2>&1
        case $1 in
        CC-*) table_run "$1" ;;
        line) make_line ;;
        *) "${1//-/_}" ;;
        esac || fault "$1 was not finished"
        dir=$folder/$1
        clean_up || die "$1: ${reason:+$reason; }the sender or a recorder does not end"
        note_ports >"$dir/ports-after.txt" 2>&1
        heed
        reason=${reason%"; $1 was not finished"}
        ! grep -q PROVISIONAL "$conf" ||
            tell "recorded with a PROVISIONAL timebase_ppb: the rate is not measured"
        if [ -z "$reason" ]; then tell "passed"; else tell "FAILED: $reason"; fi
        (cd "$dir" && find . -type f ! -name SHA256SUMS -exec sha256sum {} +) >"$dir.sums"
        mv "$dir.sums" "$dir/SHA256SUMS"
        if [ -z "$reason" ]; then
            # Before `passed`: no later command may take it for one to clear.
            [ -z "$keep_all" ] || touch "$dir/kept"
            touch "$dir/passed"
            return 0
        fi
        [ -n "$sender_late" ] && [ "$try" -eq 1 ] || return 1
        say "  the sender was at fault, not the card: once more"
    done
}

# clean_up: ends what a step has left running. The sender's set-up stays after a good step, for the
# next one; after a bad one it goes, and the next begins afresh.
clean_up() {
    local status=0 port
    end_run || status=1
    if is_cut; then
        # What fails is tried again after the next step, and at the end.
        link_restore || [ -n "$reason" ] || fault "the link is not put back: $said"
        [ -n "$reason" ] || link_quiet
    fi
    [ -n "$reason" ] || return "$status"
    sender_off || status=1
    for port in "${record[@]}"; do
        ring_back "$port" || status=1
        run ip link set dev "$port" up || status=1
    done
    return "$status"
}

# write_lines [NS]: the recorder's configuration file for the cards of the state: with NS as the
# accuracy, else with the largest there is (worst_of). Without a measured rate that counts it has
# the largest that the recorder takes and says so: a file for the runs, never the line.
write_lines() {
    local port id seen=' ' worst rate evidence
    for port in "${record[@]}"; do
        id=$(card_id "$port")
        [[ $seen != *" $id "* ]] || continue
        seen="$seen$id "
        worst=${1:-$(worst_of "$id" | cut -d' ' -f1)} rate=''
        [ -n "$(rate_void)" ] || rate=$(rate_of "$id")
        evidence=engineering/$(date +%Y%m%d)-$(card_name "$id")
        [ -n "$rate" ] || evidence=PROVISIONAL/rate-not-measured
        echo "card=$id mode=adapter stamp_acc_ns=$worst timebase_ppb=${rate:-100000}" \
            "evidence=$evidence"
    done
}

# worst_of ID: the largest stamp error of a card ID and the file it stands in, of all the runs that
# passed in the folders of this state: those of now, the repeats too, and those of the results that
# were put aside. The largest value of a run scatters by more than 1000 ns from one to the next.
worst_of() {
    local port place file
    for place in "$folder" "$folder".*; do
        for port in "${record[@]}"; do
            grep -q "^port $port card $1 " "$place/system.txt" 2>/dev/null || continue
            for file in "$place"/probe*/"$port".check "$place"/CC-*/"$port".check \
                "$place"/line*/*/*/"$port".check; do
                [ ! -f "$file" ] || ! grep -qx 'result PASS' "$file" ||
                    echo "$(figure "$file" stamp_acc_ns) $file"
            done
        done
    done | sort -n | tail -n 1
}

# make_line: writes the line of each card from the largest value there is (worst_of), and repeats
# CC-10 and CC-100 with it. A repeat above the line raises it. Above it by no more than `allowance`
# it is steady all the same; by more, both runs are repeated once more, at most twice. A card whose
# error still grows then has no line. The line is the largest value measured, no bound.
make_line() {
    local top=$dir raise id over first=$conf value file
    for raise in 0 1 2; do
        dir=$top
        write_lines >"$top/state.conf"
        conf=$top/state.conf over=
        for id in CC-10 CC-100; do
            dir=$top/$raise/$id
            new_folder "$top/$raise" && new_folder "$dir"
            tell "$id with the line of this state"
            if ! table_run "$id"; then
                conf=$first
                return 1
            fi
            within_line || over=1
        done
        if [ -z "$over" ]; then
            conf=$first
            write_lines >"$top/state.conf"
            tell "$(grep '^card=' "$top/state.conf")"
            while read -r id; do
                read -r value file <<<"$(worst_of "$id")"
                tell "$id: the largest of all runs, $value ns, is that in $file"
            done < <(sed 's/^card=\([^ ]*\) .*/\1/' "$top/state.conf")
            return 0
        fi
    done
    conf=$first
    fault "the error was above its line in three repeats"
}

# within_line: no figure of the run in $dir is above the line it was recorded with by more than the
# allowance.
within_line() {
    local port got line status=0
    for port in "${record[@]}"; do
        got=$(figure "$dir/$port.check" stamp_acc_ns)
        line=$(sed -n "s/^card=$(card_id "$port") .*stamp_acc_ns=\([0-9]*\) .*/\1/p" "$conf")
        [ "$got" -gt "$line" ] || continue
        if [ "$got" -le $((line + allowance)) ]; then
            tell "$port: $got ns is above the line of $line ns by no more than $allowance ns:\
 steady, the line gets it"
        else
            tell "$port: $got ns is above the line of $line ns by more than $allowance ns:\
 the line is raised, both runs are repeated"
            status=1
        fi
    done
    return "$status"
}

# describe: the machine, the programs and the cards. The recorder tells its version in the set-up
# line of every recording alone; which program it is stands in the list of digests.
describe() {
    local port
    echo "date $(date '+%F %T %z')"
    echo "kernel $(uname -r) $(uname -v)"
    sed -n 's/^PRETTY_NAME=/system /p' /etc/os-release
    ethtool --version
    phc2sys -v
    setpriv --version
    (cd "$here" && sha256sum bin/* sender/*)
    for port in ${send[@]+"${send[@]}"} "${record[@]}" ${other:+"$other"}; do
        echo "port $port card $(card_id "$port") address $(readlink "$net/$port/device")"
        ethtool -i "$port" | grep -E '^(driver|version|firmware-version|bus-info):'
    done
}

# note_ports: every setting of the ports of the run; it only reads.
note_ports() {
    local port what
    for port in ${send[@]+"${send[@]}"} "${record[@]}" ${other:+"$other"}; do
        echo "== $port"
        ip -d link show dev "$port"
        ethtool "$port"
        for what in -k -l -g -a -T; do ethtool "$what" "$port"; done
        hwstamp_ctl -i "$port"
    done
}

# summary N: everything of the state that the record needs, as text.
summary() {
    echo "State $1 of the card check"
    summary_cables
    if [ -z "$(rate_void)" ]; then
        echo "clocks: $(tr '\n' ';' <"$data/rate/result")"
    else
        echo "clocks: NOT MEASURED; the runs were recorded with a provisional timebase_ppb"
    fi
    cat "$folder/system.txt"
    summary_steps "$1"
}

summary_cables() {
    local i
    for i in "${!send[@]}"; do echo "cable ${send[i]} -> ${record[i]}"; done
}

# summary_steps WHICH: the results of the steps of WHICH, and where the files are.
summary_steps() {
    local name rest
    while read -r name rest; do
        echo
        echo "$name"
        cat "$folder/$name/result.txt" 2>/dev/null || echo "  not made"
    done < <(steps "$1")
    echo
    echo "files: $folder, their SHA-256 in SHA256SUMS of each run, also those of the recordings" \
        "removed after a run that passed; commands: $data/logs"
}

# measure_rate HOURS: run_rate, and what the rate was measured with. Until all that is there, the
# rate of before stays in its place and counts.
measure_rate() {
    run_rate "$1" && rate_identity >"$folder/identity.new" &&
        mv "$folder/identity.new" "$folder/identity" && rate_in_place
}

# rate_in_place: gives a new rate that is whole the place of the one before, which goes aside. The
# next start does it too: a run may have been killed in between.
rate_in_place() {
    [ -f "$data/rate.new/identity" ] || return 0
    aside "$data/rate" && mv "$data/rate.new" "$data/rate"
}

# run_rate HOURS: the rate of the clocks against the system clock, which its time service keeps. The
# ports are on and quiet and their clocks free; nothing is changed until the end. The file `hours`
# gets the hours that counted, of the clock with the fewest, never those asked for. False when it
# failed, `reason` says why; it leaves then nothing for putting back but its ports and `clocks`.
run_rate() {
    local port ports n minutes=${SCOPE_TEST_MINUTES:-$(($1 * 60 + 10))} out line judged value
    local hours=$1
    folder=$data/rate.new
    aside "$folder"
    new_folder "$folder"
    dir=$folder
    result_file=$dir/result.txt
    read -r -a ports <<<"$(key rate_ports)"
    refuse_bad_ports "${ports[@]}"
    record=("${ports[@]}")
    keep_clock
    for port in "${ports[@]}"; do
        if ! save_port "$port" rate || ! make_ready "$port"; then
            fault "port $port cannot be made ready"
            return 1
        fi
    done
    describe >"$dir/system.txt" 2>&1
    note_ports >"$dir/ports-before.txt" 2>&1
    at_rest || return 1
    spawn clocks "$dir/clocks.txt" "$dir/clocks.err" clocks "${ports[@]}"
    for ((n = 0; n <= minutes; n++)); do
        line=$(time_service_line)
        echo "$line" >>"$dir/ntp.txt"
        if [ "$n" -eq 0 ] && [[ $line != *" 1 "* ]]; then
            fault "the time service does not say that the system clock is synchronised"
            return 1
        elif gone "$child"; then
            fault "the clocks cannot be read: $(tail -n 1 "$dir/clocks.err")"
            return 1
        fi
        [ "$n" -eq "$minutes" ] || pause 60
    done
    end_children clocks TERM 5
    note_ports >"$dir/ports-after.txt" 2>&1
    note_steps
    out=$dir/rate.check judged=(rate --clocks "$dir/clocks.txt" --ntp "$dir/ntp.txt")
    for port in "${ports[@]}"; do judged+=(--clock "$port"); done
    log_command card_check "${judged[@]}"
    if ! card_check "${judged[@]}" >"$out" 2>&1; then
        fault "rate: $(grep -m 1 -E '^(fail|card_check:)' "$out")"
        return 1
    fi
    for port in "${ports[@]}"; do
        value=$(figure "$out" "timebase_ppb $port") n=$(figure "$out" "hours $port")
        [ -n "$value" ] && [ -n "$n" ] ||
            { fault "rate: no figure for the clock of $port" && return 1; }
        [ "$n" -ge "$hours" ] || hours=$n
        echo "$(card_id "$port") $value $port"
    done >"$dir/result"
    echo "$hours" >"$dir/hours"
    { cat "$dir/system.txt" "$result_file" "$out" "$dir/result"; } >"$dir/summary.txt"
    say "$(cat "$dir/result")"
}

# at_rest: waits after the ports of `rate` were switched on until no link has come, gone or changed
# its speed for 10 s, 30 s at least and 60 s at most: a card may set its clock when that happens,
# and one step in the measurement voids it. A port without a link is at rest too. The clocks are
# read meanwhile into settling.txt, the changes go to links.txt. A link that is still moving after
# 60 s is noted, no failure. False when the reader does not end.
at_rest() {
    local i n now moving links=() since=() least most quiet
    read -r least most quiet <<<"${SCOPE_TEST_REST:-30 60 10}"
    spawn clocks "$dir/settling.txt" "$dir/settling.err" clocks "${record[@]}"
    : >"$dir/links.txt"
    for n in "${!record[@]}"; do links[n]=$(link_of "${record[n]}") since[n]=0; done
    for ((i = 1; ; i++)); do
        pause 1
        moving=
        for n in "${!record[@]}"; do
            now=$(link_of "${record[n]}")
            if [ "$now" != "${links[n]}" ]; then
                echo "${record[n]} $(date '+%F %T') ${links[n]} -> $now" >>"$dir/links.txt"
                links[n]=$now since[n]=$i
            fi
            [ $((i - since[n])) -ge "$quiet" ] || moving="$moving ${record[n]}"
        done
        [ "$i" -ge "$least" ] || continue
        [ -n "$moving" ] || break
        if [ "$i" -ge "$most" ]; then
            note "${moving# }: the link still changed after $most s; measured all the same"
            break
        fi
    done
    end_children clocks TERM 5 && return 0
    fault "the reader of the clocks does not end"
    return 1
}

# link_of PORT: its carrier and speed as the kernel has them, `-` for one that cannot be read, as
# the speed without a link.
link_of() {
    local carrier='' speed=''
    { read -r carrier <"$net/$1/carrier"; } 2>/dev/null
    { read -r speed <"$net/$1/speed"; } 2>/dev/null
    echo "carrier ${carrier:--} speed ${speed:--}"
}

# note_steps: notes for every port of `rate` how often its clock moved by more than a crystal does,
# and by how much at most, in the wait and in the measurement, and how often its link changed.
note_steps() {
    local port
    for port in "${record[@]}"; do
        note "$port: in the wait $(clock_steps "$dir/settling.txt" "$port")," \
            "$(grep -c "^$port " "$dir/links.txt") changes of its link;" \
            "in the measurement $(clock_steps "$dir/clocks.txt" "$port")"
    done
}

# clock_steps FILE PORT: the steps of the clock of PORT in the readings of FILE, by the rule of
# card_check rate: it moved against the system clock by more than 100 ppm of the time between two
# readings, their widths and the step of the system clock; a step of the system clock itself above
# 1 ms is not the card's. In perl, whose whole numbers hold these times.
clock_steps() {
    # shellcheck disable=SC2016 # the variables are perl's
    perl -MPOSIX=strftime -e '
        use integer;
        my ($file, $port) = @ARGV;
        my ($steps, $largest, $at, @last) = (0, 0, 0);
        open(my $in, "<", $file) or print("not read") && exit;
        while (<$in>) {
            my ($name, @now) = split;
            next unless @now == 4 && $name eq $port;
            if (@last) {
                my $system = abs($now[3] - $last[3]);
                my $moved = $now[1] - $last[1];
                my $elapsed = ($now[0] - $now[3]) - ($last[0] - $last[3]);
                my $limit = $elapsed / 10000 + $last[2] + $now[2] + $system;
                if ($system <= 1000000 && abs($moved) > $limit) {
                    $steps++;
                    ($largest, $at) = ($moved, $now[0]) if abs($moved) > abs($largest);
                }
            }
            @last = @now;
        }
        print "$steps steps of its clock";
        print ", the largest $largest ns at ", strftime("%F %T", localtime($at / 1000000000))
            if $steps;
    ' "$1" "$2"
}
