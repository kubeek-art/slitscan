# slitcam

High-speed capture and slitscan for ZWO ASI cameras on Linux x86_64 and arm64: a command line and a web interface in one binary.

- **[Installation](docs/INSTALL.md)**: camera, packages, build, cross build, Raspberry Pi
- **[Studio](docs/STUDIO.md)**: slitscans, merges and little planets from captures, videos and photos of any device
- **[Performance and slitscan shooting](docs/PERFORMANCE.md)**: ROI, frame rates, exposure, hardware

> **Status**: tested on x86_64 with a real ASI585MC Pro and with the built-in simulator (`--sim`). The arm64 binary has only run emulated, with the simulator. Cooling has not been tested on the real camera.

Measured with the ASI585MC Pro: 46.7 fps on the full sensor, **1680 fps in 3840×2**, no frame lost ([details](docs/PERFORMANCE.md)).

## Quick start

```bash
./scripts/install-deps.sh              # packages + Rust
sudo ./scripts/install-camera.sh       # USB permissions; plug the camera in again afterwards
./scripts/build-x64.sh                 # -> dist/slitcam-x86_64
sudo install dist/slitcam-x86_64 /usr/local/bin/slitcam

slitcam doctor                         # is the installation right?
slitcam info                           # camera capabilities and controls
slitcam serve                          # interface on http://127.0.0.1:8080
```

Without a camera, add `--sim` to `list`, `info`, `snap`, `record`, `bench` or `serve`: a train crosses the frame from right to left.

## Commands

| Command | Purpose |
|---|---|
| `list`, `info`, `doctor` | Cameras, controls, diagnosis |
| `snap` | Single-exposure stills, time-lapse |
| `record` | Continuous stream: raw video, image sequence, movie, slitscan |
| `bench` | Real frame rate for each ROI size |
| `serve` | Web interface |
| `render`, `planet` | Studio on the command line: slitscan, merge, frame export, projection |
| `convert` | SER to images, movie or slitscan |

`slitcam <command> --help` lists every option. Ctrl-C stops cleanly and finalizes the files; a second Ctrl-C quits at once.

### Examples

```bash
# 16-bit still, and DNG
slitcam snap -e 5ms -g 100 --type raw16 -f tiff
slitcam snap -e 5ms --type raw16 -f dng

# Time-lapse: 500 stills, one every 5 s
slitcam snap -e 10ms --count 500 --interval 5s -f jpg

# 30 s of full sensor, lossless, timestamped
slitcam record -e 2ms -d 30s -f ser

# Thin ROI over the full length: 2 rows, or 16 columns, with an optional position
slitcam record -e 500us --line h:2 -d 20s
slitcam record -e 2ms --line v:16@1920 -d 20s

# Camera faster than needed: keep 100 frames per second, evenly spaced
slitcam record --line h:2 -e 500us --fps 100 --duration 30s

# Live slitscan: the whole ROI (2 rows) of every frame
slitcam record -e 500us --line h:2 -f slitscan --slit-size 0

# Moving slit: crosses the frame in 1000 frames
slitcam record -e 5ms -f slitscan --slit-axis col --slit-pos 0 --slit-pos-end 3839 --frames 1000

# Record first, try several slits later
slitcam render path/to/train.ser --pos 900 --size 4 --every 2
slitcam render path/to/train.ser --fit steady      # real proportions
slitcam convert path/to/train.ser -f mp4 --fps-out 25
```

### Controls

The common ones have their own option (`-e/--exposure`, `-g/--gain`, `--bandwidth`, `--high-speed`, `--cool`). All others go through `--set name=value`, using the names shown by `slitcam info`: `--set wb_r=60 --set offset=20`.

`--cool -5` targets −5 °C and waits until it is reached (except with `serve`). Cooling is turned off when the program exits.

## Formats

| Format | Content | Use |
|---|---|---|
| `ser` (default) | Raw mosaic + time of each frame | **Highest frame rate.** Read by Siril, PIPP, ffmpeg, `slitcam convert` |
| `raw` | Raw pixels only | Custom processing; dimensions are in `capture.json` |
| `png`, `tiff`, `jpg` | Demosaiced colour images | Directly usable by `slitscan.py` |
| `dng` | Raw mosaic, one file per frame | Raw developers (darktable, RawTherapee) |
| `mp4`, `hevc`, `prores`, `ffv1` | Movie, through ffmpeg | `--fps-out 25` for slow motion; `ffv1` is lossless |
| `slitscan` | Image built live | PNG, TIFF or JPEG (`--slit-ext`), 16-bit with `--type raw16` |

