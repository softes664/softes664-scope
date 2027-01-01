#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Offline tests of the fault scenario run (tools/scenario-bench.sh): the order of sender and capture, a
# scenario that fails in the sending or in the capture, a capture that does not start or ends too early, a
# scenario that was played already, a SIGTERM.
# One stand-in for softes664-scope speaks as `reserve`, `send` and `capture` do and writes a log; no
# agent, traffic sender or network card is used. Each run has 30 s and may leave no process.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

# The stand-in. FAKE says what goes wrong with FS-02: fault, refuse, die (all of `send`), capture,
# early, short (of `capture`); with slow its traffic lasts 1 s. After each sending it turns the next two `send` away, as the traffic sender
# does while it ends the last one. It takes no argument that the program does not have.
cat >"$tmp/softes664-scope" <<'FAKE'
#!/usr/bin/env bash
set -u
log() { echo "$*" >>"$FAKE_LOG"; }
bad() { log "bad arguments: $*"; exit 2; }
cmd=$1
shift
# id_of PATH: the scenario, from a path in its folder.
id_of() { basename "$(dirname "$1")"; }
fake() { [ "$id" == FS-02 ] && [ "$FAKE" == "$1" ]; }

reserve() {
    local es=
    while [ "$1" != -- ]; do
        case $1 in
            --host | --why) shift 2 ;;
            --end-system=*) es=${1#*=} && shift ;;
            *) bad reserve "$@" ;;
        esac
    done
    shift
    log "reserve $es"
    # The program passes a SIGTERM on; here the command takes its place.
    SCOPE_RESERVATION=r1 exec "$@"
}

send() {
    local word
    [ $# -eq 10 ] && [ "$1 $2 $3 $4 $7 $8" == "--speed 100 --file snd0 --file snd1" ] || bad send "$@"
    [ -f "$5" ] && [ -f "$9" ] || bad send "$@"
    id=$(id_of "$5")
    if rm "$FAKE_LOG.busy1" 2>/dev/null || rm "$FAKE_LOG.busy2" 2>/dev/null; then
        echo "softes664-scope send: another sending is under way; when there is none, the journal of the" \
            "traffic sender says why it ended" >&2
        exit 2
    fi
    if fake refuse; then
        echo "softes664-scope send: no frame was sent: snd0: no link" >&2
        exit 2
    fi
    log "$id ready"
    echo ready
    read -r word && [ "$word" == begin ] || exit 2
    log "$id begin"
    echo begun
    ! fake die || kill -KILL $$
    if fake slow; then sleep 1; else sleep 0.2; fi
    log "$id sent"
    printf 'sent %s frames=1 sent=1 least_ahead_us=300000\n' A B
    ! fake fault || echo "softes664-scope send: network A: the link was lost" >&2
    echo record >"$6"
    echo record >"${10}"
    read -r word || word="end of the input"
    log "$id $word"
    sleep 0.2
    log "$id put back"
    touch "$FAKE_LOG.busy1" "$FAKE_LOG.busy2"
    echo ended
    ! fake fault || exit 1
}

capture() {
    local es='' channels='' table='' out='' n
    while [ $# -gt 0 ]; do
        case $1 in
            --host) shift ;;
            --end-system=*) es=${1#*=} ;;
            --channel) channels+=$2 && shift ;;
            --table) table=$2 && shift ;;
            -o) out=$2 && shift ;;
            *) bad capture "$@" ;;
        esac
        shift
    done
    [ "$es $channels" == "es-1 AB" ] && [ -f "$table" ] || bad capture "$es" "$channels"
    id=$(id_of "$out")
    ! fake early || { echo "softes664-scope capture: es-1 is being captured" >&2; exit 1; }
    trap 'stopped=yes' TERM
    stopped=
    log "$id capture started in ${SCOPE_RESERVATION-none}"
    echo "started $id; Ctrl-C stops" >&2
    for ((n = 0; n < 200; n++)); do
        [ -z "$stopped" ] && ! fake short || break
        sleep 0.1
    done
    log "$id capture ended"
    touch "$out-A.pcapng" "$out-B.pcapng"
    ! fake capture || { echo "softes664-scope capture: channel A: its recorder failed" >&2; exit 1; }
}

"$cmd" "$@"
FAKE
chmod +x "$tmp/softes664-scope"

