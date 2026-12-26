#!/bin/bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Disk-full check of the capture agent, on the capture host:
#   sudo bash ~/work/scope/test/disk-full-check.sh
# sudo is needed only to mount and unmount a 512 KiB tmpfs used as the agent's captures/; the
# agent itself runs as the calling user, beside the installed service, with a configuration, a data
# folder and a socket of its own in a temp folder. No board and no real port are used: the stand-in
# for the capture recorder (deployed next to this script by tools/deploy-disk-full-check.sh) writes
# tx_100 (1.5 MB) as fast as it can on a fake port `cap0` with link up. Its file is in captures/ too:
# it fills the tmpfs long before the agent has taken all of its frames over, so both writes fail.
# perl talks to the socket.
# Expected (docs/agent-protocol.md): `status` lists two errors of the running capture (the recorder
# that stopped, and the failed write), `stop` fails with an `error`, and the file is left as
# <file>.failed, which `files` does not list. The recorder's own file, cut where the disk was full,
# may hold frames that the capture file misses: it is kept as <name>-A.pcapng.failed, the `error`
# names it, and `files` lists it. A rename needs no room in the tmpfs, so it has to work in a full
# one: a file that keeps its hidden name (.<name>-A.rec) is a FAIL, and the `error` says why.
# Prints each check and PASS or FAIL; exit 0 on PASS, 1 on FAIL. Cleans up in any case.
set -u
[ "$(id -u)" = 0 ] || { echo "run with sudo" >&2; exit 2; }
user=${SUDO_USER:?run with sudo from your own account}
group=$(id -g "$user")
here=$(cd "$(dirname "$0")" && pwd)
bin=/usr/local/bin/softes664-scope
fake=$here/fake_recorder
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

cap0=$work/sys/class/net/cap0
mkdir -p "$captures" "$cap0/device/ptp/ptp0" "$work/sys/dev"
echo up >"$cap0/operstate"
# The card is a file under this sysfs, already at the speed of the start: no real card is touched.
echo 'autoneg=0 speed=100 duplex=1 port=0 mdix=3 advertised=6f supported=6f' \
    >"$cap0/card"
# One that the recorder can record with, and its line in the recorder's configuration file.
ln -s /sys/bus/pci "$cap0/device/subsystem"
ln -s /sys/bus/pci/drivers/igb "$cap0/device/driver"
echo 0x8086 >"$cap0/device/vendor"
echo 0x1521 >"$cap0/device/device"
: >"$work/sys/dev/ptp0"
echo 'card=8086:1521 mode=adapter stamp_acc_ns=100 timebase_ppb=50000 evidence=test' \
    >"$work/recorder.conf"
cat >"$work/agent.toml" <<TOML
socket = "$work/agent.sock"
data_dir = "$work/data"
recorder = "$fake"
recorder_config = "$work/recorder.conf"
sysfs = "$work/sys"

[[port]]
name = "cap0"
end_system = "es-1"
network = "A"
TOML
chown -hR "$user:$group" "$work"
mount -t tmpfs -o "size=512k,uid=$user,gid=$group,mode=0755" tmpfs "$captures" || exit 1

# setpriv, not sudo: sudo passes no signal on from its own process group, so `cleanup` could not end
# the agent. The time limit ends it should this script be killed.
SCOPE_FAKE="cap0=nopace" setpriv --reuid "$user" --regid "$group" --init-groups timeout 120 \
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
for _ in $(seq 40); do
    status=$(ask '{"cmd":"status"}')
    case $status in *'"errors":["'*'","'*) break ;; esac
    sleep 0.2
done
# Time for a third error, which must not come.
sleep 3
status=$(ask '{"cmd":"status"}')
running=$(ask '{"cmd":"files"}')
stopped=$(ask '{"cmd":"stop","file":"'"$file"'"}')
files=$(ask '{"cmd":"files"}')

echo "--- answers"
printf '%s\n' "$started" "$status" "$running" "$stopped" "$files" | cut -c1-1000
echo "--- captures/ (tmpfs)"
ls -la "$captures"
df -h "$captures" | tail -1

fail=0
check() {
    if eval "$2"; then echo "ok:   $1"; else echo "FAIL: $1"; fail=1; fi
}
none='{"ev":"files","files":[]}'
# The recorder's own file, and `files` with it alone.
own=${file%.scope.pcapng}-A.pcapng.failed
size=$(($(wc -c <"$captures/$own")))
only='{"ev":"files","files":[{"name":"'$own'","size":'$size'}]}'
check "capture started" '[[ $started == *"\"ev\":\"started\""* ]]'
check "two errors of the running capture" \
    '[[ $status =~ \"errors\":\[\"([^\"\\]|\\.)*\",\"([^\"\\]|\\.)*\"\] ]]'
check "the recorder has stopped" '[[ $status == *"port cap0: the recorder stopped: "* ]]'
check "the write of the capture file has failed" '[[ $status == *"writing $file: "* ]]'
check "files does not list the running capture" '[ "$running" = "$none" ]'
check "stop fails with an error" '[[ $stopped == *"\"ev\":\"error\",\"cmd\":\"stop\""* ]]'
check "file set aside as .failed" '[ -n "$file" ] && [ -e "$captures/$file.failed" ]'
check "no plain capture file left" '! ls "$captures" | grep -q "\.scope\.pcapng$"'
check "the recorder's file kept as -A.pcapng.failed, not empty" \
    '[ -n "$file" ] && [ -s "$captures/$own" ]'
check "stop names the recorder's file" '[[ $stopped == *" own file is kept as captures/$own"* ]]'
check "files lists the recorder's file alone" '[ "$files" = "$only" ]'
check "no hidden file of the recorder left" '! ls -A "$captures" | grep -q "\.rec$"'
check "no recorder left" '! pgrep -u "$user" -f "$fake" >/dev/null'
if [ $fail = 0 ]; then echo PASS; else echo FAIL; echo "--- agent stderr"; tail -20 "$work/agent.err"; fi
exit $fail
