#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Offline tests of tools/build-agent.sh and tools/deploy-agent.sh:
# 1. the built binary is static;
# 2. build-agent.sh without zig on PATH prints the install hint and exits 1;
# 3. deploy-agent.sh against a fake capture machine (fake ssh, scp and sudo; the remote command run
#    by sh and, when installed, by fish): it copies the binary and the agent's configuration to a
#    folder of its own, then inside `reserve --all` of the installed program moves them to the
#    staging folder, installs both, restarts the service, and prints the --version the PATH finds,
#    all with BatchMode; --force does the same without the reservation; a refused reservation (125)
#    fails the deploy with nothing installed; an installed program without `reserve` (2) gets the
#    --force hint; the reservation goes to the socket that the configuration names; two
#    overlapping deploys install each its own files; a
#    missing binary or a failed copy stops it before anything is installed; a missing configuration
#    stops it before any remote call.
# No host is contacted; the configuration is a synthetic one in the temp dir.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

# 1. static binary
binary=$("$root/tools/build-agent.sh")
info=$(file "$binary")
if [[ $info == *static* && $info != *"dynamically linked"* && $info != *interpreter* ]]; then
    pass "static binary ($info)"
else
    fail "binary is not static: $info"
fi

# 2. no zig on PATH
stripped=
IFS=: read -ra dirs <<<"$PATH"
for d in "${dirs[@]}"; do
    [ -x "$d/zig" ] && continue
    stripped=${stripped:+$stripped:}$d
done
set +e
out=$(PATH=$stripped "$root/tools/build-agent.sh" 2>&1)
status=$?
set -e
if [ "$status" -eq 1 ] && [[ $out == *"brew install zig"* ]]; then
    pass "missing zig: install hint, exit 1"
else
    fail "missing zig: status $status, output: $out"
fi

# Stand-ins that only log their calls, for the deploys that stop before the remote steps
log=$tmp/calls.log
for tool in ssh scp; do
    cat >"$tmp/fake-$tool" <<FAKE
#!/usr/bin/env bash
echo "$tool \$*" >>"$log"
FAKE
    chmod +x "$tmp/fake-$tool"
done
config=$tmp/agent.toml
printf '[[port]]\nname = "cap0"\nend_system = "es-1"\nnetwork = "A"\n' >"$config"
export SCOPE_AGENT_CONFIG=$config

# 3. deploy against a fake capture machine. The fake ssh logs its call and runs the remote command
#    in a shell (sh, or FAKE_SHELL) in a fake home, with /usr/local/bin and /etc/softes664-scope
#    moved into a fake root; the fake scp copies there. A fake sudo and the installed program (a
#    fake `reserve` that runs COMMAND, or refuses with 125 when FAKE_BUSY is set, or exits 2 as an
#    older program does when FAKE_OLD is set) log what they do
#    in FAKE_EVENTS; so does the new program's --version. FAKE_OVERLAP names a script that the
#    fake ssh runs before the first remote command with sudo in it: a second deploy meanwhile.
export FAKE_LOG=$log FAKE_HOME=$tmp/remote FAKE_ROOT=$tmp/froot FAKE_EVENTS=$tmp/events.log
fbin=$tmp/fbin
mkdir -p "$fbin"
cat >"$tmp/fake-ssh-run" <<'FAKE'
#!/usr/bin/env bash
echo "ssh $*" >>"$FAKE_LOG"
cmd=${*:4}
if [ -n "${FAKE_OVERLAP:-}" ] && [[ $cmd == *sudo* ]]; then
    overlap=$FAKE_OVERLAP
    FAKE_OVERLAP= "$overlap" >/dev/null 2>&1
