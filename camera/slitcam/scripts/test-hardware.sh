#!/usr/bin/env bash
# Tests on a real camera (about 30 s), separate from `cargo test`, which only uses the simulator.
# Close any program using the camera first. Some light on the sensor is needed for the flip test.
# Usage: ./test-hardware.sh [test name filter]
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export PATH="$HOME/.cargo/bin:$PATH"
# One at a time: there is only one camera.
exec cargo test --release "hardware_${1:-}" -- --ignored --nocapture --test-threads=1
