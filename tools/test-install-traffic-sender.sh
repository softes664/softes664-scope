#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of packaging/install-traffic-sender.sh on a folder that stands for the machine, with
# stand-ins for systemctl, ip, id and the programs. Checked:
# - a first install, again with other ports and a new program, the question and --yes: the files and
#   their modes, the order of the calls of systemctl; what the unit then gives to `serve`: the ports,
#   the configuration file and the agent's data folder, its default and one of agent.toml;
# - what is printed names every right of the unit;
# - each refusal, after which the folder is as it was and the service was not touched;
# - a step that fails once the socket is stopped: it is said that nobody can send;
# - what an earlier sending has left is put back by the program that is there, before it is replaced;
#   when that fails, nothing is replaced;
# - --remove: a sending ended first, nothing left behind, twice; what cannot be put back keeps the
#   program.
#
# No real machine can be changed, whoever runs this: the script finds no other program on its PATH
# than those in one folder here, and those of them that change files refuse every path that is not
# below the test's own folder.
#
# What it does not reach: systemd itself, sudo and a real network port.
# shellcheck disable=SC2016 # conditions of `check`
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(cd "$(mktemp -d)" && pwd -P)
trap 'rm -rf "${tmp:?}"' EXIT
failed=0
status=0 out=''
export SANDBOX=$tmp MACHINE=$tmp/machine EVENTS=$tmp/events
: >"$EVENTS"
# check NAME CONDITION...: a condition is a command.
check() {
    local name=$1
    shift
    if "$@"; then
        echo "ok: $name"
        return
    fi
    failed=1
    {
        local condition=$*
        echo "FAIL: $name (${condition:0:300}): status $status; output:"
        printf '%s\n' "$out" | sed 's/^/    /'
        echo "  events:"
        sed 's/^/    /' "$EVENTS"
    } >&2
}
says() { [[ $out == *"$1"* ]]; }

# The one folder on the PATH of the script. Programs that only read are the real ones.
bin=$tmp/bin
mkdir "$bin"
for program in bash cat dirname grep sed; do ln -s "$(command -v $program)" "$bin/$program"; done
# Those that write get a guard before them.
for program in install rm mktemp; do
    cat >"$bin/$program" <<GUARD
