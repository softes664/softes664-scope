#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of tools/recorder-check.sh, offline, contacting no host:
# 1. it passes on the repository (the real `cargo tree`, offline);
# 2. on a small sample crate with one thing changed (RECORDER_CRATE) it fails, naming the reason:
#    the version from the workspace; a crate, a version or a dev-dependency that allowed.txt does
#    not hold, or one it holds and the crate has not; a libc function or std module used and not
#    listed, listed and not used; a libc call outside src/sys, also with blanks in it; a libc
#    function named without a call; a libc type not listed; `use libc::` and the other forms the
#    script does not read; a limit of clippy.toml that differs; a line of allowed.txt that is not
#    of its form or stands twice;
# 3. it fails when the root Cargo.toml (RECORDER_WORKSPACE) turns the overflow checks off or does
#    not name them; the profile of another crate counts for nothing;
# 4. comments, strings and test modules count for nothing, and what is used and listed passes;
# 5. the trace: it fails without a function, without a test (holds) or without a test (fails) for a
#    requirement; with a mark where it does not count (a module comment, a test's own `Implements:`,
#    a test with `#[ignore]`), on something that is no function or no test, of a wrong form or for a
#    requirement that is not built; and with a failing case for one listed as having none;
# 6. an argument is a usage error, status 2.
# The sample has the manifest and the clippy.toml of the recorder, but a source and an allowed.txt of
# its own, so that the cases do not depend on what the recorder uses at the time.
# Cases 2 to 5 read the dependency trees from files (RECORDER_TREE, RECORDER_DEV_TREE); case 1 runs
# cargo.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
crate=$root/crates/softes664-capture-agent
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
    out=$(env ${env[@]+"${env[@]}"} "$root/tools/recorder-check.sh" "$@" 2>&1)
    status=$?
    set -e
}

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$crate/Cargo.toml" | head -n 1)
libc=$(awk '$1 == "crate" && $2 == "libc" { print $3 }' "$crate/allowed.txt")
own="softes664-capture-agent v$version ($crate)"

