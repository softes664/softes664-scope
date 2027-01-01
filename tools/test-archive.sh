#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of tools/archive.sh and tools/check-archive.sh:
# 1. offline refusals of archive.sh, before any build: no arguments and an unknown target
#    (status 2), a non-empty OUT_DIR and a missing cargo-about (status 1);
# 2. offline, in a copy of the scripts with stand-ins for cargo, cargo-zigbuild, zig, cargo-about
#    and file, whose programs are small shell scripts: check-archive.sh accepts the archive of each
#    target, that of the capture machine with --run too, and refuses a broken one of each kind with
#    its own message;
# 3. when cargo-about is installed and this machine's own target is a release target
#    (aarch64-apple-darwin, x86_64-unknown-linux-gnu): one release build into a relative OUT_DIR,
#    which lands in the caller's directory; check-archive.sh --run accepts the archive.
# What it does not reach: the real programs of the other targets (the release workflow builds
# them), and part 3 where the toolchain or cargo-about is missing (it prints `skip`). cargo about
# may fetch licence data, so part 3 may need the network.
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
archive_sh=$root/tools/archive.sh

# 1. refusals
run "$archive_sh"
if [ "$status" -eq 2 ]; then pass "no arguments: usage error"; else fail "no arguments: status $status, $out"; fi
run "$archive_sh" sparc-unknown-none "$tmp/out-unknown"
if [ "$status" -eq 2 ] && [[ $out == *"unknown target"* ]] && [ ! -e "$tmp/out-unknown" ]; then
    pass "unknown target refused"
else
    fail "unknown target: status $status, $out"
fi
mkdir "$tmp/full" && : >"$tmp/full/keep"
run "$archive_sh" aarch64-apple-darwin "$tmp/full"
if [ "$status" -eq 1 ] && [[ $out == *"not empty"* ]]; then
    pass "non-empty OUT_DIR refused"
else
    fail "non-empty OUT_DIR: status $status, $out"
fi
run env PATH=/usr/bin:/bin "$archive_sh" aarch64-apple-darwin "$tmp/out-noabout"
if [ "$status" -eq 1 ] && [[ $out == *"cargo-about not found"* ]] && [ ! -e "$tmp/out-noabout" ]; then
    pass "missing cargo-about refused"
else
    fail "missing cargo-about: status $status, $out"
fi

# 2. stand-ins
repo=$tmp/repo
mkdir -p "$repo/tools" "$repo/tests/data" "$tmp/bin"
cp "$root"/tools/{archive.sh,check-archive.sh,build-agent.sh,archive-readme.txt,about.toml,about.hbs} "$repo/tools/"
cp "$root"/{LICENSE,NOTICE,THIRD-PARTY-NOTICES.md} "$repo/"
cp -R "$root/packaging" "$repo/"
cp -R "$root/tests/data/sample" "$repo/tests/data/"
# Builds shell scripts in place of the programs. Their second line is what the stand-in for `file`
# says of them; one built without remapped paths names a home path. They answer as the programs do on
# the arguments that check-archive.sh gives, and end with 64 on others.
cat >"$tmp/bin/cargo" <<'STANDIN'
#!/usr/bin/env bash
set -euo pipefail
command=$1
target= package=scope-analyze target_dir=target output=
while [ $# -gt 0 ]; do
    case $1 in
    --target) target=$2 ;;
    --target-dir) target_dir=$2 ;;
    -p) package=$2 ;;
    -o) output=$2 ;;
    esac
    shift
done
case $command in
pkgid) echo "path+file:///repo/crates/softes664-scope#9.8.7" ;;
metadata) echo "{\"target_directory\":\"$PWD/target\"}" ;;
about) echo "licences" >"$output" ;;
build | zigbuild)
    case $target in
    aarch64-apple-darwin) kind="Mach-O 64-bit executable arm64" ;;
    x86_64-apple-darwin) kind="Mach-O 64-bit executable x86_64" ;;
    x86_64-unknown-linux-gnu) kind="ELF 64-bit LSB pie executable, x86-64, dynamically linked" ;;
    x86_64-unknown-linux-musl) kind="ELF 64-bit LSB executable, x86-64, statically linked" ;;
    esac
    mkdir -p "$target_dir/$target/release"
    program=$target_dir/$target/release/$package
    printf '#!/bin/sh\n# file: %s\n' "$kind" >"$program"
    home=home # in parts, for the leak scan of this file
    [ -n "${CARGO_ENCODED_RUSTFLAGS-}" ] || echo "# /$home/someone/src/main.rs" >>"$program"
    case $package in
    softes664-scope)
        cat >>"$program" <<'PROGRAM'
