#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Leak scan of a tree that is to be published: refuses it on a private address, a home path, a
# self-hosted or mDNS host name, a site-specific pattern or a credential.
#
# Usage: tools/leak-scan.sh [--extra FILE | --no-extra] [--no-gitleaks] DIR
#   --extra FILE    site-specific patterns kept outside the repository (default:
#                   bench/leak-extra.txt, gitignored)
#   --no-extra      skip the site-specific patterns
#   --no-gitleaks   skip gitleaks
#   GITLEAKS        the gitleaks binary (default: gitleaks on PATH)
#
# Exit status: 0 clean; 1 a hit, or a required input is missing; 2 a usage error, no file to
# scan, a tree find or sort cannot list whole, or a pattern grep cannot run; 3 no hit, but
# --no-extra or --no-gitleaks left the scan incomplete, so it is not a clean scan.
#
# Every pattern of tools/leak-patterns.txt (open) and of the site-specific file is matched,
# case-insensitively and byte-wise (LC_ALL=C), against each line of each text file under DIR,
# against each relative path name and against the target of each symbolic link. A hit prints
# file:line (or the path) and the pattern's file and line, never the matched text, and the scan
# exits 1. Then `gitleaks dir` runs with its default rules only: no .gitleaks.toml,
# .gitleaksignore or gitleaks:allow comment of the scanned tree applies.
#
# What it does not reach:
# - the open patterns skip the scan's own files, which hold them or plant hits:
#   tools/leak-patterns.txt, tools/leak-scan.sh, tools/test-open-copy.sh (the site-specific
#   patterns do scan them);
# - binary files (grep -I skips them), so addresses inside the captures under tests/data and
#   any text inside a picture's pixels;
# - a host or name spelled out in words, split across lines, or in a form no pattern lists;
# - credentials of a kind gitleaks' default rules do not know.
set -euo pipefail
export LC_ALL=C

root=$(cd "$(dirname "$0")/.." && pwd)
patterns=$root/tools/leak-patterns.txt
extra=$root/bench/leak-extra.txt
use_extra=1
use_gitleaks=1
usage() {
    echo "usage: tools/leak-scan.sh [--extra FILE | --no-extra] [--no-gitleaks] DIR" >&2
    exit 2
}
dir=
while [ $# -gt 0 ]; do
    case $1 in
    --extra)
        [ $# -ge 2 ] || usage
        extra=$2
        shift 2
        ;;
    --no-extra)
        use_extra=
        shift
        ;;
    --no-gitleaks)
        use_gitleaks=
        shift
        ;;
    -*) usage ;;
    *)
        [ -z "$dir" ] || usage
        dir=$1
        shift
        ;;
    esac
done
[ -n "$dir" ] || usage
[ -d "$dir" ] || {
    echo "leak scan: not a directory: $dir" >&2
    exit 2
}
dir=$(cd "$dir" && pwd)

if [ -n "$use_extra" ] && [ ! -f "$extra" ]; then
    echo "leak scan: the site-specific pattern file $extra is missing (see tools/leak-scan.sh)" >&2
    exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# The tree: regular files (all, and those the open patterns read) and symbolic links. A list that
# find or sort cannot make whole stops the scan, so that no file goes unread.
# list TYPE OUT: writes the sorted, NUL-separated paths of find -type TYPE under DIR to OUT.
list() {
    if ! (cd "$dir" && find . -type "$1" -print0) >"$tmp/found" ||
        ! sort -z "$tmp/found" >"$2"; then
        echo "leak scan: cannot list the tree $dir" >&2
        exit 2
    fi
}
list f "$tmp/files"
list l "$tmp/links"
own=" tools/leak-patterns.txt tools/leak-scan.sh tools/test-open-copy.sh "
files=()
open_files=()
while IFS= read -r -d '' f; do
    f=${f#./}
    files+=("$f")
    case $own in *" $f "*) ;; *) open_files+=("$f") ;; esac
done <"$tmp/files"
links=()
while IFS= read -r -d '' f; do
    links+=("${f#./}")
