#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Check that a release archive (tools/archive.sh) holds what it should.
#
# Usage: tools/check-archive.sh [--run] PLATFORM ARCHIVE
#   PLATFORM  macos-arm64, macos-x86_64, linux-x86_64 or linux-x86_64-musl
#   ARCHIVE   softes664-scope-<version>-PLATFORM.tar.gz
#   --run     also run the programs, on a machine that can
#
# It checks:
# - the files, no one missing and none too many, their modes, owner 0 without a name;
# - the sum of the archive in SHA256SUMS or SHA256SUMS-PLATFORM (its name on the release page)
#   beside it; without either it says that the sum was not checked;
# - the programs: static in the musl archive, for x86_64 in that of macos-x86_64, no home path;
# - in the musl archive, that the recorder's configuration file, the example of the agent's, the
#   systemd units and the script that installs the traffic sender are those of packaging/ in this
#   checkout;
# - with --run: the program names the archive's version; the analyzer and the recorder, without
#   arguments, name themselves and end with 2; the analyzer finds the missing frame of the sample
#   (tests/data/sample) on networks A and B and passes the comparison, and `info` shows the three
#   results; the traffic sender and the traffic generator name their versions; the agent accepts the
#   example of its configuration.
#
# What it does not reach: with --run the ports of the example are on no machine, and without a card
# `agent --check` looks neither at the recorder nor at its configuration file, so this shows only
# that the example is accepted. Nothing is recorded, sent or installed, and the viewer is not opened.
#
# Exit status: 0 as it should be, 1 not so (each fault on a line of its own), 2 usage.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
usage() {
    echo "usage: tools/check-archive.sh [--run] PLATFORM ARCHIVE" >&2
    exit 2
}
run=
if [ "${1-}" = --run ]; then
    run=1
    shift
fi
[ $# -eq 2 ] || usage
platform=$1
archive=$2
programs=(softes664-scope scope-analyze)
scripts=()
texts=(README.txt LICENSE NOTICE THIRD-PARTY-NOTICES.md THIRD-PARTY-LICENSES.html)
case $platform in
macos-arm64 | macos-x86_64 | linux-x86_64) ;;
linux-x86_64-musl)
    programs+=(softes664-capture-agent softes664-traffic-sender scope-traffic)
    scripts+=(install-traffic-sender.sh)
    texts+=(capture-recorder.conf agent.example.toml softes664-scope-agent.service
        softes664-traffic-sender.socket softes664-traffic-sender@.service)
    ;;
*)
    echo "check-archive: unknown platform $platform" >&2
    usage
    ;;
esac

failed=0
bad() {
    echo "check-archive: $*" >&2
    failed=1
}
finish() {
    [ "$failed" -eq 0 ] || exit 1
    echo "check-archive: ${archive##*/} is as it should be"
    exit 0
}