case $* in
--version) echo "softes664-scope 9.8.7" ;;
"info "*/FS-04-A.pcapng)
    name=${2%-A.pcapng}
    [ -f "$2" ] && sed -n 's/^ *"end_system": "\(.*\)",$/end system: \1/p' "$name.capture.json"
    for run in A B AB; do
        [ ! -f "$name-$run.result.txt" ] || echo "result $run: $(tail -n 1 "$name-$run.result.txt")"
    done ;;
"agent --check --config agent.example.toml --recorder softes664-capture-agent --recorder-config capture-recorder.conf")
    [ -f agent.example.toml ] && [ -f softes664-capture-agent ] && [ -f capture-recorder.conf ] ;;
*) exit 64 ;;
esac
PROGRAM
        ;;
    scope-analyze)
        cat >>"$program" <<'PROGRAM'
echo "tool 0.1.0"
[ $# -ne 0 ] || { echo "ERROR no options"; exit 2; }
for result; do :; done
name=${result%/*}/FS-04
case $* in
"--table $name.table.bin --capture $name-A.pcapng --net A --result $name-A.result.txt") verdict=FAIL ;;
"--table $name.table.bin --capture $name-B.pcapng --net B --result $name-B.result.txt") verdict=FAIL ;;
"--table $name.table.bin --capture-a $name-A.pcapng --capture-b $name-B.pcapng --result $name-AB.result.txt") verdict=PASS ;;
*) exit 64 ;;
esac
[ $verdict = PASS ] || echo "reason failure TIME-016 TOR-TXCAP-149 entry 1 1 49" >"$result"
echo $verdict >>"$result"
echo $verdict
[ $verdict = PASS ]
PROGRAM
        ;;
    softes664-capture-agent)
        printf 'echo "softes664-capture-agent 0.1.0: refused: no options" >&2\nexit 2\n' >>"$program"
        ;;
    softes664-traffic-sender)
        printf '[ "$*" = --version ] || exit 64\necho "softes664-traffic-sender 0.1.0"\n' >>"$program"
        ;;
    scope-traffic) printf '[ "$*" = --version ] || exit 64\necho "scope-traffic 0.1.0"\n' >>"$program" ;;
    esac
    ;;
esac
STANDIN
cat >"$tmp/bin/file" <<'STANDIN'
#!/bin/sh
sed -n 's/^# file: //p' "$2"
STANDIN
printf '#!/bin/sh\n' >"$tmp/bin/zig"
cp "$tmp/bin/zig" "$tmp/bin/cargo-zigbuild"
cp "$tmp/bin/zig" "$tmp/bin/cargo-about"
chmod +x "$tmp/bin"/*

# check ARG...: the copy's check-archive.sh with the stand-ins.
check() { run env PATH="$tmp/bin:$PATH" "$repo/tools/check-archive.sh" "$@"; }
# accepted WHAT ARG...: check-archive.sh ARG... ends with 0.
accepted() {
    local what=$1
    shift
    check "$@"
    if [ "$status" -eq 0 ]; then pass "$what"; else fail "$what: status $status, $out"; fi
}
for leg in aarch64-apple-darwin:macos-arm64 x86_64-apple-darwin:macos-x86_64 \
    x86_64-unknown-linux-gnu:linux-x86_64 x86_64-unknown-linux-musl:linux-x86_64-musl; do
    platform=${leg#*:}
    run env PATH="$tmp/bin:$PATH" "$repo/tools/archive.sh" "${leg%:*}" "$tmp/built/$platform"
    [ "$status" -eq 0 ] || fail "archive.sh ${leg%:*}: status $status, $out"
    accepted "$platform: its archive is accepted" "$platform" "$tmp/built/$platform/softes664-scope-9.8.7-$platform.tar.gz"
done
musl=$tmp/built/linux-x86_64-musl/softes664-scope-9.8.7-linux-x86_64-musl.tar.gz
accepted "linux-x86_64-musl: --run passes" --run linux-x86_64-musl "$musl"

if tar --version | grep -q "GNU tar"; then
    owner_flags=(--owner=0 --group=0 --numeric-owner)
else
    owner_flags=(--uid 0 --gid 0 --numeric-owner)
fi
# altered PLATFORM EDIT [TAR-FLAG...]: packs the archive of PLATFORM again as $archive, with a right sum,
# after the shell text EDIT has run in its folder; owner 0 unless TAR-FLAGs say otherwise.
altered() {
    local name=softes664-scope-9.8.7-$1 built=$tmp/built/$1 edit=$2 flags=("${owner_flags[@]}")
    shift 2
    [ $# -eq 0 ] || flags=("$@")
    rm -rf "$tmp/altered"
    mkdir "$tmp/altered"
    archive=$tmp/altered/$name.tar.gz
    tar -xzf "$built/$name.tar.gz" -C "$tmp/altered"
    (cd "$tmp/altered/$name" && eval "$edit")
    COPYFILE_DISABLE=1 tar "${flags[@]}" -C "$tmp/altered" -czf "$archive" "$name"
    (cd "$tmp/altered" && shasum -a 256 "$name.tar.gz" >SHA256SUMS)
}
# refused WHAT MESSAGE ARG...: check-archive.sh ARG... ends with 1 and says MESSAGE.
refused() {
    local what=$1 message=$2
    shift 2
    check "$@"
    if [ "$status" -eq 1 ] && [[ $out == *"$message"* ]]; then
        pass "$what is refused: $message"
    else
        fail "$what: expected '$message', got status $status, $out"
    fi
}
m=linux-x86_64-musl
altered $m :
accepted "packed again without a change it is accepted" --run $m "$archive"
rm "$tmp/altered/SHA256SUMS"
check $m "$archive"
if [ "$status" -eq 0 ] && [[ $out == *"sum was not checked"* ]]; then
    pass "without a file of sums it says so"
else
    fail "without a file of sums: status $status, $out"
fi
(cd "$tmp/altered" && shasum -a 256 ./*.tar.gz | sed 's,\./,,' >"SHA256SUMS-$m")
accepted "the sum under its name on the release page" $m "$archive"
echo "$(printf '0%.0s' {1..64})  ${archive##*/}" >"$tmp/altered/SHA256SUMS-$m"
refused "a damaged sum" "is not the sum in SHA256SUMS-$m" $m "$archive"

altered $m "rm capture-recorder.conf"
refused "a missing file" "missing: capture-recorder.conf" $m "$archive"
altered $m "rm install-traffic-sender.sh"
refused "a program without its install script" "missing: install-traffic-sender.sh" $m "$archive"
altered $m "rm scope-traffic"
refused "an archive without the traffic generator" "missing: scope-traffic" $m "$archive"
altered linux-x86_64 "cp scope-analyze softes664-capture-agent"
refused "a file too many" "not expected: softes664-capture-agent" linux-x86_64 "$archive"
altered $m "chmod 644 scope-analyze"
refused "a wrong mode" "mode or owner: -rw-r--r--" $m "$archive"
altered $m "chmod 644 install-traffic-sender.sh"
refused "a script that cannot be started" "mode or owner: -rw-r--r--" $m "$archive"
if [ "$(id -u)" -eq 0 ]; then
    echo "skip: another owner (the tests run as root)"
else
    altered $m : --numeric-owner
    refused "another owner" "mode or owner: -rw" $m "$archive"
fi
altered $m "sed -i.old 's/statically linked/dynamically linked/' softes664-capture-agent; rm ./*.old"
refused "a program that is not static" "softes664-capture-agent is not static" $m "$archive"
altered macos-x86_64 "sed -i.old 's/x86_64/arm64/' scope-analyze; rm ./*.old"
refused "a program for another processor" "scope-analyze is not for x86_64" macos-x86_64 "$archive"
home=Users # in parts, for the leak scan of this file
altered macos-arm64 "echo '# /$home/someone/src/main.rs' >>scope-analyze"
refused "a home path" "scope-analyze names a home path" macos-arm64 "$archive"
altered $m "echo card=8086:0000 >>capture-recorder.conf"
refused "another capture-recorder.conf" "capture-recorder.conf is not that of packaging/capture-recorder.conf" $m "$archive"
altered $m "echo NoNewPrivileges=no >>softes664-traffic-sender@.service"
refused "another unit" "softes664-traffic-sender@.service is not that of packaging/" $m "$archive"
check sparc "$archive"
if [ "$status" -eq 2 ] && [[ $out == *"unknown platform"* ]]; then
    pass "unknown platform: usage error"
else
    fail "unknown platform: status $status, $out"
fi

# What --run finds: the static programs run nowhere but on Linux, so this is tried with scripts.
altered $m "sed -i.old 's/exit 2/exit 0/' softes664-capture-agent; rm ./*.old"
refused "a recorder that ends with 0" "softes664-capture-agent without arguments: status 0" --run $m "$archive"
altered $m "sed -i.old 's/exit 2/exit 0/' scope-analyze; rm ./*.old"
refused "an analyzer that ends with 0" "scope-analyze without arguments: status 0" --run $m "$archive"
altered $m "sed -i.old 's/exit 64/exit 1/; s/--version/--other/' softes664-traffic-sender; rm ./*.old"
refused "a sender without a version" "softes664-traffic-sender --version: status 1" --run $m "$archive"
altered $m "sed -i.old 's/exit 64/exit 1/; s/--version/--other/' scope-traffic; rm ./*.old"
refused "a generator without a version" "scope-traffic --version: status 1" --run $m "$archive"
altered $m "sed -i.old '/--net A/s/FAIL/PASS/' scope-analyze; rm ./*.old"
refused "an analyzer that passes network A" "scope-analyze on the sample, A: status 0, PASS" --run $m "$archive"
altered $m "sed -i.old '/--net B/s/FAIL/PASS/' scope-analyze; rm ./*.old"
refused "an analyzer that passes network B" "scope-analyze on the sample, B: status 0, PASS" --run $m "$archive"
altered $m "sed -i.old '/--capture-a/s/PASS/FAIL/' scope-analyze; rm ./*.old"
refused "an analyzer that fails the comparison" "scope-analyze on the sample, AB: status 1, FAIL" --run $m "$archive"
altered $m "sed -i.old 's/TIME-016/TIME-013/' scope-analyze; rm ./*.old"
refused "an analyzer that misses the missing frame" "does not name the missing frame" --run $m "$archive"
altered $m "sed -i.old 's/end system:/host:/' softes664-scope; rm ./*.old"
refused "a program that does not read the note" "does not say 'end system: FS-04'" --run $m "$archive"
altered $m "sed -i.old 's/9.8.7/9.8.6/' softes664-scope; rm ./*.old"
refused "another version" "softes664-scope --version: status 0, softes664-scope 9.8.6" --run $m "$archive"
altered $m "sed -i.old 's/\"agent --check/\"agent --other/' softes664-scope; rm ./*.old"
refused "a refused example" "softes664-scope agent --check: status 64" --run $m "$archive"

# 3. a native build
host=$(rustc -vV 2>/dev/null | sed -n 's/^host: //p') || true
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
    (cd "$tmp/caller" && "$archive_sh" "$host" dist >"$tmp/archive.out" 2>"$tmp/archive.err")
    status=$?
    set -e
    tarball=$tmp/caller/dist/$name.tar.gz
    if [ "$status" -eq 0 ] && [ -f "$tarball" ] && [ "$(cat "$tmp/archive.out")" = "$tarball" ]; then
        pass "archive $name.tar.gz in the caller's relative OUT_DIR"
        run "$root/tools/check-archive.sh" --run "$platform" "$tarball"
        if [ "$status" -eq 0 ] && [[ $out != *"not checked"* ]]; then
            pass "check-archive.sh --run accepts it"
        else
            fail "check-archive.sh --run: status $status, $out"
        fi
    else
        fail "native archive: status $status, $(tail -n 20 "$tmp/archive.err"), out: $(cat "$tmp/archive.out")"
    fi
fi

if [ "$failed" -ne 0 ]; then
    echo "test-archive: FAILED" >&2
    exit 1
fi
echo "test-archive: all passed"
