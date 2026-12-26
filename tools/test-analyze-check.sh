#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of tools/analyze-check.sh, offline, contacting no host:
# 1. it passes on the repository (the real `cargo tree`, offline);
# 2. --write into a temp file (ANALYZE_CONFIG) writes the committed build-config.txt, which begins
#    with the licence header;
# 3. it fails, naming the reason, when ANALYZE_TREE lists a third crate, lacks one of the two or has
#    one from another folder, when the compared build-config.txt differs from the description or
#    lacks its licence header, when a limit of the crate's clippy.toml differs from the root's or is
#    missing, when a manifest takes its version from the workspace, and when the analyzer's has a
#    second [dependencies] entry or a [build-dependencies] or [target.*.dependencies] one (also with
#    blanks, quoted keys or a comment in the header, as a dotted key or an inline table), none for
#    scope-decode, or one by a version, by another path, with a further key or from the workspace,
#    and when the library's (ANALYZE_DECODE) has any; when a ban or a setting of clippy.toml or a
#    lint of `forbid` or `deny` in src/lib.rs is missing in one of the two crates or stands
#    elsewhere, while a comment or another order passes; when the library has a build script or a
#    long line; when a file of a crate is missing; when a manifest line cannot be read, when the
#    tree lists nothing and when the manifest gives no version; a [target.*.dev-dependencies] entry
#    and a commented [package] header pass; it fails when the root Cargo.toml (ANALYZE_WORKSPACE)
#    adds to the lints in any of those forms or over several lines, or has a line it cannot read,
#    while another release profile there passes; when a lint of [workspace.lints] is only in the
#    root's or only in the analyzer's manifest, or has another level; when a manifest of the two
#    does not take the lints of its workspace, or sets one of its own; when the analyzer's release
#    profile does not set `overflow-checks = true`, or sets it to false for a package; when a Rust
#    file under ANALYZE_SOURCES has a line of 101 characters, named by its file and number, in the C
#    and in a UTF-8 locale (where the machine has one), while 100 characters pass, also when some
#    take more than one byte or the line ends in CR LF, and in a file with a line feed in its name;
#    when a Rust file cannot be read (not tried as root), when there is no Rust file and when the
#    folder is missing, while a long line in the `target` folder of the crate passes;
# 4. an unknown flag or a second argument is a usage error, status 2;
# 5. reached through a symbolic link it passes, and --write writes no host path.
# Cases 2 to 4 read the dependency tree from a file (ANALYZE_TREE); cases 1 and 5 run cargo.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
crate=$root/crates/scope-analyze
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

# check ENV... -- ARGS...: runs the script with the variables ENV and the arguments ARGS; sets
# $out (standard output and error) and $status.
check() {
    local env=()
    while [ "$1" != -- ]; do
        env+=("$1")
        shift
    done
    shift
    set +e
    out=$(env ${env[@]+"${env[@]}"} "$root/tools/analyze-check.sh" "$@" 2>&1)
    status=$?
    set -e
}

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$crate/Cargo.toml" | head -n 1)
good_tree=$tmp/tree.txt
library=$root/crates/scope-decode
library_version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$library/Cargo.toml" | head -n 1)
printf '%s v%s (%s) \n' scope-analyze "$version" "$crate" scope-decode "$library_version" "$library" >"$good_tree"

# 1. the repository
check --
if [ "$status" -eq 0 ]; then pass "passes on the repository"; else fail "repository: $status, $out"; fi

# 2. --write
check ANALYZE_TREE="$good_tree" ANALYZE_CONFIG="$tmp/written.txt" -- --write
if [ "$status" -eq 0 ] && cmp -s "$tmp/written.txt" "$crate/build-config.txt"; then
    pass "--write writes the committed build-config.txt"
else
    fail "--write: $status, $out, $(diff "$crate/build-config.txt" "$tmp/written.txt" || true)"
fi

header=$(sed -n 2,4p "$root/tools/analyze-check.sh")
if [ "$(head -n 3 "$tmp/written.txt")" = "$header" ]; then
    pass "--write begins with the licence header"
else
    fail "no licence header: $(head -n 4 "$tmp/written.txt")"
fi

# expect_fail WHAT NEEDLE ENV...: the script fails with status 1 and its output holds NEEDLE.
expect_fail() {
    local what=$1 needle=$2
    shift 2
    check ANALYZE_TREE="$good_tree" "$@" --
    if [ "$status" -eq 1 ] && [[ $out == *"$needle"* ]]; then
        pass "fails: $what"
    else
        fail "$what: status $status, output: $out"
    fi
}

