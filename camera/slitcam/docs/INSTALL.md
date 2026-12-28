# Installation

## 1. Camera

```bash
sudo ./scripts/install-camera.sh
```

The script installs `/etc/udev/rules.d/70-zwo-asi.rules`, which gives access to the camera without root (`plugdev` group) and raises the kernel USB memory from 16 to 200 MB, as ZWO requires. It adds the user to `plugdev` if needed, in which case you must log in again. `--uninstall` removes the rule.

**Unplug the camera and plug it in again**, then check with `slitcam doctor`.

The `asi.rules` file of SDK 1.42 has Windows line endings, so prefer this one. Both can coexist.

### Connections

- **USB 3**: blue port and USB 3 cable. Over USB 2, the full sensor drops from 47 to 5 fps. On a Raspberry Pi 4 or 5, use the blue ports.
- **12 V, 3 A** (5.5 × 2.1 mm plug, centre positive): needed for cooling. ZWO warns that a supply outside 11-14 V can destroy the camera.

## 2. Building on a PC (x86_64)

```bash
./scripts/install-deps.sh      # build-essential (with GNU ld), ffmpeg, Rust
./scripts/build-x64.sh         # -> dist/slitcam-x86_64
```

The SDK is looked up in `../ASI_linux_mac_SDK_V1.42`; set `ASI_SDK_DIR=/other/path` to use another one. The SDK and libusb are included in the binary: there is nothing else to copy.

The binary needs a glibc at least as recent as the one on the build PC.

## 3. Building for arm64

| Method | Command | Note |
|---|---|---|
| Docker (recommended) | `./scripts/build-arm64.sh` | Nothing to install besides Docker |
| Cross compiler | `./scripts/install-deps.sh --cross` then `./scripts/build-arm64.sh --host` | May need a glibc too recent for the target |
| On the arm64 machine | `./scripts/install-deps.sh` then `./scripts/build-arm64.sh` | Slower, always compatible |

Result: `dist/slitcam-aarch64`. The Docker build needs glibc 2.34: Raspberry Pi OS 12 (64-bit), Debian 12, Ubuntu 22.04 or later. For older systems, build on the machine.

The system must be **64-bit**: `uname -m` must print `aarch64`.

## 4. Installing on a Raspberry Pi

```bash
# from the PC
scp dist/slitcam-aarch64 pi@raspberrypi:slitcam
scp -r scripts pi@raspberrypi:slitcam-scripts

# on the Pi
sudo install slitcam /usr/local/bin/slitcam
./slitcam-scripts/install-deps.sh --runtime
sudo ./slitcam-scripts/install-camera.sh
slitcam doctor
```

To start the interface at boot, adapt `scripts/slitcam.service` (instructions at the top of the file).

## Troubleshooting

| Symptom | What to try |
|---|---|
| `no ZWO camera found` | `lsusb` must show `03c3`. If not: cable, port, hub |
| Access denied in `doctor` | Plug the camera in again, log in again |
| Found but does not open | Another program is using it (ASIStudio, another instance) |
| 480 Mbit/s link | USB 2 port or cable |
| `no more frames` | Lower `--bandwidth` (80, 60…), avoid hubs, try another cable |
| `GLIBC_2.xx not found` | Build on the target machine, or with Docker |
| `Address already in use` | Another port: `--listen 127.0.0.1:8081` |
