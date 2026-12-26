# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# The part of tools/card-check/root.sh that changes the machine and puts it back: the settings of
# the ports, the sender's set-up and the processes started. Before a setting is changed its old
# value is in a file below `state_dir`, before a process is waited for its number is; put_back
# works from these files alone, so it does the same after a run that was killed. Sourced, not run.
# shellcheck shell=bash disable=SC2034,SC2154 # sourced; variables of root.sh

# keep FILE TEXT: writes TEXT to FILE of the state folder, whole or not at all; false for an empty
# TEXT, which is no value but a reading that failed.
keep() {
    [ -n "$2" ] || return 1
    printf '%s\n' "$2" >"$state_dir/$1.new" && mv "$state_dir/$1.new" "$state_dir/$1"
}

# keep_first FILE TEXT: the same, unless there is such a file: the first value is the old one.
keep_first() { [ -f "$state_dir/$1" ] || keep "$1" "$2"; }

# look PID: sets `state_of`, `parent` and `started` of the process: its state, the number of its
# parent and its start time, which tells it from a later one with its number. False when there is
# none. The shell itself reads /proc/PID/stat, so that no command can fail (proc(5): behind the
# name, which may hold anything, are the state, the parent and, 17 words on, the start in ticks from
# the boot); `ps` serves in tests on a system without /proc.
look() {
    local line='' words _
    state_of='' parent='' started=''
    if [ -r /proc/self/stat ]; then
        { read -r -d '' line <"/proc/$1/stat"; } 2>/dev/null
        [ -n "$line" ] || return 1
        read -r -a words <<<"${line##*) }"
        state_of=${words[0]} parent=${words[1]} started=${words[19]}
        return 0
    fi
    for _ in 1 2 3; do
        line=$(ps -p "$1" -o stat= -o ppid= -o lstart= 2>/dev/null)
        # 1: no such process; anything else without a line is a `ps` that failed.
        case $? in 0) break ;; 1) return 1 ;; esac
    done
    read -r state_of parent started <<<"$line"
    [ -n "$started" ]
}

# gone PID: true when the process has ended, also when nobody has asked for its status yet.
gone() { ! look "$1" || [[ $state_of == [ZX]* ]]; }

# spawn ROLE OUT ERR COMMAND...: starts COMMAND in a process group of its own, with its number and
# its start time written down; `child` gets the number. The start is `-` when it had ended already.
spawn() {
    local role=$1 out=$2 err=$3
    shift 3
    log_command "$@"
    set -m
    "$@" </dev/null >"$out" 2>"$err" 9>&- &
    child=$!
    set +m
    look "$child"
    echo "$child $role ${started:--}" >>"$state_dir/children" ||
        die "the start of $role cannot be written down"
    heed
}

# signal_child SIGNAL PID: only while PID is a child of this process: bash may have asked for the
# status of one that has ended, and another process have its number now.
signal_child() { look "$2" && [ "$parent" == "$$" ] && kill "-$1" "$2" 2>/dev/null; }

# ended PID START: true when the process that started at START has ended, also when another one has
# its number now.
ended() { gone "$1" || [ "$started" != "$2" ]; }

# end_children ROLE SIGNAL SECONDS: ends the processes started as ROLE; kills one that has not ended
# after SECONDS. False when one is still there, or one that may be ours but may be another's: that
# is said and left alone.
end_children() {
    local pid role start began i status=0
    [ -f "$state_dir/children" ] || return 0
    while read -r pid role start; do
        if [ "$role" != "$1" ] || gone "$pid"; then continue; fi
        # A child of this process is ours whatever is written down.
        if [ "$parent" != "$$" ] && [ "$started" != "$start" ]; then
            [ "${start:--}" == - ] || continue
            say "process $pid has the number of a $role whose start is not known; look at it"
            status=1
            continue
        fi
        began=$started
        kill "-$2" "$pid" 2>/dev/null
        for ((i = 0; i < $3 * 10; i++)); do
            sleep 0.1
            ended "$pid" "$began" && continue 2
        done
        kill -KILL "$pid" 2>/dev/null
        say "$role (process $pid) did not end in $3 s and is killed"
        sleep 0.5
        ended "$pid" "$began" || status=1
    done <"$state_dir/children"
    return "$status"
}

