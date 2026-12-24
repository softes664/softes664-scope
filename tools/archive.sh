#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Build the release binary for one target and pack it as a release archive.
#
# Usage: tools/archive.sh TARGET OUT_DIR
#   TARGET    one of the release targets below
#   OUT_DIR   a new or empty directory; it receives softes664-scope-<version>-<platform>.tar.gz
#             and SHA256SUMS for that archive
#
#   TARGET                       platform           build
#   aarch64-apple-darwin         macos-arm64        with the viewer
#   x86_64-apple-darwin          macos-x86_64       with the viewer
#   x86_64-unknown-linux-gnu     linux-x86_64       with the viewer
#   x86_64-unknown-linux-musl    linux-x86_64-musl  static, without the viewer (tools/build-agent.sh)
#
# The archive holds one folder, softes664-scope-<version>-<platform>/, with the binary, README.txt
# (tools/archive-readme.txt), LICENSE, NOTICE, THIRD-PARTY-NOTICES.md and THIRD-PARTY-LICENSES.html,
# which cargo about generates for the target and its feature set. The version is the binary
# crate's. Prints the archive's path.
#
# Needs the target installed in the toolchain (rustup target add), cargo-about, and for the musl
# target zig and cargo-zigbuild. cargo about may fetch licence data, so it needs the network.
#
# What it does not reach: it does not run the binary it packs (the release workflow and
# tools/test-archive.sh do that), and the archive is not byte-reproducible: tar records the build's
# file times and gzip its own time.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
usage() {
    echo "usage: tools/archive.sh TARGET OUT_DIR" >&2
    exit 2
}
[ $# -eq 2 ] || usage
target=$1
out=$2

feature_flags=()
case $target in
aarch64-apple-darwin) platform=macos-arm64 ;;
x86_64-apple-darwin) platform=macos-x86_64 ;;
x86_64-unknown-linux-gnu) platform=linux-x86_64 ;;
x86_64-unknown-linux-musl)
    platform=linux-x86_64-musl
    feature_flags=(--no-default-features)
    ;;
*)
    echo "archive: unknown target $target" >&2
    usage
    ;;
esac

if [ -e "$out" ] && [ -n "$(ls -A "$out")" ]; then
    echo "archive: $out is not empty" >&2
    exit 1
fi
if ! command -v cargo-about >/dev/null 2>&1; then
    echo "archive: cargo-about not found; install it with: cargo install --locked cargo-about --features cli" >&2
    exit 1
fi
# OUT_DIR is the caller's, relative to the caller's directory.
mkdir -p "$out"
out=$(cd "$out" && pwd)

cd "$root"
# The package id ends in #<version> or #<name>@<version>.
pkgid=$(cargo pkgid --locked -p softes664-scope)
version=${pkgid##*[#@]}
if [ -z "$version" ] || [ "$version" = "$pkgid" ]; then
    echo "archive: no version for the package softes664-scope in its package id" >&2
    exit 1
fi

# The binary names no build machine's paths: the checkout and the cargo home are remapped in its
# panic and debug locations. This replaces any RUSTFLAGS of the caller for this build.
cargo_home=${CARGO_HOME:-$HOME/.cargo}
sep=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$root=/build$sep--remap-path-prefix=$cargo_home=/cargo"
unset RUSTFLAGS

if [ "$target" = x86_64-unknown-linux-musl ]; then
    binary=$(tools/build-agent.sh)
else
    cargo build --release --locked --target "$target" -p softes664-scope >&2
    target_dir=$(cargo metadata --format-version 1 --no-deps --locked |
        sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
    binary=$target_dir/$target/release/softes664-scope
fi

name=softes664-scope-$version-$platform
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
dir=$stage/$name
mkdir "$dir"
install -m 755 "$binary" "$dir/softes664-scope"
install -m 644 tools/archive-readme.txt "$dir/README.txt"
for f in LICENSE NOTICE THIRD-PARTY-NOTICES.md; do
    install -m 644 "$f" "$dir/$f"
done
cargo about generate --locked --fail -c tools/about.toml --target "$target" ${feature_flags[@]+"${feature_flags[@]}"} \
    -o "$dir/THIRD-PARTY-LICENSES.html" tools/about.hbs >&2
chmod 644 "$dir/THIRD-PARTY-LICENSES.html"

# The archive records no local user or group: owner 0, no names. COPYFILE_DISABLE keeps macOS
# tar from adding ._ metadata files.
if [[ $(tar --version 2>/dev/null) == *"GNU tar"* ]]; then
    owner_flags=(--owner=0 --group=0 --numeric-owner)
else
    owner_flags=(--uid 0 --gid 0 --numeric-owner)
fi
COPYFILE_DISABLE=1 tar "${owner_flags[@]}" -C "$stage" -czf "$out/$name.tar.gz" "$name"
if command -v sha256sum >/dev/null 2>&1; then
    (cd "$out" && sha256sum "$name.tar.gz" >SHA256SUMS)
else
    (cd "$out" && shasum -a 256 "$name.tar.gz" >SHA256SUMS)
fi
echo "$out/$name.tar.gz"
