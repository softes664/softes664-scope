#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Offline tests of tools/deploy-agent.sh against a fake capture machine: a folder, with stand-ins
# for ssh, scp, sudo, systemctl, journalctl and the programs. The remote commands are run by sh and,
# when installed, by fish. Nothing is built. Checked:
# - a good deploy: the four files copied to a folder of its own, checked there by the new program,
#   then installed with their modes inside `reserve --all` of the installed program, in their order,
#   before the one restart; the SHA-256 before and after; the --version the PATH finds;
# - --force: the same without the reservation, and it says what that means before it goes on;
# - nothing is installed and the service is not restarted when the reservation is refused (125) or
#   not known to the installed program (2), when `agent --check` refuses, of which every line is
#   shown, when a file is missing or a copy fails, without a configuration;
# - each of the four installs failing, which leaves a cut file: no restart, the files that are new
#   are named, and the next deploy completes it, with --force when the program itself is the cut one;
# - a copy that cannot be moved, a restart that fails, a connection lost in the installation: each is
#   told as what it is;
# - after the restart: an agent that answers late, also while its service is `activating`, one that
#   has ended, one that never answers, one whose `status` hangs: its journal is shown;
# - two overlapping deploys install each its own files;
# - the commands given to sudo are those the documents name, and no others.
# No host is contacted; every deploy here names the target user@host and the stand-ins.
# shellcheck disable=SC2016 # conditions of `check`
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "${tmp:?}"' EXIT
failed=0
pass() { echo "ok: $*"; }
# check NAME CONDITION...: a condition is a command.
check() {
    local name=$1
    shift
    if "$@"; then
        pass "$name"
        return
    fi
    failed=1
    {
        echo "FAIL: $name ($*): status $status; output:"
        printf '%s\n' "$out" | sed 's/^/    /'
        echo "  events:"
        sed 's/^/    /' "$FAKE_EVENTS"
    } >&2
}
says() { [[ $out == *"$1"* ]]; }
never_says() { [[ $out != *"$1"* ]]; }

# The fake ssh logs its call and runs the remote command in a shell (sh, or FAKE_SHELL) in a fake
# home, with /usr/local/bin and /etc/softes664-scope moved into a fake root; the fake scp copies
# there. What is done to the machine goes to FAKE_EVENTS. What changes it:
# FAKE_COPY_FAILS=NAME, FAKE_INSTALL_FAILS=PATH, FAKE_LOST_AFTER=PATH (the connection ends when that
# is installed), FAKE_MOVE_FAILS, FAKE_RESTART_FAILS, FAKE_REFUSED (the check refuses), FAKE_BUSY (the
# reservation is refused, and the agent says it is busy), FAKE_OLD (a program without `reserve`),
# FAKE_AFTER (what the service does after a restart: `late`, `activating` and then as `late`, `ends`,
# `silent`, `hangs`), FAKE_OVERLAP (a script that runs before the first remote command with sudo in
# it: a second deploy meanwhile).
export FAKE_LOG=$tmp/calls.log FAKE_HOME=$tmp/remote FAKE_ROOT=$tmp/froot FAKE_EVENTS=$tmp/events
export FAKE_BIN=$tmp/fbin
mkdir -p "$FAKE_BIN"
cat >"$tmp/ssh" <<'FAKE'
#!/usr/bin/env bash
echo "ssh ${*%%$'\n'*}" >>"$FAKE_LOG"
cmd=${*:4}
if [ -n "${FAKE_OVERLAP:-}" ] && [[ $cmd == *sudo* ]]; then
    overlap=$FAKE_OVERLAP
    FAKE_OVERLAP= "$overlap" >/dev/null 2>&1