# end_agent: ends a capture through the packed agent, then the agent, which puts its cards back; so
# no clock may follow another by then. A stop takes STOP_S (capture/ends.rs of the agent) at most;
# both get more here.
end_agent() {
    local pid role status=0
    [ -f "$state_dir/children" ] || return 0
    while read -r pid role _; do
        if [ "$role" != agent ] || gone "$pid"; then continue; fi
        steering=
        [ ! -f "$state_dir/sender" ] || setup_now free || true
        break
    done <"$state_dir/children"
    end_children capture INT 60 || status=1
    end_children agent TERM 90 || status=1
    return "$status"
}

# end_run: ends all programs of a step, those that send first. False when one is left.
end_run() {
    local status=0
    readings=''
    end_children setup TERM 40 || status=1
    end_children txs TERM 5 || status=1
    end_agent || status=1
    end_children recorder INT 30 || status=1
    end_children clocks TERM 5 || status=1
    return "$status"
}

# ring_back PORT: its receive ring as it was before case-ring, when that is kept.
ring_back() {
    local value file=$state_dir/ports/$1/ring
    [ -f "$file" ] || return 0
    read -r value <"$file" && run ethtool -G "$1" rx "$value" && rm -f "$file"
}

# none_left: false, and says which, when a process that this run started is still there. It is then
# written down for the next putting back, which ends it.
none_left() {
    local pid status=0
    for pid in $(jobs -rp); do
        gone "$pid" && continue
        say "process $pid, started by this run, still runs"
        echo "$pid left $started" >>"$state_dir/children"
        status=1
    done
    return "$status"
}

# link_setting PORT: its speed as the arguments of `ethtool -s`; `unknown` for a fixed speed without
# a link, which the driver does not tell.
link_setting() {
    ethtool "$1" | awk '
        BEGIN {
            split("10baseT/Half 10baseT/Full 100baseT/Half 100baseT/Full 1000baseT/Half " \
                "1000baseT/Full", names, " ")
            for (i = 1; i <= 6; i++) bit[names[i]] = 2 ^ (i - 1)
        }
        /^[ \t]*Advertised link modes:/ { modes = 1; sub(/.*modes:/, "") }
        modes && /:/ { modes = 0 }
        modes { for (i = 1; i <= NF; i++) if ($i in bit) mask += bit[$i] }
        $1 == "Speed:" { speed = $2 }
        $1 == "Duplex:" { duplex = tolower($2) }
        $1 == "Auto-negotiation:" { auto = $2 }
        END {
            if (auto == "on" && mask) printf "autoneg on advertise 0x%03x\n", mask
            else if (auto == "on") print "autoneg on"
            else if (auto == "off" && speed ~ /^[0-9]+Mb\/s$/ && duplex ~ /^(full|half)$/)
                printf "speed %d duplex %s autoneg off\n", speed, duplex
            else print "unknown"
        }'
}

# steering_files PORT: the files of its packet steering.
steering_files() {
    local file
    for file in "$net/$1/queues"/rx-*/rps_cpus "$net/$1/queues"/rx-*/rps_flow_cnt; do
        [ ! -f "$file" ] || echo "$file"
    done
}

# save_port PORT KIND: keeps the settings of PORT that are to be put back. KIND: `recording`;
# `rate`, whose speed nobody changes; `sending`, whose speed stays as tools/sender/setup.sh sets it
# and whose packet steering nobody changes.
save_port() {
    local flags ipv6=$proc/sys/net/ipv6/conf/$1/disable_ipv6 file value n=0
    mkdir -p "$state_dir/ports/$1" || return 1
    flags=$(cat "$net/$1/flags") || return 1
    keep_first "ports/$1/power" "$(cat "$net/$1/device/power/control")" || return 1
    # ARP on, multicast on, switched on.
    value="$(((flags & 0x80) ? 0 : 1)) $(((flags & 0x1000) ? 1 : 0)) $((flags & 1))"
    keep_first "ports/$1/flags" "$value" || return 1
    [ ! -f "$ipv6" ] || keep_first "ports/$1/ipv6" "$(cat "$ipv6")" || return 1
    [ "$2" != sending ] || return 0
    value=$(link_setting "$1")
    if [ "$2" == rate ]; then
        :
    elif [ "$value" == unknown ]; then
        say "the speed of $1 is fixed, but it has no link to read it from: it will not be put back"
    else
        keep_first "ports/$1/speed" "$value" || return 1
    fi
    while read -r file; do
        value=$(cat "$file")
        [ -n "$value" ] || return 1
        [[ $value =~ ^[0,]*$ ]] || keep_first "ports/$1/steering.$n" "$file $value" || return 1
        n=$((n + 1))
    done < <(steering_files "$1")
}

