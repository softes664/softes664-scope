#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Draws the viewer on a capture with results of the analyzer beside it to a PNG, with the GPU and no
# window. The capture and the results are made by the tests.
#
# Usage: tools/render-result.sh OUT.png STATE [WIDTHxHEIGHT]
#   e.g. SCOPE_RENDER_CLICK='12 ×' tools/render-result.sh /tmp/fail.png fail
#
# STATE: pass pair fail missed told not-determined no-placement no-verdict file-unusable newer-form unknown-code
#   other-files sum-none unreadable another-run newer-no-net no-result-file cut damaged many long
#   and of the runs of the analyzer: running one-ready no-result not-installed no-table
# WIDTHxHEIGHT is the viewer's window in points (default 1440x900; 640x360 is its least size).
# SCOPE_RENDER_CLICK clicks the widget whose label begins with this text first: a chip, a kind of
# fault (it begins with its number) or a place of the list; several are split by U+001F and clicked one after the other.
# SCOPE_RENDER_FOLDER is a folder, by its whole path, in which the capture with its results is left.
# SCOPE_RENDER_SCALE sets the pixels per point (default 1; 2 for a Retina-sized picture).
# Builds and runs the ignored test `render_result_png` of the softes664-scope binary.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)

if [ $# -lt 2 ] || [ $# -gt 3 ]; then
    echo "usage: tools/render-result.sh OUT.png STATE [WIDTHxHEIGHT]" >&2
    exit 2
fi

case "$1" in
/*) out=$1 ;;
*) out=$PWD/$1 ;;
esac
size=${3:-1440x900}
[[ $size =~ ^[1-9][0-9]*x[1-9][0-9]*$ ]] ||
    { echo "render-result: $size is not WIDTHxHEIGHT" >&2; exit 2; }

cd "$root"
SCOPE_RENDER_OUT=$out SCOPE_RENDER_STATE=$2 SCOPE_RENDER_SIZE=$size \
    cargo test -q -p softes664-scope --bins render_result_png -- --ignored --exact \
    gui::app::tests::render::render_result_png >&2
echo "$out"
