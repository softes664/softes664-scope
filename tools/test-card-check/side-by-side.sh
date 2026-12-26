# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Runs the jobs of a test side by side. Sourced; for bash 3.2 too, which has no `wait -n`.
#
# side_by_side DIR COMMAND JOB...: runs `COMMAND JOB DIR/JOB` for every JOB, a word without a slash
# or a colon, and prints what each wrote, whole and in the order given. A JOB with a `+` before it
# is a long one and starts first. The folder DIR/JOB is the job's own: it does not exist when the
# job starts and is gone after its end. A job writes the number of every process that it
# starts outside its own process group to DIR/JOB/pids; the command line of each has DIR/JOB/ in
# it. By these numbers alone what is left of a job is ended.
#
# False, with a line `FAIL: job JOB ...` for each, when a job ends with another status than 0, does
# not make the file DIR/JOB/done as its last step, writes no line `ok: ` or `skipped: `, or takes
# too long. DIR/all.txt gets all that was printed.
#
# SCOPE_TEST_JOBS: how many run at once, 1 for one after the other (default: the number of cores).
# SCOPE_TEST_DEADLINE: seconds each may take (default 400).
# Whoever sources this calls end_jobs in its EXIT trap, and ends at a signal.
# shellcheck shell=bash

# left_of DIR FILE: a line PID STATE COMMAND for every process whose number is in FILE and whose
# command line has DIR/ in it, by one look at all processes: thousands of numbers may be there.
left_of() {
    ps -A -ww -o pid= -o stat= -o args= | awk -v dir="$1/" '
        NR == FNR { own[$1] = 1; next }
        $1 in own && $2 !~ /^Z/ && index($0, dir)' "$2" -
}

# end_job DIR [PID]: kills what is left of the job in DIR, by the numbers it wrote down, after a
# look that each is still that process; first the job itself, PID, while it is still our child.
end_job() {
    local pid left i
    if [ $# -gt 1 ] && [[ " $(jobs -rp | tr '\n' ' ')" == *" $2 "* ]]; then
        kill -KILL -- "-$2" 2>/dev/null || true
    fi
    [ -f "$1/pids" ] || return 0
    for ((i = 0; i < 100; i++)); do
        left=
        while read -r pid _; do
            left=1
            # With its children, when it leads a process group.
            if [ "$(ps -p "$pid" -o pgid= | tr -d ' ')" == "$pid" ]; then pid=-$pid; fi
            kill -KILL -- "$pid" 2>/dev/null || true
        done < <(left_of "$1" "$1/pids")
        [ -n "$left" ] || return 0
        sleep 0.05
    done
    echo "FAIL: processes of $1 cannot be ended" >&2
    return 1
}

jobs_dir='' jobs_names=() jobs_pid=() jobs_ended=()
# end_jobs: ends all that still run, with everything they started.
end_jobs() {
    local i
    for i in ${jobs_pid[@]+"${!jobs_pid[@]}"}; do
        [ -n "${jobs_ended[i]:-}" ] || end_job "$jobs_dir/${jobs_names[i]}" "${jobs_pid[i]}"
    done
}

side_by_side() {
    local dir=$1 command=$2 limit=${SCOPE_TEST_JOBS:-} deadline=${SCOPE_TEST_DEADLINE:-400}
    local order=() late=() began=() i job left shown=0 next=0 count=0
    local running status=0
    shift 2
    [ -n "$limit" ] || limit=$(getconf _NPROCESSORS_ONLN)
    jobs_dir=$dir jobs_names=() jobs_pid=() jobs_ended=()
    for job in "$@"; do
        i=${#jobs_names[@]}
        jobs_names+=("${job#+}")
        if [[ $job == +* ]]; then order+=("$i"); else late+=("$i"); fi
    done
    order+=(${late[@]+"${late[@]}"})
    left=${#jobs_names[@]}
    while [ "$shown" -lt "${#jobs_names[@]}" ]; do
        while [ "$next" -lt "$left" ] && [ "$count" -lt "$limit" ]; do
            i=${order[next]} next=$((next + 1)) count=$((count + 1))
            job=${jobs_names[i]}
            # In a process group of its own.
            set -m
            "$command" "$job" "$dir/$job" </dev/null >"$dir/$job.txt" 2>&1 &
            jobs_pid[i]=$!
            set +m
            began[i]=$SECONDS
        done
        sleep 0.1
        running=$(jobs -rp)
        running=" ${running//$'\n'/ } "
        for i in "${!jobs_pid[@]}"; do
            [ -z "${jobs_ended[i]:-}" ] || continue
            job=${jobs_names[i]}
            if [[ $running == *" ${jobs_pid[i]} "* ]]; then
                [ $((SECONDS - began[i])) -ge "$deadline" ] || continue
                echo "FAIL: job $job took more than $deadline s" >>"$dir/$job.txt"
                end_job "$dir/$job" "${jobs_pid[i]}" || status=1
            fi
            verdict "$job" "${jobs_pid[i]}" "$dir/$job" "$((SECONDS - began[i]))" || status=1
            jobs_ended[i]=1 count=$((count - 1))
        done
        while [ -n "${jobs_ended[shown]:-}" ]; do
            tee -a "$dir/all.txt" <"$dir/${jobs_names[shown]}.txt"
            shown=$((shown + 1))
        done
    done
    return "$status"
}

# verdict JOB PID DIR SECONDS: writes what is wrong with a job that has ended to its output, and
# removes what is left of it.
verdict() {
    local code=0 bad=
    wait "$2" 2>/dev/null || code=$?
    if [ "$code" -ne 0 ]; then
        bad="ended with status $code"
    elif [ ! -e "$3/done" ]; then
        bad="ended before its last step"
    elif ! grep -qE '^(ok|skipped): ' "$3.txt"; then
        bad="has checked nothing"
    fi
    [ -z "$bad" ] || echo "FAIL: job $1 $bad" >>"$3.txt"
    echo "job $1: $4 s" >>"$3.txt"
    end_job "$3" || bad=1
    rm -rf "${3:?}"
    [ -z "$bad" ]
}
