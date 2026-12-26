#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# One job of tools/test-card-check.sh, which starts it.
#
# Usage: job.sh JOB DIR
# JOB: the name of a function job_NAME of the jobs-*.sh beside this, `-` for `_`, its arguments
# after `=`. DIR: its folder, which it makes, with a machine, stand-ins and packed programs of
# its own. SCOPE_TEST_SHARED: the folder with what all jobs copy or only read: bin, packed, root,
# pack. Exit status 1 when a check failed; the file DIR/done is made at the end.
set -euo pipefail

# A signal that whoever started the test ignores is ignored in all it starts, and bash cannot trap
# it: a shell does so with SIGINT in the background, a container may with SIGPIPE.
if [ -z "${SCOPE_TEST_SIGNALS:-}" ]; then
    export SCOPE_TEST_SIGNALS=1
    exec perl -e '$SIG{$_} = "DEFAULT" for qw(HUP INT QUIT PIPE TERM);
        exec { $ARGV[0] } @ARGV' bash "$0" "$@"
fi

beside=$(cd "$(dirname "$0")" && pwd)
# shellcheck disable=SC2034 # for the jobs
root=$(cd "$beside/../.." && pwd)
shared=$SCOPE_TEST_SHARED
tmp=$2
mkdir "$tmp"
cp -R "$shared/bin" "$shared/pack" "$tmp/"
# shellcheck disable=SC2034 # for the jobs
fake=$shared/root
out=$tmp/out.txt
here=$tmp/pack
export SCOPE_TEST_WORLD=$tmp/world
world=$SCOPE_TEST_WORLD
PATH=$tmp/bin:$PATH
export PATH
export SCOPE_SYS_ROOT=$world/sys SCOPE_PROC_ROOT=$world/proc SCOPE_DEV_ROOT=$world/dev
export SCOPE_CARD_CHECK_RUN=$world/run-state SCOPE_CARD_CHECK_HOME=$world/root-copies
export SCOPE_RUN_DIR=$world/run-sender SCOPE_TEST_NAP=0.02 SCOPE_TEST_WATCH=0.5
export SCOPE_TEST_MINUTES=5 SCOPE_TEST_SUDO=1 SCOPE_TEST_REST="2 6 2"
# The limits that no job waits for are far away: a machine under load is no failure.
export SCOPE_SETTLE_WAIT=30
unset SSH_CONNECTION TMUX STY

# shellcheck source=tools/test-card-check/side-by-side.sh
. "$beside/side-by-side.sh"
# shellcheck source=tools/test-card-check/world.sh
. "$beside/world.sh"
for file in "$beside"/jobs-*.sh; do
    # shellcheck source=/dev/null
    . "$file"
done
IFS='=' read -r -a words <<<"$1"
"job_${words[0]//-/_}" ${words[@]+"${words[@]:1}"}
# Every check that names.txt has for this job was made, and no other.
if ! grep -q '^skipped: ' "$2.txt"; then
    awk -F '\t' -v job="$1" '{ sub(/^\+/, "") } $1 == job { print $2 }' "$beside/names.txt" |
        sort >"$tmp/expected"
    if ! sort "$tmp/names" | diff "$tmp/expected" - >"$tmp/differ"; then
        fail "the checks of job $1 are not those of names.txt: $(cat "$tmp/differ")"
    fi
fi
: >"$tmp/done"
# shellcheck disable=SC2154 # of world.sh
[ "$failed" -eq 0 ]
