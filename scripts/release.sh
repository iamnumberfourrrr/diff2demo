#!/usr/bin/env bash
# Builds the release binary (UI embedded) and prints its size. Usage: scripts/release.sh [--skip-ui]
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "${1:-}" != "--skip-ui" ]; then
  scripts/build-ui.sh
fi
cargo build --release -p diff2demo
bin=target/release/diff2demo
size=$(wc -c < "$bin" | tr -d ' ')
echo "diff2demo: $size bytes ($(( size / 1024 )) KiB)"
shasum -a 256 "$bin"
