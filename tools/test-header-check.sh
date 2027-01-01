#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of tools/header-check.sh on fixture trees in a temp dir:
# 1. a tree whose files carry the header in each type's comment syntax (after a shebang in a
#    script, with LF or CRLF line ends) passes, with exempt files (LICENSE, a PNG, JSON, a Cargo.lock
#    at the root and in a folder, the recorder's configuration file) that carry none;
# 2. each of these fails with status 1, naming the file: each line missing in turn, the lines in
#    the wrong order, the old one-line form (the licence line alone), the header below other text,
#    the header above a shebang, another type's comment syntax, a file type with no rule, an empty
#    file; a file below a directory whose name holds a newline; a bad file with an unusable
#    temporary directory;
# 3. no argument, a path that is no directory and an empty tree are usage errors, status 2.
# Every case builds its own tree. Runs offline.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
check=$root/tools/header-check.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

l1="SPDX-FileCopyrightText: 2026 Konstantin Tarandevich"
l2="SPDX-License-Identifier: Apache-2.0"
l3="softes664-scope: capture and visualization tool of softes664"
# hdr OPEN [CLOSE]: the three header lines in one comment syntax.
hdr() { printf '%s\n' "$1$l1${2-}" "$1$l2${2-}" "$1$l3${2-}"; }

# Runs the check on a tree, keeping its status and output (stdout and stderr).
run() {
    set +e
    out=$("$check" "$@" 2>&1)
    status=$?
    set -e
}

# good DIR: a tree where every file carries the header or is exempt.
good() {
    mkdir -p "$1/src" "$1/tools" "$1/docs" "$1/assets" "$1/packaging" \
        "$1/crates/scope-analyze/dictionary"
    { hdr '// '; echo '//! A module.'; } >"$1/src/lib.rs"
    { hdr '// '; echo '/* A header. */'; } >"$1/tools/x.h"
    { echo '#!/usr/bin/env bash'; hdr '# '; echo 'set -eu'; } >"$1/tools/run.sh"
    { echo '#!/usr/bin/env bash'; hdr '# '; echo 'set -eu'; } | sed 's/$/\r/' >"$1/tools/crlf.sh"
    { hdr '// '; echo '//! CRLF.'; } | sed 's/$/\r/' >"$1/src/crlf.rs"
    { hdr '# '; echo '[package]'; } >"$1/Cargo.toml"
    { hdr '# '; echo 'on: push'; } >"$1/release.yml"
    { hdr '# '; echo '/target'; } >"$1/.gitignore"
    { hdr '# '; echo '[Service]'; } >"$1/agent.service"
    { hdr '# '; echo '[Socket]'; } >"$1/sender.socket"
    { hdr '<!-- ' ' -->'; echo '# Guide'; } >"$1/docs/guide.md"
    { hdr '<!-- ' ' -->'; echo '<svg/>'; } >"$1/assets/icon.svg"
    { hdr '{{!-- ' ' --}}'; echo '<!DOCTYPE html>'; } >"$1/tools/about.hbs"
    echo 'Apache License' >"$1/LICENSE"
    printf '\x89PNG\r\n' >"$1/assets/icon.png"
    echo '{}' >"$1/data.json"
    echo 'version = 4' | tee "$1/Cargo.lock" >"$1/tools/Cargo.lock"
    echo 'card=8086:1521 mode=adapter' >"$1/packaging/capture-recorder.conf"
    for f in reasons words fields; do
        printf 'form/1 version=1\n' >"$1/crates/scope-analyze/dictionary/$f.tsv"
    done
}

# 1. the positive case
good "$tmp/good"
run "$tmp/good"
if [ "$status" -eq 0 ]; then
    pass "a tree with every header in place passes"
else
    fail "good tree: status $status, output: $out"
fi

# 2. the negative cases: bad NAME FILE, with the file's content on stdin; FILE goes into a good
# tree of its own, which must then fail naming FILE and nothing else.
bad() {
    local d=$tmp/bad-$1
    good "$d"
    mkdir -p "$(dirname "$d/$2")"
    cat >"$d/$2"
    run "$d"
    local named
    named=$(grep -v '^header: FAILED' <<<"$out" | grep -c '^header: ' || true)
    if [ "$status" -eq 1 ] && [[ $out == *"header: $2"* ]] && [ "$named" -eq 1 ]; then
        pass "$1 fails, naming $2"
    else
        fail "$1: status $status, output: $out"
    fi
}

# Process substitution, not a pipe: bad must run in this shell to record a failure.
bad missing-line-1 src/lib.rs < <(echo "// $l2"; echo "// $l3"; echo '//! A module.')
bad missing-line-2 src/lib.rs < <(echo "// $l1"; echo "// $l3"; echo '//! A module.')
bad missing-line-3 src/lib.rs < <(echo "// $l1"; echo "// $l2"; echo '//! A module.')
bad wrong-order src/lib.rs < <(echo "// $l2"; echo "// $l1"; echo "// $l3")
bad wrong-order-2-3 src/lib.rs < <(echo "// $l1"; echo "// $l3"; echo "// $l2")
bad newline-in-path $'skip.json\nsrc/lib.rs' < <(echo '//! No header.')
bad one-line-form src/lib.rs < <(echo "// $l2"; echo '//! A module.')
bad not-at-top src/lib.rs < <(echo '//! A module.'; hdr '// ')
bad above-shebang tools/run.sh < <(hdr '# '; echo '#!/usr/bin/env bash')
bad wrong-syntax src/main.rs < <(hdr '# '; echo 'fn main() {}')
bad no-rule docs/other.html < <(hdr '<!-- ' ' -->'; echo '# Guide')
bad other-conf packaging/other.conf < <(hdr '# '; echo 'card=8086:1521 mode=adapter')
bad empty-file Cargo.toml </dev/null
bad service-without-header agent.service < <(echo '[Service]')
bad other-tsv crates/scope-analyze/dictionary/other.tsv < <(printf 'form/1 version=1\n')
bad tsv-elsewhere docs/reasons.tsv < <(printf 'form/1 version=1\n')

# The check makes no temporary file, so an unusable temporary directory cannot hide a bad file.
d=$tmp/bad-tmpdir
good "$d"
echo '//! No header.' >"$d/src/main.rs"
set +e
out=$(TMPDIR=$tmp/no-such-dir "$check" "$d" 2>&1)
status=$?
set -e
if [ "$status" -eq 1 ] && [[ $out == *"header: src/main.rs"* ]]; then
    pass "a bad file fails with an unusable temporary directory"
else
    fail "unusable temporary directory: status $status, output: $out"
fi

# 3. usage
run
[ "$status" -eq 2 ] && pass "no argument is a usage error" || fail "no argument: status $status"
run "$tmp/good/LICENSE"
[ "$status" -eq 2 ] && pass "a file argument is a usage error" || fail "file argument: status $status"
mkdir "$tmp/empty"
run "$tmp/empty"
[ "$status" -eq 2 ] && pass "an empty tree is an error" || fail "empty tree: status $status"

if [ "$failed" -ne 0 ]; then
    echo "test-header-check: FAILED" >&2
    exit 1
fi
echo "test-header-check: all passed"
