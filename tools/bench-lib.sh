# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# What the scripts that use the bench share (tools/bench-smoke.sh, tools/scenario-bench.sh): the
# configuration, waking a host and waiting for its ssh. Sourced, not run. The script that sources
# it sets `root` (this checkout), `ssh_cmd` (the ssh program) and `wake_wait` (seconds to wait for
# ssh after a magic packet), and has the functions `say` (a line on stderr) and `die` (the same,
# then exit 1).
# shellcheck shell=bash disable=SC2154 # sourced; those variables

# Every ssh and scp: no question, and a host that has died ends the connection within about 15 s.
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=5 -o ServerAliveCountMax=3)

remote() { "$ssh_cmd" "${ssh_opts[@]}" "$@"; }

# conf VARIABLE KEY: prints VARIABLE's value, else KEY's in bench/bench.toml; exits 1 naming both.
conf() {
    local value=${!1:-} file=$root/bench/bench.toml
    if [ -z "$value" ] && [ -f "$file" ]; then
        value=$(sed -n -e "s/^[[:space:]]*$2[[:space:]]*=[[:space:]]*\"\([^\"]*\)\".*/\1/p" \
            -e "s/^[[:space:]]*$2[[:space:]]*=[[:space:]]*'\([^']*\)'.*/\1/p" "$file" | head -n 1)
    fi
    if [ -z "$value" ]; then
        die "no $2: set $1, or $2 = \"...\" in bench/bench.toml (copy bench/bench.example.toml)"
    fi
    printf '%s\n' "$value"
}

# host VALUE NAME: checks that ssh takes VALUE as a host, not as an option.
host() {
    [[ $1 != -* && $1 != *[[:space:]]* ]] || die "$2 must be user@host: $1"
}

# agent_address VALUE NAME: checks that VALUE has the form of an agent's address; `capture` checks
# the rest of it.
agent_address() {
    [[ $1 == ssh://?* || $1 == unix:///?* ]] ||
        die "$2 must be ssh://[user@]host[:port][/path/agent.sock] or unix:///path/agent.sock: $1"
}

# wake NAME "MAC broadcast:port": sends a magic packet (6 x 0xff, then the MAC 16 times) by UDP.
wake() {
    local mac bcast
    read -r mac bcast <<<"$2"
    say "wake the $1 ($mac to $bcast)"
    python3 -I -c 'import socket, sys
mac = bytes.fromhex(sys.argv[1].replace(":", "").replace("-", ""))
if len(mac) != 6:
    sys.exit("a MAC has 6 bytes: " + sys.argv[1])
host, port = sys.argv[2].rsplit(":", 1)
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
s.sendto(b"\xff" * 6 + mac * 16, (host, int(port)))' "$mac" "$bcast" ||
        die "magic packet to the $1 failed: $2"
}

# wait_ssh NAME TARGET: waits until TARGET answers ssh, at most $wake_wait seconds.
wait_ssh() {
    local until=$((SECONDS + wake_wait))
    while ! remote "$2" true >/dev/null 2>&1; do
        [ "$SECONDS" -lt "$until" ] || die "the $1 ($2) does not answer ssh after $wake_wait s"
        sleep 1
    done
}
