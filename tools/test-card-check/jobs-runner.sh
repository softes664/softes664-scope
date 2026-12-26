# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# The job of tools/test-card-check.sh that tests side-by-side.sh.
# shellcheck shell=bash disable=SC2016,SC2034,SC2154 # sourced by job.sh; conditions of `check`

# runs ARGS...: side_by_side with the jobs ARGS of a stand-in, in a shell of its own.
runs() {
    status=0
    bash -c '. "$1" && shift && trap end_jobs EXIT && trap "exit 1" TERM && side_by_side "$@"' \
        runs "$beside/side-by-side.sh" "$tmp/runs" "$tmp/a-job" "$@" >"$out" 2>&1 || status=$?
}
# The jobs in the order of their names in the output.
order() { sed -n 's/^job \(.*\): .* s$/\1/p' "$out" | tr '\n' ' '; }
left_over() { ps -A -ww -o pid= -o args= | grep -F "$tmp/runs" | grep -v grep; }

job_side_by_side() {
    cat >"$tmp/a-job" <<'STANDIN'
#!/usr/bin/env bash
mkdir "$2"
echo "$1" >>"$2/../started"
[ "$1" == silent ] || echo "ok: $1"
case $1 in
early) exit 0 ;;
fails) touch "$2/done" && exit 1 ;;
hangs*) bash -c 'sleep 600 & wait' "$2/child" ;;
leaves)
    set -m
    bash -c 'sleep 600 & wait' "$2/child" &
    echo "$!" >"$2/pids"
    ;;
waits) until [ -e "$2/../b/done" ]; do sleep 0.05; done ;;
esac
touch "$2/done"
STANDIN
    chmod +x "$tmp/a-job"
    mkdir "$tmp/runs"
    SCOPE_TEST_JOBS=2 runs waits b +long
    check "side by side: two at once, the long one first, the output in the order given" eval \
        '[ "$status" -eq 0 ] && [ "$(order)" == "waits b long " ] &&
            [ "$(head -n 1 "$tmp/runs/started")" != b ]'
    rm "$tmp/runs"/*
    SCOPE_TEST_JOBS=1 runs a b c
    check "side by side: one after the other with 1" eval \
        '[ "$status" -eq 0 ] && [ "$(tr "\n" " " <"$tmp/runs/started")" == "a b c " ]'
    for bad in early fails silent hangs; do
        SCOPE_TEST_DEADLINE=2 runs a "$bad" b
        check "side by side: a job that $bad: named, the others made" eval \
            '[ "$status" -eq 1 ] && [ "$(order)" == "a $bad b " ] && ! left_over &&
                [ "$(grep "^FAIL: job" "$out" | cut -d" " -f3 | sort -u)" == "$bad" ]'
    done
    runs leaves
    check "side by side: no process and no folder is left of a job" eval \
        '[ "$status" -eq 0 ] && ! left_over && [ ! -e "$tmp/runs/leaves" ]'
    rm "$tmp/runs"/*
    bash -c '. "$1" && shift && trap end_jobs EXIT && trap "exit 1" TERM && side_by_side "$@"' \
        runs "$beside/side-by-side.sh" "$tmp/runs" "$tmp/a-job" hangs hangs2 >"$out" 2>&1 &
    pid=$!
    until [ "$(cat "$tmp/runs/started" 2>/dev/null | wc -l)" -eq 2 ]; do sleep 0.05; done
    kill -TERM "$pid"
    ended "$pid"
    check "side by side: TERM ends every job" eval '! left_over'
}
