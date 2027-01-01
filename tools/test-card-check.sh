#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Offline tests of tools/card-check.sh, whole, with tools/sender/setup.sh, against stand-ins for
# every program that touches the machine (tools/test-card-check/stand-ins.sh): sudo runs its command
# as the user of the test, the ports are files in a temp folder, and the stand-ins behave as the
# cards do where it matters: a port that is restarted has its clock at UTC again, a link needs both
# ends, a recorder ends with 1 when its port is restarted and leaves it one queue, with which tc
# refuses the set-up of a sender. They note a violation when
# - the system clock follows a clock that is at UTC, or that is restarted meanwhile,
# - the packed agent sets its cards or puts them back while a clock is followed,
# - txs starts while the clock of its port is not at TAI,
# - a port is changed while a recorder runs on it, but for the change of the ring on purpose,
# - a recorder starts on a port that is not ready: ARP, multicast, IPv6 or packet steering on, its
#   speed not fixed, its card allowed to sleep.
#
# Checked: every state and `rate` to the end, their first and last lines, the order of the steps,
# the recorder's rights, that no other port is touched, that everything is as before at the end and
# no process is left; the same after a failed run, a wrong and a missing cable, HUP, INT, TERM and
# PIPE at several moments, also while a program is started, Ctrl-Z, a lost reservation, an agent
# that does not answer for a while or any more, a process that SIGKILL does not end, a lost
# terminal, a step of the putting back that fails, a program of the run that it does not reach, a
# start that fails half way, a clock at UTC (phc2sys never started), a sending clock that leaves TAI
# in a run, or that is not read any more, a run that was killed (restore, also with a phc2sys of
# somebody else beside it, which is left alone), either process of the root part killed, setup.sh
# killed between two of its files; a late sender; the line of a card, from all runs that passed,
# steady within its allowance, and raised; old results, which come back when a new try has none; a
# folder of others, or one that others may write in, itself or a file or a link in it, and the owner
# of what is written; a port on which another program records, one with a route in any table, one
# with virtual functions, a sending one with a qdisc of somebody;
# a rate of which fewer hours count than asked for; links that bounce as they come up, and a
# recorder that hides it;
# runs that are kept; the recordings, pcaps and schedules that go once a run has passed, those of
# one that failed and with --keep;
# `first`, the rate and state 1 in one: what it keeps, what ends it, a rate that
# fails or is measured anew, a wrong cable before it; the wait of `rate` until the links rest and
# the steps of the clocks it counts; the word about tmux; a locale whose numbers have a comma: no
# program runs in it, the offsets of the time service are whole (these skipped where `locale -a` has
# none); sudo with a terminal of its own, also when that terminal or that sudo is gone (python3;
# skipped without it); one password, however long the schedules take to make; conf; what is refused
# before anything is changed, also while another run has the lock; the test itself started with
# signals ignored; the options given to the real card_check; the lengths and speeds of the
# schedules; the link that is cut and closed by the commands of the ports file, with contacts that
# bounce, with each of them failing, a signal and SIGKILL meanwhile, and without them; which rate of
# the clocks counts; the command `agent`: the packed agent and recorder at 100 and 10 Mb/s and with
# the link cut, its files compared, what the viewer counts in them too, and the results of an
# earlier pack untouched; a sending port that has recorded before, in every state, `first` and
# `agent`: its queues and receive offloads given back once, before any clock is set or followed, and
# kept; one that cannot have two queues, refused at the start, and one that does not get them, which
# ends before anything long. Not reached: the cards, their driver, the commands of a real ports
# file, the real sudo, setpriv, timeout, flock and reservation, the routes of a real machine.
# Needs cargo and perl. No host is contacted.
#
# Every job has a machine of its own and runs beside the others
# (tools/test-card-check/side-by-side.sh). SCOPE_TEST_JOBS: how many at once, 1 for one after the
# other; default the number of cores. The output comes job by job, always in the same order.
#
# Usage: test-card-check.sh [PATTERN]
# PATTERN (awk): only the checks whose names match it, with those of the same job: checks that build
# on one another are one job. tools/test-card-check/names.txt has every job with its checks.
set -euo pipefail
# The jobs too: the one for a locale with a comma sets it for the programs alone.
export LC_ALL=C
# The script refuses folders that a group may write in.
umask 022

root=$(cd "$(dirname "$0")/.." && pwd)
beside=$root/tools/test-card-check
# shellcheck source=tools/test-card-check/side-by-side.sh
. "$beside/side-by-side.sh"
tmp=$(mktemp -d)
tmp=$(cd "$tmp" && pwd -P)
trap 'end_jobs; rm -rf "${tmp:?}"' EXIT
for signal in HUP INT TERM; do
    # shellcheck disable=SC2064 # the signal of now
    trap "echo 'test-card-check: ended by SIG$signal' >&2; exit 1" "$signal"
done

# What the jobs share, to copy or to read: the programs, packed by `pack` itself from a copy of the
# tree with a stand-in for the build, and the real programs for two of them.
export SCOPE_TEST_SHARED=$tmp/shared
fake=$SCOPE_TEST_SHARED/root
mkdir -p "$fake/tools" "$fake/bench" "$fake/packaging" "$tmp/jobs"
cp -R "$root/tools/card-check.sh" "$root/tools/card-check" "$root/tools/sender" "$fake/tools/"
cp "$root/bench/card-check.example.toml" "$fake/bench/card-check.toml"
cp "$root/packaging/capture-recorder.conf" "$fake/packaging/"
"$beside/stand-ins.sh" "$SCOPE_TEST_SHARED/bin" "$SCOPE_TEST_SHARED/packed"
# shellcheck disable=SC2016 # its own argument
printf '#!/usr/bin/env bash\necho "%s/packed/$1"\n' "$SCOPE_TEST_SHARED" \
    >"$fake/tools/build-agent.sh"
chmod +x "$fake/tools/build-agent.sh"
SCOPE_TEST_WORLD=$SCOPE_TEST_SHARED PATH=$SCOPE_TEST_SHARED/bin:$PATH \
    "$fake/tools/card-check.sh" pack "$SCOPE_TEST_SHARED/pack" >"$tmp/pack.txt" ||
    { cat "$tmp/pack.txt" >&2 && exit 1; }
cargo build -q --manifest-path "$root/Cargo.toml" -p scope-file --example card_check \
    --example gen_scenario
SCOPE_TEST_EXAMPLES=$(cargo metadata --manifest-path "$root/Cargo.toml" --format-version 1 \
    --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/debug/examples
export SCOPE_TEST_EXAMPLES

# In the order of the output; `+` in names.txt: a long one, started first.
jobs=()
while read -r job; do jobs+=("$job"); done < <(awk -F '\t' -v pattern="${1:-.}" '
    !/^#/ && NF == 2 && $2 ~ pattern && !seen[$1]++ { print $1 }' "$beside/names.txt")
if [ "${#jobs[@]}" -eq 0 ]; then
    echo "test-card-check: no check has a name that matches $1" >&2
    exit 1
fi

if ! side_by_side "$tmp/jobs" "$beside/job.sh" "${jobs[@]}"; then
    echo "test-card-check: FAILED" >&2
    grep '^FAIL' "$tmp/jobs/all.txt" >&2 || true
    exit 1
fi
echo "test-card-check: all passed, $(grep -c '^ok: ' "$tmp/jobs/all.txt") checks"
