#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Installs the traffic sender on this machine, or takes it away again. docs/traffic-sender.md tells
# what it is for.
#
# Usage: sudo ./install-traffic-sender.sh [--yes] PORT [PORT]
#        sudo ./install-traffic-sender.sh [--yes] --remove
#   PORT      a network port that may be sent on, one or two; run it again for other ports or a new
#             version
#   --remove  ends a sending that runs, puts everything back and removes what was installed
#   --yes     does not ask before it changes anything
#
# The program and the two units lie beside this script, as in the release archive. The capture agent
# and its recorder are installed first, of the same version: the sender uses their group, their
# configuration file and the agent's data folder. A port that agent.toml names is refused.
#
# Exit status: 0 done, 1 refused or not wanted, and nothing was changed, or a step failed, which is
# named; 2 usage.
#
# SOFTES664_INSTALL_ROOT names a folder that stands for the machine, for the test of this script.
set -euo pipefail

usage() {
    echo "usage: sudo $0 [--yes] PORT [PORT]" >&2
    echo "       sudo $0 [--yes] --remove" >&2
    exit 2
}
refuse() {
    echo "install-traffic-sender: $*; nothing was changed" >&2
    exit 1
}
fail() {
    echo "install-traffic-sender: $*" >&2
    exit 1
}

yes='' remove=''
ports=()
for given in "$@"; do
    case $given in
    --yes) yes=1 ;;
    --remove) remove=1 ;;
    -* | '') usage ;;
    *) ports+=("$given") ;;
    esac