fi
cmd=${cmd//\/usr\/local\/bin\//$FAKE_ROOT/usr/local/bin/}
cmd=${cmd//\/etc\/softes664-scope\//$FAKE_ROOT/etc/softes664-scope/}
cd "$FAKE_HOME" || exit 1
PATH="$FAKE_BIN:$FAKE_ROOT/usr/local/bin:$PATH" "${FAKE_SHELL:-sh}" -c "$cmd"
status=$?
[ ! -e "$FAKE_ROOT/lost" ] || exit 255
exit "$status"
FAKE
cat >"$tmp/scp" <<'FAKE'
#!/usr/bin/env bash
echo "scp $*" >>"$FAKE_LOG"
[ "${4##*/}" != "${FAKE_COPY_FAILS:-}" ] || exit 1
cp "$3" "$FAKE_HOME/${4#*:}"
FAKE
cat >"$FAKE_BIN/sudo" <<'FAKE'
#!/usr/bin/env bash
echo "sudo $*" | sed "s|$FAKE_ROOT||g" >>"$FAKE_EVENTS.sudo"
[ "$1" = -n ] || { echo "sudo without -n: $*" >>"$FAKE_EVENTS"; exit 1; }
shift
[ ! -e "$FAKE_ROOT/lost" ] || exit 1
case $1 in
install)
    to=${5#"$FAKE_ROOT"}
    if [ "$to" = "${FAKE_INSTALL_FAILS:-}" ]; then
        # As the real one: the old file is gone, the new one not whole.
        rm -f "$5" && : >"$5" && chmod 600 "$5"
        echo "install: $to: No space left on device" >&2
        exit 1
    fi
    echo "install $3 $(grep -m1 -o 'mark-[A-Za-z-]*' "$4") $to" >>"$FAKE_EVENTS"
    install -m "$3" "$4" "$5" || exit 1
    [ "$to" != "${FAKE_LOST_AFTER:-}" ] || : >"$FAKE_ROOT/lost"
    ;;
systemctl)
    echo "systemctl $2 $3" >>"$FAKE_EVENTS"
    [ -z "${FAKE_RESTART_FAILS:-}" ] || { echo "Job failed." >&2 && exit 1; }
    echo "${FAKE_AFTER:-answers}" >"$FAKE_ROOT/service"
    : >"$FAKE_ROOT/asked"
    ;;
*) echo "sudo $*" >>"$FAKE_EVENTS"; exit 1 ;;
esac
FAKE
cat >"$FAKE_BIN/systemctl" <<'FAKE'
#!/usr/bin/env bash
[ "$*" = "is-active softes664-scope-agent" ] || { echo "systemctl $*" >>"$FAKE_EVENTS"; exit 1; }
case $(cat "$FAKE_ROOT/service") in
ends) echo failed && exit 3 ;;
activating) echo activating && exit 3 ;;
esac
echo active
FAKE
cat >"$FAKE_BIN/mv" <<'FAKE'
#!/usr/bin/env bash
[ -z "${FAKE_MOVE_FAILS:-}" ] || { echo "mv: No space left on device" >&2 && exit 1; }
exec /bin/mv "$@"
FAKE
# Not on every machine of the tests; 1 s here stands for any time.
cat >"$FAKE_BIN/timeout" <<'FAKE'
#!/usr/bin/env bash
[[ $1 =~ ^[1-9][0-9]*$ ]] || exit 125
shift
exec perl -e 'alarm 1; exec @ARGV or die' "$@"
FAKE
cat >"$FAKE_BIN/journalctl" <<'FAKE'
#!/usr/bin/env bash
[[ $* == "-u softes664-scope-agent "* ]] || exit 1
echo "agent: agent.toml: port cap0: no access to the clock"
FAKE
# The program, old and new: `reserve` runs COMMAND or refuses, `agent --check` judges the files it
# is given, `status` answers as the service does, `--version` names the build; a line mark-NAME
# tells the builds apart.
cat >"$tmp/program" <<'FAKE'
#!/usr/bin/env bash
# mark-NAME
case $1 in
--version)
    echo "version NAME" >>"$FAKE_EVENTS"
    echo "softes664-scope NAME"
    exit 0
    ;;
