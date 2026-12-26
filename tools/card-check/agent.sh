# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# The part of tools/card-check/root.sh for the command `agent`: the packed capture agent, with the
# packed recorder and its configuration file, records on the cables of state 1 what the sender
# sends; all its files are compared. Nothing is installed. Sourced, not run.
#
# The agent sets the speed of the recording ports when a capture starts and puts it back when that
# ends, which cuts the link and sets the clocks of these cards back to UTC. So, as in the probe,
# each capture starts with the sending ports off, before any clock is followed, and the clocks are
# let go before it is stopped (let_go).
# shellcheck shell=bash disable=SC2034,SC2154 # sourced; variables of root.sh

# run_agent: all steps of `agent`, anew each time, and their summary; it reads the results of the
# states and of the rate, and changes none.
run_agent() {
    local name rest failed=''
    folder=$data/agent
    aside "$folder" old_results || die "the results in $folder cannot be put aside"
    new_folder "$folder"
    read_state 1 >/dev/null || die "$(read_state 1)"
    # The port that nobody uses has no part here.
    other=''
    take_ports
    conf=$here/capture-recorder.conf
    cp "$conf" "$folder/"
    { describe && echo "agent $("$here/bin/softes664-scope" --version)"; } \
        >"$folder/system.txt" 2>&1
    while read -r -u 3 name rest; do
        do_step "$name" "$rest" && continue
        failed="$failed, $name ($reason)"
        [ -z "$cable" ] || break
    done 3< <(steps agent)
    [ -n "$cable" ] || rm -f "$state_dir/old_results"
    agent_summary >"$folder/summary.txt"
    if [ -z "$failed" ]; then
        last="The new agent PASSED on these cards. Leave the cables as they are. The results:"
        last="$last $folder/summary.txt"
        return 0
    fi
    last="The new agent FAILED: ${failed#, }."
    [ -z "$cable" ] || last="The new agent FAILED at once: $cable."
    last="$last Everything is put back; then the same command again, it makes all steps anew."
    return 1
}

agent_summary() {
    echo "The capture agent of the pack on the cables of state 1"
    summary_cables
    cat "$folder/system.txt"
    summary_steps agent
}

agent_100() { agent_step CC-100; }
agent_10() { agent_step CC-10; }
agent_link_down() { agent_step CC-S cut; }

# agent_step ID [CUT]: a new agent, one capture of schedule ID over every cable, stopped after the
# last frame, and the comparison of its files. With CUT the link of the second cable is cut before
# the stop: that recording has to end with 1, for this cause, with every frame in all its files.
agent_step() {
    local i port cut=${2:-}
    held=()
    sender_off || return 1
    for port in "${send[@]}"; do run ip link set dev "$port" down; done
    # As they were, so that the agent has something to set; at a speed that it has set already it
    # would not show whether it puts one back.
    for port in "${record[@]}"; do old_speed "$port" || return 1; done
    [ -z "$cut" ] || prepare_cut || return 1
    links_gone
    # The agent leaves its cards alone from the start of the capture until its stop.
    start_agent && start_capture "$1" && count_from || return 1
    recorder_rights
    sender_on "$(schedule_speed "$1")" && links || return 1
    # With CUT only to see that the clock which the system clock follows stays at TAI.
    if [ -n "$cut" ]; then
        start_clocks "${send[0]}"
    else
        start_clocks "${send[@]}" "${record[@]}"
    fi
    play run "$1" "${!send[@]}" || return 1
    played run "$1" "${!send[@]}"
    if [ -z "$cut" ]; then
        # A reading after the last frame is needed.
        pause 1
        stop_clocks
    fi
    let_go && count_to || return 1
    if [ -n "$cut" ]; then
        stop_clocks
        cut_link || return 1
    fi
    stop_capture ${cut:+1} || return 1
    stop_agent
    [ -z "$cut" ] || link_back || return 1
    for i in "${!record[@]}"; do
        cards_back "${record[i]}"
        sent "$i" run "$1"
        [ -n "$cut" ] || with_clocks "$i"
        # shellcheck disable=SC2086 # several arguments
        judge "$i" ${lost[i]} ${cut:+--want-status "${rec_status[i]}"}
        same_frames "$i"
    done
    [ -z "$cut" ] || cut_named
    viewer_file "$cut"
    [ -z "$reason" ]
}

