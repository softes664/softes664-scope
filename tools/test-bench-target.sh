#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Offline tests of the deploy scripts' target resolution (tools/bench-target.sh):
# SCOPE_BENCH wins, bench/bench.toml comes next (double- or single-quoted), a commented target is
# none, and neither gives an error that names both sources. The deploy scripts use it when no
# argument is given, refuse before any build or remote call when there is no target, and
# deploy-disk-full-check.sh builds and copies to the resolved target.
# Runs on copies of the scripts in a temp root with stand-ins for cargo, zig, cargo-zigbuild, ssh
# and scp that only log their arguments; no host is contacted.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

fake=$tmp/root
mkdir -p "$fake/tools" "$fake/bench" "$tmp/bin"
cp "$root/tools/bench-target.sh" "$root/tools/build-agent.sh" "$root/tools/deploy-agent.sh" \
    "$root/tools/deploy-disk-full-check.sh" "$fake/tools/"
unset SCOPE_BENCH SCOPE_AGENT_BIN

# Stand-ins: each logs "<tool> <args>"; cargo prints a target directory for `metadata`.
log=$tmp/calls.log
: >"$log"
for tool in ssh scp cargo zig cargo-zigbuild; do
    printf '#!/usr/bin/env bash\necho "%s $*" >>"%s"\n' "$tool" "$log" >"$tmp/bin/$tool"
done
printf '[ "$1" != metadata ] || echo %s\n' "'{\"target_directory\":\"$tmp/target\"}'" >>"$tmp/bin/cargo"
chmod +x "$tmp/bin/"*

# Runs a command with the stand-ins first on PATH; keeps $status and $out (stdout and stderr).
run() {
    : >"$log"
    set +e
    out=$(PATH=$tmp/bin:$PATH "$@" 2>&1)
    status=$?
    set -e
}
resolve() { run "$fake/tools/bench-target.sh"; }
# expect_target LABEL TARGET: the last resolve printed TARGET with status 0.
expect_target() {
    if [ "$status" -eq 0 ] && [ "$out" == "$2" ]; then pass "$1"; else fail "$1: status $status, $out"; fi
}
# expect_none LABEL: the last run found no target and made no build or remote call.
expect_none() {
    if [ "$status" -ne 0 ] && [[ $out == *SCOPE_BENCH* && $out == *bench/bench.toml* ]] &&
        [ ! -s "$log" ]; then
        pass "$1"
    else
        fail "$1: status $status, output: $out, calls: $(cat "$log")"
    fi
}

resolve
expect_none "no target: error names both sources"
echo '# nothing here' >"$fake/bench/bench.toml"
resolve
expect_none "file without a target line refused"
echo '# target = "x@y"' >"$fake/bench/bench.toml"
resolve
expect_none "commented target refused"

printf '# bench\ntarget = "file-user@file-host"\n' >"$fake/bench/bench.toml"
resolve
expect_target "file gives the target" file-user@file-host
printf "target = 'quoted-user@quoted-host'\n" >"$fake/bench/bench.toml"
resolve
expect_target "single-quoted target" quoted-user@quoted-host
printf '# bench\ntarget = "file-user@file-host"\n' >"$fake/bench/bench.toml"
SCOPE_BENCH=env-user@env-host resolve
expect_target "SCOPE_BENCH wins" env-user@env-host
SCOPE_BENCH= resolve
expect_target "empty SCOPE_BENCH ignored" file-user@file-host

# deploy-agent.sh with all files given, without an argument and with one
: >"$tmp/agent"
: >"$tmp/agent.toml"
deploy() {
    run env SCOPE_SSH="$tmp/bin/ssh" SCOPE_SCP="$tmp/bin/scp" SCOPE_AGENT_CONFIG="$tmp/agent.toml" \
        SCOPE_RECORDER_BIN="$tmp/agent" SCOPE_RECORDER_CONFIG="$tmp/agent" "$@" \
        "$fake/tools/deploy-agent.sh"
}
deploy SCOPE_AGENT_BIN="$tmp/agent" SCOPE_BENCH=env-user@env-host
if [ "$status" -eq 0 ] && grep -q '^ssh -o BatchMode=yes env-user@env-host ' "$log" &&
    ! grep -q 'file-host' "$log"; then
    pass "deploy-agent uses SCOPE_BENCH"
else
    fail "deploy-agent with SCOPE_BENCH: status $status, $out, calls: $(cat "$log")"
fi
run env SCOPE_SSH="$tmp/bin/ssh" SCOPE_SCP="$tmp/bin/scp" SCOPE_AGENT_CONFIG="$tmp/agent.toml" \
    SCOPE_RECORDER_BIN="$tmp/agent" SCOPE_RECORDER_CONFIG="$tmp/agent" \
    SCOPE_AGENT_BIN="$tmp/agent" "$fake/tools/deploy-agent.sh" arg-user@arg-host
if [ "$status" -eq 0 ] && grep -q '^ssh -o BatchMode=yes arg-user@arg-host ' "$log"; then
    pass "deploy-agent argument wins"
else
    fail "deploy-agent with an argument: status $status, $out, calls: $(cat "$log")"
fi

# no target: both deploy scripts refuse before any build (cargo is on PATH, no agent is given)
# or remote call
rm "$fake/bench/bench.toml"
deploy
expect_none "deploy-agent without a target refused before any build"
run "$fake/tools/deploy-disk-full-check.sh"
expect_none "deploy-disk-full-check without a target refused before any build"

# deploy-disk-full-check.sh builds the stand-in recorder and copies it to the resolved target
SCOPE_BENCH=env-user@env-host run "$fake/tools/deploy-disk-full-check.sh"
if [ "$status" -eq 0 ] && grep -q '^cargo zigbuild .*--example fake_recorder' "$log" &&
    grep -q '^ssh -o BatchMode=yes env-user@env-host ' "$log" &&
    grep -q "^scp -o BatchMode=yes $tmp/target/.*fake_recorder .* env-user@env-host:work/scope/test/" "$log"; then
    pass "deploy-disk-full-check builds and copies to SCOPE_BENCH"
else
    fail "deploy-disk-full-check: status $status, $out, calls: $(cat "$log")"
fi

if [ "$failed" -ne 0 ]; then
    echo "test-bench-target: FAILED" >&2
    exit 1
fi
echo "test-bench-target: all passed"
