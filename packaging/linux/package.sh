#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
output=dist/linux
mkdir -p "$output"

cargo deb -p liteauth-app --no-build --no-strip --output "$output/"
cargo generate-rpm -p crates/liteauth-app --output "$output/"
install -m 755 target/release/liteauth "$output/liteauth"
tar -czf "$output/liteauth-linux-x64.tar.gz" -C "$output" liteauth