# viewer_file CUT: the viewer reads its file, and what that ends with are the numbers of the frames
# in it and of those dropped: none, or not known when a recorder gave up, as with CUT.
viewer_file() {
    local file=$dir/capture.scope.pcapng found wanted="frames ${held[*]-}, drops 0 0"
    [ -z "$1" ] || wanted="frames ${held[*]-}, drops unknown"
    if ! "$here/bin/softes664-scope" info "$file" >"$dir/viewer.txt" 2>&1; then
        fault "the viewer cannot read its file: $(tail -n 1 "$dir/viewer.txt")"
        return 1
    fi
    tell "the viewer file: $(grep -m 1 '^drops:' "$dir/viewer.txt")"
    if ! found=$(statistics_of "$file" 2>&1); then
        fault "the viewer file: $found"
    elif [ "$found" != "$wanted" ]; then
        fault "the viewer file: its statistics say $found, not $wanted"
    fi
}

# old_speed PORT: the speed it had before this command, where that is known.
old_speed() {
    local value file=$state_dir/ports/$1/speed
    [ -f "$file" ] || return 0
    read -r value <"$file"
    # shellcheck disable=SC2086 # several arguments in one file
    run ethtool -s "$1" $value && return 0
    fault "the speed of $1 cannot be set"
    return 1
}

ms_since() { echo $((($(date +%s%N) - $1) / 1000000)); }

# start_agent: the agent, as the calling user with the two rights of its service, with a
# configuration, a socket and a data folder of its own; waits until it answers.
start_agent() {
    local began i nets=(A B)
    new_folder "$here/agent" && new_folder "$dir/agent" || return 1
    socket=$here/agent/socket
    {
        echo "socket = \"$socket\""
        echo "data_dir = \"$dir/agent\""
        echo "recorder = \"$here/bin/softes664-capture-agent\""
        echo "recorder_config = \"$conf\""
        for i in "${!record[@]}"; do
            printf '\n[[port]]\nname = "%s"\nend_system = "card-check"\nnetwork = "%s"\n' \
                "${record[i]}" "${nets[i]}"
        done
    } >"$dir/agent.toml"
    began=$(date +%s%N)
    spawn agent "$dir/agent.out" "$dir/agent.err" "${as_user[@]}" \
        "$here/bin/softes664-scope" agent --config "$dir/agent.toml"
    agent_pid=$child
    # It gives up itself after 20 s without the cards or their clocks.
    until "$here/bin/softes664-scope" status --host "unix://$socket" >"$dir/status.txt" 2>&1; do
        if gone "$agent_pid" || [ "$(ms_since "$began")" -gt 50000 ]; then
            fault "the agent does not start: $(tail -n 1 "$dir/agent.err")"
            return 1
        fi
        tick
        sleep 0.1
    done
    tell "the agent answered after $(ms_since "$began") ms"
}

# start_capture ID: a capture of both ports with the table of schedule ID, by a client without a
# right; not in the reservation around this command, which another agent holds.
start_capture() {
    local began
    began=$(date +%s%N)
    spawn capture "$dir/capture.out" "$dir/capture.err" setpriv --reuid "$uid" --regid "$gid" \
        --groups "$groups" --no-new-privs --inh-caps=-all --ambient-caps=-all \
        --bounding-set=-all env -u SCOPE_RESERVATION "$here/bin/softes664-scope" capture \
        --host "unix://$socket" --table "$schedules/$1/$1.table.bin" --recording --pcap \
        -o "$dir/capture.scope.pcapng"
    capture_pid=$child
    until grep -q '^started ' "$dir/capture.err"; do
        if gone "$capture_pid" || [ "$(ms_since "$began")" -gt 60000 ]; then
            fault "the capture does not start: $(tail -n 1 "$dir/capture.err")"
            return 1
        fi
        tick
        sleep 0.05
    done
    tell "the capture started after $(ms_since "$began") ms"
}

