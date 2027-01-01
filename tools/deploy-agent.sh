#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Installs the agent on the capture host, with the capture recorder and the configuration of both,
# and restarts its service. In this order:
# 1. copies the four files to a folder of this deploy alone, ~/work/scope/staging.<random> of the
#    login user, and checks the configuration there with the new program, recorder and recorder's
#    configuration (`agent --check`): a card that cannot be recorded with ends the deploy here;
# 2. while every End System of the agent is reserved (`softes664-scope reserve --all`, run by the
#    program that is installed), moves them to ~/work/scope/staging, installs them with sudo and
#    restarts softes664-scope-agent. A capture or a reservation of somebody else ends the deploy
#    before anything is changed; so does an agent that cannot be reached. An install that fails ends
#    it before the restart. It may leave its file missing or cut, and the agent that runs takes
#    recorder and capture-recorder.conf anew for every capture: the deploy has to be given again
#    before the next one;
# 3. waits until the new agent answers, about 50 s at most: it may wait 20 s for its access to the
#    cards and 20 s for recorders of the agent before it. When the service has ended or does not
#    answer, the end of its journal is shown;
# 4. prints the version of the `softes664-scope` that the login user's PATH finds.
#
# Usage: tools/deploy-agent.sh [--force] [user@host]
#
# --force installs without the reservation: for the first install, for a configuration that moves
# the socket, where the program that is installed is not of the version of the agent that runs, and
# where it is missing or cut after an install that failed.
# It ends a running capture; its recordings are finished and kept.
# Without a target the target comes from SCOPE_BENCH, then bench/bench.toml
# (tools/bench-target.sh).
# What is installed, and what replaces it:
#   /usr/local/bin/softes664-scope               tools/build-agent.sh       SCOPE_AGENT_BIN
#   /usr/local/bin/softes664-capture-agent       tools/build-agent.sh       SCOPE_RECORDER_BIN
#   /etc/softes664-scope/agent.toml              bench/agent.toml           SCOPE_AGENT_CONFIG
#                                                (copy packaging/agent.toml)
#   /etc/softes664-scope/capture-recorder.conf   packaging/capture-recorder.conf
#                                                                           SCOPE_RECORDER_CONFIG
# The remote part ends with 1 when it has installed nothing, 3 when only the restart failed, 4 when
# an install failed; 125 is the reservation's own.
# The reservation goes to the socket that the configuration names (`socket = '...'`), or to the
# agent's default socket; a configuration that moves the socket reaches the old agent only when
# the old socket is the same.
# SCOPE_SSH and SCOPE_SCP replace ssh and scp, SCOPE_ANSWER_WAIT the 50 s
# (tools/test-deploy-agent.sh).
# On the host: the service unit and the folder /etc/softes664-scope exist, the login user is in the
# agent's group (the reservation goes through the agent's socket) and may read the journal, and sudo
# lets it run the five commands of CONTRIBUTING.md without a password.
# Remote commands are plain words and single quotes, valid in any POSIX login shell and in fish.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
force=0
if [ "${1:-}" = --force ]; then
    force=1
    shift