# make_ready PORT: a saved port becomes a quiet recording port, still at its old speed; then every
# setting is read back.
make_ready() {
    local port=$1 file
    run sh -c "echo on >'$net/$port/device/power/control'"
    if [ -f "$state_dir/ports/$port/ipv6" ]; then
        run sysctl -q -w "net/ipv6/conf/$port/disable_ipv6=1"
    fi
    run ip link set dev "$port" arp off multicast off
    while read -r file; do
        [[ $(cat "$file") =~ ^[0,]*$ ]] || run sh -c "echo 0 >'$file'"
    done < <(steering_files "$port")
    run phc_ctl "$port" freq 0 || return 1
    run ip link set dev "$port" up
    is_ready "$port"
}

is_ready() {
    local flags file ipv6=$proc/sys/net/ipv6/conf/$1/disable_ipv6 bad=
    flags=$(cat "$net/$1/flags")
    [ $((flags & 0x1)) -ne 0 ] || bad="$bad it is off;"
    [ $((flags & 0x80)) -ne 0 ] || bad="$bad ARP is on;"
    [ $((flags & 0x1000)) -eq 0 ] || bad="$bad multicast is on;"
    [ ! -f "$ipv6" ] || [ "$(cat "$ipv6")" == 1 ] || bad="$bad IPv6 is on;"
    [ "$(cat "$net/$1/device/power/control")" == on ] || bad="$bad it may go to sleep;"
    while read -r file; do
        [[ $(cat "$file") =~ ^[0,]*$ ]] || bad="$bad packet steering is on;"
    done < <(steering_files "$1")
    [ -z "$bad" ] || say "port $1 is not ready:$bad"
    [ -z "$bad" ]
}