# recorder_rights: the rights of the running recorders, one for each port, which are the processes
# of the packed program: CAP_NET_RAW and CAP_NET_ADMIN, bits 13 and 12, and no other.
recorder_rights() {
    local exe rights n=0
    for exe in "$proc"/[0-9]*/exe; do
        [ "$exe" -ef "$here/bin/softes664-capture-agent" ] || continue
        rights=$(awk '$1 == "CapEff:" { print $2 }' "${exe%/exe}/status")
        n=$((n + 1))
        tell "recorder: CapEff $rights"
        [ "$rights" == 0000000000003000 ] || fault "a recorder has the rights $rights"
    done
    [ "$n" -eq "${#record[@]}" ] || fault "$n recorders run, not ${#record[@]}"
}

# let_go: no clock follows another any more; the sending ports stay on.
let_go() {
    steering=
    setup free
}

# stop_capture [WANTED]: asks the capture to end, as Ctrl-C does, and waits until its files are
# there; it must end with status WANTED (0). `rec_status` gets that of each recorder, by the name
# the agent gave its file.
stop_capture() {
    local began i code=0 nets=(A B) file
    began=$(date +%s%N)
    signal_child INT "$capture_pid"
    until grep -q '^stopped ' "$dir/capture.err" || gone "$capture_pid"; do
        [ "$(ms_since "$began")" -le 90000 ] || break
        tick
        sleep 0.05
    done
    tell "the capture stopped after $(ms_since "$began") ms"
    wait_child "$capture_pid" 120 || code=$?
    tell "its files were there after $(ms_since "$began") ms, status $code"
    grep -E '^(agent.toml|cards|port) ' "$dir/capture.out" >>"$result_file"
    if [ "$code" -ne "${1:-0}" ]; then
        fault "the capture ended with $code: $(tail -n 1 "$dir/capture.err")"
    fi
    for i in "${!record[@]}"; do
        file=$dir/capture-${nets[i]}.pcapng
        rec_status[i]=0
        [ -f "$file" ] || { file=$file.failed && rec_status[i]=1; }
        # The name that judge takes.
        if ! ln "$file" "$dir/${record[i]}.pcapng"; then
            fault "there is no recording of ${record[i]}"
            return 1
        fi
    done 2>>"$log_dir/tools.log"
}

stop_agent() {
    local began code=0
    began=$(date +%s%N)
    signal_child TERM "$agent_pid"
    wait_child "$agent_pid" 90 || code=$?
    tell "the agent ended after $(ms_since "$began") ms, status $code"
    [ "$code" -eq 0 ] || fault "the agent ended with $code: $(tail -n 1 "$dir/agent.err")"
}

# cards_back PORT: the agent has left PORT on and at the speed it found.
cards_back() {
    local was now
    [ $(($(cat "$net/$1/flags") & 1)) -eq 1 ] || fault "the agent left $1 off"
    was=$(cat "$state_dir/ports/$1/speed" 2>/dev/null) now=$(link_setting "$1")
    if [ -z "$was" ] || [ "$now" == unknown ]; then
        note "$1: whether the agent put its speed back cannot be seen"
    elif [ "$now" != "$was" ]; then
        fault "the agent left $1 at \"$now\", not at \"$was\""
    else
        tell "$1: its speed is put back: $now"
    fi
}

# cut_named: with the link cut the client names the cause, and no other port fails.
cut_named() {
    local line
    line=$(grep "port ${record[second]}: .*the carrier is absent at the end read" \
        "$dir/capture.err")
    tell "${line:-no word of the carrier}"
    [ -n "$line" ] || fault "the capture does not name the cause of its end"
    [ "${rec_status[*]}" == "0 1" ] || fault "the recorders ended with ${rec_status[*]}, not 0 1"
}

# same_frames I: the recorder's file of cable I, the viewer file and the pcap hold the same frames
# in the same order with the same time stamps, and each is read to its end.
same_frames() {
    local port=${record[$1]} nets=(A B) wanted found name file interface
    # A recorder that gave up may leave a block that is not whole.
    # shellcheck disable=SC2086 # no argument for the status 0
    if ! wanted=$(frames_of "$dir/$port.pcapng" 0 ${rec_status[$1]/0/} 2>&1); then
        fault "$port: the recording: $wanted"
        return 1
    fi
    held[$1]=${wanted%% *}
    while read -r file interface name; do
        if ! found=$(frames_of "$dir/$file" "$interface" 2>&1); then
            fault "$port: the $name: $found"
        elif [ "$found" != "$wanted" ]; then
            fault "$port: the recording holds $wanted, the $name $found"
        else
            tell "$port: recording and $name hold the same $wanted"
        fi
    done <<<"capture.scope.pcapng $1 viewer file
capture-${nets[$1]}.pcap 0 pcap"
}