# expect_pass WHAT ENV...: the script passes.
expect_pass() {
    local what=$1
    shift
    check ANALYZE_TREE="$good_tree" "$@" --
    if [ "$status" -eq 0 ]; then pass "passes: $what"; else fail "$what: status $status, output: $out"; fi
}

# 3. each rule
printf '%s\n' "$(cat "$good_tree")" "serde v1.0.0 " >"$tmp/tree-edited.txt"
expect_fail "a third crate in the tree" \
    "lists crates beside scope-analyze and scope-decode: serde v1.0.0" ANALYZE_TREE="$tmp/tree-edited.txt"
grep -v '^scope-decode' "$good_tree" >"$tmp/tree-edited.txt"
expect_fail "a tree without the library" \
    "does not list scope-decode v$library_version (./crates/scope-decode)" ANALYZE_TREE="$tmp/tree-edited.txt"
sed 's,crates/scope-decode,vendor/scope-decode,' "$good_tree" >"$tmp/tree-edited.txt"
expect_fail "the library from another folder in the tree" \
    "lists crates beside scope-analyze and scope-decode: scope-decode v$library_version (./vendor/scope-decode)" \
    ANALYZE_TREE="$tmp/tree-edited.txt"

sed 's/^workspace.package.edition = .*/workspace.package.edition = "2021"/' "$crate/build-config.txt" >"$tmp/config.txt"
expect_fail "build-config.txt differs" '-workspace.package.edition = "2021"' ANALYZE_CONFIG="$tmp/config.txt"
sed 1,3d "$crate/build-config.txt" >"$tmp/config.txt"
expect_fail "build-config.txt without its licence header" "+# SPDX-License-Identifier" ANALYZE_CONFIG="$tmp/config.txt"

sed 's/^too-many-lines-threshold = .*/too-many-lines-threshold = 101/' "$crate/clippy.toml" >"$tmp/clippy.toml"
expect_fail "a clippy.toml limit differs" "too-many-lines-threshold" ANALYZE_CLIPPY="$tmp/clippy.toml"
grep -v '^cognitive-complexity-threshold' "$crate/clippy.toml" >"$tmp/clippy-missing.toml"
expect_fail "a clippy.toml limit is missing" "cognitive-complexity-threshold" \
    ANALYZE_CLIPPY="$tmp/clippy-missing.toml"

sed 's/^version = ".*"/version.workspace = true/' "$crate/Cargo.toml" >"$tmp/Cargo.toml"
expect_fail "the version comes from the workspace" "the version of scope-analyze comes from the workspace" ANALYZE_MANIFEST="$tmp/Cargo.toml"

for deps in '[dependencies]' '[build-dependencies]' "[target.'cfg(unix)'.dependencies]"; do
    { cat "$crate/Cargo.toml"; printf '\n%s\nlibc = "0.2"\n' "$deps"; } >"$tmp/deps.toml"
    expect_fail "a $deps entry" 'libc = "0.2"' ANALYZE_MANIFEST="$tmp/deps.toml"
done
{ cat "$crate/Cargo.toml"; printf '\n[dependencies.libc]\nversion = "0.2"\n'; } >"$tmp/deps.toml"
expect_fail "a [dependencies.NAME] table" "[dependencies.libc]" ANALYZE_MANIFEST="$tmp/deps.toml"
for deps in '[ dependencies ] # deps' '["dependencies"]' "['build-dependencies']" \
    '[target.aarch64-apple-darwin."dependencies"]' "[ target . 'cfg(unix)' . build-dependencies ]"; do
    { cat "$crate/Cargo.toml"; printf '\n%s\nlibc = "0.2"\n' "$deps"; } >"$tmp/deps.toml"
    expect_fail "a $deps entry" 'libc = "0.2"' ANALYZE_MANIFEST="$tmp/deps.toml"
done
for line in 'dependencies.libc = "0.2"' '"dependencies" = { libc = "0.2" }' \
    "target.'cfg(unix)'.dependencies.libc = \"0.2\"" "target = { 'cfg(unix)' = {} }"; do
    { printf '%s\n' "$line"; cat "$crate/Cargo.toml"; } >"$tmp/deps.toml"
    expect_fail "the dotted or inline key $line" "1: $line" ANALYZE_MANIFEST="$tmp/deps.toml"
