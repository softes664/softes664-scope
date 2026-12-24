#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Build the static Linux (x86_64, musl) binary of softes664-scope for the bench
# host, without the GUI, and print its path.
set -euo pipefail

target=x86_64-unknown-linux-musl
root=$(cd "$(dirname "$0")/.." && pwd)

missing=0
if ! command -v zig >/dev/null 2>&1; then
    echo "zig not found; install it with: brew install zig" >&2
    missing=1
fi
if ! command -v cargo-zigbuild >/dev/null 2>&1; then
    echo "cargo-zigbuild not found; install it with: cargo install cargo-zigbuild" >&2
    missing=1
fi
if [ "$missing" -ne 0 ]; then
    exit 1
fi

cd "$root"
cargo zigbuild --release --locked --target "$target" -p softes664-scope --no-default-features >&2
target_dir=$(cargo metadata --format-version 1 --no-deps |
    sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
echo "$target_dir/$target/release/softes664-scope"
