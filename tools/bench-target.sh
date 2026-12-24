#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Print the bench host target (user@host) for the deploy scripts: SCOPE_BENCH when set,
# otherwise `target` from bench/bench.toml (copy bench/bench.example.toml), a TOML string in
# double or single quotes.
# Exits 1, naming both sources, when neither gives a target.
set -euo pipefail

if [ -n "${SCOPE_BENCH:-}" ]; then
    echo "$SCOPE_BENCH"
    exit 0
fi
root=$(cd "$(dirname "$0")/.." && pwd)
file=$root/bench/bench.toml
target=
if [ -f "$file" ]; then
    target=$(sed -n -e 's/^[[:space:]]*target[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' \
        -e "s/^[[:space:]]*target[[:space:]]*=[[:space:]]*'\([^']*\)'.*/\1/p" "$file" | head -n 1)
fi
if [ -z "$target" ]; then
    echo "no bench target: set SCOPE_BENCH=user@host, or target = \"user@host\" in" \
        "bench/bench.toml (copy bench/bench.example.toml)" >&2
    exit 1
fi
echo "$target"
