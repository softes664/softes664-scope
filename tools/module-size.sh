#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Module size limit: no Rust file over the limit.
#
# Sizes are lines of code: a line counts unless it is blank or only comment (`//`, `///`, `//!`,
# or inside `/* */`, nested ones included), as clippy's `too_many_lines` counts a function. A line
# with code and a trailing comment counts. Every `crates/**/*.rs` file counts, tests and examples
# included, and fails when it has more lines than the limit (800, or `--max N`).
#
# What it does not reach: files outside `crates/` and code generated at build time; it counts
# lines, not items; it reads string, raw string (byte and C ones too) and char literals but no
# other syntax, so a macro whose input is not Rust tokens could be miscounted, and a line of a
# multi-line string counts as code.
#
# Usage: tools/module-size.sh [--root DIR] [--max N]
#   --root DIR   tree to check (default: this repository)
#   --max N      the most lines of code a file may have (default 800)
set -euo pipefail

usage() {
    echo "usage: tools/module-size.sh [--root DIR] [--max N]" >&2
    exit 2
}

root=$(cd "$(dirname "$0")/.." && pwd)
max_lines=800
while [ $# -gt 0 ]; do
    case $1 in
    --root)
        [ $# -ge 2 ] || usage
        root=$2
        shift 2
        ;;
    --max)
        [[ ${2:-} =~ ^[0-9]+$ ]] || usage
        max_lines=$2
        shift 2
        ;;
    *)
        usage
        ;;
    esac
done

# Prints "<lines of code> <path>" for each file named on stdin (one per line). A line counts when
# it holds anything outside comments; string, raw string and char literals are skipped over, so
# comment markers inside them are not taken as comments. Bytes, not characters (`LC_ALL=C`).
loc() {
    while IFS= read -r f; do
        LC_ALL=C awk -v path="$f" -v q="'" '
            {
                code = 0
                len = length($0)
                i = 1
                while (i <= len) {
                    c = substr($0, i, 1)
                    two = substr($0, i, 2)
                    if (state == "block") {
                        if (two == "/*") { depth++; i += 2 }
                        else if (two == "*/") { if (--depth == 0) state = ""; i += 2 }
                        else i++
                        continue
                    }
                    if (state != "" && c !~ /[ \t\r]/) code = 1
                    if (state == "str") {
                        if (c == "\\") i += 2
                        else { if (c == "\"") state = ""; i++ }
                        continue
                    }
                    if (state == "raw") {
                        if (c == "\"" && substr($0, i + 1, hashes) == closing) { state = ""; i += 1 + hashes }
                        else i++
                        continue
                    }
                    if (two == "//") break
                    if (two == "/*") { state = "block"; depth = 1; i += 2; continue }
                    if (c !~ /[ \t\r]/) code = 1
                    if (c == "\"") { state = "str"; i++; continue }
                    # Since edition 2021 an identifier glued to a literal is an error, so `r"`
                    # or `r#"` outside a literal starts a raw string (`br`, `cr` included).
                    if (c == "r" && match(substr($0, i), /^r#*"/)) {
                        hashes = RLENGTH - 2
                        closing = ""
                        for (k = 0; k < hashes; k++) closing = closing "#"
                        state = "raw"; i += RLENGTH; continue
                    }
                    if (c == q) {
                        rest = substr($0, i)
                        if (match(rest, "^" q "\\\\.[^" q "]*" q) || match(rest, "^" q "[^" q "\\\\]" q)) {
                            i += RLENGTH; continue
                        }
                        j = i + 1
                        while (j <= len && substr($0, j, 1) > "~") j++
                        if (j > i + 1 && substr($0, j, 1) == q) { i = j + 1; continue }
                    }
                    i++
                }
                n += code
            }
            END { print n + 0, path }
        ' "$f"
    done
}

# "<lines of code> <path>" of every module, largest first.
sizes() {
    (cd "$root" && find crates -name '*.rs' -not -path '*/target/*' | loc | sort -k1,1nr -k2)
}

sizes | awk -v max="$max_lines" '
    $1 + 0 > max + 0 {
        printf "FAIL: %s has %d lines of code, the limit is %d\n", $2, $1, max > "/dev/stderr"
        failed = 1
    }
    END { exit failed }
'
