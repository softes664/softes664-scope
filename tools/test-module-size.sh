#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of tools/module-size.sh on a fixture tree in a temp dir:
# 1. files within the limit pass;
# 2. the fixed limit: a file over it fails and is named, a file at it passes, a test file counts,
#    and --max N overrides it (default 800: 800 passes, 801 fails);
# 3. an unknown flag, --root without a value, or --max without a number is a usage error;
# 4. lines of code, one file per construct with its own count: blank lines, line, doc and block
#    comments (also over several lines, nested) do not count, a line with code and a trailing
#    comment counts; comment markers and quotes inside string, raw string (with any number of
#    hashes, byte and C ones), char and byte literals are not taken as comments or literal ends,
#    and escapes, non-ASCII chars, lifetimes and loop labels do not throw the count off.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

tree=$tmp/tree
src=$tree/crates/a/src
mkdir -p "$src"
# lines N FILE: writes a file of N lines of code.
lines() { local i; : >"$2"; for ((i = 0; i < $1; i++)); do echo "const C$i: u32 = $i;" >>"$2"; done; }
lines 50 "$src/big.rs"
lines 30 "$src/mid.rs"
lines 5 "$src/small.rs"

# check ROOT ARGS...: runs the script on the tree ROOT with ARGS; sets $out and $status.
check() {
    local at=$1
    shift
    set +e
    out=$("$root/tools/module-size.sh" --root "$at" "$@" 2>&1)
    status=$?
    set -e
}

# 1. within the limit
check "$tree"
if [ "$status" -eq 0 ]; then pass "files within the limit pass"; else fail "within the limit: $status, $out"; fi

# 2. the fixed limit
check "$tree" --max 49
if [ "$status" -ne 0 ] && [[ $out == *"crates/a/src/big.rs"* ]] && [[ $out != *"mid.rs"* ]]; then
    pass "a file over the limit fails and is named"
else
    fail "over the limit: $status, $out"
fi
check "$tree" --max 50
if [ "$status" -eq 0 ]; then pass "a file at the limit passes"; else fail "at the limit: $status, $out"; fi
mkdir -p "$tree/crates/a/tests"
lines 45 "$tree/crates/a/tests/t.rs"
check "$tree" --max 44
if [ "$status" -ne 0 ] && [[ $out == *"crates/a/tests/t.rs"* ]]; then
    pass "a test file counts against the limit"
else
    fail "test file over the limit: $status, $out"
fi
rm -r "$tree/crates/a/tests"
lines 800 "$src/big.rs"
check "$tree"
if [ "$status" -eq 0 ]; then pass "a file at the default limit passes"; else fail "800 by default: $status, $out"; fi
lines 801 "$src/big.rs"
check "$tree"
if [ "$status" -ne 0 ] && [[ $out == *"crates/a/src/big.rs"* ]]; then
    pass "the default limit is 800"
else
    fail "default limit: $status, $out"
fi
check "$tree" --max 801
if [ "$status" -eq 0 ]; then pass "--max overrides the limit"; else fail "--max 801: $status, $out"; fi
lines 50 "$src/big.rs"

# 3. usage
check "$tree" --bogus
if [ "$status" -eq 2 ]; then pass "an unknown flag is a usage error"; else fail "unknown flag: $status, $out"; fi
set +e
out=$("$root/tools/module-size.sh" --root 2>&1)
status=$?
set -e
if [ "$status" -eq 2 ]; then pass "--root without a value is a usage error"; else fail "--root alone: $status, $out"; fi
for arg in "" x; do
    check "$tree" --max $arg
    if [ "$status" -eq 2 ]; then pass "--max '$arg' is a usage error"; else fail "--max '$arg': $status, $out"; fi
done

# 4. lines of code, per construct: each file below is written as crates/x/src/NAME.rs of its own
# tree with the count it must get. Most literals are followed by a comment that opens on their
# line, or by a comment-only line: a literal read wrong either hides code in a comment or turns a
# comment into string, so the count moves.
loc_tree=$tmp/loc
mkdir -p "$loc_tree/crates/x/src"
expect=()
# loc_case NAME COUNT: writes stdin as NAME.rs and expects COUNT lines of code in it.
loc_case() { cat >"$loc_tree/crates/x/src/$1.rs"; expect+=("$2 crates/x/src/$1.rs"); }

loc_case comments 5 <<'RS'
//! Module doc.

/// Item doc.
// A line comment.
const A: u32 = 1; // trailing comment
/* a block comment */
/*
 * over several lines
 */
/** A block doc comment. */
    // indented comment
fn f() -> u32 {
    /* nested /* inner */ still in the outer
    comment */
    A
}
const B: u32 = /* inline */ 2;
/* a */ // b
RS
loc_case strings 7 <<'RS'
const URL: &str = "http://example"; /* trailing block */
const GLOB: &str = "none/*";
const ESC: &str = "\"/*";
const BS: &str = "\\"; /* a comment
*/
const MULTI: &str = "first
// a line of the string
";
RS
loc_case raw 9 <<'RS'
const RAW: &str = r#"a " /* x"#;
// c
const MANY: &str = r####################"a "################### /* x"####################;
// c
const R2: &str = r##"a "# /* x"##;
// c
const BR: &[u8] = br#"a " /* x"#;
// c
const CR: &std::ffi::CStr = cr#"a " /* x"#;
// c
const PLAIN: &str = r"a \";
// c
const BPLAIN: &[u8] = br"a \";
// c
const CPLAIN: &std::ffi::CStr = cr"a \";
// c
fn k() -> u32 { let r#type = 1; r#type }
// c
RS
loc_case chars 9 <<'RS'
const QUOTE: char = '"'; /* the quote did not open a string
 */
const APOS: [char; 2] = ['\'','"']; /* c
 */
const BS: [char; 2] = ['\\','"']; /* c
 */
const E: [char; 2] = ['é','"']; /* c
 */
const U: [char; 2] = ['\u{22}','"']; /* c
 */
const BQ: [u8; 2] = [b'"',b'"']; /* c
 */
fn g<'a>(s: &'a str) -> &'a str { s } // a lifetime is not a char literal
fn h() { 'outer: loop { break 'outer; } } /* a loop label is not one either
 */
const AFTER: [char; 2] = ['x','"']; /* c
 */
RS
# With --max 0 every file fails, and its message carries its count.
check "$loc_tree" --max 0
for want in "${expect[@]}"; do
    count=${want%% *}
    path=${want#* }
    if [ "$status" -ne 0 ] && [[ $out == *"FAIL: $path has $count lines of code,"* ]]; then
        pass "lines of code: $want"
    else
        fail "lines of code: want $want, got $(grep -F "$path" <<<"$out")"
    fi
done

exit "$failed"
