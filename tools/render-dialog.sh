#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Draws the capture dialog over an empty viewer (card-left, stopped-early, failed-at-stop,
# port-and-card and at-maximum: over the opened capture) to a PNG, with the GPU and no window.
#
# Usage: tools/render-dialog.sh OUT.png STATE [WIDTHxHEIGHT]
#   e.g. SCOPE_RENDER_SCALE=2 tools/render-dialog.sh /tmp/running.png running 640x360
#
# STATE: not-connected bad-address connecting connected one-channel es-list more-options no-link
#   in-use in-use-long captured (somebody else's End System) starting running taken-up stopping
#   stop-refused fetching card-left stopped-early failed-at-stop port-and-card (both of them) at-maximum
#   error-connect error-table error-start error-recorder error-recorder-only (the one ticked channel)
#   error-gone start-refused other-version
#   goes-on (after Disconnect) goes-on-over (a minute later) connection-lost connect-again (it failed)
#   start-lost stop-lost (no answer) ended-away file-gone may-be-recorded long-names table-none
#   table-chosen (the form of the table-* scrolled to its end) commands (both fields filled)
#   script (the first one runs, in its popup) script-ending (after a Cancel) script-failed (it did,
#   and the second has ended) script-second (it goes on)
# WIDTHxHEIGHT is the viewer's window in points (default 1440x900; 640x360 is its least size).
# SCOPE_RENDER_SCALE sets the pixels per point (default 1; 2 for a Retina-sized picture).
# Builds and runs the ignored test `render_dialog_png` of the softes664-scope binary.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)

if [ $# -lt 2 ] || [ $# -gt 3 ]; then
    echo "usage: tools/render-dialog.sh OUT.png STATE [WIDTHxHEIGHT]" >&2
    exit 2
fi

case "$1" in
/*) out=$1 ;;
*) out=$PWD/$1 ;;
esac
size=${3:-1440x900}
[[ $size =~ ^[1-9][0-9]*x[1-9][0-9]*$ ]] ||
    { echo "render-dialog: $size is not WIDTHxHEIGHT" >&2; exit 2; }

cd "$root"
SCOPE_RENDER_OUT=$out SCOPE_RENDER_STATE=$2 SCOPE_RENDER_SIZE=$size \
    cargo test -q -p softes664-scope --bins render_dialog_png -- --ignored --exact \
    gui::app::tests::render::render_dialog_png >&2
echo "$out"
