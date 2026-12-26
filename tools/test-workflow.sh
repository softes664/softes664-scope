#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# shellcheck disable=SC2016 # the $ in the perl substitutions and job lines are not the shell's
# Static checks of the release workflow, .github/workflows/release.yml:
# 1. every `uses:` is pinned by a 40-hex commit SHA, with its tag in a comment;
# 2. the top-level permissions are `contents: read` and nothing else;
# 3. every job's `if:` starts with the guard `github.server_url == 'https://github.com'` and has no
#    `||` that could bypass it;
# 4. `publish` runs only on a push of a tag v* and needs every other job;
# 5. no secret is read;
# 6. no job but `publish` holds a write permission, in any form (a block, a flow map, write-all,
#    quoted or not);
# 7. actionlint passes; when it is not installed the check is skipped, unless REQUIRE_ACTIONLINT=1,
#    which makes it a failure;
# 8. the one tag filter is `tags: ["v*"]`: a release tag starts the workflow, a tag with another
#    beginning does not;
# 9. a folder made with `mkdir NAME` is not one of the repository, where the checkout has put it;
# 10. the job `archive` calls tools/check-archive.sh, with `--run` where its leg has `run: true` and
#    without it elsewhere.
# Then each rule is shown to fail, with its own message, on a broken copy of the workflow.
#
# The checks read the workflow as text, by indentation: block-style YAML with keys on their own
# lines; `needs:` may be a flow list, a block list or one name. Comment lines and trailing
# comments are ignored. What they do not reach: YAML anchors or multi-line `if:` values, and
# whether GitHub's runners behave as the YAML says (only a run on GitHub shows that).
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
workflow=$root/.github/workflows/release.yml
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

guard="github.server_url == 'https://github.com'"
publish_if="$guard && github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')"