fi
cmd=${cmd//\/usr\/local\/bin\//$FAKE_ROOT/usr/local/bin/}
cmd=${cmd//\/etc\/softes664-scope\//$FAKE_ROOT/etc/softes664-scope/}
cd "$FAKE_HOME" && PATH="$FAKE_BIN:$FAKE_ROOT/usr/local/bin:$PATH" exec "${FAKE_SHELL:-sh}" -c "$cmd"
FAKE
cat >"$tmp/fake-scp-run" <<'FAKE'
#!/usr/bin/env bash
echo "scp $*" >>"$FAKE_LOG"
cp "$3" "$FAKE_HOME/${4#*:}"
FAKE
cat >"$fbin/sudo" <<'FAKE'
#!/usr/bin/env bash
[ "$1" = -n ] || { echo "sudo without -n: $*" >>"$FAKE_EVENTS"; exit 1; }
shift
case $1 in
    install)
        echo "install $3 $(grep -m1 -o 'mark-[A-Za-z]*' "$4") ${5#"$FAKE_ROOT"}" >>"$FAKE_EVENTS"
        exec install -m "$3" "$4" "$5"
        ;;
    systemctl) echo "systemctl $2 $3" >>"$FAKE_EVENTS" ;;
    *) echo "sudo $*" >>"$FAKE_EVENTS"; exit 1 ;;
esac
FAKE
# The installed program: `reserve` runs COMMAND or refuses, `--version` names the build; a line
# mark-NAME tells the builds apart.
cat >"$tmp/program" <<'FAKE'
#!/usr/bin/env bash
# mark-NAME
if [ "$1" = --version ]; then
    echo "version NAME" >>"$FAKE_EVENTS"
    echo "softes664-scope NAME"
    exit 0