#!$BASH
for given in "\$@"; do
    case \$given in
    *..*) ;;
    "\$SANDBOX"/* | -* | [0-9][0-9][0-9]) continue ;;
    esac
    echo "ESCAPED: $program \$*" >>"\$EVENTS"
    echo "$program: \$given is not below the folder of the test" >&2
    exit 99
done
exec $(command -v $program) "\$@"
GUARD
done
printf '#!%s\necho 1000\n' "$BASH" >"$bin/id"
# FAKE_SENDING: units of a sending that runs; FAKE_LATER: one that begins once the socket is stopped;
# FAKE_START_FAILS: the socket does not start; FAKE_RELOAD_FAILS: the units are not loaded anew.
cat >"$bin/systemctl" <<FAKE
#!$BASH
[ "\$1" = list-units ] || echo "systemctl \$*" >>"\$EVENTS"
case \$* in
"list-units --all --plain --no-legend softes664-traffic-sender@*.service")
    if [ -e "\$SANDBOX/sending" ]; then
        echo "softes664-traffic-sender@0-1-1000.service loaded active running Traffic sender"
    fi
    ;;
"stop softes664-traffic-sender.socket") [ -z "\${FAKE_LATER:-}" ] || : >"\$SANDBOX/sending" ;;
"stop softes664-traffic-sender@*.service") $(command -v rm) "\$SANDBOX/sending" ;;
daemon-reload) [ -z "\${FAKE_RELOAD_FAILS:-}" ] || exit 1 ;;
"enable --now "*) [ -z "\${FAKE_START_FAILS:-}" ] || exit 1 ;;
esac
FAKE
# FAKE_ADDRESS, FAKE_ROUTE, FAKE_ROUTE6=PORT: what the port has. The kernel's own IPv6 routes are always there.
cat >"$bin/ip" <<FAKE
#!$BASH
case \$* in
"-o address show dev \${FAKE_ADDRESS:-none} scope global") echo "2: eno9 inet 192.0.2.5/24 scope global" ;;
"-4 route show dev \${FAKE_ROUTE:-none}") echo "198.51.100.0/24 scope link" ;;
"-6 route show dev "*)
    echo "fe80::/64 proto kernel metric 256 pref medium"
    echo "multicast ff00::/8 proto kernel metric 256 pref medium"
    [ "\$5" != "\${FAKE_ROUTE6:-none}" ] || echo "\${FAKE_ROUTE6_IS:?}"
    ;;
"-o address show dev "*" scope global" | "-4 route show dev "*) ;;
*) echo "ip \$*" >>"\$EVENTS" && exit 1 ;;
esac
FAKE
chmod +x "$bin"/{install,rm,mktemp,id,systemctl,ip}

# The package, with a program that says how it was started.
pack=$tmp/pack
mkdir "$pack"
cp "$root"/packaging/{install-traffic-sender.sh,softes664-traffic-sender.socket,softes664-traffic-sender@.service} "$pack/"
program() {
    cat >"$pack/softes664-traffic-sender" <<FAKE
#!$BASH
# $1
echo "sender \$*" >>"\$EVENTS"
[ -z "\${FAKE_LEFT:-}" ] || { echo "not put back: port tx1" >&2 && exit 1; }
FAKE
}
program "version 1"

# machine: makes it anew, with an agent that has run, three ports of cards that can send, and one each
# of a card that cannot, of one that is not known and of none.
port() {
    mkdir -p "$MACHINE/sys/class/net/$1/device"
    echo "0x${2%:*}" >"$MACHINE/sys/class/net/$1/device/vendor"
    echo "0x${2#*:}" >"$MACHINE/sys/class/net/$1/device/device"
}
machine() {
    rm -rf "$MACHINE" "$tmp/sending"
    mkdir -p "$MACHINE"/{usr/local/bin,etc/systemd/system,etc/softes664-scope,run,var/lib/softes664-scope,srv/data}
    port tx1 8086:1533 && port tx2 8086:1533 && port tx3 8086:1533
    port rx1 8086:1521 && port rx2 8086:150e
    mkdir -p "$MACHINE/sys/class/net/veth1"
    cat >"$MACHINE/etc/softes664-scope/capture-recorder.conf" <<'CONF'
card=8086:1521 mode=adapter stamp_acc_ns=1 timebase_ppb=1 evidence=EXAMPLE/not-tried
card=8086:150e mode=adapter stamp_acc_ns=1 timebase_ppb=1 evidence=EXAMPLE/not-tried
card=8086:1533 send=launchtime evidence=EXAMPLE/not-tried
card=8086:1521 send=none evidence=EXAMPLE/not-tried
CONF
    cp "$root/packaging/agent.toml" "$MACHINE/etc/softes664-scope/agent.toml"
    printf '#!%s\n[ "$*" = "send --help" ]\n' "$BASH" >"$MACHINE/usr/local/bin/softes664-scope"
    chmod +x "$MACHINE/usr/local/bin/softes664-scope"
}
# run ANSWER ARG...: the script on that machine.
run() {
    local answer=$1
    shift
    : >"$EVENTS"
    status=0
    out=$(cd "$tmp" && printf '%s' "$answer" | env PATH="$bin" TMPDIR="$tmp" \
        SOFTES664_INSTALL_ROOT="$MACHINE" "$BASH" "$pack/install-traffic-sender.sh" "$@" 2>&1) || status=$?
}
# state: every file of the machine, its mode and its sum.
state() {
    (cd "$MACHINE" && find . \( -type f -o -type l -o -type d \) -exec ls -ld {} + | awk '{ print $1, $NF }' &&
        find . -type f -exec cksum {} +) | LC_ALL=C sort
}
events() { [ "$(cat "$EVENTS")" = "$1" ]; }
mode() { [[ $(ls -l "$MACHINE/$2") == "$1"* ]]; }
sender=softes664-traffic-sender
units=etc/systemd/system
dropin=$units/$sender@.service.d/ports.conf

# served: what `serve` gets, as systemd makes it of the installed files: the words of ExecStart, those
# of the two variables apart, as they stand there without quotes and braces.
served() {
    local start env
    start=$(sed -n 's/^ExecStart=//p' "$MACHINE/$units/$sender@.service")
    env=$(sed -n 's/^Environment=//p' "$MACHINE/$dropin")
    : >"$EVENTS"
    env -i EVENTS="$EVENTS" "$BASH" -c "export $env; $MACHINE$start"
    cat "$EVENTS"
}
serves() { [ "$(served)" = "sender serve --config /etc/softes664-scope/capture-recorder.conf $1" ]; }

# The guard itself: a path of the real machine, and one that leaves the folder.
machine
: >"$EVENTS"
for path in /usr/local/bin/x "$tmp/../x"; do
    status=0
    out=$(env PATH="$bin" "$bin/install" -m 755 "$pack/$sender" "$path" 2>&1) || status=$?
    check "the guard refuses $path" [ "$status" -eq 99 ]
done
# The script writes into files in no other way than by those programs.
check "the script writes one file itself, its own temporary one" \
    [ "$(sed 's/^ *#.*//; s/>&2//g; s,>/dev/null 2>&1,,g' "$pack/install-traffic-sender.sh" | grep '>' | grep -v '"usage: \|"  *sudo ')" = 'cat >"$written" <<TEXT' ]

