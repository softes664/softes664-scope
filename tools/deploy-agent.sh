#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Install the agent on the capture host and restart its service: copies the binary and the agent's
# configuration to a folder of this deploy alone, ~/work/scope/staging.<random> of the login user,
# then, while every End System of the agent is reserved (`softes664-scope reserve --all`, run by the
# program that is installed), moves them to ~/work/scope/staging, installs them with sudo as
# /usr/local/bin/softes664-scope and /etc/softes664-scope/agent.toml and restarts
# softes664-scope-agent; then prints the version of the `softes664-scope` the login user's PATH
# finds. A capture or a reservation of somebody else stops the deploy before anything is changed;
# so does an agent that cannot be reached.
#
# Usage: tools/deploy-agent.sh [--force] [user@host]
#
# --force installs without the reservation: for the first install, and over an agent that speaks
# another protocol version. It ends a running capture; its file is finished and kept.
# Without a target the target comes from SCOPE_BENCH, then bench/bench.toml
# (tools/bench-target.sh). The configuration is bench/agent.toml (copy packaging/agent.toml), or
# SCOPE_AGENT_CONFIG when set.
# The binary comes from tools/build-agent.sh, or from SCOPE_AGENT_BIN when set.
# The reservation goes to the socket that the configuration names (`socket = '...'`), or to the
# agent's default socket; a configuration that moves the socket reaches the old agent only when
# the old socket is the same.
# SCOPE_SSH and SCOPE_SCP replace ssh and scp (used by the offline test).
# On the host: the service unit and the folder /etc/softes664-scope exist, the login user is in the
# agent's group (the reservation goes through the agent's socket), and sudo lets the login user run
# the three commands below without a password.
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
bin=/usr/local/bin/softes664-scope
etc=/etc/softes664-scope/agent.toml

if [ -n "${SCOPE_AGENT_BIN:-}" ]; then
    binary=$SCOPE_AGENT_BIN
else
    binary=$("$root/tools/build-agent.sh")
fi
if [ ! -f "$binary" ]; then
    echo "binary not found: $binary" >&2
    exit 1
fi

echo "deploy $binary to $target:$bin" >&2
"$ssh_cmd" -o BatchMode=yes "$target" "mkdir -p work/scope && mkdir $mine"
# Removes this deploy's own folder when a later step fails (best effort).
cleanup() { "$ssh_cmd" -o BatchMode=yes "$target" "rm -rf $mine" || true; }
"$scp_cmd" -o BatchMode=yes "$binary" "$target:$mine/softes664-scope" || { cleanup; exit 1; }
"$scp_cmd" -o BatchMode=yes "$config" "$target:$mine/agent.toml" || { cleanup; exit 1; }
# `install` removes the old file first: a running agent keeps its inode, so no ETXTBSY.
steps="mkdir -p $stage && mv -f $mine/softes664-scope $mine/agent.toml $stage/ && rmdir $mine &&\
 sudo -n install -m 755 $stage/softes664-scope $bin &&\
 sudo -n install -m 644 $stage/agent.toml $etc &&\
 sudo -n systemctl restart softes664-scope-agent"
if [ "$force" -eq 1 ]; then
    remote="sh -c '$steps'"
else
    echo "the restart ends the agent and with it this deploy's reservation: a line that the" \
        "reservation is lost is expected" >&2
    remote="$bin reserve --all $host--who deploy --why 'new agent version' -- sh -c '$steps'"
fi
set +e
"$ssh_cmd" -o BatchMode=yes "$target" "$remote && softes664-scope --version"
status=$?
set -e
if [ "$status" -ne 0 ]; then
    cleanup
    if [ "$force" -eq 0 ] && [ "$status" -eq 125 ]; then
        echo "deploy refused, nothing changed: the agent is busy or cannot be reached (see above);" \
            "--force deploys without a reservation (first install, another protocol version)" >&2
    elif [ "$force" -eq 0 ] && [ "$status" -eq 2 ]; then
        echo "deploy failed (status 2): an installed program without \`reserve\` (before agent" \
            "protocol 3) ends so; --force deploys without a reservation" >&2
    else
        echo "deploy failed (status $status)" >&2
    fi
    exit 1
fi
