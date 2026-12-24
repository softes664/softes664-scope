#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of tools/archive.sh:
# 1. offline refusals, before any build: no arguments and an unknown target (status 2), a
#    non-empty OUT_DIR and a missing cargo-about (status 1);
# 2. when cargo-about is installed and this machine's own target is a release target
#    (aarch64-apple-darwin, x86_64-unknown-linux-gnu): one release build into a relative OUT_DIR,
#    which lands in the caller's directory; the archive is named by the workspace version and
#    platform, holds exactly the expected files with their modes and owner 0, its SHA256SUMS
#    verifies, the binary names no home path and runs `--version` and `info` on a sample capture.
# What it does not reach: the other targets (the release workflow builds them), and part 2 where
# the toolchain or cargo-about is missing (it prints `skip`). cargo about may fetch licence data,
# so part 2 may need the network.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

run() {
    set +e
    out=$("$@" 2>&1)
    status=$?
    set -e
}
archive=$root/tools/archive.sh

# 1. refusals
run "$archive"
if [ "$status" -eq 2 ]; then pass "no arguments: usage error"; else fail "no arguments: status $status, $out"; fi
run "$archive" sparc-unknown-none "$tmp/out-unknown"
if [ "$status" -eq 2 ] && [[ $out == *"unknown target"* ]] && [ ! -e "$tmp/out-unknown" ]; then
    pass "unknown target refused"
else
    fail "unknown target: status $status, $out"
fi
mkdir "$tmp/full" && : >"$tmp/full/keep"
run "$archive" aarch64-apple-darwin "$tmp/full"
if [ "$status" -eq 1 ] && [[ $out == *"not empty"* ]]; then
    pass "non-empty OUT_DIR refused"
else
    fail "non-empty OUT_DIR: status $status, $out"
fi
run env PATH=/usr/bin:/bin "$archive" aarch64-apple-darwin "$tmp/out-noabout"
if [ "$status" -eq 1 ] && [[ $out == *"cargo-about not found"* ]] && [ ! -e "$tmp/out-noabout" ]; then
    pass "missing cargo-about refused"
else
    fail "missing cargo-about: status $status, $out"
fi

# 2. a native build
host=$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')
case $host in
aarch64-apple-darwin) platform=macos-arm64 ;;
x86_64-unknown-linux-gnu) platform=linux-x86_64 ;;
*) platform= ;;
esac
if [ -z "$platform" ] || ! command -v cargo-about >/dev/null 2>&1; then
    echo "skip: native archive (host '${host:-none}' is no release target, or cargo-about is missing)"
else
    version=$(awk -F'"' '/^\[/ { p = ($0 == "[workspace.package]") } p && /^version *=/ { print $2; exit }' \
        "$root/Cargo.toml")
    name=softes664-scope-$version-$platform
    mkdir "$tmp/caller"
    set +e
    (cd "$tmp/caller" && "$archive" "$host" dist >"$tmp/archive.out" 2>"$tmp/archive.err")
    status=$?
    set -e
    tarball=$tmp/caller/dist/$name.tar.gz
    if [ "$status" -eq 0 ] && [ -f "$tarball" ] && [ "$(cat "$tmp/archive.out")" = "$tarball" ]; then
        pass "archive $name.tar.gz in the caller's relative OUT_DIR"
    else
        fail "native archive: status $status, $(tail -n 20 "$tmp/archive.err"), out: $(cat "$tmp/archive.out")"
    fi
    if [ -f "$tarball" ]; then
        if (cd "$tmp/caller/dist" && shasum -a 256 -c SHA256SUMS >/dev/null); then
            pass "SHA256SUMS verifies"
        else
            fail "SHA256SUMS does not verify"
        fi
        listing=$(tar -tzf "$tarball" | LC_ALL=C sort)
        expected=$(printf '%s/\n' "$name"
            for f in LICENSE NOTICE README.txt THIRD-PARTY-LICENSES.html THIRD-PARTY-NOTICES.md softes664-scope; do
                echo "$name/$f"
            done | LC_ALL=C sort)
        if [ "$listing" = "$expected" ]; then pass "the expected files, nothing else"; else fail "files: $listing"; fi
        verbose=$(tar --numeric-owner -tvzf "$tarball")
        bad=$(printf '%s\n' "$verbose" | awk '
            $NF ~ /\/$/ { next }
            {
                mode = $1
                want = ($NF ~ /\/softes664-scope$/) ? "-rwxr-xr-x" : "-rw-r--r--"
                owner = ($2 == "0/0") || ($3 == "0" && $4 == "0")
                if (mode != want || !owner) print
            }')
        if [ -z "$bad" ]; then pass "modes 755/644, owner 0"; else fail "modes or owner: $bad"; fi
        user=$(id -un)
        if [[ $verbose != *"$user"* ]]; then pass "no local user name"; else fail "the archive names the local user"; fi
        mkdir "$tmp/unpacked"
        tar -xzf "$tarball" -C "$tmp/unpacked"
        bin=$tmp/unpacked/$name/softes664-scope
        if strings -a "$bin" | grep -E '/(Users|home)/[A-Za-z0-9]' >/dev/null; then
            fail "the binary names a home path"
        else
            pass "the binary names no home path"
        fi
        if "$bin" --version >/dev/null && "$bin" info "$root/tests/data/sabre_tx100.scope.pcapng" >/dev/null; then
            pass "the packed binary runs --version and info"
        else
            fail "the packed binary does not run"
        fi
    fi
fi

if [ "$failed" -ne 0 ]; then
    echo "test-archive: FAILED" >&2
    exit 1
fi
echo "test-archive: all passed"