# Installed
machine
run "y" tx1 tx2
check "a first install" [ "$status" -eq 0 ]
check "it asks once" [ "$(grep -o 'Go on?' <<<"$out" | wc -l | tr -d ' ')" = 1 ]
check "systemctl: loaded anew, then the socket" events "systemctl daemon-reload
systemctl enable --now $sender.socket"
check "the program" mode -rwxr-xr-x "usr/local/bin/$sender"
for file in "$units/$sender.socket" "$units/$sender@.service" "$dropin"; do
    check "${file##*/}" mode -rw-r--r-- "$file"
done
check "the units are those of the package" cmp -s "$pack/$sender@.service" "$MACHINE/$units/$sender@.service"
check "serve gets both ports" serves "--agent-data /var/lib/softes664-scope tx1 tx2"
rights=$(sed -n 's/^CapabilityBoundingSet=//p' "$pack/$sender@.service")
for right in $rights; do
    check "it says what $right is for" says "  $right "
done
check "it names no other right" \
    [ "$(grep -c '^  CAP_' <<<"$out")" = "$(wc -w <<<"$rights" | tr -d ' ')" ]
check "it names the ports and their card" says "tx2, card 8086:1533"

program "version 2"
run "" --yes tx3
check "again, for another port and a new program" [ "$status" -eq 0 ]
check "it does not ask with --yes" [ "${out/Go on/}" = "$out" ]
check "systemctl: the socket is stopped meanwhile" events "systemctl stop $sender.socket
systemctl daemon-reload
systemctl enable --now $sender.socket"
check "the new program" grep -q "version 2" "$MACHINE/usr/local/bin/$sender"
check "serve gets the new port alone" serves "--agent-data /var/lib/softes664-scope tx3"

echo 'data_dir = "/srv/data"' >"$MACHINE/etc/softes664-scope/agent.toml"
run "" --yes tx1
check "another data folder of the agent" serves "--agent-data /srv/data tx1"
FAKE_START_FAILS=1 run "" --yes tx1
check "a socket that does not start is told" [ "$status" -eq 1 ]
check "with where to look" says "the socket did not start"
FAKE_RELOAD_FAILS=1 run "" --yes tx1
check "a step that fails once the socket is stopped" [ "$status" -eq 1 ]
check "it says that nobody can send" says "nobody can send now"
check "its temporary file is gone" [ -z "$(find "$tmp" -maxdepth 1 -name 'install-traffic-sender.*')" ]
run "" --yes tx1
check "again: it is installed" [ "$status" -eq 0 ]
check "and does not say that any more" [ "${out/nobody can/}" = "$out" ]

