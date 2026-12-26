#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Checks the rules of the analyzer crate, crates/scope-analyze, and of the library it is built with,
# crates/scope-decode, that their build and clippy do not:
# 1. each manifest gives the crate's own version (no `version.workspace`). The analyzer's has one
#    dependency, `scope-decode = { path = "../scope-decode" }`, written so; the library's has none;
#    neither has a build dependency. Any other entry under [dependencies] or [build-dependencies]
#    fails, also one under [target.*], in any form the TOML reader below takes (blanks, quoted keys
#    and a comment in a header, dotted keys, inline tables);
# 2. `cargo tree` of the analyzer's normal and build dependencies lists the two crates, each from its
#    folder, and nothing else, for the Linux musl target and for every target (`--target all`, so a
#    dependency of another target is listed);
# 3. the two clippy.toml have the same settings (comments and the order of the lines aside), and in
#    them the root clippy.toml's two limits (function length, complexity); the two src/lib.rs have
#    the same `#![forbid(...)]` and `#![deny(...)]` lints; the analyzer's manifest repeats the
#    [workspace.lints] of the root Cargo.toml, and both manifests take them (`[lints]` with
#    `workspace = true` and nothing else); the analyzer's [profile.release] sets
#    `overflow-checks = true`, which no other line of that profile takes back;
# 4. the build configuration, the parts of the analyzer's build that are not files of the two crates,
#    equals the committed crates/scope-analyze/build-config.txt;
# 5. no line of a Rust file of either crate, the tests among them, is longer than 100 characters
#    (rustfmt leaves a long comment or string as it is); a `target` folder in the crate's folder is
#    left out. Characters of the UTF-8 text count, not bytes, whatever the locale; each longer line
#    is named by its file and number.
# With --write it writes that description into build-config.txt first (then 4 holds).
#
# The description holds: the licence header; the name and version of both crates; rust-toolchain.toml; the parts of the
# root Cargo.toml the library inherits (edition, rust-version; its lints are in rule 3), each value
# as one line `full.dotted.key = value`; the repository's .cargo/config files; the `cargo tree`
# listing for the musl target; which of the two crates has a build script (`none`, or
# `NAME: build.rs present` with the zig and cargo-zigbuild versions); `none` for an empty section.
# Sections come in a fixed order, listings sorted; the repository's path is written `.`
# (as reached and as cargo prints it, symbolic links resolved), so the file holds no host path. The
# root's release profile is not in it: the analyzer is a workspace of its own, whose manifest gives
# the profile of all its code.
#
# Usage: tools/analyze-check.sh [--write]
# Exit status: 0 all rules hold, 1 a rule fails, 2 usage.
#
# Runs `cargo tree --locked --offline`: run it after a cargo step on the analyzer's manifest, which
# fetches the dependencies.
# For the tests of this script only: ANALYZE_TREE (a file read in place of both `cargo tree`
# outputs), ANALYZE_CONFIG (the file compared, or written, in place of build-config.txt),
# ANALYZE_CLIPPY, ANALYZE_MANIFEST and ANALYZE_LIB (the analyzer's clippy.toml, Cargo.toml and
# src/lib.rs to read), ANALYZE_WORKSPACE (the root Cargo.toml to read), ANALYZE_SOURCES (the folder
# whose Rust files rule 5 reads in place of the analyzer's), ANALYZE_DECODE (the folder read in place
# of crates/scope-decode, for every rule but the `cargo tree` of 2).
#
# What it does not reach: cargo configuration outside the repository (parent folders, the home
# folder), environment variables that change a build (RUSTFLAGS, CARGO_*), the installed toolchain
# itself beyond its pinned version, and the crates' own files (git holds those). Rule 3 compares: a
# ban or a lint taken out of both crates at once passes, and so does a lint that an `allow` in a
# crate sets back. The TOML reader (below) reads a subset of TOML; a line outside it fails rules 1,
# 3 and 4. It does not look into inline tables: a value set at `target` or `target.X` itself counts
# as a dependency, and a line that sets a parent of a table that `section` reads
# (`workspace = { ... }`) is a value of that table. Rule 5 counts a combining mark as a character of
# its own and a tab as one.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
# cargo prints the physical path; the repository may be reached through a symbolic link
physical=$(cd "$root" && pwd -P)
crate=$root/crates/scope-analyze
manifest=${ANALYZE_MANIFEST:-$crate/Cargo.toml}
clippy=${ANALYZE_CLIPPY:-$crate/clippy.toml}
config=${ANALYZE_CONFIG:-$crate/build-config.txt}
workspace=${ANALYZE_WORKSPACE:-$root/Cargo.toml}
sources=${ANALYZE_SOURCES:-$crate}
lib=${ANALYZE_LIB:-$crate/src/lib.rs}
library=scope-decode
library_crate=${ANALYZE_DECODE:-$root/crates/$library}
library_manifest=$library_crate/Cargo.toml
target=x86_64-unknown-linux-musl
longest_line=100