done
{ cat "$crate/Cargo.toml"; printf "\n[target.'cfg(unix)']\ndependencies = { libc = \"0.2\" }\n"; } >"$tmp/deps.toml"
expect_fail "an inline dependency table of a target" 'dependencies = { libc' ANALYZE_MANIFEST="$tmp/deps.toml"
{ cat "$crate/Cargo.toml"; printf '\n[dependencies]\n"lib\\u0063" = "0.2"\n'; } >"$tmp/deps.toml"
expect_fail "an escape in a quoted key" "(unreadable)" ANALYZE_MANIFEST="$tmp/deps.toml"
{ cat "$crate/Cargo.toml"; printf "\n[target.'cfg(unix)'.dev-dependencies]\nlibc = \"0.2\"\n"; } >"$tmp/dev.toml"
expect_pass "a [target.*.dev-dependencies] entry" ANALYZE_MANIFEST="$tmp/dev.toml"

# The one dependency of the analyzer: scope-decode by its path, written so.
dependency='scope-decode = { path = "../scope-decode" }'
at=$(grep -nxF "$dependency" "$crate/Cargo.toml" | cut -d: -f1)
if ! [[ $at =~ ^[0-9]+$ ]]; then
    fail "the analyzer's Cargo.toml has not one line $dependency for the cases to edit"
    at=0
fi
# dependency_as TEXT: the analyzer's manifest with TEXT in place of that line, in $tmp/deps.toml.
dependency_as() {
    TEXT=$1 LINE=$dependency awk '$0 == ENVIRON["LINE"] { print ENVIRON["TEXT"]; next } { print }' \
        "$crate/Cargo.toml" >"$tmp/deps.toml"
}
has_to="the manifest of scope-analyze has to have one dependency, scope-decode by its path"
dependency_as "$dependency"$'\n''serde = "1"'
expect_fail "a second dependency" "$has_to (dev-dependencies aside): $((at + 1)): serde = \"1\"" ANALYZE_MANIFEST="$tmp/deps.toml"
dependency_as ''
expect_fail "no dependency on the library" "$has_to (dev-dependencies aside): no line $dependency" \
    ANALYZE_MANIFEST="$tmp/deps.toml"
for text in 'scope-decode = "0.1.0"' 'scope-decode = { path = "../../vendor/scope-decode" }' \
    'scope-decode = { path = "../scope-decode", version = "0.1.0" }' \
    'scope-decode = { version = "0.1.0" } # path = "../scope-decode"' 'scope-decode.workspace = true' \
    'scope-decode = { package = "../scope-decode" }' \
    'other = { path = "../scope-decode" }'; do
    dependency_as "$text"
    expect_fail "the dependency written $text" "$has_to (dev-dependencies aside): $at: $text" \
        ANALYZE_MANIFEST="$tmp/deps.toml"
done
dependency_as '"scope-decode" = {path="../scope-decode"} # the library'
expect_pass "the dependency with a quoted key, other blanks and a comment" ANALYZE_MANIFEST="$tmp/deps.toml"

sed 's/^\[package\]$/[ package ] # the analyzer/' "$crate/Cargo.toml" >"$tmp/package.toml"
expect_pass "a [package] header with blanks and a comment" ANALYZE_MANIFEST="$tmp/package.toml"

# library_copy: a fresh copy of the library's folder in $decode, for a case to edit.
decode=$tmp/decode/scope-decode
library_copy() {
    rm -rf "$decode"
    mkdir -p "$(dirname "$decode")"
    cp -R "$library" "$decode"
}
# edited FILE NEW_FILE: the edit of a case took hold (NEW_FILE differs from FILE).
edited() {
    if cmp -s "$1" "$2"; then fail "the edit of ${1#"$root"/} changed nothing"; fi
}
library_copy
expect_pass "an unchanged copy of the library" ANALYZE_DECODE="$decode"

# No dependency of the library, in any form.
has_none="the manifest of scope-decode has dependencies (only dev-dependencies are allowed): "
for deps in '[dependencies]' '[build-dependencies]' "[target.'cfg(unix)'.dependencies]" \
    '[ "dependencies" ] # deps' '[dependencies.libc]'; do
    { cat "$library/Cargo.toml"; printf '\n%s\nversion = "0.2"\n' "$deps"; } >"$decode/Cargo.toml"
    expect_fail "a $deps entry of the library" "$has_none" ANALYZE_DECODE="$decode"