# check_rules FILE: rules 1 to 6; prints one line per broken rule.
check_rules() {
    awk -v guard="$guard" -v publish_if="$publish_if" '
        function err(msg) { printf "%s: %s\n", FILENAME, msg }
        function indent(s) { match(s, /^ */); return RLENGTH }
        function trim(s) { gsub(/^[[:space:]]+|[[:space:]]+$/, "", s); return s }
        # A scalar without its quotes or ${{ }} wrapper.
        function scalar(s) {
            s = trim(s)
            if (s ~ /^\$\{\{.*\}\}$/) s = trim(substr(s, 4, length(s) - 5))
            if (s ~ /^".*"$/ || s ~ /^\047.*\047$/) s = substr(s, 2, length(s) - 2)
            return s
        }
        function add_needs(j, list,   n, parts, k, v) {
            gsub(/[][]/, "", list)
            n = split(list, parts, ",")
            for (k = 1; k <= n; k++) { v = scalar(parts[k]); if (v != "") needed[j, v] = 1 }
        }
        /^[[:space:]]*(-[[:space:]]+)?uses:/ {
            u = $0
            sub(/^[[:space:]]*(-[[:space:]]+)?uses:[[:space:]]*/, "", u)
            if (u !~ /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.\/-]+@[0-9a-f]{40}[[:space:]]+#[[:space:]]+v[0-9]/)
                err(FNR ": uses is not pinned by a full SHA with its tag in a comment")
        }
        /^[[:space:]]*(#|$)/ { next }
        {
            line = $0
            sub(/[[:space:]]+#.*$/, "", line)
            ind = indent(line)
            body = trim(line)
            key = ""; value = ""
            if (body ~ /^[A-Za-z0-9_-]+:/) { key = body; sub(/:.*/, "", key); value = body; sub(/^[^:]*:/, "", value); value = trim(value) }
        }
        body ~ /(^|[^A-Za-z0-9_])secrets([^A-Za-z0-9_]|$)/ { err(FNR ": reads a secret") }
        ind == 0 {
            in_jobs = (key == "jobs"); in_top_perm = 0; job = ""; job_ind = 0
            if (key == "permissions") {
                top_perm_seen = 1
                if (value != "") top_perm = value
                else in_top_perm = 1
            }
            next
        }
        in_top_perm { top_perm = top_perm (top_perm == "" ? "" : ";") body; next }
        !in_jobs { if (body ~ /write/) err(FNR ": write permission outside a job"); next }
        job_ind == 0 { job_ind = ind }
        ind == job_ind && key != "" {
            job = key; jobs[++njobs] = job; key_ind = 0; cur = ""
            next
        }
        ind <= job_ind { next }
        key_ind == 0 { key_ind = ind }
        ind == key_ind && key != "" {
            cur = key
            if (key == "if") ifs[job] = scalar(value)
            if (key == "needs" && value != "") add_needs(job, value)
        }
        ind > key_ind && cur == "needs" && body ~ /^-/ { add_needs(job, substr(body, 2)) }
        body ~ /(^|[^A-Za-z0-9_-])write-all([^A-Za-z0-9_-]|$)/ || body ~ /:[[:space:]]*["\047]?write["\047]?([^A-Za-z0-9_-]|$)/ {
            if (job != "publish") err("job " job " grants a write permission (line " FNR ")")
            else if (body ~ /contents:[[:space:]]*["\047]?write/) publish_writes = 1
        }
        END {
            if (!top_perm_seen || top_perm != "contents: read")
                err("top-level permissions are not exactly contents: read")
            if (njobs == 0) err("no jobs")
            has_publish = 0
            for (i = 1; i <= njobs; i++) {
                j = jobs[i]
                if (j == "publish") has_publish = 1
                if (!(j in ifs)) { err("job " j " has no if"); continue }
                if (index(ifs[j], guard) != 1) err("job " j " does not start its if with the server guard")
                if (index(ifs[j], "||") > 0) err("job " j " has || in its if")
            }
            if (!has_publish) { err("no publish job"); exit }
            if (ifs["publish"] != publish_if) err("publish does not run on a tag push alone")
            if (!publish_writes) err("publish has no contents: write")
            for (i = 1; i <= njobs; i++)
                if (jobs[i] != "publish" && !(("publish", jobs[i]) in needed))
                    err("publish does not need " jobs[i])
        }' "$1"
}

# check_tag_filter FILE: rule 8; prints one line when it is broken.
check_tag_filter() {
    if [ "$(grep -E '^[[:space:]]*tags:' "$1")" != '    tags: ["v*"]' ]; then
        echo "$1: the tag filter is not the one line 'tags: [\"v*\"]'"
    fi
}

# check_new_folders FILE: rule 9; prints one line per folder that is there already.
check_new_folders() {
    local folder
    for folder in $(sed -n 's/^[[:space:]]*mkdir[[:space:]][[:space:]]*\([^-[:space:]][^[:space:]]*\).*/\1/p' "$1"); do
        if [ -e "$root/$folder" ]; then
            echo "$1: mkdir $folder: the repository has it already"
        fi
    done
}

# check_archive_call FILE: rule 10; prints one line when it is broken.
check_archive_call() {
    local steps call='tools/check-archive.sh "$PLATFORM" dist/*.tar.gz'
    # The lines of the job without their indentation and without comment lines.
    steps=$(sed -n '/^  archive:/,/^  publish:/s/^ *//p' "$1" | grep -v '^#')
    if [[ $steps != *tools/check-archive.sh* ]]; then
        echo "$1: the job archive does not call tools/check-archive.sh"
    elif [[ $steps != *'RUN: ${{ matrix.run }}'* || $steps != *'if [ "$RUN" = true ]; then
tools/check-archive.sh --run "$PLATFORM" dist/*.tar.gz
else
'"$call"'
fi'* ]]; then
        echo "$1: the job archive does not call tools/check-archive.sh with --run for a leg with run: true, and without it elsewhere"
    fi
}

# check FILE: prints one line per broken rule; prints nothing when the file keeps every rule.
check() {
    check_rules "$1"
    check_tag_filter "$1"
    check_new_folders "$1"
    check_archive_call "$1"
}

# 1-6 and 8-10 on the real workflow
problems=$(check "$workflow")
if [ -z "$problems" ]; then
    pass "release workflow: pins, permissions, guards, publish job, secrets, writers, tag filter, new folders, archive check"
else
    echo "$problems" >&2
    fail "release workflow breaks a rule (above)"
fi

# 7 actionlint
if command -v actionlint >/dev/null 2>&1; then
    if actionlint "$workflow"; then
        pass "actionlint"
    else
        fail "actionlint"
    fi
elif [ "${REQUIRE_ACTIONLINT:-}" = 1 ]; then
    fail "actionlint is not installed and REQUIRE_ACTIONLINT=1"
else
    echo "skip: actionlint is not installed (brew install actionlint)"
fi

# Each rule fails on a broken copy, with its own message.
# refused NAME MESSAGE COPY: the check of COPY prints MESSAGE.
refused() {
    local name=$1 message=$2 copy=$3 got
    got=$(check "$copy")
    if cmp -s "$workflow" "$copy"; then
        fail "broken copy '$name' is unchanged; its change no longer applies"
    elif [[ $got == *"$message"* ]]; then
        pass "broken copy '$name' is refused: $message"
    else
        fail "broken copy '$name': expected '$message', got: ${got:-nothing}"
    fi
}
# edited NAME PERL: a copy with one perl substitution over the whole file (perl -0).
edited() {
    perl -0pe "$2" "$workflow" >"$tmp/$1.yml"
    echo "$tmp/$1.yml"
}
# with_job NAME JOB-LINES: a copy with one more job, after the last one; JOB-LINES are the job's
# keys, one per line, without indentation.
with_job() {
    local copy=$tmp/$1.yml
    {
        cat "$workflow"
        echo "  extra:"
        printf '%s\n' "$2" "runs-on: ubuntu-24.04" "steps:" "  - run: echo extra" | sed 's/^/    /'
    } >"$copy"
    echo "$copy"
}
g="if: $guard"
refused unpinned "is not pinned" "$(edited unpinned 's/@[0-9a-f]{40}/\@v7/')"
refused no-tag-comment "is not pinned" "$(edited no-tag-comment 's/(@[0-9a-f]{40})[ \t]+#[^\n]*/$1/')"
refused top-write "top-level permissions are not exactly contents: read" \
    "$(edited top-write 's/^(permissions:\s*\n\s+contents:)\s*read/$1 write/m')"
refused no-guard "job extra has no if" "$(with_job no-guard 'timeout-minutes: 5')"
refused guard-bypass "job extra has || in its if" "$(with_job guard-bypass "$g || true")"
refused publish-on-dispatch "publish does not run on a tag push alone" \
    "$(edited publish-on-dispatch "s/ && github\\.event_name == 'push'//")"
refused publish-needs-less "publish does not need archive" \
    "$(edited publish-needs-less 's/^(\s+needs:).*$/$1 []/m')"
refused reads-secret "reads a secret" \
    "$(with_job reads-secret "$g"$'\nenv:\n  T: ${{ secrets['"'"'T'"'"'] }}')"
refused block-writer "job extra grants a write permission" \
    "$(with_job block-writer "$g"$'\npermissions:\n  id-token: write')"
refused write-all "job extra grants a write permission" \
    "$(with_job write-all "$g"$'\npermissions: write-all')"
refused flow-writer "job extra grants a write permission" \
    "$(with_job flow-writer "$g"$'\npermissions: { contents: write }')"
refused quoted-writer "job extra grants a write permission" \
    "$(with_job quoted-writer "$g"$'\npermissions:\n  contents: "write"')"
refused single-quoted-writer "job extra grants a write permission" \
    "$(with_job single-quoted-writer "$g"$'\npermissions: { contents: \'write\' }')"
refused tag-filter-all "the tag filter is not" \
    "$(edited tag-filter-all 's/tags: \["v\*"\]/tags: ["*"]/')"
refused tag-filter-block "the tag filter is not" \
    "$(edited tag-filter-block 's/tags: \["v\*"\]/tags:\n      - "v*"\n      - "other-v*"/')"
refused tag-filter-none "the tag filter is not" \
    "$(edited tag-filter-none 's/tags: \["v\*"\]/tags: ["v*", "!v0.*"]/')"
refused folder-of-the-repository "mkdir assets: the repository has it already" \
    "$(edited folder-of-the-repository 's/mkdir release-files/mkdir assets/')"
refused no-archive-check "the job archive does not call tools/check-archive.sh" \
    "$(edited no-archive-check 's/^( +)tools\/check-archive\.sh .*$/$1true/mg')"
refused archive-check-without-run "does not call tools/check-archive.sh with --run" \
    "$(edited archive-check-without-run 's/(check-archive\.sh) --run/$1/')"

if [ "$failed" -ne 0 ]; then
    echo "test-workflow: FAILED" >&2
    exit 1
fi
echo "test-workflow: all passed"