agent)
    shift
    [ "$1 $3 $4 $6" = "--config --check --recorder --recorder-config" ] || exit 9
    marks=$(grep -hm1 -o 'mark-[A-Za-z-]*' "$2" "$5" "$7") || exit 9
    echo "check NAME" $marks "in ${2%/*}" | sed 's/staging\.[0-9a-f]*$/staging.R/' >>"$FAKE_EVENTS"
    [ -n "${FAKE_REFUSED:-}" ] || exit 0
    echo "agent: agent.toml: port cap0: this network card is not supported" >&2
    echo "agent: agent.toml: port cap1: this network card is not set up" >&2
    exit 2
    ;;
status)
    [ -z "${FAKE_BUSY:-}" ] || { echo "es-1: captured by tester" && exit 3; }
    echo >>"$FAKE_ROOT/asked"
    case $(cat "$FAKE_ROOT/service" 2>/dev/null) in
    answers) exit 0 ;;
    hangs) sleep 15 ;;
    late | activating) [ "$(wc -l <"$FAKE_ROOT/asked")" -lt 3 ] || exit 3 ;;
    esac
    echo "softes664-scope status: no agent" >&2
    exit 1
    ;;
esac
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
sed 's/NAME/old/' "$tmp/program" >"$tmp/old-program"
for letter in A B; do
    sed "s/mark-NAME/mark-bin$letter/; s/NAME/NEW-$letter/" "$tmp/program" >"$tmp/new-$letter"
    printf '# mark-conf%s\n[[port]]\nname = "cap0"\nend_system = "es-1"\nnetwork = "A"\n' \
        "$letter" >"$tmp/conf-$letter"
    echo "mark-recorder$letter" >"$tmp/recorder-$letter"
    echo "# mark-cards$letter" >"$tmp/cards-$letter"
done
chmod +x "$tmp/ssh" "$tmp/scp" "$FAKE_BIN/"* "$tmp/old-program" "$tmp/new-"* "$tmp/recorder-"*

bin=/usr/local/bin/softes664-scope
recorder=/usr/local/bin/softes664-capture-agent
conf=/etc/softes664-scope/agent.toml
cards=/etc/softes664-scope/capture-recorder.conf