done
{ cat "$library/Cargo.toml"; printf '\n[dependencies]\nscope-decode = { path = "../scope-decode" }\n'; } \
    >"$decode/Cargo.toml"
expect_fail "the library's dependency by a path" "${has_none}" ANALYZE_DECODE="$decode"
{ printf 'dependencies.libc = "0.2"\n'; cat "$library/Cargo.toml"; } >"$decode/Cargo.toml"
expect_fail "a dotted dependency of the library" "${has_none}1: dependencies.libc" ANALYZE_DECODE="$decode"
{ cat "$library/Cargo.toml"; printf "\n[target.'cfg(unix)'.dev-dependencies]\nlibc = \"0.2\"\n"; } \
    >"$decode/Cargo.toml"
expect_pass "a [target.*.dev-dependencies] entry of the library" ANALYZE_DECODE="$decode"
sed 's/^version = ".*"/version.workspace = true/' "$library/Cargo.toml" >"$decode/Cargo.toml"
expect_fail "the library's version comes from the workspace" \
    "the version of scope-decode comes from the workspace" ANALYZE_DECODE="$decode"
grep -v '^version = ' "$library/Cargo.toml" >"$decode/Cargo.toml"
expect_fail "no version of the library" "the manifest of scope-decode gives no version" ANALYZE_DECODE="$decode"
sed 's/^version = ".*"/version = "7.0.0"/' "$library/Cargo.toml" >"$decode/Cargo.toml"
expect_fail "another version of the library" '+version = "7.0.0"' ANALYZE_DECODE="$decode"
library_copy
echo 'fn main() {}' >"$decode/build.rs"
expect_fail "a build script of the library" "+scope-decode: build.rs present" ANALYZE_DECODE="$decode"

# The same settings of clippy.toml, the same forbid and deny lints, whichever crate lacks one.
library_copy
settings_differ="the settings of clippy.toml differ between scope-analyze and scope-decode"
lints_differ="the forbid and deny lints of src/lib.rs differ between scope-analyze and scope-decode"
# differs WHAT RULE LINE ENV...: the script fails with RULE, and names LINE below it.
differs() {
    local what=$1 rule=$2 line=$3
    shift 3
    expect_fail "$what" "FAIL: $rule:" "$@"
    if [[ $out == *"$line"* ]]; then pass "names it: $what"; else fail "$what, no '$line': $out"; fi
}
for ban in std::collections::HashMap std::env::var; do
    grep -vF "\"$ban\"," "$crate/clippy.toml" >"$tmp/clippy.toml"
    edited "$crate/clippy.toml" "$tmp/clippy.toml"
    differs "the ban of $ban missing in the analyzer" "$settings_differ" "only in scope-decode: disallowed-" \
        ANALYZE_CLIPPY="$tmp/clippy.toml"
    grep -vF "\"$ban\"," "$library/clippy.toml" >"$decode/clippy.toml"
    edited "$library/clippy.toml" "$decode/clippy.toml"
    differs "the ban of $ban missing in the library" "$settings_differ" "only in scope-analyze: disallowed-" \
        ANALYZE_DECODE="$decode"
done
sed 's/^\( *\)"std::env::var",/\1# "std::env::var",/' "$library/clippy.toml" >"$decode/clippy.toml"
edited "$library/clippy.toml" "$decode/clippy.toml"
differs "a ban of the library in a comment" "$settings_differ" \
    'only in scope-analyze: disallowed-methods: "std::env::var"' ANALYZE_DECODE="$decode"
sed 's/^disallowed-types/disallowed-macros/' "$library/clippy.toml" >"$decode/clippy.toml"
edited "$library/clippy.toml" "$decode/clippy.toml"
differs "the bans of the library under another setting" "$settings_differ" \
    'only in scope-decode: disallowed-macros: "std::collections::HashMap"' ANALYZE_DECODE="$decode"
sed 's/^too-many-lines-threshold = .*/too-many-lines-threshold = 101/' "$library/clippy.toml" >"$decode/clippy.toml"
edited "$library/clippy.toml" "$decode/clippy.toml"
differs "a limit of the library" "$settings_differ" "only in scope-decode: too-many-lines-threshold = 101" \
    ANALYZE_DECODE="$decode"
{ cat "$library/clippy.toml"; echo 'x = """'; } >"$decode/clippy.toml"
expect_fail "a line of clippy.toml that cannot be read" "has lines this script cannot read" ANALYZE_DECODE="$decode"
# The settings after the lists of bans, one ban moved to the end of its list, more comments.
{
    sed -n '/^# No hash-ordered/,$p' "$library/clippy.toml" | awk '
        /"std::env::var",/ { next }
        /"std::env::args",/ { print; print "    \"std::env::var\" # last"; next }
        { print }'
    echo '# the limits'
    sed '/^# No hash-ordered/,$d' "$library/clippy.toml"
} >"$decode/clippy.toml"
expect_pass "the same settings in another order, with other comments" ANALYZE_DECODE="$decode"

