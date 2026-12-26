#!/bin/sh
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Copy the disk-full check to the bench host: ~/work/scope/test/ gets disk-full-check.sh, the
# stand-in for the capture recorder (static Linux build) and the tx_100 table. The agent it checks
# is the installed one (tools/deploy-agent.sh). Then run it there with
#   sudo bash ~/work/scope/test/disk-full-check.sh
# Usage: tools/deploy-disk-full-check.sh [user@host]
# Without an argument the target comes from SCOPE_BENCH, then bench/bench.toml
# (tools/bench-target.sh).
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
if [ $# -ge 1 ]; then
    host=$1
else
    host=$("$root/tools/bench-target.sh")
fi
cd "$root"
recorder=$(tools/build-agent.sh fake_recorder)
ssh -o BatchMode=yes "$host" 'mkdir -p ~/work/scope/test'
scp -o BatchMode=yes "$recorder" tools/disk-full-check.sh tests/data/tx_100.table.bin \
    "$host":work/scope/test/
echo "deployed; on $host run: sudo bash ~/work/scope/test/disk-full-check.sh"