# fresh: a fake machine with the old program installed, and empty logs.
fresh() {
    rm -rf "${FAKE_HOME:?}" "${FAKE_ROOT:?}"
    mkdir -p "$FAKE_HOME" "$FAKE_ROOT/usr/local/bin" "$FAKE_ROOT/etc/softes664-scope"
    cp "$tmp/old-program" "$FAKE_ROOT$bin"
    echo "# mark-old" >"$FAKE_ROOT$conf"
    echo answers >"$FAKE_ROOT/service"
    clear_logs
}
clear_logs() {
    : >"$FAKE_LOG"
    : >"$FAKE_EVENTS"
    : >"$FAKE_EVENTS.sudo"
}
# environment LETTER: what a deploy of the files of LETTER is given.
environment() {
    echo "SCOPE_SSH=$tmp/ssh SCOPE_SCP=$tmp/scp SCOPE_AGENT_BIN=$tmp/new-$1" \
        "SCOPE_AGENT_CONFIG=$tmp/conf-$1 SCOPE_RECORDER_BIN=$tmp/recorder-$1" \
        "SCOPE_RECORDER_CONFIG=$tmp/cards-$1 SCOPE_ANSWER_WAIT=${answer_wait:-20}"
}
# deploy LETTER [ARGS]: keeps $status and $out. VARIABLES: more of the environment.
VARIABLES=()
deploy() {
    local letter=$1 given
    shift
    read -r -a given <<<"$(environment "$letter")"
    status=0
    out=$(env "${given[@]}" ${VARIABLES[@]+"${VARIABLES[@]}"} "$root/tools/deploy-agent.sh" "$@" \
        user@host 2>&1) || status=$?
    out=${out//$FAKE_ROOT/}
}
events_are() { diff <(echo "$1") "$FAKE_EVENTS" >&2; }
checks() { echo "check NEW-$1 mark-conf$1 mark-recorder$1 mark-cards$1 in work/scope/staging.R"; }
reserves="reserve 5: --all --who deploy --why new agent version"
# installs LETTER: the events of the installation and the restart.
installs() {
    echo "install 644 mark-cards$1 $cards
install 755 mark-recorder$1 $recorder
install 644 mark-conf$1 $conf
install 755 mark-bin$1 $bin
systemctl restart softes664-scope-agent"
}
deployed() {
    echo "$(checks "$1")
$reserves
$(installs "$1")
release 0
version NEW-$1"
}
# is_new LETTER: the four files are installed with their modes, and no folder of a deploy is left.
is_new() {
    cmp "$FAKE_ROOT$bin" "$tmp/new-$1" && cmp "$FAKE_ROOT$conf" "$tmp/conf-$1" &&
        cmp "$FAKE_ROOT$recorder" "$tmp/recorder-$1" && cmp "$FAKE_ROOT$cards" "$tmp/cards-$1" &&
        [ "$(find "$FAKE_ROOT/usr/local/bin" -type f -perm 755 | wc -l)" -eq 2 ] &&
        [ "$(find "$FAKE_ROOT/etc" -type f -perm 644 | wc -l)" -eq 2 ] && no_folder_left
}
no_folder_left() { [ -z "$(find "$FAKE_HOME" -name 'staging.*')" ]; }
# is_old: the old program, nothing beside it, the service not restarted.
is_old() {
    grep -q mark-old "$FAKE_ROOT$bin" && grep -q mark-old "$FAKE_ROOT$conf" &&
        [ ! -e "$FAKE_ROOT$recorder" ] && [ ! -e "$FAKE_ROOT$cards" ] &&
        ! grep -q '^install\|^systemctl' "$FAKE_EVENTS" && no_folder_left
}
sum_of() { sha256sum <"$1" | cut -d' ' -f1; }
# times TEXT: how often it stands in the output.
times() { grep -cF -- "$1" <<<"$out" || true; }

shells=(sh)
! command -v fish >/dev/null || shells+=(fish)
for shell in "${shells[@]}"; do
    fresh
    before=$(sum_of "$FAKE_ROOT$conf")
    VARIABLES=(FAKE_SHELL="$shell")
    deploy A
    check "deploy ($shell): the check, then all inside the reservation" events_are "$(deployed A)"
    check "deploy ($shell): status 0, the four files and their modes" eval \
        '[ "$status" -eq 0 ] && is_new A'
    check "deploy ($shell): the version, and that the lost reservation is expected" eval \
        'says "softes664-scope NEW-A" && [[ $out == *reservation*lost*expected* ]]'
    for file in new recorder conf cards; do
        check "deploy ($shell): the SHA-256 of $file before and after" eval \
            '[ "$(times "$(sum_of "$tmp/$file-A")")" -ge 2 ]'
    done
    check "deploy ($shell): the SHA-256 of what was installed" says "$before"
done
VARIABLES=()
check "deploy: BatchMode in every call" eval \
    '! grep -vE "^(ssh|scp) -o BatchMode=yes " "$FAKE_LOG" && [ -s "$FAKE_LOG" ]'
check "deploy: the commands of sudo" diff - "$FAKE_EVENTS.sudo" <<EXPECTED
sudo -n install -m 644 work/scope/staging/capture-recorder.conf $cards
sudo -n install -m 755 work/scope/staging/softes664-capture-agent $recorder
sudo -n install -m 644 work/scope/staging/agent.toml $conf
sudo -n install -m 755 work/scope/staging/softes664-scope $bin
sudo -n systemctl restart softes664-scope-agent
EXPECTED
while read -r _ command; do
    check "CONTRIBUTING.md has: sudo $command" grep -qxF "sudo $command" "$root/CONTRIBUTING.md"
done <"$FAKE_EVENTS.sudo"

fresh
rm "$FAKE_ROOT$bin"
deploy A --force
check "--force: no reservation, also where nothing is installed" events_are \
    "$(checks A)"$'\n'"$(installs A)"$'\n'"version NEW-A"
check "--force: all four" eval '[ "$status" -eq 0 ] && is_new A'
fresh
VARIABLES=(FAKE_BUSY=1)
deploy A --force
check "--force: says that a running capture is not protected, and what runs, before it installs" \
    eval '[[ $out == *"--force"*"no reservation"*"es-1: captured by tester"*"installed before"* ]]'

fresh
deploy A
check "a refused reservation: nothing is changed" eval \
    '[ "$status" -ne 0 ] && is_old && events_are "$(checks A)"$'"'\\n'"'"$reserves"'
check "a refused reservation: its holder and --force are named" eval \
    'says "reserved by tester: busy" && says --force'

fresh
VARIABLES=(FAKE_OLD=1)
deploy A
check "a program without reserve: --force is named, nothing is changed" eval \
    '[ "$status" -ne 0 ] && [[ $out == *"status 2"*--force* ]] && is_old'

fresh
VARIABLES=(FAKE_REFUSED=1)
deploy A
check "a refused check: nothing is changed, not even reserved" eval \
    '[ "$status" -ne 0 ] && is_old && events_are "$(checks A)"'
check "a refused check: every line of it is shown" eval \
    'says "cap0: this network card is not supported" && says "cap1: this network card is not set up" &&
        says "nothing was changed"'
fresh
deploy A --force
check "a refused check: --force does not go past it" eval '[ "$status" -ne 0 ] && is_old'
VARIABLES=()

fresh
printf "socket = '/run/other/agent.sock'\n" | cat - "$tmp/conf-A" >"$tmp/conf-S"
VARIABLES=(SCOPE_AGENT_CONFIG="$tmp/conf-S")
deploy A
check "the reservation is taken at the socket of the configuration" eval \
    '[ "$status" -eq 0 ] && grep -qx "reserve 7: --all --host unix:///run/other/agent.sock --who\
 deploy --why new agent version" "$FAKE_EVENTS"'
VARIABLES=()

# Each of the four installs failing: `done_before` are those that come before it.
done_before=''
for file in "$cards" "$recorder" "$conf" "$bin"; do
    fresh
    VARIABLES=(FAKE_INSTALL_FAILS="$file")
    deploy A
    check "the install of $file fails: no restart" eval \
        '[ "$status" -ne 0 ] && ! grep -q "^systemctl" "$FAKE_EVENTS"'
    check "the install of $file fails: what is new is named" eval \
        'says "$file was not installed" && says "new already: ${done_before:-none}"'
    check "the install of $file fails: that it may be cut, and that the old agent uses the new" eval \
        'says "may be missing or cut" && says "before the next capture" && never_says "as it was"'
    VARIABLES=()
    clear_logs
    deploy A
    if [ "$file" == "$bin" ]; then
        check "the program itself is cut: the next deploy names --force, nothing is changed" eval \
            '[ "$status" -ne 0 ] && says "nothing was changed" && says --force &&
                events_are "$(checks A)"'
        deploy A --force
        check "the program itself is cut: --force completes it" eval \
            '[ "$status" -eq 0 ] && is_new A'
    else
        check "the install of $file fails: the next deploy completes it" eval \
            '[ "$status" -eq 0 ] && is_new A && events_are "$(deployed A)"'
    fi
    done_before=${done_before:+$done_before }$file
done

fresh
VARIABLES=(FAKE_MOVE_FAILS=1)
deploy A
check "the copies cannot be moved: failed, nothing is installed" eval \
    '[ "$status" -ne 0 ] && says "nothing was installed" && ! grep "^install\|^systemctl" "$FAKE_EVENTS"'
check "the copies cannot be moved: no folder of this deploy is left" no_folder_left
fresh
VARIABLES=(FAKE_RESTART_FAILS=1)
deploy A
check "a restart that fails: all four are new, the service was not restarted" eval \
    '[ "$status" -ne 0 ] && is_new A && says "all four files are new" && says "was not restarted" &&
        never_says "before the restart"'
fresh
VARIABLES=(FAKE_LOST_AFTER="$recorder")
deploy A
check "the connection is lost in the installation: how far it came is not claimed" eval \
    '[ "$status" -ne 0 ] && says "status 255" && says "not known" && never_says "before the restart" &&
        ! grep "^systemctl" "$FAKE_EVENTS"'

fresh
VARIABLES=(FAKE_AFTER=activating)
deploy A
check "a service that is activating is waited for" eval '[ "$status" -eq 0 ] && says NEW-A'
fresh
VARIABLES=(FAKE_AFTER=hangs)
began=$SECONDS
answer_wait=2 deploy A
check "a new agent that takes the question and never answers: the deploy ends in time" eval \
    '[ "$status" -ne 0 ] && [ $((SECONDS - began)) -lt 12 ] && says "does not answer after 2 s"'
fresh
VARIABLES=(FAKE_AFTER=late)
deploy A
check "an agent that answers late is waited for" eval '[ "$status" -eq 0 ] && says NEW-A'
fresh
VARIABLES=(FAKE_AFTER=ends)
deploy A
check "a service that has ended: the deploy fails and shows its journal" eval \
    '[ "$status" -ne 0 ] && says "has ended (failed)" && says "no access to the clock"'
check "a service that has ended: nothing more is asked of it" eval \
    '[ "$(wc -l <"$FAKE_ROOT/asked")" -le 2 ]'
fresh
VARIABLES=(FAKE_AFTER=silent)
answer_wait=2 deploy A
check "a service that does not answer: the deploy ends in time and shows its journal" eval \
    '[ "$status" -ne 0 ] && says "does not answer after 2 s" && says "no access to the clock"'
VARIABLES=()

# B copies and installs while A waits between its check and its reservation.
fresh
printf '#!/usr/bin/env bash\nexec env %s %q user@host\n' "$(environment B)" \
    "$root/tools/deploy-agent.sh" >"$tmp/deploy-b"
chmod +x "$tmp/deploy-b"
VARIABLES=(FAKE_OVERLAP="$tmp/deploy-b")
deploy A
check "two overlapping deploys install each its own files" eval '[ "$status" -eq 0 ] && is_new A &&
    events_are "$(checks A)"$'"'\\n'"'"$(deployed B)"$'"'\\n'"'"$(tail -n +2 <<<"$(deployed A)")"'

for variable in SCOPE_AGENT_BIN SCOPE_AGENT_CONFIG SCOPE_RECORDER_BIN SCOPE_RECORDER_CONFIG; do
    fresh
    VARIABLES=("$variable=$tmp/none")
    deploy A
    check "$variable is missing: no call to the machine" eval \
        '[ "$status" -ne 0 ] && says "$tmp/none" && [ ! -s "$FAKE_LOG" ]'
done
VARIABLES=(SCOPE_AGENT_CONFIG="$tmp/none")
deploy A
check "without a configuration the example is named" says packaging/agent.toml

for copied in softes664-scope agent.toml softes664-capture-agent capture-recorder.conf; do
    fresh
    VARIABLES=(FAKE_COPY_FAILS="$copied")
    deploy A
    check "the copy of $copied fails: nothing is changed" eval \
        '[ "$status" -ne 0 ] && grep -q "^scp .*/$copied\$" "$FAKE_LOG" && is_old && [ ! -s "$FAKE_EVENTS" ]'
done

if [ "$failed" -ne 0 ]; then
    echo "test-deploy-agent: FAILED" >&2
    exit 1
fi
echo "test-deploy-agent: all passed"