library_copy
for lint in 'clippy::panic,' '#![forbid(unsafe_code)]'; do
    case $lint in '#'*) named="forbid unsafe_code" ;; *) named="deny clippy::panic" ;; esac
    grep -vF "$lint" "$crate/src/lib.rs" >"$tmp/lib.rs"
    edited "$crate/src/lib.rs" "$tmp/lib.rs"
    differs "$named missing in the analyzer" "$lints_differ" "only in scope-decode: $named" ANALYZE_LIB="$tmp/lib.rs"
    grep -vF "$lint" "$library/src/lib.rs" >"$decode/src/lib.rs"
    edited "$library/src/lib.rs" "$decode/src/lib.rs"
    differs "$named missing in the library" "$lints_differ" "only in scope-analyze: $named" ANALYZE_DECODE="$decode"
done
sed 's,^\( *\)clippy::indexing_slicing\,,\1// clippy::indexing_slicing\,,' "$library/src/lib.rs" >"$decode/src/lib.rs"
edited "$library/src/lib.rs" "$decode/src/lib.rs"
differs "a denied lint of the library in a comment" "$lints_differ" \
    "only in scope-analyze: deny clippy::indexing_slicing" ANALYZE_DECODE="$decode"
sed 's/^#!\[forbid(unsafe_code)\]/#![deny(unsafe_code)]/' "$library/src/lib.rs" >"$decode/src/lib.rs"
edited "$library/src/lib.rs" "$decode/src/lib.rs"
differs "a lint of the library denied, not forbidden" "$lints_differ" "only in scope-decode: deny unsafe_code" \
    ANALYZE_DECODE="$decode"
sed 's/^#!\[deny($/#![deny(clippy::panic, clippy::todo)]\
&/; /^    clippy::panic,$/d; /^    clippy::todo,$/d' "$library/src/lib.rs" >"$decode/src/lib.rs"
edited "$library/src/lib.rs" "$decode/src/lib.rs"
expect_pass "the same lints in two attributes" ANALYZE_DECODE="$decode"
sed 's,^    clippy::panic\,$,    // no abnormal end\, ever\
    clippy::panic\, // nor this,' "$library/src/lib.rs" >"$decode/src/lib.rs"
edited "$library/src/lib.rs" "$decode/src/lib.rs"
expect_pass "the same lints with comments between them" ANALYZE_DECODE="$decode"
grep -v '^#!\[forbid' "$crate/src/lib.rs" | sed '/^#!\[deny($/,/^)\]$/d' >"$tmp/lib.rs"
expect_fail "no forbid and deny lints" "scope-analyze has none of the forbid and deny lints" ANALYZE_LIB="$tmp/lib.rs"

# A file of a crate that is not there.
for file in Cargo.toml clippy.toml src/lib.rs; do
    library_copy
    rm "$decode/$file"
    expect_fail "no $file in the library" "there is no file $decode/$file" ANALYZE_DECODE="$decode"
done

# root_fails WHAT NEEDLE TEXT: the root Cargo.toml with TEXT appended fails, its output holding
# NEEDLE. A lint there that the analyzer's manifest lacks is named after $root_only.
root_only="only in the root Cargo.toml: workspace.lints"
root_fails() {
    { cat "$root/Cargo.toml"; printf '\n%s\n' "$3"; } >"$tmp/root.toml"
    expect_fail "$1" "$2" ANALYZE_WORKSPACE="$tmp/root.toml"
}
root_fails "a [workspace.lints.rust] header with a comment" "$root_only"'.rust.missing_docs = "warn"' \
    "$(printf '[workspace.lints.rust] # lints\nmissing_docs = "warn"')"
root_fails "a quoted [workspace.lints.rust] header" "$root_only"'.rust.missing_docs = "warn"' \
    "$(printf '[ workspace . "lints" . \047rust\047 ]\nmissing_docs = "warn"')"
