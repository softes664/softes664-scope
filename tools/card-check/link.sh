# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# The part of tools/card-check/root.sh that takes the link of the second cable away and gives it
# back, for the single cases, with four commands of the ports file: before_cut, before the recorder
# of a case starts; cut_link; close_link; after_cut, when no recorder runs any more. They cut the
# cable itself. A port of this machine switched off instead would break what the recorder relies
# on: the kernel closes the port under a lock, and a read of the carrier waited 26 to 29 ms for it
# (three measurements, links at their default speed). A loss is marked only when its two reads are
# through within 200 ms and find no carrier, so nothing here may hold them up.
# Sourced, not run.
# shellcheck shell=bash disable=SC2034,SC2154 # sourced; variables of root.sh

# link_command TEXT: carries out TEXT, commands of the shell, until one fails, for 30 s at most;
# `said` gets the last line of their output.
link_command() {
    local size=0 code=0
    [ ! -f "$log_dir/tools.log" ] || size=$(wc -c <"$log_dir/tools.log")
    run timeout -k 5 30 bash -ec "$1" || code=1
    said=$(tail -c "+$((size + 1))" "$log_dir/tools.log" | tail -n 1)
    said=${said:-no word from it}
    return "$code"
}

# prepare_cut: what has to be done once before a link can be cut, then the wait until the link
# rests. What undoes it is kept before.
prepare_cut() {
    keep after_cut "$(key after_cut)" || return 1
    if ! link_command "$(key before_cut)"; then
        fault "before_cut failed: $said"
        return 1
    fi
    link_quiet
}

# cut_link: cuts the link and waits until the kernel has counted the loss; false, with the reason,
# when it did not go. What closes it is kept before.
cut_link() {
    local port=${record[second]}
    link_counts || return 1
    downs_before=$downs ups_before=$ups
    keep cut_ports "${send[second]} $port" && keep close_link "$(key close_link)" || return 1
    if ! link_command "$(key cut_link)"; then
        fault "cut_link failed: $said"
    elif ! link_rests away; then
        fault "a fault of the cut, not of the recorder: after cut_link the link of $port went\
 $((downs - downs_before)) times and came back $((ups - ups_before)) times"
    else
        return 0
    fi
    return 1
}

# link_undo NAME: carries out the kept command NAME, close_link or after_cut, when there is one;
# false when it failed, or when the link has not come back after close_link, whatever that ended
# with: then it stays, and the next putting back tries it again.
link_undo() {
    local text ports
    [ -f "$state_dir/$1" ] || return 0
    text=$(cat "$state_dir/$1")
    read -r -a ports 2>/dev/null <"$state_dir/cut_ports" || ports=()
    if ! link_command "$text"; then
        said="$1 failed: $said"
    elif [ "$1" == close_link ] && ! link_came ${ports[@]+"${ports[@]}"}; then
        said="after close_link the link of ${ports[1]} did not come back"
    else
        rm -f "${state_dir:?}/$1"
        [ "$1" == after_cut ] || rm -f "${state_dir:?}/cut_ports"
        return 0
    fi
    say "FAILED: $said; the command: $text"
    return 1
}

# link_came PORT...: waits, 20 s at most, until one of the ports of the cable that was cut has a
# link: the other one may be in another cable by now. Nothing can be seen while one of them is
# switched off, or when they are not known.
link_came() {
    local port until=$((SECONDS + ${SCOPE_TEST_LINK:-20}))
    [ $# -gt 0 ] || return 0
    while :; do
        for port in "$@"; do
            [ "$(cat "$net/$port/carrier" 2>/dev/null)" != 1 ] || return 0
            [ $(($(cat "$net/$port/flags" 2>/dev/null || echo 0) & 1)) -eq 1 ] || return 0
        done
        [ "$SECONDS" -lt "$until" ] || return 1
        [ -n "$putting_back" ] || tick
        sleep 0.2
    done
}

# is_cut: true while a link may be cut or prepared for it.
is_cut() { [ -f "$state_dir/close_link" ] || [ -f "$state_dir/after_cut" ]; }

# link_restore: closes the link and undoes the preparation, each when it is due; both may be done
# twice. For the end of a case and for put_back.
link_restore() {
    local status=0
    link_undo close_link || status=1
    link_undo after_cut || status=1
    return "$status"
}

# link_back: closes the link and waits until it is there again; `losses` gets how often it went from
# the cut on: a contact bounces, so this may be more than once.
link_back() {
    if ! link_undo close_link; then
        fault "$said"
        return 1
    elif ! link_rests back; then
        fault "after close_link the link of ${record[second]} did not come back"
        return 1
    fi
    losses=$((downs - downs_before))
    tell "the link is back; losses since the cut: $losses"
}

# link_quiet: waits until the link does not change any more, there or not.
link_quiet() {
    link_counts || return 1
    link_rests any && return 0
    fault "the link of ${record[second]} does not come to rest"
    return 1
}

# link_counts: reads how often the link of the second cable has gone and come, `downs` and `ups`.
# Reading these takes no lock of the kernel, so it holds up nobody.
link_counts() {
    local at=$net/${record[second]}
    { read -r downs <"$at/carrier_down_count" && read -r ups <"$at/carrier_up_count"; } \
        2>/dev/null && [[ $downs/$ups =~ ^[0-9]+/[0-9]+$ ]] && return 0
    fault "the counts of the link of ${record[second]} cannot be read"
    return 1
}

# link_rests HOW: waits, 20 s at most, until nothing has changed for 2 s and the link, having gone
# at least once since cut_link, is `away` or `back`; `any`: however it is. By the counts alone.
link_rests() {
    local until=$((SECONDS + ${SCOPE_TEST_LINK:-20})) rested=0 before now="$downs $ups" open
    while [ "$rested" -lt 4 ]; do
        [ "$SECONDS" -lt "$until" ] || return 1
        nap 0.5
        tick
        before=$now
        link_counts || return 1
        now="$downs $ups" open=$((downs - downs_before - ups + ups_before))
        if [ "$now" != "$before" ]; then
            rested=0
        elif [ "$1" == any ] || { [ "$downs" -gt "$downs_before" ] &&
            [[ "$open $1" == "1 away" || "$open $1" == "0 back" ]]; }; then
            rested=$((rested + 1))
        fi
    done
}