# put_back_port PORT: every setting that is kept; what fails stays kept. False when one failed.
put_back_port() {
    local port=$1 dir=$state_dir/ports/$1 status=0 file path value arp multicast up
    [ -d "$dir" ] || return 0
    # A value that a killed run had not yet given its name: nothing was changed for it.
    rm -f "$dir"/*.new
    ring_back "$port" || status=1
    if [ -f "$dir/speed" ]; then
        # shellcheck disable=SC2086 # several arguments in one file
        read -r value <"$dir/speed" && run ethtool -s "$port" $value &&
            rm -f "$dir/speed" || status=1
    fi
    for file in "$dir"/steering.*; do
        [ -f "$file" ] || continue
        read -r path value <"$file"
        # The recorder leaves one queue: the files of the others are gone.
        if [ ! -f "$path" ] || run sh -c "echo '$value' >'$path'"; then
            rm -f "$file"
        else
            status=1
        fi
    done
    if [ -f "$dir/ipv6" ]; then
        read -r value <"$dir/ipv6" &&
            run sysctl -q -w "net/ipv6/conf/$port/disable_ipv6=$value" &&
            rm -f "$dir/ipv6" || status=1
    fi
    if [ -f "$dir/flags" ]; then
        read -r arp multicast up <"$dir/flags"
        run ip link set dev "$port" arp "$(on_off "$arp")" multicast "$(on_off "$multicast")" \
            "$([ "$up" -eq 1 ] && echo up || echo down)" && rm -f "$dir/flags" || status=1
    fi
    if [ -f "$dir/power" ]; then
        read -r value <"$dir/power" &&
            run sh -c "echo '$value' >'$net/$port/device/power/control'" &&
            rm -f "$dir/power" || status=1
    fi
    rmdir "$dir" 2>/dev/null || status=1
    [ "$status" -eq 0 ] || say "port $port is not put back whole; its old settings are in $dir"
    return "$status"
}

on_off() { [ "$1" -eq 1 ] && echo on || echo off; }

# setup_now VERB...: runs tools/sender/setup.sh for the set-up that is kept, in the foreground.
setup_now() {
    local a b owner
    read -r a b owner <"$state_dir/sender"
    log_command setup.sh "$1" "$a" "$b" "$owner"
    bash "$here/sender/setup.sh" "$1" "$a" "$b" "$owner" >>"$log_dir/tools.log" 2>&1 9>&-
}

# put_back: ends and puts back everything there is a file for. The order: the sender stops; the
# packed agent and the recorders stop, and have ended; no clock follows another any more; the link
# is closed and its preparation undone; the recording ports; the sender's ports, stamps, the
# kernel's TAI offset and the time service (setup.sh stop); on/off and multicast of the sending
# ports, with IPv6 and ARP once more; at last the look at the system clock. A step that fails does
# not keep the others back; false when there was one. No signal ends it.
put_back() {
    local status=0 dir sending=' ' a b putting_back=1
    is_left || return 0
    say "putting everything back"
    end_children left TERM 5 || status=1
    end_run || status=1
    if [ -f "$state_dir/sender" ]; then
        read -r a b _ <"$state_dir/sender"
        sending=" $a $b "
        # Fails when its start has undone itself already.
        setup_now free || true
    fi
    link_restore || status=1
    for dir in "$state_dir/ports"/*; do
        [ -d "$dir" ] || continue
        [[ $sending == *" ${dir##*/} "* ]] || put_back_port "${dir##*/}" || status=1
    done
    if [ -f "$state_dir/sender" ]; then
        if setup_now stop; then
            rm -f "$state_dir/sender"
        else
            say "the sender's set-up is not undone whole (setup.sh stop failed)"
            status=1
        fi
    fi
    for dir in "$state_dir/ports"/*; do
        [ -d "$dir" ] || continue
        [[ $sending != *" ${dir##*/} "* ]] || put_back_port "${dir##*/}" || status=1
    done
    system_clock_kept || status=1
    none_left || status=1
    results_back || status=1
    if [ "$status" -eq 0 ]; then
        rm -rf "${state_dir:?}/ports"
        rm -f "$state_dir/children" "$state_dir/step" "$state_dir"/*.new
        say "everything is put back"
    fi
    return "$status"
}

# results_back: the results that were put aside for new ones come back, unless one of the new runs
# has passed (the probe is none), or the command came to its end, which removes the note. What there
# is of the new ones goes aside.
results_back() {
    local old new
    [ -f "$state_dir/old_results" ] || return 0
    read -r old <"$state_dir/old_results"
    new=${old%.*}
    if [ -d "$old" ] && has_passed "$old" && ! has_passed "$new"; then
        if ! aside "$new" || ! mv "$old" "$new"; then
            say "the results of before are not back in $new; they are in $old"
            return 1
        fi
        say "the results of before are back in $new; what this run has is beside them"
    fi
    rm -f "${state_dir:?}/old_results"
}

# has_passed FOLDER: a run in it has passed, the probe aside.
has_passed() {
    local step
    for step in "$1"/*/; do
        step=${step%/}
        [ ! -f "$step/passed" ] || [[ ${step##*/} == probe* ]] || return 0
    done
    return 1
}

# system_clock_kept: says whether the system clock was set since the start. False when it was, by
# more than 1 ms, or when nobody knows.
system_clock_kept() {
    local before after moved
    [ -f "$state_dir/step" ] || return 0
    read -r before <"$state_dir/step"
    nap 3
    # The system clock less the monotonic one changes only when the system clock is set, never when
    # it is slewed.
    after=$(clocks --step)
    if ! [[ $after =~ ^-?[0-9]+$ ]]; then
        say "whether the system clock jumped is not known: it cannot be read"
        return 1
    fi
    moved=$((after - before))
    if [ "${moved#-}" -gt 1000000 ]; then
        say "the system clock JUMPED by $moved ns since the start"
        # The jump has been told; a second putting back would find the same one for ever.
        rm -f "$state_dir/step"
        return 1
    fi
    say "the system clock did not jump ($moved ns)"
}