usage() {
    echo "usage: tools/analyze-check.sh [--write]" >&2
    exit 2
}
[ $# -le 1 ] || usage
write=
case ${1-} in
"") ;;
--write) write=1 ;;
*) usage ;;
esac

failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }
finish() {
    if [ "$failed" -ne 0 ]; then
        echo "analyze-check: FAILED" >&2
        exit 1
    fi
    echo "analyze-check: all passed"
    exit 0
}

for file in "$manifest" "$clippy" "$lib" "$library_manifest" "$library_crate"/{clippy.toml,src/lib.rs}; do
    [ -f "$file" ] || fail "there is no file ${file#"$root"/}"
done
[ "$failed" -eq 0 ] || finish

# ---- TOML line reader --------------------------------------------------------------------------
# toml_lib: awk functions that read a TOML file line by line, for rules 1, 3 and 4. The subset it
# reads: blank and comment lines; table and array-of-tables headers ([a.b], [[a.b]]) with blanks
# and a trailing comment; key lines (`key = value`) with dotted, "basic" or 'literal' key parts
# (no escape in a key) and a trailing comment; arrays and inline tables over several lines. A `#`
# starts a comment only outside a quoted string. Anything else (a multi-line string, an escape in a
# quoted key, a line that is no TOML) is `bad`, and a bad line fails the check.
# toml_line(LINE) sets `kind` (skip: a blank or comment line; header; key; cont: a further line of
# a multi-line value; bad), for the others `path`, the key of the table (header) or of the value
# (key, cont), its `pathn` parts unquoted and joined by SUBSEP, and for key and cont `value`, the
# value text of the line without its comment and outer blanks.
# shellcheck disable=SC2016 # awk code
toml_lib='
# toml_key(s, base, basen): sets key_path to base (basen parts) followed by the dotted key s (bare,
# "basic" or literal parts, blanks around the dots); gives its number of parts, -1 for no key.
function toml_key(s, base, basen,   n, i, c, part, q, quoted, after) {
    n = basen; part = ""; q = ""; quoted = 0; after = 0
    for (i = 1; i <= length(s); i++) {
        c = substr(s, i, 1)
        if (q != "") {
            if (c == q) { q = ""; after = 1 }
            else if (c == "\\" && q == "\"") return -1
            else part = part c
            continue
        }
        if (c == "\"" || c == "\047") {
            if (part != "" || after) return -1
            q = c; quoted = 1; continue
        }
        if (c == " " || c == "\t") { if (part != "" || quoted) after = 1; continue }
        if (c == ".") {
            if (part == "" && !quoted) return -1
            base = (n ? base SUBSEP : "") part; n++; part = ""; quoted = 0; after = 0; continue
        }
        if (after || c !~ /[A-Za-z0-9_-]/) return -1
        part = part c
    }
    if (q != "" || (part == "" && !quoted)) return -1
    key_path = (n ? base SUBSEP : "") part
    return n + 1
}
# toml_scan(s, stop): s up to the first character of stop outside a quoted string (all of s when
# none); sets scan_at (its position, 0 for none), scan_depth (brackets opened minus closed) and
# scan_multi (1 when a multi-line string opens before it).
function toml_scan(s, stop,   i, c, q) {
    q = ""; scan_depth = 0; scan_multi = 0
    for (i = 1; i <= length(s); i++) {
        c = substr(s, i, 1)
        if (q != "") {
            if (c == "\\" && q == "\"") i++
            else if (c == q) q = ""
            continue
        }
        if (index(stop, c)) { scan_at = i; return substr(s, 1, i - 1) }
        if (c == "\"" || c == "\047") { q = c; if (substr(s, i, 3) == c c c) scan_multi = 1 }
        else if (c == "[" || c == "{") scan_depth++
        else if (c == "]" || c == "}") scan_depth--
    }
    scan_at = 0
    return s
}
function toml_line(line,   s, open, keytext, rest, n) {
    s = toml_scan(line, "#"); sub(/^[ \t]+/, "", s); sub(/[ \t\r]+$/, "", s)
    if (scan_multi) { kind = "bad"; return }
    if (depth > 0) { depth += scan_depth; value = s; kind = "cont"; return }
    if (s == "") { kind = "skip"; return }
    if (substr(s, 1, 1) == "[") {
        open = (substr(s, 2, 1) == "[") ? 2 : 1
        keytext = toml_scan(substr(s, open + 1), "]")
        rest = substr(s, open + 1 + scan_at)
        if (open == 2) {
            if (substr(rest, 1, 1) != "]") { kind = "bad"; return }
            rest = substr(rest, 2)
        }
        n = scan_at ? toml_key(keytext, "", 0) : -1
        if (n < 1 || rest !~ /^[ \t]*$/) { kind = "bad"; return }
        table = key_path; tablen = n; path = table; pathn = n; kind = "header"; return
    }
    keytext = toml_scan(s, "=")
    n = scan_at ? toml_key(keytext, table, tablen) : -1
    if (n < 1) { kind = "bad"; return }
    value = substr(s, scan_at + 1); sub(/^[ \t]+/, "", value)
    toml_scan(value, ""); depth = scan_depth
    path = key_path; pathn = n; kind = "key"
}
'
# ---- end of the TOML line reader ----------------------------------------------------------------