Each capture has its own directory, `<date>_<time>_<identifier>_<name>/`, with a `capture.json` file: camera, ROI, controls, number of frames, error if any.

Pixel types (`--type`): `raw8` (fast), `raw16` (full dynamic range, twice the data), `rgb24`, `y8`.

Good to know:

- timestamps are the **arrival** time of the frame in the computer, not the start of the exposure;
- the DNG colour matrix is generic, not a calibration of the sensor: set the white balance when developing;
- `flip` shifts the Bayer pattern; this is handled automatically. If colours are still wrong, force it with `--bayer`;
- a long slitscan is split into images of 20,000 lines (`--slit-chunk`), which bounds memory use.

With the existing Python script, from the repository root:

```bash
slitcam record -e 2ms --frames 2000 -f png -n train
python -c "from slitscan import create_slitscan; create_slitscan('captures/<capture directory>', 'outputs')"
```

## Web interface

- preview, 1:1 zoom for focusing, sharpness figure, histogram, saturated pixels;
- every camera control, adjustable while capturing;
- ROI by numbers, by drawing a frame with the mouse, or with buttons from 2 to 1080 rows and 16 to 128 columns;
- **Guides** to position the camera by hand: grid, movable reference lines, direction of the subject, live tilt angle ([how to](docs/PERFORMANCE.md#positioning-guides));
- number of frames kept per second, when the camera is faster than needed;
- recording in every format, slitscan preview while it is being built, file-less dry run;
- **Studio** tab: slitscans from recordings and other footage, with instant preview and real proportions from the measured speed of the subject ([guide](docs/STUDIO.md));
- **Captures** and **Results** tabs: search, filters, favourites, names, trash ([guide](docs/STUDIO.md#managing-captures-and-results));
- frame rate, data rate, regularity (p99), lost frames, buffer, temperature, disk.

The preview does not slow the capture down: it takes the latest frame and skips the others.

**Security**: the interface has no password and only listens on the machine itself. For remote access, prefer a tunnel: `ssh -L 8080:127.0.0.1:8080 pi@raspberrypi`. `--listen 0.0.0.0:8080` opens it to the whole local network; use it on trusted networks only. Requests are only accepted for an IP address, `localhost` or the machine's own name (also with `.local`); add others with `--allowed-host NAME`.

## How it works

```
capture thread ──> recycled buffers ──> writer thread (+ encoders)
 (the only one          │
  using the camera)     └─> latest frame ──> preview ──> browser
```

If the disk or the encoder falls behind, frames wait in memory (`--buffer-mb`, 1 GB by default). Once the buffer is full they are lost **and counted**. Recording stops cleanly when less than 500 MB of disk is left or when the camera is unplugged.

| File | Role |
|---|---|
| `src/asi.rs` / `src/sim.rs` | Real camera (SDK) / simulated camera |
| `src/engine.rs` | Capture thread, commands, statistics |
| `src/record.rs` | Recording, slitscan |
| `src/formats.rs`, `src/image.rs` | Files, demosaicing |
| `src/source.rs`, `src/studio.rs` | Reading videos, image folders and SER; slitscan, merge, projection |
| `src/proxy.rs`, `src/motion.rs` | Reduced copy of a set in memory; speed of the subject |
| `src/level.rs` | Tilt of the lines of the scene |
| `src/shelf.rs`, `web/gallery.html` | Names, favourites and trash; Captures and Results tabs |
| `src/library.rs`, `web/studio.html` | Studio: sets, preview, recipes, render queue |
| `src/hardware_tests.rs` | Tests on a real camera |
| `src/web.rs`, `web/index.html` | Web interface |

## Tests

```bash
cargo test --release           # simulator only, no camera needed
./scripts/test-hardware.sh     # real camera, about 30 s; run on demand
```

The hardware tests check opening, frame rates against the model, thin ROIs, `flip` colours, and a 3 s full-rate recording (1.2 GB in the temporary directory, removed afterwards). They never use the cooler. A plain `cargo test` reports them as `ignored`.

## Linker note

`build.rs` forces GNU ld. The x86_64 SDK archive keeps its C++ constructors in a legacy section that `rust-lld`, Rust's default linker, ignores: the program would then hang when opening the camera.