done <"$tmp/links"
if [ ${#files[@]} -eq 0 ] && [ ${#links[@]} -eq 0 ]; then
    echo "leak scan: $dir holds no file to scan" >&2
    exit 2
fi

hits=0
hit() {
    echo "leak: $*" >&2
    hits=$((hits + 1))
}

# scan PATTERN_FILE FILE...: matches each pattern of the file against the files' lines, every
# path name and every link target. A grep that cannot run (status 2) stops the scan with status 2.
scan() {
    local pf=$1 name n=0 pat found status line l target
    shift
    name=${pf#"$root"/}
    while IFS= read -r pat || [ -n "$pat" ]; do
        n=$((n + 1))
        case $pat in '' | '#'*) continue ;; esac
        if [ $# -gt 0 ]; then
            set +e
            found=$(cd "$dir" && grep -H -n -I -i -E -e "$pat" -- "$@" 2>&1)
            status=$?
            set -e
            if [ "$status" -ge 2 ]; then
                echo "leak scan: grep failed on $name:$n" >&2
                exit 2
            fi
            if [ "$status" -eq 0 ]; then
                while IFS= read -r line; do
                    [[ $line =~ ^([^:]*):([0-9]+): ]] || {
                        echo "leak scan: grep failed on $name:$n" >&2
                        exit 2
                    }
                    hit "${BASH_REMATCH[1]}:${BASH_REMATCH[2]}: matches $name:$n"
                done <<<"$found"
            fi
        fi
        set +e
        found=$(printf '%s\n' ${files[@]+"${files[@]}"} ${links[@]+"${links[@]}"} |
            grep -i -E -e "$pat")
        status=$?
        set -e
        if [ "$status" -ge 2 ]; then
            echo "leak scan: grep failed on $name:$n" >&2
            exit 2
        fi
        if [ "$status" -eq 0 ]; then
            while IFS= read -r line; do
                hit "path name $line: matches $name:$n"
            done <<<"$found"
        fi
        for l in ${links[@]+"${links[@]}"}; do
            target=$(readlink "$dir/$l") || {
                echo "leak scan: cannot read the link $l" >&2
                exit 2
            }
            set +e
            grep -q -i -E -e "$pat" <<<"$target"
            status=$?
            set -e
            if [ "$status" -ge 2 ]; then
                echo "leak scan: grep failed on $name:$n" >&2
                exit 2
            fi
            [ "$status" -ne 0 ] || hit "link target of $l: matches $name:$n"
        done
    done <"$pf"
}

scan "$patterns" ${open_files[@]+"${open_files[@]}"}
if [ -n "$use_extra" ]; then
    scan "$extra" ${files[@]+"${files[@]}"}
fi

if [ "$hits" -ne 0 ]; then
    echo "leak scan: FAILED, $hits hit(s)" >&2
    exit 1
fi

skipped=()
[ -n "$use_extra" ] || skipped+=("--no-extra")
if [ -n "$use_gitleaks" ]; then
    gitleaks=${GITLEAKS:-gitleaks}
    if ! command -v "$gitleaks" >/dev/null 2>&1; then
        echo "leak scan: gitleaks not found (brew install gitleaks); without it the scan fails" >&2
        exit 1
    fi
    printf '[extend]\nuseDefault = true\n' >"$tmp/gitleaks.toml"
    if ! "$gitleaks" dir --no-banner --redact --ignore-gitleaks-allow --log-level warn \
        --config "$tmp/gitleaks.toml" --gitleaks-ignore-path "$tmp" "$dir" >&2; then
        echo "leak scan: FAILED, gitleaks reports a finding" >&2
        exit 1
    fi
else
    skipped+=("--no-gitleaks")
fi

if [ ${#skipped[@]} -ne 0 ]; then
    echo "leak scan: INCOMPLETE, no hit, but this is not a clean scan; skipped: ${skipped[*]}" >&2
    exit 3
fi
echo "leak scan: clean"