done
if [ -n "$remove" ]; then [ ${#ports[@]} -eq 0 ] || usage; else
    [ ${#ports[@]} -ge 1 ] && [ ${#ports[@]} -le 2 ] || usage
fi

root=${SOFTES664_INSTALL_ROOT:-}
if [ -z "$root" ] && [ "$(id -u)" -ne 0 ]; then refuse "run it with sudo"; fi

name=softes664-traffic-sender
here=$(cd "$(dirname "$0")" && pwd)
bin=/usr/local/bin
units=/etc/systemd/system
etc=/etc/softes664-scope
run=/run/$name
cards=$etc/capture-recorder.conf

# sending: a sending runs, or is being put back.
sending() {
    local listed
    listed=$(systemctl list-units --all --plain --no-legend "$name@*.service") ||
        fail "systemctl does not tell whether a sending runs"
    [ -n "$listed" ]
}
# confirm: asks once whether to go on.
confirm() {
    local answer=
    [ -z "$yes" ] || return 0
    printf 'Go on? [y/N] '
    read -r answer || true
    case $answer in
    y | Y | yes) ;;
    *) refuse "not wanted" ;;
    esac
}

if [ -n "$remove" ]; then
    echo "This ends a sending that runs, puts back what it has changed, and removes:"
    echo "  $bin/$name"
    echo "  $units/$name.socket"
    echo "  $units/$name@.service, with its folder $name@.service.d"
    echo "  $run"
    confirm
    if [ -e "$root$units/$name.socket" ]; then systemctl disable --now "$name.socket"; fi
    if sending; then systemctl stop "$name@*.service"; fi
    # The service puts back by itself. This is for what it could not put back.
    if [ -s "$root$run/notes" ] && ! "$root$bin/$name" put-back; then
        fail "not everything is put back, so the program stays; put right what it says above, then" \
            "give --remove again. A restart of the machine puts it back too"
    fi
    rm -rf "$root$units/$name@.service.d" "$root$run"
    rm -f "$root$units/$name.socket" "$root$units/$name@.service" "$root$bin/$name"
    systemctl daemon-reload
    echo "The traffic sender is removed."
    exit 0
fi

for file in "$name" "$name.socket" "$name@.service"; do
    [ -f "$here/$file" ] || refuse "$file is not beside this script, as it is in the release archive"
done

# The agent and the recorder come first. An older agent would record on a port that is sent on.
first="install the capture agent and its recorder first, of the same version as the sender"
"$root$bin/softes664-scope" send --help >/dev/null 2>&1 ||
    refuse "$bin/softes664-scope is not there, or older than the sender: $first"
[ -f "$root$cards" ] || refuse "$cards is not there: $first"
[ -f "$root$etc/agent.toml" ] || refuse "$etc/agent.toml is not there: $first"
data=/var/lib/softes664-scope
if grep -q '^[[:space:]]*data_dir[[:space:]]*=' "$root$etc/agent.toml"; then
    data=$(sed -n "s/^[[:space:]]*data_dir[[:space:]]*=[[:space:]]*[\"']\([^\"']*\)[\"'].*/\1/p" \
        "$root$etc/agent.toml")
fi
[[ $data =~ ^/[A-Za-z0-9/._-]+$ ]] ||
    refuse "data_dir in $etc/agent.toml is not a path of letters, digits and /._- alone"
[ -d "$root$data" ] ||
    refuse "the agent's data folder $data is not there: start the agent once before this"
# Where it really lies, as the unit has ProtectHome and PrivateTmp.
top=$(cd "$root/" && pwd -P)
real=$(cd "$root$data" && pwd -P)
case ${real#"${top%/}"}/ in
/home/* | /root/* | /run/user/* | /tmp/* | /var/tmp/*)
    refuse "the agent's data folder $data lies in a home or temporary folder, which the service of the" \
        "sender does not see: give the agent another data_dir"
    ;;
esac

# look PORT: refuses a port that cannot be sent on or that this machine itself uses; adds it to
# $shown with its card.
shown=
look() {
    local port=$1 sys=$root/sys/class/net/$1 vendor device card used routes upper
    [[ $port =~ ^[A-Za-z0-9][A-Za-z0-9_.-]*$ ]] && [ -e "$sys" ] ||
        refuse "there is no network port $port"
    [ -f "$sys/device/vendor" ] && [ -f "$sys/device/device" ] ||
        refuse "port $port is no PCI network card"
    # The agent puts a card back only at the end of a capture, some time after the recorder has let the
    # port go: a sending that begins in between would take its settings for those of the machine.
    if grep -Eq "^[^#]*name[\"']?[[:space:]]*=[[:space:]]*[\"']${port//./\\.}[\"']" "$root$etc/agent.toml"; then
        refuse "port $port is a capture port in $etc/agent.toml, and the agent changes the settings of its ports too"
    fi
    vendor=$(cat "$sys/device/vendor")
    device=$(cat "$sys/device/device")
    card=${vendor#0x}:${device#0x}
    if grep -q "^card=$card send=none " "$root$cards"; then
        refuse "port $port: its card $card cannot send at given times, as $cards says"
    fi
    grep -q "^card=$card send=launchtime " "$root$cards" ||
        refuse "port $port: $cards has no line \`card=$card send=launchtime\`, so its card is not known" \
            "to send at given times; if a newer version has this line, install its agent, recorder" \
            "and capture-recorder.conf first"
    for upper in "$sys"/upper_*; do
        [ ! -L "$upper" ] || refuse "port $port belongs to ${upper##*/upper_}, a network of this machine"
    done
    if ! used=$(ip -o address show dev "$port" scope global) ||
        ! used=$used$(ip -4 route show dev "$port") ||
        ! routes=$(ip -6 route show dev "$port"); then
        refuse "ip does not tell the addresses and routes of port $port"
    fi
    # The kernel gives every port that is on these two.
    used=$used$(printf '%s\n' "$routes" |
        grep -Ev '^(fe80::/64|(multicast )?ff00::/8) (.* )?proto kernel( |$)' || true)
    [ -z "$used" ] || refuse "port $port has an address or a route: it is a network of this machine"
    shown="$shown  $port, card $card"$'\n'
}
look "${ports[0]}"
if [ ${#ports[@]} -eq 2 ]; then
    [ "${ports[0]}" != "${ports[1]}" ] || refuse "port ${ports[0]} is given twice"
    look "${ports[1]}"
fi
if sending; then refuse "a sending runs, or is being put back"; fi

cat <<TEXT
This lets every member of the group softes664-scope send prepared traffic out of:
$shown
It installs:
  $bin/$name
  $units/$name.socket, which starts the program for each sending
  $units/$name@.service
  $units/$name@.service.d/ports.conf, with the ports and the
      agent's data folder $data

The program runs only while somebody sends. It runs as root, with these rights of root alone:
  CAP_NET_ADMIN   sets speed, pause frames, energy saving and queues of the ports
  CAP_NET_RAW     sends whole frames
  CAP_SYS_NICE    sends with real-time priority
  CAP_IPC_LOCK    keeps its memory from being paged out
It puts all settings of the ports back at the end, the rate of their clocks too. It cannot touch the
system time.
TEXT
confirm

# at_exit: a step has failed.
written=''
at_exit() {
    [ -z "$written" ] || rm -f "$written"
    echo "install-traffic-sender: not finished, so nobody can send now: put right what is said above, then" \
        "run this again" >&2
}
trap at_exit EXIT
if [ -e "$root$units/$name.socket" ]; then
    systemctl stop "$name.socket"
    if sending; then
        systemctl start "$name.socket"
        trap - EXIT
        refuse "a sending has just begun"
    fi
fi
# What a sending could not put back is noted in the form of the installed program, which another version
# need not read.
if [ -s "$root$run/notes" ] && ! "$root$bin/$name" put-back; then
    if [ -e "$root$units/$name.socket" ]; then systemctl start "$name.socket"; fi
    trap - EXIT
    fail "not everything is put back that an earlier sending has changed, so the installed version stays:" \
        "put right what it says above, then run this again. A restart of the machine puts it back too"
fi
install -m 755 "$here/$name" "$root$bin/$name"
install -m 644 "$here/$name.socket" "$here/$name@.service" "$root$units/"
install -d -m 755 "$root$units/$name@.service.d"
written=$(mktemp "${TMPDIR:-/tmp}/install-traffic-sender.XXXXXX")
cat >"$written" <<TEXT
# Written by install-traffic-sender.sh: run it again for other ports.
[Service]
Environment="AGENT_DATA=$data" "PORTS=${ports[*]}"
TEXT
install -m 644 "$written" "$root$units/$name@.service.d/ports.conf"
systemctl daemon-reload
systemctl enable --now "$name.socket" ||
    fail "the files are installed, but the socket did not start; see: systemctl status $name.socket"
trap - EXIT
rm -f "$written"
echo "Installed. Try it: softes664-scope send --help"