base=${archive##*/}
name=${base%.tar.gz}
version=${name#softes664-scope-}
version=${version%-"$platform"}
if [ ! -f "$archive" ] || [ "$base" != "softes664-scope-$version-$platform.tar.gz" ]; then
    bad "$archive is no file softes664-scope-<version>-$platform.tar.gz"
    finish
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# The sum
sums=
for f in SHA256SUMS "SHA256SUMS-$platform"; do
    if [ -z "$sums" ] && [ -f "$(dirname "$archive")/$f" ]; then sums=$(dirname "$archive")/$f; fi
done
if [ -z "$sums" ]; then
    echo "check-archive: no SHA256SUMS or SHA256SUMS-$platform beside $base: its sum was not checked"
else
    if command -v sha256sum >/dev/null 2>&1; then
        sum=$(sha256sum <"$archive")
    else
        sum=$(shasum -a 256 <"$archive")
    fi
    if ! grep -qxF "${sum%% *}  $base" "$sums"; then
        bad "the sum of $base is not the sum in ${sums##*/}"
    fi
fi

# The files
executables=("${programs[@]}" ${scripts[@]+"${scripts[@]}"})
printf '%s\n' "$name/" "${executables[@]/#/$name/}" "${texts[@]/#/$name/}" | LC_ALL=C sort >"$tmp/expected"
if ! tar -tzf "$archive" >"$tmp/listed"; then
    bad "$base cannot be read"
    finish
fi
LC_ALL=C sort -o "$tmp/listed" "$tmp/listed"
while read -r f; do bad "missing: ${f#"$name"/}"; done < <(LC_ALL=C comm -23 "$tmp/expected" "$tmp/listed")
while read -r f; do bad "not expected: ${f#"$name"/}"; done < <(LC_ALL=C comm -13 "$tmp/expected" "$tmp/listed")
# GNU tar lists OWNER/GROUP as one field, macOS tar as two; a name stands there in place of a number.
while read -r line; do bad "mode or owner: $line"; done < <(
    tar -tvzf "$archive" | awk -v executables=" ${executables[*]} " '
        {
            file = $NF
            sub(/.*\//, "", file)
            want = index(executables, " " file " ") ? "-rwxr-xr-x" : "-rw-r--r--"
            owner = ($2 == "0/0") || ($3 == "0" && $4 == "0")
            if (!owner || (file != "" && $1 != want)) print
        }'
)

mkdir "$tmp/unpacked"
tar -xzf "$archive" -C "$tmp/unpacked"
dir=$tmp/unpacked/$name

# The programs
for p in "${programs[@]}"; do
    [ -f "$dir/$p" ] || continue
    kind=$(file -b "$dir/$p")
    case $platform in
    linux-x86_64-musl)
        if [[ $kind != *static* || $kind == *"dynamically linked"* || $kind == *interpreter* ]]; then
            bad "$p is not static: $kind"
        fi
        ;;
    macos-x86_64) [[ $kind == *x86_64* ]] || bad "$p is not for x86_64: $kind" ;;
    esac
    if LC_ALL=C grep -aqE '/(Users|home)/[A-Za-z0-9]' "$dir/$p"; then bad "$p names a home path"; fi
done

# same FILE SOURCE: FILE of the archive is packaging/SOURCE.
same() {
    if [ -f "$dir/$1" ] && ! cmp -s "$dir/$1" "$root/packaging/$2"; then
        bad "$1 is not that of packaging/$2"
    fi
}
same capture-recorder.conf capture-recorder.conf
same agent.example.toml agent.toml
same softes664-scope-agent.service softes664-scope-agent.service
for file in softes664-traffic-sender.socket softes664-traffic-sender@.service install-traffic-sender.sh; do
    same "$file" "$file"
done

if [ -z "$run" ] || [ "$failed" -ne 0 ]; then finish; fi

# The programs run, in the unpacked folder.
cd "$dir"
# try ARG...: runs a program of the archive; its status and what it says.
try() {
    status=0
    out=$("./$@" 2>&1) || status=$?
}
try softes664-scope --version
if [ "$status" -ne 0 ] || [ "$out" != "softes664-scope $version" ]; then
    bad "softes664-scope --version: status $status, $out"
fi
number='[0-9]+\.[0-9]+\.[0-9]+'
try scope-analyze
if [ "$status" -ne 2 ] || ! [[ ${out%%$'\n'*} =~ ^tool\ $number$ ]]; then
    bad "scope-analyze without arguments: status $status, $out"
fi

# The sample: a recording of A and B in which one frame is missing on both. The result files are made
# beside a copy of it, where `info` looks for them; those that a viewer left beside the sample stay there.
sample=$tmp/sample/FS-04
mkdir "$tmp/sample"
cp "$root/tests/data/sample/FS-04"{-A.pcapng,-B.pcapng,.table.bin,.capture.json} "$tmp/sample/"
# judged NAME STATUS VERDICT ARG...: the analyzer's run on the sample with the result file NAME.
judged() {
    local result=$sample-$1.result.txt what="scope-analyze on the sample, $1" want=$2 verdict=$3
    shift 3
    try scope-analyze --table "$sample.table.bin" "$@" --result "$result"
    if [ "$status" -ne "$want" ] || [ "${out##*$'\n'}" != "$verdict" ]; then
        bad "$what: status $status, ${out##*$'\n'}"
    elif [ "$verdict" = FAIL ] && ! grep -q '^reason failure TIME-016 ' "$result"; then
        bad "$what: the result file does not name the missing frame (TIME-016)"
    fi
}
judged A 1 FAIL --capture "$sample-A.pcapng" --net A
judged B 1 FAIL --capture "$sample-B.pcapng" --net B
judged AB 0 PASS --capture-a "$sample-A.pcapng" --capture-b "$sample-B.pcapng"
try softes664-scope info "$sample-A.pcapng"
[ "$status" -eq 0 ] || bad "softes664-scope info: status $status, $out"
for line in "end system: FS-04" "result A: FAIL" "result B: FAIL" "result AB: PASS"; do
    [[ $'\n'$out == *$'\n'"$line"* ]] || bad "softes664-scope info on the sample does not say '$line'"
done

if [ "$platform" = linux-x86_64-musl ]; then
    try softes664-capture-agent
    if [ "$status" -ne 2 ] || [[ $out == *$'\n'* ]] || ! [[ $out =~ ^softes664-capture-agent\ $number:\  ]]; then
        bad "softes664-capture-agent without arguments: status $status, $out"
    fi
    try softes664-traffic-sender --version
    if [ "$status" -ne 0 ] || ! [[ $out =~ ^softes664-traffic-sender\ $number$ ]]; then
        bad "softes664-traffic-sender --version: status $status, $out"
    fi
    try scope-traffic --version
    if [ "$status" -ne 0 ] || ! [[ $out =~ ^scope-traffic\ $number$ ]]; then
        bad "scope-traffic --version: status $status, $out"
    fi
    try softes664-scope agent --check --config agent.example.toml \
        --recorder softes664-capture-agent --recorder-config capture-recorder.conf
    [ "$status" -eq 0 ] || bad "softes664-scope agent --check: status $status, $out"
fi
finish
