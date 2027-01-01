#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Draws the viewer to a PNG with the GPU and no window: what `view FILE FLAGS` would show at its
# start.
#
# Usage: tools/render-view.sh OUT.png FILE [view flags...]
#   e.g. tools/render-view.sh /tmp/frame.png tests/data/tx_100.pcap --find "vl 17 sn 5"
#
# SCOPE_RENDER_SCALE sets the pixels per point (default 1; 2 for a Retina-sized picture).
# SCOPE_RENDER_FIELD selects a field of the frame that --at or --find selected, by its name in
# the field tree, the column titled Fields (e.g. "Destination port"); without a selected frame,
# or with a name that is no field of it, the drawing fails.
# SCOPE_RENDER_SUMMARY=1 shows the summary block, as its button does (default: hidden).
# SCOPE_RENDER_DETAILS=1 drags the upper edge of the details panel to the top of the window; without
# a frame that --at or --find selected the drawing fails.
# SCOPE_RENDER_LEGEND=1 shows the list of the legend, with a pointer on its line.
# SCOPE_RENDER_SPAN=FROM-TO shows this part of the run, in whole ms (e.g. 98-118).
# SCOPE_RENDER_POINTER=X,Y rests the pointer there, in points from the top left corner, for the text
# that it shows.
# SCOPE_RENDER_SIZE is the window, WIDTHxHEIGHT in points (default 1440x900; 640x360 is its least
# size).
# Builds and runs the ignored test `render_view_png` of the softes664-scope binary.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)

if [ $# -lt 2 ]; then
    echo "usage: tools/render-view.sh OUT.png FILE [view flags...]" >&2
    exit 2
fi

abs() {
    case "$1" in
    /*) printf '%s' "$1" ;;
    *) printf '%s/%s' "$PWD" "$1" ;;
    esac
}

out=$(abs "$1")
file=$(abs "$2")
shift 2
[ -e "$file" ] || { echo "render-view: $file: no such file" >&2; exit 1; }

# The view arguments, split by U+001F so that a flag value may hold spaces.
args=$file
for a in "$@"; do
    args+=$'\x1f'"$a"
done

cd "$root"
SCOPE_RENDER_OUT=$out SCOPE_RENDER_ARGS=$args \
    cargo test -q -p softes664-scope --bins render_view_png -- --ignored --exact \
    gui::app::tests::render::render_view_png >&2
echo "$out"