# begin NAME FAKE [ID...]: starts the script on a new folder with FS-02 and FS-14, in a process group of its
# own; sets $pid, the process, and $log.
begin() {
    local id at=$tmp/$1
    log=$at/log
    for id in FS-02 FS-14; do
        mkdir -p "$at/run/$id"
        touch "$at/run/$id/"{version,table.bin,port-A.traffic.pcapng,port-B.traffic.pcapng}
    done
    [ "$1" != again ] || echo "of the first time" >"$at/run/FS-02/send.out"
    : >"$log"
    set -m
    (cd "$at" && FAKE=$2 FAKE_LOG=$log SCOPE_BIN=$tmp/softes664-scope exec "$root/tools/scenario-bench.sh" \
        run/ snd0 snd1 es-1 "${@:3}") </dev/null >"$at/out" 2>"$at/err" &
    pid=$!
    set +m
}

# finish NAME: waits for the script, 30 s at most; sets $status and $out, and checks that no process is left.
finish() {
    local n=0
    while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 300 ]; do
        n=$((n + 1))
        sleep 0.1
    done
    [ "$n" -lt 300 ] || fail "$1: not done after 30 s"
    [ "$n" -lt 300 ] || kill -KILL -- "-$pid"
    status=0
    wait "$pid" 2>/dev/null || status=$?
    out=$(cat "$tmp/$1/out")
    if kill -KILL -- "-$pid" 2>/dev/null; then fail "$1: a process is left"; fi
}

# expect NAME STATUS OUT LOG: how the run NAME ended, what it printed and what the stand-in logged.
expect() {
    if [ "$status" -eq "$2" ] && [ "$out" == "$3" ] && [ "$(cat "$log")" == "$4" ]; then
        pass "$1"
    else
        fail "$1: status $status, output:
$out
$(cat "$tmp/$1/err")
log:
$(cat "$log")"
    fi
}

# right ID: the log of a scenario without a fault.
right() {
    printf "$1 %s\n" ready "capture started in r1" begin sent "capture ended" end "put back"
}
played="reserve es-1
$(right FS-02)
$(right FS-14)"

begin right none
finish right
expect right 0 $'FS-02: ok\nFS-14: ok\nplayed 2, failed 0' "$played"

# fails NAME WHY LOG: FS-02 fails with WHY and leaves LOG, and FS-14 is played all the same.
fails() {
    begin "$1" "$1"
    finish "$1"
    expect "$1" 1 "FS-02: FAILED: $2"$'\nFS-14: ok\nplayed 2, failed 1' "reserve es-1${3:+
$3}
$(right FS-14)"
}
said="softes664-scope"
fails fault "send: status 1: ended: $said send: network A: the link was lost" "$(right FS-02)"
fails refuse "send: status 2: $said send: no frame was sent: snd0: no link; no \`ready\` of send" ""
fails capture "capture: status 1: $said capture: channel A: its recorder failed" "$(right FS-02)"
fails early "send: status 2: ready; no \`started\` of capture; capture: status 1: $said capture: es-1 is being captured" \
    "FS-02 ready"
fails short "not all was sent; capture ended by itself" \
    "$(printf 'FS-02 %s\n' ready "capture started in r1" "capture ended" begin sent end "put back")"
fails die "send: status 137: begun; not all was sent" \
    "$(right FS-02 | sed -e '/ sent$/d' -e '/ end$/d' -e '/ put back$/d')"
fails again "played already" ""
if [ "$(cat "$tmp/again/run/FS-02/send.out")" == "of the first time" ]; then
    pass "a folder played already is left as it is"
else
    fail "send.out of a folder played already: $(cat "$tmp/again/run/FS-02/send.out")"
fi

begin sigterm slow FS-02 FS-14
for ((n = 0; n < 100; n++)); do
    ! grep -q "FS-02 begin" "$log" || break
    sleep 0.1
done
kill -TERM "$pid"
finish sigterm
expect sigterm 130 "" "reserve es-1
$(printf 'FS-02 %s\n' ready "capture started in r1" begin "capture ended" sent "end of the input" "put back")"

if [ "$failed" -ne 0 ]; then
    echo "test-scenario-bench: FAILED" >&2
    exit 1
fi
echo "test-scenario-bench: all passed"
