# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Jobs of tools/test-card-check.sh: pack, wrong use, what is refused before anything is changed,
# the word about tmux, the other programs.
# shellcheck shell=bash disable=SC2016,SC2034,SC2154 # sourced by job.sh; conditions of `check`

job_pack() {
    here=$tmp/pack1
    "$fake/tools/card-check.sh" pack "$here" >"$out"
    check "pack: all programs, with a list that sha256sum accepts" \
        bash -c "cd '$here' && sha256sum -c --quiet SHA256SUMS && [ -x bin/card_check ] &&
            [ -f sender/clocks.c ] && [ -f ports.toml ] && [ -x bin/softes664-scope ] &&
            grep -q ^card= capture-recorder.conf && [ \$(wc -l <SHA256SUMS) -eq 21 ]"
    (umask 002 && "$fake/tools/card-check.sh" pack "$tmp/pack3" >"$out")
    check "pack: nobody else may write in it, whatever the umask" eval \
        '[ -s "$tmp/pack3/SHA256SUMS" ] && [ -z "$(find "$tmp/pack3" -perm -020)" ]'

    for wrong in "$here" "$tmp/pack2 $tmp/no-ports"; do
        read -ra args <<<"$wrong"
        status=0
        "$fake/tools/card-check.sh" pack "${args[@]}" >"$out" 2>&1 || status=$?
        check "pack: a folder that exists, a ports file that does not: refused" \
            eval '[ "$status" -eq 1 ] && [ ! -e "$tmp/pack2" ]'
    done
}

job_misuse() {
    for wrong in "" "4" "rate" "rate 2" "rate x" "1 2" "restore 1" "conf" "--data data 1" \
        "--other 1" "first 2" "first x" "first 3 1" "agent 1" "--again agent"; do
        new_world
        read -ra args <<<"$wrong"
        status=0
        "$here/card-check.sh" ${args[@]+"${args[@]}"} >"$out" 2>&1 || status=$?
        check "wrong use '$wrong': exit 2" eval \
            '[ "$status" -eq 2 ] && grep -q "^usage" "$out" && nothing_changed'
    done
}

# refused NAME TEXT ARGS...: exit 3, the reason in the last line, no password, nothing changed.
refused() {
    local name=$1 text=$2
    shift 2
    card_check "$@"
    check "refused: $name" eval \
        '[ "$status" -eq 3 ] && last_is "REFUSED: *$text*. Nothing was changed." && nothing_changed'
}

job_refused() {
    new_world
    rm "$world/data/rate/result"
    refused "no rate" "rate of the clocks is not measured" 1
    new_world
    grep -v 150e "$world/data/rate/result" >"$world/r" && mv "$world/r" "$world/data/rate/result"
    refused "a card that rate did not measure" "8086:150e" 2
    new_world
    echo "4: cap1 inet 192.0.2.9/24 scope global cap1" >"$world/address/cap1"
    refused "a port with an address" "cap1 has an address: 192.0.2.9/24" 1
    new_world
    echo "192.0.2.0/24 dev tx1 scope link" >"$world/route/tx1"
    refused "a port with a route" "tx1 has a route" 1
    new_world
    echo "default via 192.0.2.1 dev cap3 proto static" >"$world/route/default"
    refused "the port of the default route, the free one" "cap3 has a route" 1
    new_world
    echo "2001:db8:5::/48 via fe80::9 dev tx1 metric 1024 pref medium" >"$world/route6/tx1"
    refused "a port with an IPv6 route and no address but its own" "tx1 has a route" 1
    new_world
    echo "2001:db8:5::/48 dev cap1 table 100 proto static metric 1024 pref medium" \
        >"$world/route6/cap1"
    refused "a port with an IPv6 route in a table of its own" "cap1 has a route" 1
    new_world
    echo "198.51.100.0/24 dev tx1 table 100 scope link" >"$world/route/tx1"
    refused "a port with a route in a table of its own" "tx1 has a route" 1
    new_world
    printf 'default proto static metric 20 \\\tnexthop via 192.0.2.1 dev eth0 weight 1 %s\n' \
        '\	nexthop via 192.0.2.2 dev cap1 weight 1 ' >"$world/route/default"
    refused "a port with a share of a route" "cap1 has a route" 1
    new_world
    echo '^ip -o -6' >"$world/fails"
    refused "routes that cannot be read" "routes of port tx0 cannot be read" 1
    new_world
    SSH_CONNECTION="fe80::2%cap0 5000 fe80::1%cap0 22" refused "the ssh connection" "ssh" 1
    for port in cap1 tx1; do
        new_world
        echo 2 >"$world/sys/class/net/$port/device/sriov_numvfs"
        refused "virtual functions of $port in use" "$port has virtual functions" 1
    done
    for what in 1 agent; do
        new_world
        echo "qdisc fq 8002: root refcnt 2 limit 10000p" >"$world/qdiscs/tx1"
        before=$(snapshot)
        refused "$what, a sending port with a qdisc of somebody" "tx1 has a qdisc *fq 8002:" "$what"
    done
    new_world
    ln -sfn ../../drivers/e1000e "$world/sys/class/net/cap0/device/driver"
    refused "another driver" "driver e1000e" 1
    new_world
    rm -r "$world/sys/class/net/cap1" && before=$(snapshot)
    refused "a port that is not there" "no port cap1" 1
    new_world
    : >"$world/sys/class/net/cap1/upper_br0"
    refused "a port of a bridge" "part of another interface" 1
    new_world
    echo 3 >"$world/agent-status"
    refused "a capture agent that is not free" "agent is not free" 1
    new_world
    echo ptp4l >"$world/running"
    refused "a clock program that runs" "ptp4l runs already" 1
    new_world
    echo "MemAvailable: 900000 kB" >"$world/proc/meminfo"
    refused "too little memory for the long schedule" "free memory" 1
    new_world
    echo no >"$world/synchronised"
    refused "rate without a synchronised clock" "not synchronised" rate 3
    new_world
    : >"$world/no-sudo"
    refused "a wrong password" "sudo" 1
    new_world
    cp "$here/ports.toml" "$tmp/kept"
    sed 's/^never = .*/never = "eth0 cap1"/' "$tmp/kept" >"$tmp/ports"
    cp "$tmp/ports" "$here/ports.toml"
    refused "a file that is not the packed one" "not those that were packed" 1
    (cd "$here" && cp SHA256SUMS "$tmp/sums" &&
        awk '{ print $2 }' "$tmp/sums" | xargs sha256sum >SHA256SUMS)
    refused "a port on the list never" "never" 1
    sed 's/^rate_ports = .*/rate_ports = "cap2 tx1"/' "$tmp/kept" >"$here/ports.toml"
    (cd "$here" && awk '{ print $2 }' "$tmp/sums" | xargs sha256sum >SHA256SUMS)
    refused "first, whose rate would leave out a card of state 1" "8086:1521" first
    cp "$tmp/kept" "$here/ports.toml" && cp "$tmp/sums" "$here/SHA256SUMS"
    new_world
    : >"$world/refuse-reservation"
    card_check 3
    check "no reservation: exit 1, nothing changed" eval \
        '[ "$status" -eq 1 ] && last_is "FAILED: the reservation was not given. *" &&
            [ "$(snapshot)" == "$before" ]'
}

