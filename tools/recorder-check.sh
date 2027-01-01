#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Checks the rules of the capture recorder, crates/softes664-capture-agent, that clippy does not:
# 1. its manifest gives its own version (no `version.workspace`);
# 2. `cargo tree` of its normal and build dependencies, for the Linux musl target and for every
#    target, lists the crate and exactly the crates of its allowed.txt, at the versions there; its
#    dev-dependencies are exactly those of allowed.txt;
# 3. the functions called as `libc::NAME(`, the types of libc and the modules fs, net, process, env,
#    time and thread of std (also as `core::` and `std::os::unix::`) named in src/ are exactly
#    those of allowed.txt; libc functions are called only in src/sys.rs and src/sys/;
# 4. its clippy.toml has the root clippy.toml's limits (function length, complexity) and clippy's
#    own limit of 7 parameters;
# 5. the root Cargo.toml keeps the overflow checks on in its release build;
# 6. the trace to the requirements, for each requirement built (001 to 037 but 009, which is deleted,
#    and 046):
#    a function of the program with it in a line `Implements: TOR-CAPAG-nnn, ...` of its doc comment,
#    and two marks in lines `Verifies: TOR-CAPAG-nnn (holds), TOR-CAPAG-nnn (fails), ...` of tests:
#    a test in which the requirement is met and the program does what it says, and one in which what
#    it asks for is not so and the program refuses, aborts or reports it. The requirements without
#    a failing case are named with their reason in `no_failing_case` below; one of them that has
#    such a test is an error too, so the list cannot outlive its reason.
#
# Rule 3 reads the source with comments, string contents and test modules (`mod NAME` after
# `#[cfg(test)]`, inline or in a file of its own) left out. Blanks around `::` and before a parenthesis
# count for nothing. A lower case name of libc without a call is taken for a type, so a function
# named that way (`let f = libc::close;`) is one that allowed.txt does not hold. The rule fails on
# what it cannot follow: `use libc`, `use std as x`, groups such as `std::{fs, io}`, a path that goes
# over two lines, `extern`, `asm!`, block comments, raw strings.
#
# Rule 6 reads `///` comments only: a module comment (`//!`) names requirements and is no mark. A test
# with `#[ignore]` does not count, since it does not run everywhere.
#
# Usage: tools/recorder-check.sh
# Exit status: 0 all rules hold, 1 a rule fails, 2 usage.
#
# Runs `cargo tree --locked --offline`: run it after a cargo step that fetched the dependencies.
# For the tests of this script only: RECORDER_CRATE (the crate's folder), RECORDER_TREE and
# RECORDER_DEV_TREE (files read in place of the `cargo tree` outputs), RECORDER_WORKSPACE (the root
# Cargo.toml).
#
# What it does not reach: a libc function with an upper case name (CMSG_LEN) named without a call,
# which looks like a constant, a function that allowed.txt lists as a type, what a function that
# takes a request number (ioctl, setsockopt, syscall) is asked to do, system access through other
# parts of std (std::io, std::os::fd), a path or call a macro builds, a test module whose file
# `#[path]` names (it is read as code), and whether the requirement on a line of allowed.txt asks
# for its entry (review judges that). Of the trace: whether a function builds what it names, a function
# that builds a requirement and does not name it, whether a test shows what its mark says, and
# whether a test compiled for one system alone runs (review judges these too).
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
crate=${RECORDER_CRATE:-$root/crates/softes664-capture-agent}
workspace=${RECORDER_WORKSPACE:-$root/Cargo.toml}
name=softes664-capture-agent
target=x86_64-unknown-linux-musl
tab=$'\t'

