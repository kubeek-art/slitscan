#!/usr/bin/env bash
# Installs the build packages (Debian, Ubuntu, Raspberry Pi OS).
# Usage: ./install-deps.sh [--cross] [--runtime]
#   (none)     native build
#   --cross    adds the arm64 cross compiler (not needed with build-arm64.sh --docker)
#   --runtime  only what is needed to run an already compiled binary
set -euo pipefail

cross=0 runtime=0
for a in "$@"; do
    case $a in
        --cross) cross=1 ;;
        --runtime) runtime=1 ;;
        *) sed -n '2,7p' "$0"; exit 1 ;;
    esac
done

command -v apt-get >/dev/null || { echo "This script needs apt. Equivalents elsewhere: gcc, g++, ffmpeg, curl." >&2; exit 1; }
SUDO=
[[ $EUID -eq 0 ]] || SUDO=sudo

# libusb is compiled with the project: neither libusb-dev nor libudev-dev is needed.
pkgs=(ffmpeg libstdc++6)
[[ $runtime -eq 1 ]] || pkgs+=(build-essential curl ca-certificates)
[[ $cross -eq 0 ]] || pkgs+=(gcc-aarch64-linux-gnu g++-aarch64-linux-gnu)
$SUDO apt-get update
$SUDO apt-get install -y --no-install-recommends "${pkgs[@]}"

[[ $runtime -eq 0 ]] || exit 0
if ! command -v cargo >/dev/null && [[ ! -x $HOME/.cargo/bin/cargo ]]; then
    echo "Installing Rust (rustup)..."
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
fi
export PATH="$HOME/.cargo/bin:$PATH"
[[ $cross -eq 0 ]] || rustup target add aarch64-unknown-linux-gnu
cargo --version