root_fails "a dotted key in [workspace.lints]" "$root_only"'.clippy.unwrap_used = "deny"' \
    "$(printf '[workspace.lints]\nclippy.unwrap_used = "deny"')"
root_fails "a dotted key in [workspace]" "$root_only"'.clippy.unwrap_used = "deny"' \
    "$(printf '[workspace]\nlints.clippy.unwrap_used = "deny"')"
root_fails "an unreadable line" "cannot read" "$(printf '[workspace.lints.clippy]\nx = \"\"\"\nmulti\n\"\"\"')"
{ cat "$root/Cargo.toml"; printf '\n# a comment holding """ and \047\047\047\n'; } >"$tmp/root.toml"
expect_pass "a comment holding a multi-line string quote" ANALYZE_WORKSPACE="$tmp/root.toml"
{ cat "$crate/Cargo.toml"; printf '\n# a comment holding """\n'; } >"$tmp/comment.toml"
expect_pass "a manifest comment holding a multi-line string quote" ANALYZE_MANIFEST="$tmp/comment.toml"
root_fails "a trailing comment holding a multi-line string quote" "$root_only"'.clippy.todo = "warn"' \
    "$(printf '[workspace.lints.clippy] # see """\ntodo = "warn" # was \047\047\047')"
root_fails "a # inside a quoted value" "$root_only.clippy.todo = \"warn#info'''\"" \
    "$(printf '[workspace.lints.clippy]\ntodo = "warn#info\047\047\047" # comment')"
root_fails "a multi-line array" "$root_only"'.clippy.x = [ "a#b", "c", ]' \
    "$(printf '[workspace.lints.clippy]\nx = [ # list\n  "a#b", # one\n  # comment\n  "c",\n]')"

# The root's release profile does not reach the analyzer.
{
    cat "$root/Cargo.toml"
    printf '\n[profile.release]\nopt-level = 1\noverflow-checks = false\n'
    printf '\n[profile.release.package.scope-decode]\nopt-level = 1\n'
} >"$tmp/root.toml"
expect_pass "another release profile of the root" ANALYZE_WORKSPACE="$tmp/root.toml"

# The analyzer's lints are the root's, whichever of the two has one more or another level, in any
# table.
root_lints="the lints of [workspace.lints] differ between scope-analyze and the root Cargo.toml"
grep -v '^unsafe_code = ' "$crate/Cargo.toml" >"$tmp/lints.toml"
edited "$crate/Cargo.toml" "$tmp/lints.toml"
differs "a lint of the root missing in the analyzer" "$root_lints" \
    'only in the root Cargo.toml: workspace.lints.rust.unsafe_code = "deny"' ANALYZE_MANIFEST="$tmp/lints.toml"
sed 's/^similar_names = "allow"/similar_names = "warn"/' "$crate/Cargo.toml" >"$tmp/lints.toml"
edited "$crate/Cargo.toml" "$tmp/lints.toml"
differs "another level of a lint in the analyzer" "$root_lints" \
    'only in scope-analyze: workspace.lints.clippy.similar_names = "warn"' ANALYZE_MANIFEST="$tmp/lints.toml"
{ cat "$crate/Cargo.toml"; printf '\n[workspace.lints.rustdoc]\nall = "allow"\n'; } >"$tmp/lints.toml"
differs "a lint of the analyzer alone" "$root_lints" \
    'only in scope-analyze: workspace.lints.rustdoc.all = "allow"' ANALYZE_MANIFEST="$tmp/lints.toml"
{ cat "$root/Cargo.toml"; printf '\n[workspace.lints.rustdoc]\nall = "warn"\n'; } >"$tmp/root.toml"
differs "a lint of the root alone" "$root_lints" \
    'only in the root Cargo.toml: workspace.lints.rustdoc.all = "warn"' ANALYZE_WORKSPACE="$tmp/root.toml"

# Both crates take those lints.
# lints_as WHAT SED: the manifest of either crate, edited by the sed script SED, fails.
lints_as() {
    local has_lints="has to have [lints] with workspace = true alone"
    sed "$2" "$crate/Cargo.toml" >"$tmp/lints.toml"
    edited "$crate/Cargo.toml" "$tmp/lints.toml"
    expect_fail "$1 in the analyzer" "the manifest of scope-analyze $has_lints" \
        ANALYZE_MANIFEST="$tmp/lints.toml"
    library_copy
    sed "$2" "$library/Cargo.toml" >"$decode/Cargo.toml"
    edited "$library/Cargo.toml" "$decode/Cargo.toml"
    expect_fail "$1 in the library" "the manifest of scope-decode $has_lints" ANALYZE_DECODE="$decode"
}
lints_as "no [lints]" '/^\[lints\]$/,/^workspace = true$/d'
lints_as "a lint beside workspace = true in [lints]" 's/^workspace = true$/&\
rust.unsafe_code = "allow"/'