# fresh: a new sample crate at $copy, with its trees and the root manifest at $tmp; it uses std env
# and process and no function of libc.
copy=$tmp/crate
fresh() {
    rm -rf "$copy"
    mkdir -p "$copy/src"
    cp "$crate/Cargo.toml" "$crate/clippy.toml" "$copy/"
    cat >"$copy/allowed.txt" <<EOF
# the list of the sample
crate libc $libc TOR-CAPAG-001 system calls

dev sha2 a reference
dev tempfile folders
std env TOR-CAPAG-002 arguments
std process TOR-CAPAG-003,TOR-CAPAG-004 exit status
EOF
    cat >"$copy/src/main.rs" <<'EOF'
use std::process::ExitCode;
fn main() -> ExitCode {
    let _ = std::env::args_os();
    ExitCode::from(2)
}
EOF
    trace_files
    printf '%s\nlibc v%s\n' "$own" "$libc" >"$tmp/tree.txt"
    printf '%s\nsha2 v0.11.3\ntempfile v3.27.0\n' "$own" >"$tmp/dev.txt"
    cp "$root/Cargo.toml" "$tmp/root.toml"
}
# trace_files: src/trace.rs with a function for each requirement and its tests in src/trace/tests.rs,
# a line for each mark but for the lists of 005 to 007, which go over two lines.
trace_files() {
    local number
    mkdir -p "$copy/src/trace"
    {
        printf '%s\n' '//! What the sample builds.' '' '/// Three at once.' '///' \
            '/// Implements: TOR-CAPAG-005, TOR-CAPAG-006,' '/// TOR-CAPAG-007' 'pub(crate) fn f005() {}'
        for number in $(printf '%03d ' 1 2 3 4 8 $(seq 10 37) 46); do
            printf '%s\n' "/// Implements: TOR-CAPAG-$number" "fn f$number() {}"
        done
        printf '%s\n' '#[cfg(test)]' 'mod tests;'
    } >"$copy/src/trace.rs"
    {
        printf '%s\n' '/// Verifies: TOR-CAPAG-005 (holds), TOR-CAPAG-005 (fails), TOR-CAPAG-006 (holds),' \
            '/// TOR-CAPAG-006 (fails), TOR-CAPAG-007 (holds), TOR-CAPAG-007 (fails)' '///' \
            '/// More words.' '#[test]' '#[expect(' '    dead_code' ')]' 'fn t005() {}'
        for number in $(printf '%03d ' 1 2 3 4 8 $(seq 10 37) 46); do
            printf '%s\n' "/// Verifies: TOR-CAPAG-$number (holds)" '#[test]' "fn h$number() {}"
            case $number in
            013 | 025 | 029 | 030) ;;
            *) printf '%s\n' "/// Verifies: TOR-CAPAG-$number (fails)" '#[test]' "fn f$number() {}" ;;
            esac
        done
    } >"$copy/src/trace/tests.rs"
}
check_copy() {
    check RECORDER_CRATE="$copy" RECORDER_TREE="$tmp/tree.txt" RECORDER_DEV_TREE="$tmp/dev.txt" \
        RECORDER_WORKSPACE="$tmp/root.toml" --
}
# fails WHAT NEEDLE: the script fails on the copy with status 1, its output holding NEEDLE; the
# copy is fresh again after it.
fails() {
    check_copy
    if [ "$status" -eq 1 ] && [[ $out == *"$2"* ]]; then
        pass "fails: $1"
    else
        fail "$1: status $status, output: $out"
    fi
    fresh
}
# passes WHAT: the script passes on the copy, which is fresh again after it.
passes() {
    check_copy
    if [ "$status" -eq 0 ]; then pass "passes: $1"; else fail "$1: status $status, output: $out"; fi
    fresh
}
# edit FILE SED: changes FILE of the copy, or of $tmp, with the sed script SED.
edit() {
    sed "$2" "$1" >"$tmp/edited"
    cat "$tmp/edited" >"$1"
}
# code FILE TEXT: writes TEXT as a source file of the copy.
code() {
    mkdir -p "$(dirname "$copy/src/$1")"
    printf '%s\n' "$2" >"$copy/src/$1"
}
allow() { printf '%s\n' "$1" >>"$copy/allowed.txt"; }

# 1. the repository
check --
if [ "$status" -eq 0 ]; then pass "passes on the repository"; else fail "repository: $status, $out"; fi

# 2. each rule
fresh
passes "the sample unchanged"

edit "$copy/Cargo.toml" 's/^version = ".*"/version.workspace = true/'
fails "the version comes from the workspace" "no version of its own"

echo "memchr v2.8.0" >>"$tmp/tree.txt"
fails "a second crate in the tree" "memchr 2.8.0"
edit "$tmp/tree.txt" 's/^libc v.*/libc v0.2.1/'
fails "another version of libc" "libc 0.2.1"
edit "$tmp/tree.txt" '/^libc/d'
fails "a listed crate the tree lacks" "libc $libc"
: >"$tmp/tree.txt"
fails "an empty tree" "listed nothing"
echo "proptest v1.0.0" >>"$tmp/dev.txt"
fails "a dev-dependency not listed" "proptest"
edit "$tmp/dev.txt" '/^sha2/d'
fails "a listed dev-dependency the manifest lacks" "sha2"

code sys/x.rs 'fn f() { unsafe { libc::ioctl(1, 2) }; }'
fails "a libc function not listed" "libc ioctl is used and not in allowed.txt (src/sys/x.rs:1)"
allow "libc ioctl TOR-CAPAG-015 stamp filter"
fails "a listed libc function not used" "libc ioctl is in allowed.txt and not used"
code sysfs.rs 'fn f() { unsafe { libc::ioctl(1, 2) }; }'
allow "libc ioctl TOR-CAPAG-015 stamp filter"
fails "a libc call outside src/sys" "src/sysfs.rs:1: libc::ioctl is called outside src/sys"

