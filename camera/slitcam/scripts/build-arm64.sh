#!/usr/bin/env bash
# Builds for arm64 (Raspberry Pi 4/5, Jetson, Rock...) -> dist/slitcam-aarch64
# Usage: ./build-arm64.sh [--docker | --host]
#   --docker  (default on a PC) builds inside Debian 12: the binary runs with an older glibc
#   --host    system cross compiler (install-deps.sh --cross); the binary may then need
#             a glibc as recent as the one on this PC
# When run directly on an arm64 machine, it does a native build.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export PATH="$HOME/.cargo/bin:$PATH"
target=aarch64-unknown-linux-gnu
mode=${1:---docker}
[[ $(uname -m) != aarch64 ]] || mode=--native

case $mode in
    --docker)
        sdk=$(realpath "${ASI_SDK_DIR:-../ASI_linux_mac_SDK_V1.42}")
        docker build -t slitcam-cross-arm64 -f scripts/Dockerfile.arm64 scripts
        mkdir -p target/docker-arm64/cargo-home
        docker run --rm -u "$(id -u):$(id -g)" \
            -v "$PWD:/work/slitcam" -v "$sdk:/work/sdk:ro" -w /work/slitcam \
            -e ASI_SDK_DIR=/work/sdk \
            -e CARGO_HOME=/work/slitcam/target/docker-arm64/cargo-home \
            -e CARGO_TARGET_DIR=/work/slitcam/target/docker-arm64 \
            slitcam-cross-arm64 cargo build --release --locked --target $target
        out=target/docker-arm64/$target/release/slitcam ;;
    --host)
        command -v aarch64-linux-gnu-g++ >/dev/null || { echo "Compiler not found: scripts/install-deps.sh --cross" >&2; exit 1; }
        cargo build --release --locked --target $target
        out=target/$target/release/slitcam ;;
    --native)
        cargo build --release --locked --target $target --config "target.$target.linker='cc'"
        out=target/$target/release/slitcam ;;
    *) sed -n '2,8p' "$0"; exit 1 ;;
esac

mkdir -p dist
install -m 755 "$out" dist/slitcam-aarch64
ls -lh dist/slitcam-aarch64