# Refused: refused WHAT MESSAGE STATUS ANSWER ARG...
refused() {
    local what=$1 message=$2 wanted=$3 before
    shift 3
    before=$(state)
    run "$@"
    check "$what: status $wanted" [ "$status" -eq "$wanted" ]
    check "$what: $message" says "$message"
    check "$what: nothing is changed" [ "$(state)" = "$before" ]
    check "$what: the service is left alone" events ''
}
machine
refused "no port" "usage:" 2 "y"
refused "three ports" "usage:" 2 "y" tx1 tx2 tx3
refused "an unknown option" "usage:" 2 "y" --force tx1
refused "--remove with a port" "usage:" 2 "y" --remove tx1
refused "no" "not wanted" 1 "n" tx1
refused "no answer" "not wanted" 1 "" tx1
refused "a port that is not there" "there is no network port tx9" 1 "y" tx9
refused "a path for a port" "there is no network port ../net/tx1" 1 "y" ../net/tx1
refused "one port twice" "tx1 is given twice" 1 "y" tx1 tx1
refused "a port without a card" "veth1 is no PCI network card" 1 "y" veth1
refused "a card that cannot send" "cannot send at given times" 1 "y" tx1 rx1
refused "a card without a line" "no line \`card=8086:150e send=launchtime\`" 1 "y" rx2
FAKE_ADDRESS=tx1 refused "a port with an address" "a network of this machine" 1 "y" tx1
FAKE_ROUTE=tx2 refused "a port with a route" "a network of this machine" 1 "y" tx1 tx2
for route in "default via fe80::1 proto ra metric 1024 pref medium" "2001:db8:1::/48 via fe80::1 metric 1024 pref medium"; do
    FAKE_ROUTE6=tx1 FAKE_ROUTE6_IS=$route refused "the route ${route%% via*}" "a network of this machine" 1 "y" tx1
done
ln -s ../br0 "$MACHINE/sys/class/net/tx1/upper_br0"
refused "a port of a bridge" "belongs to br0" 1 "y" tx1
: >"$tmp/sending"
refused "a sending that runs" "a sending runs" 1 "y" tx2

machine
echo 'data_dir = "/srv/my data"' >"$MACHINE/etc/softes664-scope/agent.toml"
refused "a data folder of another form" "data_dir in" 1 "y" tx1
echo 'data_dir = "/srv/none"' >"$MACHINE/etc/softes664-scope/agent.toml"
refused "an agent that never ran" "start the agent once" 1 "y" tx1
for folder in home/x root/x run/user/x tmp/x var/tmp/x; do
    mkdir -p "$MACHINE/$folder"
    echo "data_dir = \"/$folder\"" >"$MACHINE/etc/softes664-scope/agent.toml"
    refused "a data folder in /${folder%/x}" "in a home or temporary folder" 1 "y" tx1
done
ln -s "$MACHINE/home/x" "$MACHINE/srv/linked"
echo 'data_dir = "/srv/linked"' >"$MACHINE/etc/softes664-scope/agent.toml"
refused "a link to one" "in a home or temporary folder" 1 "y" tx1
# Every form in which a port can be written there, and what is none.
for line in 'name = "tx1"' "name='tx1'" '"name" = "tx1"' 'port = [{ name = "tx1", end_system = "es-1", network = "A" }]'; do
    echo "$line" >"$MACHINE/etc/softes664-scope/agent.toml"
    refused "a port of the agent, $line" "tx1 is a capture port in" 1 "y" tx2 tx1
done
for line in '#name = "tx1"' 'name = "tx11"' 'end_system = "tx1"'; do
    echo "$line" >"$MACHINE/etc/softes664-scope/agent.toml"
    refused "no port of the agent, $line" "not wanted" 1 "n" tx1
done
rm "$MACHINE/etc/softes664-scope/agent.toml"
refused "no agent.toml" "agent.toml is not there" 1 "y" tx1
rm "$MACHINE/etc/softes664-scope/capture-recorder.conf"
refused "no configuration file" "capture-recorder.conf is not there" 1 "y" tx1
printf '#!%s\nexit 2\n' "$BASH" >"$MACHINE/usr/local/bin/softes664-scope"
refused "an older agent" "older than the sender: install the capture agent" 1 "y" tx1
rm "$MACHINE/usr/local/bin/softes664-scope"
refused "no agent" "softes664-scope is not there" 1 "y" tx1
machine
mv "$pack/$sender.socket" "$tmp/"
refused "a file missing beside it" "$sender.socket is not beside this script" 1 "y" tx1
mv "$tmp/$sender.socket" "$pack/"