if [ $# -ne 0 ]; then
    echo "usage: tools/recorder-check.sh" >&2
    exit 2
fi

failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

# table_value FILE TABLE KEY: the value of KEY in the table [TABLE] of the TOML file FILE, its
# quotes and comment left out; TABLE and KEY as written there.
table_value() {
    awk -v table="[$2]" -v key="$3" '
        /^\[/ { on = ($0 == table); next }
        on && $1 == key && $2 == "=" { sub(/^[^=]*=[ \t]*/, ""); sub(/[ \t]*#.*$/, ""); gsub(/"/, ""); print; exit }
    ' "$1"
}

# compare WHAT USED LISTED: fails for each line of USED that LISTED does not hold and the other way
# round; a line of USED is an entry, then a tab and its place, where there is one.
compare() {
    local what=$1 used=$2 listed=$3 names entry place bad=
    names=$(cut -f1 <<<"$used")
    while IFS=$'\t' read -r entry place; do
        [ -n "$entry" ] || continue
        if ! grep -Fxq -- "$entry" <<<"$listed"; then
            fail "$entry is used and not in allowed.txt ($place)"
            bad=1
        fi
    done <<<"$used"
    while IFS= read -r entry; do
        [ -n "$entry" ] || continue
        if ! grep -Fxq -- "$entry" <<<"$names"; then
            fail "$entry is in allowed.txt and not used"
            bad=1
        fi
    done <<<"$listed"
    [ -n "$bad" ] || pass "$what: exactly those of allowed.txt"
}

# 1. own version
version=$(table_value "$crate/Cargo.toml" package version)
if [ -n "$version" ]; then
    pass "own version $version"
else
    fail "the crate's manifest gives no version of its own"
fi

# allowed.txt: its form, then its entries, `KIND NAME`, a crate with its version
problems=$(awk '
    /^#/ || /^[ \t]*$/ { next }
    {
        tor = "^TOR-CAPAG-[0-9][0-9][0-9](,TOR-CAPAG-[0-9][0-9][0-9])*$"
        ok = ($1 == "crate" && $3 ~ /^[0-9]+\.[0-9]+\.[0-9]+/ && $4 ~ tor && NF >= 5) ||
            ($1 == "dev" && NF >= 3) ||
            ($1 == "libc" && $2 ~ /^[A-Za-z0-9_]+$/ && $3 ~ tor && NF >= 4) ||
            ($1 == "type" && $2 ~ /^[a-z_][A-Za-z0-9_]*$/ && NF >= 3) ||
            ($1 == "std" && $2 ~ /^(fs|net|process|env|time|thread)$/ && $3 ~ tor && NF >= 4)
        if (!ok) print "line " FNR " is not of the form: " $0
        else if (seen[$1 " " $2]++) print "line " FNR ": " $1 " " $2 " stands twice"
        else if ($1 ~ /^(libc|type)$/ && named[$2]++) print "line " FNR ": " $2 " stands as a function and as a type"
    }' "$crate/allowed.txt")
if [ -n "$problems" ]; then
    fail "allowed.txt: $problems"
fi
# allowed KIND: the entries of KIND, sorted.
allowed() {
    awk -v kind="$1" '$1 == kind { print kind " " $2 (kind == "crate" ? " " $3 : "") }' \
        "$crate/allowed.txt" | LC_ALL=C sort
}

# 2. the crates
# crates STUB ARGS...: the crates `cargo tree ARGS` lists beside the recorder, `NAME VERSION` each
# (read from the file STUB when it is given); fails when the recorder itself is not listed.
crates() {
    local stub=$1 out
    shift
    if [ -n "$stub" ]; then
        out=$(cat "$stub")
    else
        out=$(cd "$root" && cargo tree --locked --offline -p "$name" --prefix none "$@") || return 1
    fi
    grep -q "^$name v" <<<"$out" || return 1
    awk -v own="$name" 'NF && $1 != own { sub(/^v/, "", $2); print $1 " " $2 }' <<<"$out" |
        LC_ALL=C sort -u
}
for which in "$target" all; do
    if listed=$(crates "${RECORDER_TREE-}" -e normal,build --target "$which"); then
        compare "crates of the program, target $which" \
            "$(sed -n "s/..*/crate &${tab}cargo tree --target $which/p" <<<"$listed")" \
            "$(allowed crate)"
    else
        fail "cargo tree --target $which failed or listed nothing (run a cargo step that fetches the" \
            "dependencies first)"
    fi
done
if listed=$(crates "${RECORDER_DEV_TREE-}" -e dev --depth 1 --target all); then
    compare "crates of the tests" \
        "$(sed -n "s/^\([^ ]*\) .*/dev \1${tab}cargo tree -e dev/p" <<<"$listed")" "$(allowed dev)"
else
    fail "cargo tree -e dev failed or listed nothing"
fi

# 3. the system functions and modules of the source
# test_files: the paths, below src/, of the test modules that have files of their own: NAME.rs,
# NAME/ (`#[cfg(test)]`, further attributes, then `mod NAME;`).
test_files() {
    local file folder module
    while IFS= read -r file; do
        case ${file##*/} in
        lib.rs | main.rs | mod.rs) folder=$(dirname "$file")/ ;;
        *) folder=${file%.rs}/ ;;
        esac
        folder=${folder#./}
        awk '
            /^#\[cfg\(test\)\]$/ { test = 1; next }
            test && /^(pub(\([a-z]+\))? )?mod [A-Za-z0-9_]+;/ { sub(/;.*/, ""); print $NF }
            /^[A-Za-z]/ { test = 0 }
        ' "$crate/src/$file" | while IFS= read -r module; do
            printf '%s\n' "$folder$module.rs" "$folder$module/"
        done
    done <<<"$1"
}
sources=$(cd "$crate/src" && find . -name '*.rs' | sed 's|^\./||' | LC_ALL=C sort)
tests=$(test_files "$sources")
# is_test FILE: FILE is a test module's or below one.
is_test() {
    local entry
    while IFS= read -r entry; do
        case $entry in
        "") ;;
        */) [ "${1#"$entry"}" = "$1" ] || return 0 ;;
        *) [ "$1" != "$entry" ] || return 0 ;;
        esac
    done <<<"$tests"
    return 1
}
# scan FILE: what FILE, a path below src/, takes from the system: lines `libc NAME`, `type NAME`,
# `std MODULE` and `bad WHAT`, each with a tab and its place.
scan() {
    awk -v place="src/$1" '
        function found(what) { print what "\t" place ":" FNR }
        # The line without comments and string contents; `open` stays 1 inside a string.
        function code(s,   i, c, out) {
            out = ""
            for (i = 1; i <= length(s); i++) {
                c = substr(s, i, 1)
                if (open) {
                    if (c == "\\") i++
                    else if (c == "\"") { open = 0; out = out c }
                } else if (c == "\"") {
                    if (out ~ /(^|[^A-Za-z0-9_])[bc]?r#*$/) found("bad a raw string")
                    open = 1; out = out c
                } else if (c == "\047" && match(substr(s, i), /^\047(\\.|[^\\\047])\047/)) {
                    i += RLENGTH - 1; out = out " "
                } else if (substr(s, i, 2) == "//") break
                else if (substr(s, i, 2) == "/*") { found("bad a block comment"); break }
                else out = out c
            }
            return out
        }
        # Every path that begins with libc, std or core.
        function paths(s,   first) {
            while (match(s, /(^|[^A-Za-z0-9_])(libc|std|core)([^A-Za-z0-9_]|$)/)) {
                s = substr(s, RSTART)
                sub(/^[^A-Za-z0-9_]/, "", s)
                match(s, /^[a-z]+/)
                first = substr(s, 1, RLENGTH)
                s = substr(s, RLENGTH + 1)
                if (first == "libc") libc_path(s)
                else if (s ~ /^::/) std_path(s)
            }
        }
        function libc_path(rest,   name) {
            if (!match(rest, /^::[A-Za-z0-9_]+/)) { found("bad `libc` is not followed by a name"); return }
            name = substr(rest, 3, RLENGTH - 2)
            if (substr(rest, RLENGTH + 1) ~ /^[ \t]*\(/) found("libc " name)
            else if (name ~ /^[a-z_]/) found("type " name)
        }
        function std_path(rest) {
            if (rest ~ /^::os([^A-Za-z0-9_]|$)/) {
                sub(/^::os/, "", rest)
                if (rest ~ /^::(unix|linux)([^A-Za-z0-9_]|$)/) sub(/^::(unix|linux)/, "", rest)
            }
            if (!match(rest, /^::[A-Za-z0-9_]+/)) found("bad a path of `std` that names no single module")
            else {
                rest = substr(rest, 3, RLENGTH - 2)
                if (rest ~ /^(fs|net|process|env|time|thread)$/) found("std " rest)
            }
        }
        {
            line = code($0)
            if (inline) { if (line ~ /^}/) inline = 0; next }
            if (line ~ /^#\[cfg\(test\)\]$/) { test = 1; next }
            if (test && line ~ /^(pub(\([a-z]+\))? )?mod [A-Za-z0-9_]+ \{/) {
                test = 0; if (line !~ /\}$/) inline = 1; next
            }
            if (line ~ /^[A-Za-z]/) test = 0
            gsub(/[ \t]*::[ \t]*/, "::", line)
            if (line ~ /^::/) found("bad a path that goes over two lines")
            if (line ~ /(^|[^A-Za-z0-9_])use([ \t]+|::)libc([^A-Za-z0-9_]|$)/) found("bad `use libc` is not allowed")
            if (line ~ /(^|[^A-Za-z0-9_])use([ \t]+|::)((std|core)([ \t;]|$)|\{)/)
                found("bad `use` of a whole crate or of a group of crates is not allowed")
            if (line ~ /(^|[^A-Za-z0-9_])extern([^A-Za-z0-9_]|$)/) found("bad `extern` is not allowed")
            if (line ~ /asm[ \t]*!/) found("bad `asm!` is not allowed")
            paths(line)
        }
        END { if (open || inline) found("bad the end of the file inside a string or a test module") }
    ' "$crate/src/$1"
}
uses=
while IFS= read -r file; do
    is_test "$file" || uses+=$(scan "$file")$'\n'
done <<<"$sources"
unread=$(printf '%s' "$uses" | sed -n "s/^bad \(.*\)$tab\(.*\)\$/\2: \1/p")
[ -z "$unread" ] || fail "$unread"
outside=$(printf '%s' "$uses" | sed -n "s|^libc \(.*\)$tab\(.*\)\$|\2: libc::\1 is called outside src/sys|p" |
    grep -Ev '^src/sys(\.rs|/)' || true)
[ -z "$outside" ] || fail "$outside"
for kind in libc type std; do
    compare "$kind in the source" "$(printf '%s' "$uses" | grep "^$kind " || true)" "$(allowed "$kind")"
done

# 4. the limits of clippy.toml
limit() { awk -F= -v key="$1" '$1 ~ "^[ \t]*" key "[ \t]*$" { v = $2; gsub(/[ \t]/, "", v); print v; exit }' "$2"; }
for key in too-many-lines-threshold cognitive-complexity-threshold too-many-arguments-threshold; do
    want=$(limit "$key" "$root/clippy.toml")
    # The root file leaves the parameters at clippy's default.
    [ "$key" != too-many-arguments-threshold ] || want=${want:-7}
    got=$(limit "$key" "$crate/clippy.toml")
    if [ -n "$want" ] && [ "$want" = "$got" ]; then
        pass "$key = $got"
    else
        fail "$key is '${got:-absent}' in the crate's clippy.toml, not '${want:-absent}'"
    fi
done

# 5. the overflow checks of the release build
if [ "$(table_value "$workspace" "profile.release.package.$name" overflow-checks)" = true ]; then
    pass "overflow-checks are on in the release build"
else
    fail "the root Cargo.toml has no 'overflow-checks = true' under [profile.release.package.$name]"
fi

# 6. the trace
# The requirements that ask for no refusal, abort or report of their own, each with the reason: what
# must not be is shown for them by tests of the kind (holds) that a constant or a wrong value fails.
no_failing_case() {
    cat <<'EOF'
013 a form of a line that is always written; a file or a text it cannot be made from is 006 and 012
025 it says itself that it fixes no refusal and no abort; a frame that comes cut is 022
029 a mark that is written or not; a loss that cannot be placed is 046, a number too large 031
030 a line that every capture has; a count that cannot be read is 021, a number too large 031
EOF
}
# marks FILE KIND: the marks of FILE, a path below the crate: `implements nnn`, `holds nnn`, `fails nnn`
# and `bad WHAT`, each with a tab and its place. KIND is test when the whole file is one of tests.
marks() {
    awk -v place="$1" -v kind="$2" '
        function found(what, line) { print what "\t" place ":" line }
        # Ends the mark that the comment is in, whose text may go over several lines.
        function close_mark() { if (word != "") { n++; words[n] = word; texts[n] = text; at[n] = begun }; word = "" }
        function drop_marks() { n = 0; is_test = 0; ignored = 0 }
        function take_marks(   i, j, count, entries, entry, form) {
            for (i = 1; i <= n; i++) {
                form = words[i] == "Verifies" ? " \\((holds|fails)\\)$" : "$"
                count = split(texts[i], entries, /,/)
                for (j = 1; j <= count; j++) {
                    entry = entries[j]
                    gsub(/^[ \t]+|[ \t]+$/, "", entry)
                    if (entry !~ ("^TOR-CAPAG-[0-9][0-9][0-9]" form)) {
                        found("bad `" words[i] ":` is not followed by its list: " entry, at[i])
                    } else if (words[i] == "Implements") {
                        if (kind != "test" && !inline) found("implements " substr(entry, 11, 3), at[i])
                    } else if (!is_test) found("bad `Verifies:` on something that is no test", at[i])
                    else if (!ignored) {
                        found((entry ~ /holds/ ? "holds " : "fails ") substr(entry, 11, 3), at[i])
                    } else found("ignored " substr(entry, 11, 3), at[i])
                }
            }
            drop_marks()
        }
        {
            line = $0
            sub(/^[ \t]+/, "", line)
            if (line ~ /^\/\/\//) {
                sub(/^\/\/\/[ \t]*/, "", line)
                if (line ~ /^(Implements|Verifies):/) {
                    close_mark()
                    word = substr(line, 1, index(line, ":") - 1)
                    text = substr(line, index(line, ":") + 1)
                    begun = FNR
                } else if (line == "") close_mark()
                else if (word != "") text = text " " line
                next
            }
            close_mark()
            if (attribute) { if (line ~ /\]$/) attribute = 0; next }
            if (line ~ /^#\[/) {
                if (line == "#[cfg(test)]") cfg_test = 1
                if (line == "#[test]") is_test = 1
                if (line ~ /^#\[ignore/) ignored = 1
                if (line !~ /\]$/) attribute = 1
                next
            }
            if (cfg_test && $0 ~ /^(pub(\([a-z]+\))? )?mod [A-Za-z0-9_]+ \{$/) inline = 1
            cfg_test = 0
            if ($0 ~ /^}/) inline = 0
            if (line ~ /^(pub(\([a-z]+\))? )?((const|unsafe|async) )*fn /) take_marks()
            else {
                if (n > 0 && line != "") found("bad `" words[1] ":` on something that is no function", at[1])
                if (line != "") drop_marks()
            }
        }
    ' "$crate/$1"
}
trace=
while IFS= read -r file; do
    if is_test "$file"; then
        trace+=$(marks "src/$file" test)$'\n'
    else
        trace+=$(marks "src/$file" program)$'\n'
    fi
done <<<"$sources"
if [ -d "$crate/tests" ]; then
    while IFS= read -r file; do
        [ -n "$file" ] || continue
        trace+=$(marks "$file" test)$'\n'
    done <<<"$(cd "$crate" && find tests -name '*.rs' | LC_ALL=C sort)"
fi
built=$(printf '%03d ' $(seq 1 8) $(seq 10 37) 46)
unread=$(printf '%s' "$trace" | sed -n "s/^bad \(.*\)$tab\(.*\)\$/\2: \1/p")
unknown=$(printf '%s' "$trace" | awk -F"$tab" -v built="$built" '
    BEGIN { count = split(built, list, " "); for (i = 1; i <= count; i++) known[list[i]] = 1 }
    $1 !~ /^bad / && split($1, mark, " ") == 2 && !(mark[2] in known) { print $2 ": TOR-CAPAG-" mark[2] " is no requirement built" }')
gaps=
# has MARK: a line of the trace has it.
has() { [[ $'\n'$trace == *$'\n'"$1$tab"* ]]; }
for number in $built; do
    uid=TOR-CAPAG-$number
    has "implements $number" || gaps+="no function of the program names $uid in an \`Implements:\` line"$'\n'
    has "holds $number" || gaps+="no test has the mark \`$uid (holds)\`"$'\n'
    if [[ $'\n'$(no_failing_case) == *$'\n'"$number "* ]]; then
        if has "fails $number"; then
            gaps+="$uid is listed as one without a failing case and a test has the mark \`$uid (fails)\`"$'\n'
        fi
    elif ! has "fails $number"; then
        gaps+="no test has the mark \`$uid (fails)\`"$'\n'
    fi
done
if [ -n "$unread$unknown$gaps" ]; then
    fail "the trace to the requirements:"$'\n'"$(printf '%s\n' "$unread" "$unknown" "$gaps" | sed '/^$/d')"
else
    pass "every requirement built is named by a function and by its tests; without a failing case:" \
        "$(no_failing_case | cut -d' ' -f1 | tr '\n' ' ')"
fi

if [ "$failed" -ne 0 ]; then
    echo "recorder-check: FAILED" >&2
    exit 1
fi
echo "recorder-check: all passed"
