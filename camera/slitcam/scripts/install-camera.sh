#!/usr/bin/env bash
# Installs the udev rule for ZWO cameras: access without root + 200 MB of USB memory.
# Usage: sudo ./install-camera.sh [--uninstall]
set -euo pipefail

RULE=70-zwo-asi.rules
DEST=/etc/udev/rules.d/$RULE
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

if [[ $EUID -ne 0 ]]; then
    echo "Run with sudo: sudo $0 $*" >&2
    exit 1
fi

if [[ ${1:-} == --uninstall ]]; then
    rm -f "$DEST"
    udevadm control --reload-rules
    echo "Rule removed."
    exit 0
fi

getent group plugdev >/dev/null || groupadd --system plugdev
install -m 644 "$here/$RULE" "$DEST"

user=${SUDO_USER:-}
if [[ -n $user && $user != root ]] && ! id -nG "$user" | tr ' ' '\n' | grep -qx plugdev; then
    usermod -aG plugdev "$user"
    echo "User $user added to the plugdev group (takes effect at the next login)."
fi

udevadm control --reload-rules
udevadm trigger --action=add --subsystem-match=usb --attr-match=idVendor=03c3

# Apply now, without waiting for the next plug-in; never lower a larger value.
param=/sys/module/usbcore/parameters/usbfs_memory_mb
if [[ -w $param && $(cat $param) -ne 0 && $(cat $param) -lt 200 ]]; then
    echo 200 > $param
fi

echo "Rule installed: $DEST"
echo "Unplug the camera, plug it in again, then run: slitcam doctor"