run "" --yes tx1
before=$(state)
FAKE_LATER=1 run "" --yes tx2
check "a sending that begins meanwhile is refused" [ "$status" -eq 1 ]
check "and the socket is there again" events "systemctl stop $sender.socket
systemctl start $sender.socket"
check "and nothing is changed" [ "$(state)" = "$before" ]
check "and it does not say that nobody can send" [ "${out/nobody can/}" = "$out" ]

# What an earlier sending has left, which the program puts back that is installed.
rm "$tmp/sending"
program "version 3"
mkdir "$MACHINE/run/$sender"
: >"$MACHINE/run/$sender/notes"
run "" --yes tx1
check "empty notes: installed" [ "$status" -eq 0 ]
check "and nothing is put back" events "systemctl stop $sender.socket
systemctl daemon-reload
systemctl enable --now $sender.socket"
echo '{"port":"tx1"}' >"$MACHINE/run/$sender/notes"
before=$(state)
program "version 4"
FAKE_LEFT=1 run "" --yes tx2
check "notes that are not put back: status 1" [ "$status" -eq 1 ]
check "it says what is left" says "not put back: port tx1"
check "and that the installed version stays" says "the installed version stays"
check "nothing is replaced" [ "$(state)" = "$before" ]
check "the socket is there again" events "systemctl stop $sender.socket
sender put-back
systemctl start $sender.socket"
check "and it does not say that nobody can send" [ "${out/nobody can/}" = "$out" ]
sed -i.bak 's/"sender \$\*"/"new sender $*"/' "$pack/$sender" && "$bin/rm" "$pack/$sender.bak"
run "" --yes tx2
check "notes that are put back: installed" [ "$status" -eq 0 ]
check "by the program that was there, before it is replaced" events "systemctl stop $sender.socket
sender put-back
systemctl daemon-reload
systemctl enable --now $sender.socket"
check "then the new one is there" grep -q "version 4" "$MACHINE/usr/local/bin/$sender"
rm "$MACHINE/$units/$sender.socket"
FAKE_LEFT=1 run "" --yes tx2
check "without a socket none is started" events "new sender put-back"
program "version 1"

# The stand-in for id says that this is no superuser. Without the folder the script ends there.
status=0
: >"$EVENTS"
out=$(env -u SOFTES664_INSTALL_ROOT PATH="$bin" "$BASH" "$pack/install-traffic-sender.sh" --yes tx1 2>&1) || status=$?
check "without sudo: refused" [ "$status" -eq 1 ]
check "without sudo: it says so" says "run it with sudo"

# Removed
machine
clean=$(state)
run "" --yes tx1 tx2
mkdir "$MACHINE/run/$sender"
echo '{"port":"tx1"}' >"$MACHINE/run/$sender/notes"
: >"$tmp/sending"
before=$(state)
run "n" --remove
check "--remove, not wanted" [ "$status" -eq 1 ]
check "leaves everything" [ "$(state)" = "$before" ]
FAKE_LEFT=1 run "y" --remove
check "--remove with something not put back" [ "$status" -eq 1 ]
check "says so" says "not put back: port tx1"
check "and keeps the program and the notes" [ "$(state)" = "$before" ]
: >"$tmp/sending"
run "y" --remove
check "--remove" [ "$status" -eq 0 ]
check "ends the socket and the sending, then puts back" events "systemctl disable --now $sender.socket
systemctl stop $sender@*.service
sender put-back
systemctl daemon-reload"
check "leaves nothing behind" [ "$(state)" = "$clean" ]
run "y" --remove
check "--remove once more" [ "$status" -eq 0 ]
check "still nothing" [ "$(state)" = "$clean" ]

if [ "$failed" -ne 0 ]; then
    echo "test-install-traffic-sender: FAILED" >&2
    exit 1
fi
echo "test-install-traffic-sender: all passed"