fi
if [ $# -ge 1 ]; then
    target=$1
else
    target=$("$root/tools/bench-target.sh")
fi
config=${SCOPE_AGENT_CONFIG:-$root/bench/agent.toml}
if [ ! -f "$config" ]; then
    echo "configuration not found: $config (copy packaging/agent.toml to bench/agent.toml" \
        "and list the host's capture ports)" >&2
    exit 1
fi
cards=${SCOPE_RECORDER_CONFIG:-$root/packaging/capture-recorder.conf}
# The agent's socket, when the configuration names one: the reservation is taken there.
socket=$(sed -n "s/^[[:space:]]*socket[[:space:]]*=[[:space:]]*['\"]\([^'\"]*\)['\"].*/\1/p" \
    "$config" | head -n 1)
host=
if [ -n "$socket" ]; then
    if [[ ! $socket =~ ^/[A-Za-z0-9/._-]+$ ]]; then
        echo "socket $socket in $config: only an absolute path of letters, digits and /._- is" \
            "supported here" >&2
        exit 1
    fi
    host="--host unix://$socket "
fi
ssh_cmd=${SCOPE_SSH:-ssh}
scp_cmd=${SCOPE_SCP:-scp}
stage=work/scope/staging
mine=$stage.$(od -An -N4 -tx1 /dev/urandom | tr -d ' \n')
bin=/usr/local/bin
etc=/etc/softes664-scope
service=softes664-scope-agent
wait=${SCOPE_ANSWER_WAIT:-50}

for given in "${SCOPE_AGENT_BIN:-}" "${SCOPE_RECORDER_BIN:-}" "$cards"; do
    if [ -n "$given" ] && [ ! -f "$given" ]; then
        echo "file not found: $given" >&2
        exit 1
    fi
done
binary=${SCOPE_AGENT_BIN:-$("$root/tools/build-agent.sh")}
recorder=${SCOPE_RECORDER_BIN:-$("$root/tools/build-agent.sh" softes664-capture-agent)}

remote() { "$ssh_cmd" -o BatchMode=yes "$target" "$1"; }
# Removes this deploy's own folder (best effort).
clean() { remote "rm -rf $mine" || true; }
# Ends the deploy before anything was changed.
give_up() {
    clean
    echo "deploy refused, nothing was changed: $1" >&2
    exit 1
}

echo "deploy to $target; to be installed:" >&2
sha256sum "$cards" "$recorder" "$config" "$binary" >&2
remote "mkdir -p work/scope && mkdir $mine"
copy() { "$scp_cmd" -o BatchMode=yes "$1" "$target:$mine/$2" || give_up "$2 cannot be copied"; }
copy "$binary" softes664-scope
copy "$recorder" softes664-capture-agent
copy "$config" agent.toml
copy "$cards" capture-recorder.conf
remote "$mine/softes664-scope agent --config $mine/agent.toml --check\
 --recorder $mine/softes664-capture-agent --recorder-config $mine/capture-recorder.conf" ||
    give_up "the new agent does not accept its configuration on this machine (see above)"

# `install` removes the old file first: a running program keeps its inode, so no ETXTBSY. The
# reservation gives the exit status of this, so 125 and 2 stay its own.
steps="
sums() {
    echo \"\$1:\"
    for file in $etc/capture-recorder.conf $bin/softes664-capture-agent $etc/agent.toml\
 $bin/softes664-scope; do
        if [ -f \$file ]; then sha256sum \$file; else echo \"none  \$file\"; fi
    done
}
new=
put() {
    if sudo -n install -m \$1 $stage/\$2 \$3; then
        new=\"\$new \$3\"
        return
    fi
    echo \"\$3 was not installed; new already:\${new:- none}\" >&2
    exit 4
}
mkdir -p $stage && mv -f $mine/* $stage/ && rmdir $mine || exit 1
sums \"installed before\"
put 644 capture-recorder.conf $etc/capture-recorder.conf
put 755 softes664-capture-agent $bin/softes664-capture-agent
put 644 agent.toml $etc/agent.toml
put 755 softes664-scope $bin/softes664-scope
sums \"installed now\"
sudo -n systemctl restart $service || { echo \"all four files are new\" >&2; exit 3; }
"
if [ "$force" -eq 1 ]; then
    echo "--force: there is no reservation. The restart ends a capture that runs (its recordings" \
        "are finished and kept), and another deploy at this moment is not kept apart." \
        "The agent now:" >&2
    remote "$bin/softes664-scope status $host" >&2 || true
    command="sh -c '$steps'"
else
    echo "the restart ends the agent and with it this deploy's reservation: a line that the" \
        "reservation is lost is expected" >&2
    command="$bin/softes664-scope reserve --all $host--who deploy --why 'new agent version' --\
 sh -c '$steps'"
fi
status=0
remote "$command" || status=$?
if [ "$status" -eq 125 ] && [ "$force" -eq 0 ]; then
    give_up "the agent is busy or cannot be reached (see above); --force deploys without a\
 reservation (first install, another socket)"
elif [ "$status" -eq 2 ] && [ "$force" -eq 0 ]; then
    give_up "status 2: an installed program without \`reserve\` (before agent protocol 3) ends so;\
 --force deploys without a reservation"
elif [[ $status == 12[67] ]] && [ "$force" -eq 0 ]; then
    give_up "status $status: $bin/softes664-scope, which takes the reservation, is missing or not\
 whole; --force deploys without a reservation"
elif [ "$status" -eq 3 ]; then
    echo "deploy failed: all four files are new, but $service was not restarted: the old agent" \
        "may still run, with the new recorder; look at it on the machine" >&2
    exit 1
elif [ "$status" -eq 4 ]; then
    echo "deploy failed before the restart. The file that was not installed may be missing or" \
        "cut; those named are new. The agent that runs goes on, but takes the recorder and its" \
        "configuration as they are now at its next capture, the other two files at its next" \
        "start: give the same deploy again before the next capture, with --force when it is" \
        "$bin/softes664-scope that was not installed" >&2
    exit 1
elif [ "$status" -eq 1 ]; then
    clean
    echo "deploy failed: the copies could not be made ready on the machine; nothing was" \
        "installed" >&2
    exit 1
elif [ "$status" -ne 0 ]; then
    echo "deploy failed (status $status): how far it came is not known here; files may be new or" \
        "cut, the agent restarted or not. Give the same deploy again before the next capture" >&2
    exit 1
fi

# No reservation answers here: this asks the new agent. One that takes the question and does not
# answer it counts as silent.
answers="
began=\$(date +%s)
while :; do
    timeout 10 $bin/softes664-scope status $host >/dev/null 2>&1
    case \$? in 0 | 3) exit 0 ;; esac
    state=\$(systemctl is-active $service)
    case \$state in
    failed | inactive) why=\"has ended (\$state)\" ;;
    *)
        if [ \$((\$(date +%s) - began)) -lt $wait ]; then
            sleep 1
            continue
        fi
        why=\"does not answer after $wait s\"
        ;;
    esac
    break
done
echo \"$service \$why; the end of its journal:\" >&2
journalctl -u $service -n 30 --no-pager >&2
exit 1
"
if ! remote "sh -c '$answers'"; then
    echo "deploy failed: the four files are installed, but the new agent does not serve" >&2
    exit 1
fi
remote "softes664-scope --version"
