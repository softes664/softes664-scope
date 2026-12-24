#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Build the open copy of a commit: its tracked files that public-paths.txt names, then the leak
# scan over them.
#
# Usage: tools/open-copy.sh [--extra FILE | --no-extra] [--no-gitleaks] COMMIT OUT_DIR
#   COMMIT    any commit of this repository; its own public-paths.txt is the allowlist
#   OUT_DIR   a new or empty directory that receives the open tree
#   The flags go to tools/leak-scan.sh.
#
# Exit status: 0 built and the scan is clean; 1 refused (a bad allowlist, a non-empty OUT_DIR, a
# leak); 2 a usage error, or the scan could not run; 3 built and no hit, but the scan was
# incomplete (--no-extra or --no-gitleaks), so the tree is not cleared for publishing.
#
# public-paths.txt: one entry per line, '#' starts a comment line. An entry ending in '/' opens
# that folder, recursively; any other entry names one file, at the root or below it. Everything
# not named stays closed. The script refuses an entry that the commit does not track, a duplicate,
# an entry inside a folder entry, and one that is not a canonical relative path (or holds a
# backslash); it then builds nothing. Entries reach git as literal paths, never as globs.
#
# What it does not reach: files that are not tracked at COMMIT (they never enter the copy), and
# whatever tools/leak-scan.sh lists as out of its reach.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
scan_flags=()
usage() {
    echo "usage: tools/open-copy.sh [--extra FILE | --no-extra] [--no-gitleaks] COMMIT OUT_DIR" >&2
    exit 2
}
args=()
while [ $# -gt 0 ]; do
    case $1 in
    --extra)
        [ $# -ge 2 ] || usage
        scan_flags+=(--extra "$2")
        shift 2
        ;;
    --no-extra | --no-gitleaks)
        scan_flags+=("$1")
        shift
        ;;
    -*) usage ;;
    *)
        args+=("$1")
        shift
        ;;
    esac
done
[ ${#args[@]} -eq 2 ] || usage
commit=${args[0]}
out=${args[1]}
refuse() {
    echo "open copy: $*" >&2
    exit 1
}

rev=$(git -C "$root" rev-parse --verify --quiet "$commit^{commit}") ||
    refuse "not a commit: $commit"
list=$(git -C "$root" show "$rev:public-paths.txt" 2>/dev/null) ||
    refuse "$commit has no public-paths.txt"
tracked=$(git -C "$root" ls-tree -r --name-only "$rev")

entries=()
errors=0
bad() {
    echo "open copy: public-paths.txt: $*" >&2
    errors=$((errors + 1))
}
while IFS= read -r e || [ -n "$e" ]; do
    case $e in '' | '#'*) continue ;; esac
    if [[ $e =~ [[:space:]] || $e == *\\* || $e == /* || $e == *//* || /$e/ == */./* || /$e/ == */../* ]]; then
        bad "not a canonical relative path: '$e'"
        continue
    fi
    for s in ${entries[@]+"${entries[@]}"}; do
        if [ "$s" = "$e" ]; then
            bad "duplicate entry: $e"
            continue 2
        fi
    done
    if [[ $e == */ ]]; then
        p=$e awk 'index($0, ENVIRON["p"]) == 1 { found = 1; exit } END { exit !found }' <<<"$tracked" ||
            bad "missing at $commit (no tracked file in it): $e"
    else
        grep -q -F -x -e "$e" <<<"$tracked" || bad "missing at $commit (not a tracked file): $e"
    fi
    entries+=("$e")
done <<<"$list"
for e in ${entries[@]+"${entries[@]}"}; do
    for d in "${entries[@]}"; do
        if [[ $d == */ && $d != "$e" && $e == "$d"* ]]; then
            bad "nested entry: $e is inside $d"
        fi
    done
done
[ "$errors" -eq 0 ] || refuse "refused, $errors bad entr$([ "$errors" -eq 1 ] && echo y || echo ies)"
[ ${#entries[@]} -gt 0 ] || refuse "public-paths.txt names nothing"

if [ -e "$out" ] && [ -n "$(ls -A "$out")" ]; then
    refuse "the output directory is not empty: $out"
fi
mkdir -p "$out"
git -C "$root" --literal-pathspecs archive --format=tar "$rev" -- "${entries[@]}" | tar -x -C "$out"
echo "open copy: $(find "$out" -type f | wc -l | tr -d ' ') files of $commit in $out"

set +e
"$root/tools/leak-scan.sh" ${scan_flags[@]+"${scan_flags[@]}"} "$out"
status=$?
set -e
case $status in
0) ;;
3)
    echo "open copy: built in $out, but the scan was incomplete: not cleared for publishing" >&2
    exit 3
    ;;
1) refuse "REFUSED by the leak scan; the tree stays in $out for inspection" ;;
*)
    echo "open copy: the leak scan could not run (status $status); the tree stays in $out" >&2
    exit 2
    ;;
esac