for text in 'use libc::ioctl;' 'use libc::{ioctl, close};' 'use libc;' 'use ::libc::close;' \
    'use libc as c;' 'extern crate libc as c;' 'pub(crate) use libc::close;'; do
    code sys/x.rs "$text"
    fails "$text" "src/sys/x.rs:1: "
done
for text in 'extern "C" { fn getpid() -> i32; }' 'fn f() { asm!("nop"); }' \
    'const A: &str = r"\";' 'const A: &str = r#"libc"#;' '/* libc */' 'const A: &str = "open'; do
    code sys/x.rs "$text"
    fails "$text" "src/sys/x.rs:"
done

# A call is one with blanks or a line end before its parenthesis, a path one with blanks around `::`.
for text in 'libc::close (1);' 'libc::close	(1);' 'libc :: close(1);' 'libc:: close (1);'; do
    code sys/x.rs 'fn f() { unsafe { libc::close(1) }; }'
    code x.rs "$text"
    allow "libc close TOR-CAPAG-033 output file"
    fails "$text outside src/sys" "src/x.rs:1: libc::close is called outside src/sys"
done
code x.rs 'std :: fs::read("x");'
fails "blanks in a path of std" "std fs is used and not in allowed.txt (src/x.rs:1)"
for text in 'use std ::fs;' 'use::std::fs;'; do
    code x.rs "$text"
    fails "$text" "std fs is used"
done
for text in 'libc
::close(1);' 'libc::
close(1);' 'std
    ::fs::read("x");' 'std::
fs::read("x");' 'use::libc::close;' 'use::std as s;' 'asm !("nop");'; do
    code sys/x.rs "$text"
    fails "$text" "src/sys/x.rs:"
done
# A function that is named without a call can be called by another name.
for text in 'let f = libc::close;' 'call(libc::close, 1);' '(libc::close)(1);' 'libc::close
(1);' 'let f = libc::r#close;'; do
    code sys/x.rs 'fn f() { unsafe { libc::close(1) }; }'
    code x.rs "$text"
    allow "libc close TOR-CAPAG-033 output file"
    fails "$text" "is used and not in allowed.txt (src/x.rs:1)"
done
code sys/x.rs 'fn f(a: libc::pollfd) {}'
fails "a type of libc not listed" "type pollfd is used and not in allowed.txt (src/sys/x.rs:1)"
allow "type pollfd what poll waits for"
fails "a listed type of libc not used" "type pollfd is in allowed.txt and not used"
code sys/x.rs 'fn f() { unsafe { libc::close(1) }; let f = libc::close; }'
allow "libc close TOR-CAPAG-033 output file"
allow "type close a function given as a type"
fails "a function listed as a type too" "close stands as a function and as a type"

for module in fs net thread time; do
    code x.rs "use std::$module;"
    fails "std::$module not listed" "std $module is used and not in allowed.txt (src/x.rs:1)"
done
code x.rs 'fn f() { let _ = std::fs::read("x"); }'
fails "a std path in the code" "std fs is used"
code x.rs 'use core::time::Duration;'
fails "a path of core" "std time is used"
code x.rs 'use std::os::unix::fs::FileExt;'
fails "an extension of the system" "std fs is used"
edit "$copy/src/main.rs" 's/std::process::ExitCode/other::ExitCode/'
fails "a listed std module not used" "std process is in allowed.txt and not used"
for text in 'use std::{fs, io};' 'use std::*;' 'use std as s;' 'use std::os;' 'use std::os::unix;' \
    'use {std::fs, core::time};' 'use ::std::{fs};' 'use std::os::{unix, fd};' 'use std::os::unix::{fs, net};'; do
    code x.rs "$text"
    fails "$text" "src/x.rs:1: "