# statistics_of FILE: what the statistics say that a viewer file ends with (docs/file-format.md,
# `stats`), for each network: "frames N N, drops N N", or "drops unknown". False, with the reason on
# stderr, for a file without them.
statistics_of() {
    # shellcheck disable=SC2016 # the variables are perl's
    perl -e '
        open(my $in, "<:raw", $ARGV[0]) or die "it cannot be opened\n";
        sub end {
            seek($in, -$_[0], 2) && read($in, my $text, $_[0]) or die "it is no pcapng\n";
            return $text;
        }
        # The last word of a file is the length of its last block.
        my $length = unpack("V", end(4));
        my $block = end($length);
        my ($type, $first, $number, $kind) = unpack("V3 v", $block);
        die "it ends without its statistics\n"
            if $length < 20 || $type != 0xBAD || $first != $length || $number || $kind != 3;
        my %value;
        for (my $at = 16; $at + 8 < $length;) {
            my ($tag, $size) = unpack("v x2 V", substr($block, $at, 8));
            $value{$tag} = join(" ", unpack("Q<*", substr($block, $at + 8, $size)));
            $at += 8 + $size + (-$size & 3);
        }
        printf("frames %s, drops %s\n", map { $value{$_} // "unknown" } 1, 2);' "$1"
}

# frames_of FILE INTERFACE [CUT]: how many frames of INTERFACE are in FILE, a pcapng or a pcap
# (which has the one interface 0), and the SHA-256 over time stamp (ns), length and bytes of each.
# For the files of agent and recorder only: little-endian, stamps in ns. False, with the reason on
# stderr, when FILE does not end with a whole block or frame; with CUT what follows the last whole
# one is not read.
frames_of() {
    # shellcheck disable=SC2016 # the variables are perl's
    perl -e '
        my ($file, $interface, $may_be_cut) = @ARGV;
        my $count = 0;
        open(my $in, "<:raw", $file) or die "it cannot be opened\n";
        my $adder = open(my $sum, "|-", "sha256sum") or die "no sum\n";
        binmode($sum);
        # take: so many bytes, nothing at the end of the file; need: what has to follow.
        sub take {
            my $size = read($in, my $text, $_[0]);
            die "it cannot be read\n" unless defined $size;
            die "cut\n" if $size && $size != $_[0];
            return $size == $_[0] ? $text : undef;
        }
        sub need { return $_[0] ? take($_[0]) // die "cut\n" : "" }
        sub frame {
            print $sum pack("Q< V", $_[0], length $_[1]), $_[1];
            $count++;
        }
        sub pcap {
            need(20);
            while (defined(my $head = take(16))) {
                my ($seconds, $ns, $size) = unpack("V3", $head);
                frame($seconds * 1000000000 + $ns, need($size));
            }
        }
        sub pcapng {
            my $kind = 0x0A0D0D0A;
            while (1) {
                my $size = unpack("V", need(4));
                die "a block has the length $size\n" if $size < 12 || $size % 4;
                my $body = need($size - 12);
                die "a block has two lengths\n" if unpack("V", need(4)) != $size;
                if ($kind == 6) {
                    die "a block is too short\n" if length $body < 20;
                    my ($of, $high, $low, $length) = unpack("V4", $body);
                    die "a block is too short\n" if length $body < 20 + $length;
                    frame($high << 32 | $low, substr($body, 20, $length)) if $of == $interface;
                }
                $kind = unpack("V", take(4) // return undef);
            }
        }
        eval {
            my $kind = unpack("V", take(4) // "") // 0;
            if ($kind == 0xA1B23C4D) { pcap() }
            elsif ($kind == 0x0A0D0D0A) { pcapng() }
            else { die "it is no pcap and no pcapng\n" }
        };
        if ($@ && !($may_be_cut && $@ eq "cut\n")) {
            kill("KILL", $adder);
            close($sum);
            die $@ eq "cut\n" ? "it is cut after $count frames\n" : $@;
        }
        $| = 1;
        print "$count frames ";
        close($sum) or die "no sum\n";' "$@" | sed 's/ *-$//'
    return "${PIPESTATUS[0]}"
}