# Somebody records on a port without the agent.
job_recorded_port() {
    local packets=$world/proc/net/packet
    new_world
    holds cap1 4711 tcpdump 1000 >>"$packets"
    refused "a port on which another program records" "cap1 *uid 1000*packet socket" 1
    refused "agent, a port on which another program records" "cap1 *packet socket" agent
    refused "rate, a port on which another program records" "cap1 *packet socket" rate 3
    new_world "tx0 tx1"
    holds - 4712 dhclient >>"$packets"
    holds cap1 4713 tcpdump >>"$packets"
    card_check 3
    check "a packet socket on no port or on another one is no reason" eval \
        '[ "$status" -eq 0 ] && put_back'
    new_world
    { cat "$packets" && holds tx1 4714 tcpdump; } >"$world/late-socket"
    card_check 1
    check "another program records from the last moment on: ended before a change, named" eval \
        '[ "$status" -eq 1 ] && last_is "FAILED: port tx1 *tcpdump*process 4714*" && put_back &&
            not_logged "^(ethtool|ip|hwstamp_ctl|systemctl st|phc_ctl|sysctl)"'
}

job_no_tmux() {
    for inside in "" TMUX=x STY=x; do
        new_world "tx0 tx1"
        : >"$world/no-sudo"
        status=0
        env ${inside:+"$inside"} "$here/card-check.sh" --data "$world/data" 3 \
            >"$out" 2>&1 </dev/null ||
            status=$?
        check "outside tmux and screen: said once, after the time (${inside:-outside})" eval \
            '[[ $(first) == "State 3: this takes "* ]] &&
                [ "$(grep -c "not inside tmux" "$out")" \
                    -eq "$([ -z "$inside" ] && echo 1 || echo 0)" ]'
    done
}

job_schedules() {
    # bash 5 gives a `return` without a number in a trap the status from before the trap.
    out=$tmp/returns
    grep -nE '\breturn[[:space:]]*($|[;&|})#])' "$root/tools/card-check.sh" \
        "$root"/tools/card-check/*.sh "$root/tools/sender/setup.sh" >"$out" || true
    check 'no `return` without its status in the programs' [ ! -s "$out" ]
    # Speed and length of each schedule as the script has them.
    code=0
    (
        config=/dev/null
        # shellcheck source=tools/card-check/common.sh
        . "$root/tools/card-check/common.sh"
        awk '/^id = /{ gsub(/"/, "", $3); id = $3; speed[id] = 100; order[++n] = id }
            /^periods = /{ periods[id] = $3 }
            /^speed = /{ speed[id] = $3 }
            END { for (i = 1; i <= n; i++) printf "%s %d %.0f\n", order[i], speed[order[i]],
                periods[order[i]] * 0.128 }' "$root/tools/sender/card-check.toml" |
            while read -r id speed seconds; do
                [ "$(schedule_speed "$id") $(schedule_time "$id")" == "$speed $seconds" ] || exit 1
            done
    ) || code=$?
    check "speeds and lengths of the schedules" [ "$code" -eq 0 ]
    mkdir "$tmp/short"
    "$SCOPE_TEST_EXAMPLES/gen_scenario" "$root/tools/sender/card-check.toml" CC-S \
        "$tmp/short" >/dev/null
    check "the names of the schedule files are gen_scenario's" eval \
        '[ "$(cd "$tmp/short" && echo *)" == "CC-S-A.pcapng CC-S-B.pcapng CC-S.A.sch CC-S.B.sch\
 CC-S.capture.json CC-S.table.bin" ]'
}