fi
[ "$1" = reserve ] && [ -z "${FAKE_OLD:-}" ] || { echo "NAME $*" >>"$FAKE_EVENTS"; exit 2; }
shift
args=()
while [ $# -gt 0 ] && [ "$1" != -- ]; do args+=("$1"); shift; done
shift
# The count tells a word-split --why apart.
echo "reserve ${#args[@]}: ${args[*]}" >>"$FAKE_EVENTS"
if [ -n "${FAKE_BUSY:-}" ]; then
    echo "softes664-scope reserve: es-1 is reserved by tester: busy" >&2
    exit 125
fi
SCOPE_RESERVATION=r-1 "$@"
status=$?
echo "release $status" >>"$FAKE_EVENTS"
exit "$status"
FAKE
export FAKE_BIN=$fbin
sed 's/NAME/old/' "$tmp/program" >"$tmp/old-program"
for letter in A B; do
    sed "s/mark-NAME/mark-bin$letter/; s/NAME/NEW-$letter/" "$tmp/program" >"$tmp/new-$letter"
    printf '# mark-conf%s\n[[port]]\nname = "cap0"\nend_system = "es-1"\nnetwork = "A"\n' \
        "$letter" >"$tmp/conf-$letter"
done
chmod +x "$tmp/fake-ssh-run" "$tmp/fake-scp-run" "$fbin/sudo" "$tmp/old-program" "$tmp/new-"*
# fresh: an empty fake machine with the old program installed, and empty logs.
fresh() {
    rm -rf "$FAKE_HOME" "$FAKE_ROOT"
    mkdir -p "$FAKE_HOME" "$FAKE_ROOT/usr/local/bin" "$FAKE_ROOT/etc/softes664-scope"
    cp "$tmp/old-program" "$FAKE_ROOT/usr/local/bin/softes664-scope"
    : >"$log"
    : >"$FAKE_EVENTS"
}
# deploy_new LETTER [ARGS]: deploys new-LETTER and conf-LETTER; keeps $status and $out.
deploy_new() {
    local letter=$1
    shift
    set +e
    out=$(SCOPE_SSH=$tmp/fake-ssh-run SCOPE_SCP=$tmp/fake-scp-run SCOPE_AGENT_BIN=$tmp/new-$letter \
        SCOPE_AGENT_CONFIG=$tmp/conf-$letter "$root/tools/deploy-agent.sh" "$@" user@host 2>&1)
    status=$?
    set -e
}
# installs LETTER: the events of one deploy of new-LETTER inside a reservation, after its start.
installs() {
    echo "install 755 mark-bin$1 /usr/local/bin/softes664-scope
install 644 mark-conf$1 /etc/softes664-scope/agent.toml
systemctl restart softes664-scope-agent"
}
reserved() {
    echo "reserve 5: --all --who deploy --why new agent version
$(installs "$1")
release 0
version NEW-$1"
}
# staged LETTER: the staging folder holds new-LETTER's pair, and no folder of a deploy is left.
staged() {
    local stage=$FAKE_HOME/work/scope
    cmp -s "$stage/staging/softes664-scope" "$tmp/new-$1" &&
        cmp -s "$stage/staging/agent.toml" "$tmp/conf-$1" &&
        [ -z "$(find "$stage" -name 'staging.*')" ]
}

# 3a. a good deploy, in sh and (when installed) in fish: three calls with BatchMode, the files in
# a folder of this deploy alone, then the reservation of every End System around the move to
# staging, the two installs and the restart, then --version of the program the PATH finds; the
# program is installed for every user (mode 755); the script says the lost reservation is expected
shells=(sh)
command -v fish >/dev/null && shells+=(fish)
for shell in "${shells[@]}"; do
    fresh
    FAKE_SHELL=$shell deploy_new A
    stage=work/scope/staging.R
    expected="ssh -o BatchMode=yes user@host mkdir -p work/scope && mkdir $stage
scp -o BatchMode=yes $tmp/new-A user@host:$stage/softes664-scope
scp -o BatchMode=yes $tmp/conf-A user@host:$stage/agent.toml"
    calls=$(sed -E 's/staging\.[0-9a-f]{8}/staging.R/g' "$log" | head -n 3)
    mode=$(find "$FAKE_ROOT/usr/local/bin/softes664-scope" -perm 755)
    if [ "$status" -ne 0 ]; then
        fail "deploy ($shell): status $status: $out"
    elif [ "$calls" != "$expected" ] || [ "$(wc -l <"$log")" -ne 4 ]; then
        fail "deploy calls ($shell) differ:"$'\n'"$(diff <(echo "$expected") <(echo "$calls"))"$'\n'"$(cat "$log")"
    elif [ "$(cat "$FAKE_EVENTS")" != "$(reserved A)" ]; then
        fail "deploy ($shell) did not install inside the reservation:"$'\n'"$(cat "$FAKE_EVENTS")"
    elif ! staged A; then
        fail "deploy ($shell) left other files: $(find "$FAKE_HOME" | sort)"
    elif [ -z "$mode" ]; then
        fail "deploy ($shell): the program is not installed with mode 755"
    elif [[ $out != *"softes664-scope NEW-A"* || $out != *"reservation"*"lost"*"expected"* ]]; then
        fail "deploy ($shell) output: $out"
    else
        pass "deploy inside the reservation ($shell)"
    fi
done

# 3b. --force: the same without a reservation, also where nothing is installed yet
fresh
rm "$FAKE_ROOT/usr/local/bin/softes664-scope"
deploy_new A --force
if [ "$status" -eq 0 ] && [ "$(cat "$FAKE_EVENTS")" == "$(installs A)"$'\n'"version NEW-A" ] && staged A; then
    pass "deploy --force without a reservation"
else
    fail "deploy --force: status $status, $out, events: $(cat "$FAKE_EVENTS")"
fi

# 3c. a refused reservation (125): the deploy fails, names the holder, installs nothing and leaves
# no folder of its own behind
fresh
FAKE_BUSY=1 deploy_new A
if [ "$status" -eq 0 ]; then
    fail "deploy with a refused reservation succeeded"
elif [ "$(cat "$FAKE_EVENTS")" != "reserve 5: --all --who deploy --why new agent version" ]; then
    fail "deploy with a refused reservation did something: $(cat "$FAKE_EVENTS")"
elif [ -n "$(find "$FAKE_HOME" -name 'staging*')" ] ||
    ! grep -q mark-old "$FAKE_ROOT/usr/local/bin/softes664-scope"; then
    fail "deploy with a refused reservation changed files: $(find "$FAKE_HOME" "$FAKE_ROOT" | sort)"
elif [[ $out != *"reserved by tester: busy"* || $out != *--force* ]]; then
    fail "deploy with a refused reservation: output $out"
else
    pass "deploy with a refused reservation installs nothing"
fi

# 3c2. an installed program without `reserve` (status 2): the --force hint; a socket that the
# configuration names is where the reservation goes
fresh
FAKE_OLD=1 deploy_new A
if [ "$status" -eq 0 ] || [[ $out != *"status 2"*--force* ]] ||
    ! grep -q mark-old "$FAKE_ROOT/usr/local/bin/softes664-scope"; then
    fail "deploy over a program without reserve: status $status, $out"
else
    pass "deploy over a program without reserve gives the --force hint"
fi
fresh
printf "socket = '/run/other/agent.sock'\n" | cat - "$tmp/conf-A" >"$tmp/conf-S"
set +e
out=$(SCOPE_SSH=$tmp/fake-ssh-run SCOPE_SCP=$tmp/fake-scp-run SCOPE_AGENT_BIN=$tmp/new-A \
    SCOPE_AGENT_CONFIG=$tmp/conf-S "$root/tools/deploy-agent.sh" user@host 2>&1)
status=$?
set -e
first=$(head -n 1 "$FAKE_EVENTS")
if [ "$status" -eq 0 ] &&
    [ "$first" == "reserve 7: --all --host unix:///run/other/agent.sock --who deploy --why new agent version" ]; then
    pass "deploy reserves at the socket of the configuration"
else
    fail "deploy with a socket: status $status, $out, events: $(cat "$FAKE_EVENTS")"
fi

# 3d. two deploys that overlap: B copies and installs while A waits between its copies and its
# reservation; each installs its own pair
fresh
printf '#!/usr/bin/env bash\nSCOPE_SSH=%q SCOPE_SCP=%q SCOPE_AGENT_BIN=%q SCOPE_AGENT_CONFIG=%q %q user@host\n' \
    "$tmp/fake-ssh-run" "$tmp/fake-scp-run" "$tmp/new-B" "$tmp/conf-B" "$root/tools/deploy-agent.sh" \
    >"$tmp/deploy-b"
chmod +x "$tmp/deploy-b"
FAKE_OVERLAP=$tmp/deploy-b deploy_new A
if [ "$status" -eq 0 ] && [ "$(cat "$FAKE_EVENTS")" == "$(reserved B)"$'\n'"$(reserved A)" ] && staged A; then
    pass "two overlapping deploys install each its own files"
else
    fail "overlapping deploys: status $status, $out, events:"$'\n'"$(cat "$FAKE_EVENTS")"
fi

# 3e. deploy with a missing binary fails before any remote call
: >"$log"
if SCOPE_SSH=$tmp/fake-ssh SCOPE_SCP=$tmp/fake-scp SCOPE_AGENT_BIN=$tmp/none \
    "$root/tools/deploy-agent.sh" user@host 2>/dev/null; then
    fail "deploy with a missing binary succeeded"
elif [ -s "$log" ]; then
    fail "deploy with a missing binary contacted the host"
else
    pass "deploy with a missing binary refused"
fi

# 3f. a failed copy, of the binary or of the configuration, stops the deploy before the install
for copy in softes664-scope agent.toml; do
    : >"$log"
    cat >"$tmp/fake-scp-fail" <<FAKE
#!/usr/bin/env bash
echo "scp \$*" >>"$log"
case "\$*" in *"/$copy") exit 1 ;; esac
FAKE
    chmod +x "$tmp/fake-scp-fail"
    if SCOPE_SSH=$tmp/fake-ssh SCOPE_SCP=$tmp/fake-scp-fail SCOPE_AGENT_BIN=$binary \
        "$root/tools/deploy-agent.sh" user@host 2>/dev/null; then
        fail "deploy with a failed copy of $copy succeeded"
    elif ! grep -q "/$copy\$" "$log"; then
        fail "deploy did not copy $copy:"$'\n'"$(cat "$log")"
    elif grep -q sudo "$log"; then
        fail "deploy with a failed copy of $copy installed something:"$'\n'"$(cat "$log")"
    else
        pass "deploy with a failed copy of $copy stops before the install"
    fi
done

# 3g. no configuration: refused, naming the example, before any remote call
: >"$log"
set +e
out=$(SCOPE_AGENT_CONFIG=$tmp/none.toml SCOPE_SSH=$tmp/fake-ssh SCOPE_SCP=$tmp/fake-scp \
    SCOPE_AGENT_BIN=$binary "$root/tools/deploy-agent.sh" user@host 2>&1)
status=$?
set -e
if [ "$status" -eq 0 ]; then
    fail "deploy without a configuration succeeded"
elif [ -s "$log" ]; then
    fail "deploy without a configuration contacted the host"
elif [[ $out != *packaging/agent.toml* ]]; then
    fail "deploy without a configuration does not name the example: $out"
else
    pass "deploy without a configuration refused"
fi

exit "$failed"