# The analyzer's release build checks overflow in all its code.
overflow="the release profile of scope-analyze has to check arithmetic overflow in all its code: "
none_there="no line overflow-checks = true in [profile.release]"
# profile_as SED: the analyzer's manifest edited by the sed script SED, in $tmp/profile.toml.
profile_as() {
    sed "$1" "$crate/Cargo.toml" >"$tmp/profile.toml"
    edited "$crate/Cargo.toml" "$tmp/profile.toml"
}
profile_as '/^overflow-checks = /d'
expect_fail "no overflow-checks" "$overflow$none_there" ANALYZE_MANIFEST="$tmp/profile.toml"
profile_as 's/^overflow-checks = true/# &/'
expect_fail "overflow-checks in a comment" "$overflow$none_there" ANALYZE_MANIFEST="$tmp/profile.toml"
profile_as 's/^overflow-checks = true/overflow-checks = false/'
expect_fail "overflow-checks = false" ": overflow-checks = false" ANALYZE_MANIFEST="$tmp/profile.toml"
profile_as 's/^\[profile\.release\]$/[profile.dev]/'
expect_fail "overflow-checks of another profile" "$overflow$none_there" ANALYZE_MANIFEST="$tmp/profile.toml"
{ cat "$crate/Cargo.toml"; printf '\n[profile.release.package.scope-decode]\noverflow-checks = false\n'; } \
    >"$tmp/profile.toml"
expect_fail "overflow-checks = false for the library" ": overflow-checks = false" \
    ANALYZE_MANIFEST="$tmp/profile.toml"
{ cat "$crate/Cargo.toml"; printf '\n[profile.release.package]\n"*" = { overflow-checks = false }\n'; } \
    >"$tmp/profile.toml"
expect_fail "overflow-checks = false in an inline table" '"*" = { overflow-checks = false }' \
    ANALYZE_MANIFEST="$tmp/profile.toml"
profile_as 's/^\[profile\.release\]$/[ profile . "release" ] # all code/; s/^overflow-checks = true/"overflow-checks"=true # &/'
expect_pass "overflow-checks with quoted keys, other blanks and comments" ANALYZE_MANIFEST="$tmp/profile.toml"

expect_fail "an empty tree" "listed nothing" ANALYZE_TREE=/dev/null
grep -v '^version = ' "$crate/Cargo.toml" >"$tmp/no-version.toml"
expect_fail "no version" "gives no version" ANALYZE_MANIFEST="$tmp/no-version.toml"

# line_of N [END COUNT]: a comment line of N characters, at its end END, COUNT characters long.
line_of() {
    printf '// %s%s' "$(printf '%*s' $(($1 - 3 - ${3:-0})) '' | tr ' ' x)" "${2-}"
}
# The dash takes 3 bytes, the letter 2, the clef 4: 100 characters in 106 bytes.
wide=$(printf '\342\210\222\303\251\360\235\204\236')
# bash takes C for a locale the machine does not have, without failing.
locales=(C)
utf8=$(locale -a 2>/dev/null | awk 'tolower($0) ~ /^(c|en_us)\.utf-?8$/ && !n++' || true)
if [ -n "$utf8" ]; then
    locales+=("$utf8")
else
    echo "skipped: the line length in a UTF-8 locale, this machine has neither C.UTF-8 nor en_US.UTF-8"
fi
mkdir -p "$tmp/sources/src/deep" "$tmp/sources/tests" "$tmp/no-sources" "$tmp/unreadable"
printf '%s\n' '//! A module.' "$(line_of 100)" "$(line_of 100 "$wide" 3)" '' >"$tmp/sources/src/a file.rs"
# The CR of a CR LF is no character of the line; a name may hold a line feed.
printf '%s\r\n' '//! A module.' "$(line_of 100)" >"$tmp/sources/src/crlf.rs"
odd_name=$'odd\nname.rs'
line_of 100 >"$tmp/sources/src/$odd_name"
line_of 101 >"$tmp/sources/tests/notes.txt"
for locale in "${locales[@]}"; do
    expect_pass "lines of 100 characters, locale $locale" \
        LC_ALL="$locale" ANALYZE_SOURCES="$tmp/sources"
