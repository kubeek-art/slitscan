#!/usr/bin/env bash
# Builds for x86_64 -> dist/slitcam-x86_64
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export PATH="$HOME/.cargo/bin:$PATH"
[[ $(uname -m) == x86_64 ]] || { echo "This script must run on an x86_64 PC (this is $(uname -m))." >&2; exit 1; }
target=x86_64-unknown-linux-gnu
cargo build --release --locked --target $target
mkdir -p dist
install -m 755 target/$target/release/slitcam dist/slitcam-x86_64
ls -lh dist/slitcam-x86_64