# package_field KEY MANIFEST: the quoted string value of KEY in MANIFEST's [package] table.
package_field() {
    awk -v key="$1" '
        /^[[:space:]]*\[/ { in_pkg = ($0 ~ /^[[:space:]]*\[[[:space:]]*package[[:space:]]*\][[:space:]]*(#.*)?$/); next }
        in_pkg && $0 ~ "^[[:space:]]*" key "[[:space:]]*=[[:space:]]*\"" {
            sub(/^[^"]*"/, ""); sub(/".*$/, ""); print; exit
        }' "$2"
}

# unreadable FILE: the lines of the TOML file FILE the reader cannot place, with their numbers.
unreadable() {
    awk "$toml_lib"'{ toml_line($0); if (kind == "bad") print FNR ": " $0 }' "$1"
}

# section NAME FILE: the values of the manifest FILE set under the table NAME (dotted, unquoted) or at
# a parent of it; one line each, `full.dotted.key = value` (a part that is no bare key quoted), the
# further lines of a multi-line value joined to it, comments left out, sorted; `none` for no value.
section() {
    local body
    body=$(awk -v want="$1" "$toml_lib"'
        function under(p, t) { return p == t || index(p, t SUBSEP) == 1 }
        function picked(p) { return under(p, want) || under(want, p) }
        function dotted(p,   parts, n, i, out, q) {
            n = split(p, parts, SUBSEP); out = ""
            for (i = 1; i <= n; i++) {
                q = index(parts[i], "\"") ? "\047" : "\""
                out = out (i > 1 ? "." : "") (parts[i] ~ /^[A-Za-z0-9_-]+$/ ? parts[i] : q parts[i] q)
            }
            return out
        }
        BEGIN { gsub(/\./, SUBSEP, want) }
        {
            toml_line($0)
            if (kind == "key") { on = picked(path); if (on) entry[++n] = dotted(path) " = " value }
            else if (kind == "cont" && on && value != "") entry[n] = entry[n] " " value
        }
        END { for (i = 1; i <= n; i++) print entry[i] }' "$2" | LC_ALL=C sort)
    printf '%s\n' "${body:-none}"
}

# 1. own versions, the one dependency
# own_version NAME VERSION MANIFEST: the crate NAME gives its VERSION itself.
own_version() {
    if grep -Eq '^[[:space:]]*version[[:space:]]*(\.[[:space:]]*workspace|=[[:space:]]*\{[^}]*workspace)' "$3"; then
        fail "the version of $1 comes from the workspace; it keeps its own"
    elif [ -z "$2" ]; then
        fail "the manifest of $1 gives no version"
    else
        pass "$1 has its own version $2"
    fi
}
# dependencies MANIFEST [ALLOWED]: `LINE: TEXT` for each header or key line under a normal or build
# dependency table, also one of a target, for a value set at `target` or `target.X` itself and for
# each line the reader cannot place. With ALLOWED the line `ALLOWED = { path = "../ALLOWED" }` of
# [dependencies] is left out, and its absence is a line of its own.
dependencies() {
    awk -v allowed="${2-}" "$toml_lib"'
    function dep(p) { return p == "dependencies" || p == "build-dependencies" || p == "build_dependencies" }
    # by_path(v): v is an inline table that holds the path of the allowed crate and nothing else.
    function by_path(v) {
        return v ~ /^[{][ \t]*path[ \t]*=[ \t]*"[^"]*"[ \t]*[}]$/ && index(v, "\"../" allowed "\"")
    }
    {
        toml_line($0)
        if (kind == "bad") { print FNR ": (unreadable) " $0; next }
        if (kind != "header" && kind != "key") next
        if (allowed != "" && kind == "key" && path == "dependencies" SUBSEP allowed && by_path(value)) {
            seen = 1; next
        }
        split(path, p, SUBSEP)
        own = dep(p[1]) && (pathn >= 2 || kind == "key")
        of_target = p[1] == "target" &&
            ((kind == "key" && pathn <= 2) || (pathn >= 3 && dep(p[3]) && (pathn >= 4 || kind == "key")))
        if (own || of_target) print FNR ": " $0
    }
    END { if (allowed != "" && !seen) print "no line " allowed " = { path = \"../" allowed "\" }" }' "$1"
}
name=$(package_field name "$manifest")
version=$(package_field version "$manifest")
library_version=$(package_field version "$library_manifest")
own_version "$name" "$version" "$manifest"
own_version "$library" "$library_version" "$library_manifest"
deps=$(dependencies "$manifest" "$library")
if [ -n "$deps" ]; then
    fail "the manifest of $name has to have one dependency, $library by its path (dev-dependencies aside): $deps"
else
    pass "the manifest of $name has one dependency, $library by its path"
fi
deps=$(dependencies "$library_manifest")
if [ -n "$deps" ]; then
    fail "the manifest of $library has dependencies (only dev-dependencies are allowed): $deps"
else
    pass "no normal or build dependency in the manifest of $library"
fi

# 2. the dependency tree
# cargo_tree TARGET: the sorted `cargo tree` listing of the analyzer for TARGET, the repository's path
# written `.`.
cargo_tree() {
    local out
    if [ -n "${ANALYZE_TREE-}" ]; then
        out=$(cat "$ANALYZE_TREE")
    elif ! out=$(cd "$root" && cargo tree --manifest-path "$crate/Cargo.toml" --locked --offline --target "$1" \
        -e normal,build --prefix none -f "{p} {f}"); then
        fail "cargo tree --target $1 failed (run a cargo step that fetches the dependencies first)"
        out=
    fi
    printf '%s\n' "$out" | while IFS= read -r line; do
        line=${line//"$physical"/.}
        line=${line//"$root"/.}
        line=${line%"${line##*[![:space:]]}"}
        [ -z "$line" ] || printf '%s\n' "$line"
    done | sort -u
}
tree=$(cargo_tree "$target")
tree_all=$(cargo_tree all)
expected=("$name v$version (./crates/$name)" "$library v$library_version (./crates/$library)")
for listing in "$target:$tree" "all:$tree_all"; do
    which=${listing%%:*}
    listed=${listing#*:}
    if [ -z "$listed" ]; then
        fail "cargo tree --target $which listed nothing"
        continue
    fi
    others=$listed
    wrong=
    for line in "${expected[@]}"; do
        if [[ $'\n'$listed != *$'\n'"$line"* ]]; then
            fail "cargo tree --target $which does not list $line"
            wrong=1
        fi
        others=$(printf '%s\n' "$others" | grep -vF "$line" || true)
    done
    if [ -n "$others" ]; then
        fail "cargo tree --target $which lists crates beside $name and $library: $others"
        wrong=1
    fi
    [ -n "$wrong" ] || pass "cargo tree --target $which lists $name and $library alone"
done

# 3. the settings of clippy.toml, the lints, the release profile
# same WHAT FUNCTION FILE OTHER_FILE [OTHER]: FUNCTION prints the same for the analyzer's FILE and
# for OTHER_FILE, that of OTHER (the library when not given), and something; the lines that differ
# are named.
same() {
    local what=$1 other=${5:-$library} ours theirs differ
    if ! ours=$("$2" "$3") || ! theirs=$("$2" "$4"); then
        fail "$what of $name and $other cannot be read"
    elif [ -z "$ours" ]; then
        fail "$name has none of $what"
    elif differ=$(diff <(printf '%s\n' "$ours") <(printf '%s\n' "$theirs")); then
        pass "$what are the same in $name and $other"
    else
        fail "$what differ between $name and $other:"
        printf '%s\n' "$differ" |
            sed -n -e "s/^< /  only in $name: /p" -e "s/^> /  only in $other: /p" >&2
    fi
}
# settings FILE: the settings of the clippy.toml FILE, sorted: `key = value`, each further line of a
# value over several lines (a ban list has one ban a line) as `key: line`.
# shellcheck disable=SC2329 # called through `same`
settings() {
    awk "$toml_lib"'
        { toml_line($0); gsub(SUBSEP, ".", path) }
        kind == "bad" { print "(unreadable) " $0 }
        kind == "key" { print path " = " value }
        kind == "cont" && value != "" { sub(/,$/, "", value); print path ": " value }' "$1" | LC_ALL=C sort
}
# denied FILE: the lints of the `#![forbid(...)]` and `#![deny(...)]` attributes of the Rust file
# FILE, one a line after its level, sorted; `//` comments left out.
# shellcheck disable=SC2329 # called through `same`
denied() {
    awk '
        { sub(/\/\/.*/, "") }
        !level && /^[ \t]*#!\[[ \t]*(forbid|deny)[ \t]*\(/ {
            level = /^[ \t]*#!\[[ \t]*forbid/ ? "forbid" : "deny"
            sub(/^[^(]*\(/, "")
        }
        level {
            last = sub(/\)[ \t]*\].*/, "")
            n = split($0, lint, ",")
            for (i = 1; i <= n; i++) {
                gsub(/^[ \t]+|[ \t\r]+$/, "", lint[i])
                if (lint[i] != "") print level " " lint[i]
            }
            if (last) level = ""
        }' "$1" | LC_ALL=C sort
}
# workspace_lints FILE: the lints of [workspace.lints] in the manifest FILE.
# shellcheck disable=SC2329 # called through `same`
workspace_lints() { section workspace.lints "$1"; }
# overflow_problems MANIFEST: a line when [profile.release] does not set overflow-checks to true, and
# each line of that profile that sets it to something else, for a package or in an inline table.
overflow_problems() {
    awk "$toml_lib"'
        { toml_line($0) }
        kind != "key" && kind != "cont" { next }
        {
            n = split(path, p, SUBSEP)
            if (p[1] != "profile" || (n > 1 && p[2] != "release")) next
            if (kind == "key" && p[n] == "overflow-checks" && value == "true") { if (n == 3) seen = 1; next }
            if ((kind == "key" && p[n] == "overflow-checks") || value ~ /overflow-checks/) print FNR ": " $0
        }
        END { if (!seen) print "no line overflow-checks = true in [profile.release]" }' "$1"
}
bad=$(unreadable "$clippy"; unreadable "$library_crate/clippy.toml")
[ -z "$bad" ] || fail "a clippy.toml of the two crates has lines this script cannot read: $bad"
same "the settings of clippy.toml" settings "$clippy" "$library_crate/clippy.toml"
same "the forbid and deny lints of src/lib.rs" denied "$lib" "$library_crate/src/lib.rs"
bad=$(unreadable "$workspace")
[ -z "$bad" ] || fail "the root Cargo.toml has lines this script cannot read: $bad"
same "the lints of [workspace.lints]" workspace_lints "$manifest" "$workspace" "the root Cargo.toml"
for file in "$manifest" "$library_manifest"; do
    named=$(package_field name "$file")
    if [ "$(section lints "$file")" = "lints.workspace = true" ]; then
        pass "$named takes the lints of its workspace"
    else
        fail "the manifest of $named has to have [lints] with workspace = true alone"
    fi
done
overflow=$(overflow_problems "$manifest")
if [ -n "$overflow" ]; then
    fail "the release profile of $name has to check arithmetic overflow in all its code: $overflow"
else
    pass "the release profile of $name checks arithmetic overflow"
fi
limit() { awk -F= -v key="$1" '$1 ~ "^[[:space:]]*" key "[[:space:]]*$" { v = $2; gsub(/[[:space:]]/, "", v); print v; exit }' "$2"; }
for key in too-many-lines-threshold cognitive-complexity-threshold; do
    want=$(limit "$key" "$root/clippy.toml")
    got=$(limit "$key" "$clippy")
    if [ -n "$want" ] && [ "$want" = "$got" ]; then
        pass "$key = $got as in the root clippy.toml"
    else
        fail "$key is '${got:-absent}' in the clippy.toml of $name, '${want:-absent}' in the root one"
    fi
done

# 4. the build configuration
# tool_version CMD...: the first line CMD prints, or `absent`.
tool_version() {
    local out
    out=$("$@" 2>/dev/null | head -n 1) || out=
    printf '%s\n' "${out:-absent}"
}
# has_build_script FOLDER MANIFEST: the crate has a build script.
has_build_script() {
    [ -f "$1/build.rs" ] || grep -Eq '^[[:space:]]*build[[:space:]]*=' "$2"
}
describe() {
    echo "# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich"
    echo "# SPDX-License-Identifier: Apache-2.0"
    echo "# softes664-scope: capture and visualization tool of softes664"
    echo "# Build configuration of $name: the parts of its build that are not files of the crate"
    echo "# or of $library, the library it is built with."
    echo "# Written by tools/analyze-check.sh --write; tools/analyze-check.sh compares it."
    echo
    echo "[crate]"
    echo "name = \"$name\""
    echo "version = \"$version\""
    echo
    echo "[library]"
    echo "name = \"$library\""
    echo "version = \"$library_version\""
    echo
    echo "[rust-toolchain.toml]"
    if [ -f "$root/rust-toolchain.toml" ]; then cat "$root/rust-toolchain.toml"; else echo none; fi
    echo
    echo "[workspace.package, inherited]"
    { section workspace.package.edition "$workspace"; section workspace.package.rust-version "$workspace"; } |
        grep -v '^none$' || echo none
    echo
    echo "[.cargo/config]"
    local found='' f
    for f in "$root"/.cargo/config "$root"/.cargo/config.toml; do
        [ -f "$f" ] || continue
        found=1
        echo "## ${f#"$root"/}"
        cat "$f"
    done
    [ -n "$found" ] || echo none
    echo
    echo "[cargo tree -e normal,build --target $target]"
    printf '%s\n' "$tree"
    echo
    echo "[build script]"
    found=
    if has_build_script "$(dirname "$manifest")" "$manifest"; then found=1; echo "$name: build.rs present"; fi
    if has_build_script "$library_crate" "$library_manifest"; then found=1; echo "$library: build.rs present"; fi
    if [ -n "$found" ]; then
        echo "zig $(tool_version zig version)"
        echo "cargo-zigbuild $(tool_version cargo zigbuild --version)"
    else
        echo none
    fi
}
described=$(describe)
if [ -n "$write" ]; then
    printf '%s\n' "$described" >"$config"
    echo "wrote ${config#"$root"/}"
fi
if [ ! -f "$config" ]; then
    fail "no build configuration at ${config#"$root"/}; write it with tools/analyze-check.sh --write"
elif diff_out=$(printf '%s\n' "$described" | diff -u "$config" - 2>&1); then
    pass "the build configuration equals ${config#"$root"/}"
else
    fail "the build configuration differs from ${config#"$root"/} (tools/analyze-check.sh --write after review):"
    printf '%s\n' "$diff_out" >&2
fi

# 5. the length of the lines
# rust_files FOLDER: the Rust files below FOLDER, from there (`./src/lib.rs`), without those of
# FOLDER/target; each name ended by a NUL, since a name may hold a line feed.
rust_files() {
    (cd "$1" && find . -path ./target -prune -o -type f -name '*.rs' -print0) | LC_ALL=C sort -z
}
# long_lines FOLDER: `FILE:LINE: N characters` for each line over the limit of the files of FOLDER
# named on standard input, and a line for a file that cannot be read. Without the bytes that go on a
# character (0x80 to 0xBF in UTF-8) a character is one byte. The CR of a line that ends in CR LF does
# not count.
long_lines() {
    local file
    while IFS= read -r -d '' file; do
        file=$1/${file#./}
        LC_ALL=C tr -d '\200-\277' <"$file" |
            FILE=${file#"$root"/} LC_ALL=C awk -v longest="$longest_line" '
                { sub(/\r$/, "") }
                length($0) > longest {
                    print ENVIRON["FILE"] ":" FNR ": " length($0) " characters"
                }' || echo "${file#"$root"/}: cannot be read"
    done
}
for folder in "$sources" "$library_crate"; do
    shown=${folder#"$root"/}
    if ! listed=$(rust_files "$folder" | tr '\0' '\n'); then
        fail "the Rust files under $shown cannot be listed"
    elif [ -z "$listed" ]; then
        fail "no Rust file under $shown"
    else
        long=$(rust_files "$folder" | long_lines "$folder")
        if [ -n "$long" ]; then
            fail "lines of more than $longest_line characters, or files that cannot be read:"
            printf '%s\n' "$long" >&2
        else
            pass "no line of a Rust file under $shown is longer than $longest_line characters"
        fi
    fi
done

finish