done

for key in too-many-lines-threshold cognitive-complexity-threshold too-many-arguments-threshold; do
    edit "$copy/clippy.toml" "s/^$key = .*/$key = 101/"
    fails "$key differs" "$key"
    edit "$copy/clippy.toml" "/^$key/d"
    fails "$key is missing" "$key"
done

for line in 'lib ioctl TOR-CAPAG-015 stamps' 'libc ioctl stamps' 'libc ioctl TOR-CAPAG-15 stamps' \
    'libc ioctl TOR-TXCAP-015 stamps' 'std fs TOR-CAPAG-006' 'crate libc TOR-CAPAG-001 calls' \
    'dev proptest' 'type pollfd' 'std os TOR-CAPAG-006 files'; do
    allow "$line"
    fails "the line '$line'" "is not of the form"
done
allow "dev sha2 again"
fails "a line given twice" "dev sha2 stands twice"

# 3. the release profile
for change in 's/^overflow-checks = true/overflow-checks = false/' '/^overflow-checks/d' \
    's/^\[profile.release.package.softes664-capture-agent\]/[profile.release.package.other]/'; do
    edit "$tmp/root.toml" "$change"
    fails "the root manifest after $change" "overflow-checks"
done
printf '%s\n' '[profile.release.package.other]' 'overflow-checks = false' '' |
    cat - "$tmp/root.toml" >"$tmp/edited"
cat "$tmp/edited" >"$tmp/root.toml"
passes "the overflow checks of another crate turned off"

# 4. what counts for nothing, and what is used and listed
cat >"$copy/src/x.rs" <<'RS'
// std::net and libc::fork() in a comment
/// std::net::TcpStream, see `libc::fork()`
const A: &str = "std::net \" libc::fork() // std::thread
    std::net";
const B: [char; 3] = ['"', '\'', '\\'];
struct Net<'a>(&'a str);
fn mystd() { my_std::net::f(); let _ = net::f(); let core = 1; }
#[cfg(test)]
#[expect(
    dead_code
)]
mod tests {
    use std::{net, thread};
    fn f() { unsafe { libc::fork() }; }
}
RS
passes "comments, strings and an inline test module"
code x.rs '#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod helper;'
code x/tests.rs 'use std::net;'
code x/tests/more.rs 'use std::net;'
code x/helper.rs 'use std::thread;'
passes "test modules in files of their own"
code x.rs '#[cfg(test)]
mod tests {
}
use std::net;'
fails "code after an inline test module" "std net is used"
code x.rs '#[cfg(test)]
use std::net;
mod tests;'
code x/tests.rs 'use std::thread;'
fails "a module after a test import is no test module" "std thread is used"
code sys/x.rs 'fn f() -> libc::c_int { unsafe { libc::ioctl(libc::AF_PACKET) } }
use std::os::fd::OwnedFd;'
allow "libc ioctl TOR-CAPAG-015,TOR-CAPAG-020 stamp filter and counters"
allow "type c_int the answer of a call"
passes "a listed function, with types and constants of libc"
code sys.rs 'fn f() { unsafe { libc::close(1) }; }'
allow "libc close TOR-CAPAG-033 output file"
passes "a listed call in src/sys.rs"
code sys/x.rs 'libc::close(1); libc::ioctl(1); f(libc::fork());'
allow "libc close TOR-CAPAG-033 output file"
allow "libc ioctl TOR-CAPAG-015 stamp filter"
fails "the third call of a line that begins with one" "libc fork is used and not in allowed.txt"

