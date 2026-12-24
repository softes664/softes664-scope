#!/bin/bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Disk-full check of the capture agent, on the capture host:
#   sudo bash ~/work/scope/test/disk-full-check.sh
# sudo is needed only to mount and unmount a 512 KiB tmpfs used as the agent's captures/; the
# agent itself runs as the calling user, beside the installed service, with a configuration, a data
# folder and a socket of its own in a temp folder. No board and no real port are used: the fake
# tcpdump (deployed next to this script by tools/deploy-disk-full-check.sh) streams tx_100 (1.5 MB)
# on a fake port `cap0` with link up, so the capture fills the tmpfs. perl talks to the socket.
# Expected (docs/agent-protocol.md): `status` lists one error of the running capture (a failed
# write), `stop` fails with an `error`, the file is left as <file>.failed, `files` does not list it.
# Prints each check and PASS or FAIL; exit 0 on PASS, 1 on FAIL. Cleans up in any case.
set -u
[ "$(id -u)" = 0 ] || { echo "run with sudo" >&2; exit 2; }
user=${SUDO_USER:?run with sudo from your own account}
group=$(id -g "$user")
here=$(cd "$(dirname "$0")" && pwd)
bin=/usr/local/bin/softes664-scope
fake=$here/fake_tcpdump
table=$here/tx_100.table.bin
for f in "$bin" "$fake" "$table"; do
    [ -e "$f" ] || { echo "missing $f" >&2; exit 2; }
done

work=$(mktemp -d /tmp/scope-full.XXXXXX)
captures=$work/data/captures
agent=
cleanup() {
    if [ -n "$agent" ]; then
        kill "$agent" 2>/dev/null
        wait "$agent" 2>/dev/null
    fi
    mountpoint -q "$captures" && umount "$captures"
    rm -rf "$work"
}
trap cleanup EXIT

mkdir -p "$captures" "$work/sys/class/net/cap0"
echo up >"$work/sys/class/net/cap0/operstate"
# The card is a file under this sysfs, already at the speed of the start: no real card is touched.
echo 'autoneg=0 speed=100 duplex=1 port=0 mdix=3 advertised=6f supported=6f' \
    >"$work/sys/class/net/cap0/card"
cat >"$work/agent.toml" <<TOML
socket = "$work/agent.sock"
data_dir = "$work/data"
tcpdump = "$fake"
sysfs = "$work/sys"

[[port]]
name = "cap0"
end_system = "es-1"
network = "A"
TOML
chown -R "$user:$group" "$work"
mount -t tmpfs -o "size=512k,uid=$user,gid=$group,mode=0755" tmpfs "$captures" || exit 1

# setpriv, not sudo: sudo passes no signal on from its own process group, so `cleanup` could not end
# the agent. The time limit ends it should this script be killed.
SCOPE_FAKE="cap0=speed:1" setpriv --reuid "$user" --regid "$group" --init-groups timeout 120 \
    "$bin" agent --config "$work/agent.toml" 2>"$work/agent.err" &
agent=$!
for _ in $(seq 50); do
    [ -S "$work/agent.sock" ] && break
    sleep 0.2
done

# ask COMMAND: sends one command line to the agent and prints its answer, the line after `hello`.
ask() {
    printf '%s\n' "$1" | perl -MIO::Socket::UNIX -e '
        alarm 60;
        my $s = IO::Socket::UNIX->new(Peer => $ARGV[0]) or die "$ARGV[0]: $!\n";
        print $s "{\"cmd\":\"hello\"}\n", <STDIN>;
        $s->flush;
        <$s>;
        print scalar <$s>;' "$work/agent.sock"
}

started=$(ask '{"cmd":"start","ports":["cap0"],"table_b64":"'"$(base64 "$table" |
    tr -d '\n')"'","speed_mbps":100}')
file=$(printf '%s' "$started" | sed -n 's/.*"file":"\([^"]*\)".*/\1/p')
# The fake streams for 5 s, so the tmpfs is full about 2 s after the start was answered.
for _ in $(seq 40); do
    status=$(ask '{"cmd":"status"}')
    case $status in *'"errors":["'*) break ;; esac
    sleep 0.2
done
# Time for a second error, which must not come.
sleep 3
status=$(ask '{"cmd":"status"}')
running=$(ask '{"cmd":"files"}')
stopped=$(ask '{"cmd":"stop","file":"'"$file"'"}')
files=$(ask '{"cmd":"files"}')

echo "--- answers"
printf '%s\n' "$started" "$status" "$running" "$stopped" "$files" | cut -c1-300
echo "--- captures/ (tmpfs)"
ls -la "$captures"
df -h "$captures" | tail -1

fail=0
check() {
    if eval "$2"; then echo "ok:   $1"; else echo "FAIL: $1"; fail=1; fi
}
none='{"ev":"files","files":[]}'
check "capture started" '[[ $started == *"\"ev\":\"started\""* ]]'
check "one error of the running capture (failed write)" \
    '[[ $status =~ \"errors\":\[\"([^\"\\]|\\.)*\"\] ]]'
check "files does not list the running capture" '[ "$running" = "$none" ]'
check "stop fails with an error" '[[ $stopped == *"\"ev\":\"error\",\"cmd\":\"stop\""* ]]'
check "file set aside as .failed" '[ -n "$file" ] && [ -e "$captures/$file.failed" ]'
check "no plain capture file left" '! ls "$captures" | grep -q "\.scope\.pcapng$"'
check "files does not list it" '[ "$files" = "$none" ]'
check "no tcpdump left" '! pgrep -u "$user" -f "$fake" >/dev/null'
if [ $fail = 0 ]; then echo PASS; else echo FAIL; echo "--- agent stderr"; tail -20 "$work/agent.err"; fi
exit $fail
