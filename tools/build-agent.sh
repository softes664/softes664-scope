#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Build a static Linux (x86_64, musl) program and print its path.
#
# Usage: tools/build-agent.sh [PACKAGE]
#   softes664-scope          the capture agent and the command line, without the GUI (the default)
#   softes664-capture-agent  the capture recorder
#   softes664-traffic-sender  the traffic sender
#   scope-analyze            the capture analyzer, a workspace of its own, built in target/analyzer
#   scope-traffic            the traffic generator
#   card_check, gen_scenario  the examples of scope-file that tools/card-check.sh needs
#   fake_recorder            the stand-in recorder of the disk-full check
# Exit status: 0 built, 1 a tool is missing or the build failed, 2 usage.
set -euo pipefail

usage() {
    local packages="softes664-scope|softes664-capture-agent|softes664-traffic-sender|scope-analyze"
    packages+="|scope-traffic|card_check|gen_scenario|fake_recorder"
    echo "usage: tools/build-agent.sh [$packages]" >&2
    exit 2
}

[ $# -le 1 ] || usage
package=${1-softes664-scope}
target_dir=
case $package in
softes664-scope) options=(-p "$package" --no-default-features) built=$package ;;
softes664-capture-agent | softes664-traffic-sender | scope-traffic) options=(-p "$package") built=$package ;;
scope-analyze)
    target_dir=target/analyzer
    options=(--manifest-path crates/scope-analyze/Cargo.toml --target-dir "$target_dir")
    built=$package
    ;;
card_check | gen_scenario)
    options=(-p scope-file --example "$package") built=examples/$package
    ;;
fake_recorder)
    options=(-p softes664-scope --no-default-features --example "$package") built=examples/$package
    ;;
*) usage ;;
esac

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
cargo zigbuild --release --locked --target "$target" "${options[@]}" >&2
if [ -n "$target_dir" ]; then
    target_dir=$root/$target_dir
else
    target_dir=$(cargo metadata --format-version 1 --no-deps |
        sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
fi
echo "$target_dir/$target/release/$built"
