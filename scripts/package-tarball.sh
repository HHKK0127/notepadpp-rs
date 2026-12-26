#!/usr/bin/env bash
# Build a distributable tarball of notepadpp-rs for Linux x86_64.
#
# Usage: scripts/package-tarball.sh
# Output: target/package/notepadpp-rs-<version>-x86_64-linux.tar.gz
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

cargo build --release --locked

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
name="notepadpp-rs-${version}-x86_64-linux"
stage="target/package/${name}"

rm -rf "$stage"
mkdir -p \
    "$stage/bin" \
    "$stage/share/applications" \
    "$stage/share/icons/hicolor/scalable/apps" \
    "$stage/share/doc/notepadpp-rs"

cp target/release/notepadpp-rs "$stage/bin/"
cp packaging/notepadpp-rs.desktop "$stage/share/applications/"
cp packaging/notepadpp-rs.svg \
    "$stage/share/icons/hicolor/scalable/apps/notepadpp-rs.svg"
cp LICENSE NOTICE THIRD-PARTY.md README.md "$stage/share/doc/notepadpp-rs/"

tar -C target/package -czf "target/package/${name}.tar.gz" "$name"
echo "wrote target/package/${name}.tar.gz"