done
printf '%s\n' '//! A module.' '' "$(line_of 101 "$wide" 3)" >"$tmp/sources/src/deep/b.rs"
# The last line of a file may end without a line feed.
printf '%s\n%s' "$(line_of 100)" "$(line_of 101)" >"$tmp/sources/tests/c.rs"
printf '%s\r\n' "$(line_of 100)" "$(line_of 101)" >"$tmp/sources/tests/crlf.rs"
line_of 101 >"$tmp/sources/tests/$odd_name"
for locale in "${locales[@]}"; do
    expect_fail "a line of 101 characters, locale $locale" "$tmp/sources/src/deep/b.rs:3: 101 characters" \
        LC_ALL="$locale" ANALYZE_SOURCES="$tmp/sources"
    if [[ $out == *"$tmp/sources/tests/c.rs:2: 101 characters"* &&
        $out == *"$tmp/sources/tests/crlf.rs:2: 101 characters"* &&
        $out == *"$tmp/sources/tests/$odd_name:1: 101 characters"* &&
        $out != *"a file.rs"* && $out != *src/crlf.rs* && $out != *"src/$odd_name"* &&
        $out != *notes.txt* && $out != *crlf.rs:1:* &&
        $out != *": cannot be read"* ]]; then
        pass "names the long line of each file and no other, locale $locale"
    else
        fail "the long lines named, locale $locale: $out"
    fi
done
expect_fail "no Rust file" "no Rust file" ANALYZE_SOURCES="$tmp/no-sources"
library_copy
{ echo; line_of 101; } >"$decode/src/long.rs"
expect_fail "a line of 101 characters in the library" "$decode/src/long.rs:2: 101 characters" ANALYZE_DECODE="$decode"
rm "$decode/src/long.rs"
mkdir -p "$decode/target/debug" "$decode/src/target"
line_of 101 >"$decode/target/debug/built.rs"
expect_pass "a line of 101 characters in the crate's target folder" ANALYZE_DECODE="$decode"
line_of 101 >"$decode/src/target/module.rs"
expect_fail "a line of 101 characters in a module named target" "$decode/src/target/module.rs:1: 101 characters" \
    ANALYZE_DECODE="$decode"
expect_fail "a missing folder of Rust files" "the Rust files under $tmp/missing cannot be listed" \
    ANALYZE_SOURCES="$tmp/missing"
if [[ $out == *"analyze-check: FAILED"* ]]; then
    pass "a missing folder does not end the check early"
else
    fail "a missing folder ends the check early: $out"
fi
echo '//! A module.' >"$tmp/unreadable/d.rs"
chmod 000 "$tmp/unreadable/d.rs"
if [ -r "$tmp/unreadable/d.rs" ]; then
    echo "skipped: a Rust file that cannot be read, this user reads any file"
else
    expect_fail "a Rust file that cannot be read" "$tmp/unreadable/d.rs: cannot be read" \
        ANALYZE_SOURCES="$tmp/unreadable"
fi

# 4. usage
check ANALYZE_TREE="$good_tree" -- --bogus
if [ "$status" -eq 2 ]; then pass "an unknown flag is a usage error"; else fail "unknown flag: $status, $out"; fi
check ANALYZE_TREE="$good_tree" ANALYZE_CONFIG="$tmp/unused.txt" -- --write extra
if [ "$status" -eq 2 ] && [ ! -e "$tmp/unused.txt" ]; then
    pass "a second argument is a usage error"
else
    fail "second argument: $status, $out"
fi

# 5. through a symbolic link: cargo prints the physical path of the crate
ln -s "$root" "$tmp/link"
set +e
out=$(ANALYZE_CONFIG="$tmp/linked.txt" "$tmp/link/tools/analyze-check.sh" --write 2>&1)
status=$?
set -e
if [ "$status" -eq 0 ] && cmp -s "$tmp/linked.txt" "$crate/build-config.txt"; then
    pass "through a symbolic link it passes and writes the committed build-config.txt"
else
    fail "symbolic link: $status, $out, $(diff "$crate/build-config.txt" "$tmp/linked.txt" || true)"
fi

if [ "$failed" -ne 0 ]; then
    echo "test-analyze-check: FAILED" >&2
    exit 1
fi
echo "test-analyze-check: all passed"