# 5. the trace
edit "$copy/src/trace.rs" '/Implements: TOR-CAPAG-012/d'
fails "a requirement no function names" "no function of the program names TOR-CAPAG-012 "
edit "$copy/src/trace.rs" 's/, TOR-CAPAG-006,/,/'
fails "a requirement left out of a list" "no function of the program names TOR-CAPAG-006 "
edit "$copy/src/trace/tests.rs" '/TOR-CAPAG-023 (holds)/d'
fails "a requirement without a test (holds)" "no test has the mark \`TOR-CAPAG-023 (holds)\`"
edit "$copy/src/trace/tests.rs" '/TOR-CAPAG-034 (fails)/d'
fails "a requirement without a test (fails)" "no test has the mark \`TOR-CAPAG-034 (fails)\`"
edit "$copy/src/trace/tests.rs" '/TOR-CAPAG-030 (holds)/d'
fails "one without a failing case and without a test (holds)" "TOR-CAPAG-030 (holds)"

edit "$copy/src/trace.rs" 's|^/// Implements: TOR-CAPAG-012|//! Implements: TOR-CAPAG-012|'
fails "a module comment is no mark" "no function of the program names TOR-CAPAG-012 "
edit "$copy/src/trace.rs" '/Implements: TOR-CAPAG-012/d'
printf '%s\n' '/// Implements: TOR-CAPAG-012' 'fn helper() {}' >>"$copy/src/trace/tests.rs"
fails "a function of the tests is none of the program" "no function of the program names TOR-CAPAG-012 "
edit "$copy/src/trace/tests.rs" 's|^fn f034|#[ignore = "needs a card"]\
fn f034|'
fails "a test that is ignored does not count" "TOR-CAPAG-034 (fails)"

code x.rs '/// Implements: TOR-CAPAG-012
struct S;'
fails "a mark on a structure" "src/x.rs:1: \`Implements:\` on something that is no function"
edit "$copy/src/trace/tests.rs" '/^#\[test\]$/d'
fails "a mark on a function that is no test" "on something that is no test"
for list in 'TOR-CAPAG-12 (holds)' 'TOR-CAPAG-012 (hold)' 'TOR-CAPAG-012' 'TOR-CAPAG-012 (holds) TOR-CAPAG-013 (holds)' \
    'TOR-TXCAP-012 (holds)' ''; do
    printf '%s\n' "/// Verifies: $list" '#[test]' 'fn more() {}' >>"$copy/src/trace/tests.rs"
    fails "the mark '$list'" "is not followed by its list"
done
code x.rs '/// Implements: TOR-CAPAG-012 (holds)
fn f() {}'
fails "a function with the mark of a test" "src/x.rs:1: \`Implements:\` is not followed by its list"
for number in 009 038; do
    code x.rs "/// Implements: TOR-CAPAG-$number
fn f() {}"
    fails "TOR-CAPAG-$number in the program" "src/x.rs:1: TOR-CAPAG-$number is no requirement built"
done
printf '%s\n' '/// Verifies: TOR-CAPAG-025 (fails)' '#[test]' 'fn more() {}' >>"$copy/src/trace/tests.rs"
fails "a failing case for one listed without" "TOR-CAPAG-025 is listed as one without a failing case"

edit "$copy/src/trace/tests.rs" '/TOR-CAPAG-034 (fails)/d'
mkdir -p "$copy/tests/group"
printf '%s\n' 'mod inner {' '    /// Verifies: TOR-CAPAG-034 (fails)' '    #[test]' '    fn t() {}' '}' \
    >"$copy/tests/group/main.rs"
passes "a test in the folder of the integration tests"
edit "$copy/src/trace/tests.rs" '/TOR-CAPAG-034 (fails)/d'
code x.rs '#[cfg(test)]
mod tests {
    /// Verifies: TOR-CAPAG-034 (fails)
    #[test]
    fn t() {}
}'
passes "a test in an inline module"

# 6. usage
check -- --bogus
if [ "$status" -eq 2 ]; then pass "an argument is a usage error"; else fail "argument: $status, $out"; fi

if [ "$failed" -ne 0 ]; then
    echo "test-recorder-check: FAILED" >&2
    exit 1
fi
echo "test-recorder-check: all passed"
