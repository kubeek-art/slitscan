# Performance and slitscan shooting

## The height sets the frame rate

The sensor is read row by row. Reducing the ROI height speeds it up; reducing the width changes almost nothing, unless USB is the limit.

Measured on 2026-12-28 with an ASI585MC Pro, SDK 1.42, USB 3, x86_64 PC, 32 µs exposure, no frame lost:

| ROI | RAW8 fps | RAW16 fps |
|---|---|---|
| 3840×2160 | 46.7 | 23.3 (USB limit) |
| 3840×1080 | 91.4 | 46.7 (USB limit) |
| 3840×720 | 133.6 | – |
| 3840×480 | 192.9 | – |
| 3840×240 | 347 | 213 (USB limit) |
| 3840×128 | 554 | – |
| 3840×64 | 840 | 740-760 (USB limit) |
| 3840×32 | 1132 | – |
| 3840×16 | 1371 | 1371 |
| 3840×8 | 1532 | – |
| 3840×4 | 1628 | – |
| **3840×2** | **1680** | **1680** |
| 16×2160 | 46.9 | – |

This follows `frame time = 9.6 µs × (height + 60)`, with USB topping out at about 387 MB/s. The simulator uses the same two rules. They match ZWO's published table, which stops at 240 rows.

What this means:

- **thin rows are extremely fast, thin columns are not**: 16×2160 runs no faster than the full sensor;
- going below 16 rows gains little: 16 rows give 21,900 rows/s, 2 rows only 3,360;
- in thin ROIs, RAW16 costs nothing: use it;
- the 10-bit readout (`--high-speed`) is no faster at any size, so it is off by default.

Smallest ROIs: **3840×2** and **16×2160**. The SDK also accepts a width of 8, but the camera then never sends a frame, so `slitcam` uses at least 16.

To measure your own setup (another PC, a Raspberry Pi, another camera):

```bash
slitcam bench -e 32us                                   # rows
slitcam bench -e 32us --vertical --sizes 128,64,32,16   # columns
slitcam bench -e 32us --type raw16
```

## Orienting the camera

The slit must be **perpendicular to the motion**.

| | Horizontal slit (`--line h:2`) | Vertical slit (`--line v:16`) |
|---|---|---|
| Frame rate | up to 1680 fps | 47 fps |
| Thinnest | 2 px | 16 px (thinner with `--slit-size`) |
| Slit length | 3840 px | 2160 px |
| Subject moving horizontally | **camera rotated by 90°** | camera upright |

For a train, a car or passers-by, rotate the camera by 90° and use `--line h:N`. `--time-axis x` (default) puts time back on the horizontal axis. If the subject comes out upside down or mirrored, rotate the camera the other way or flip the final image.

### Positioning guides

The camera is oriented by hand. On the Camera page, the **Guides** button helps to set it straight:

1. Show the full sensor: the guides are hidden on strips of 128 rows or fewer.
2. Choose how the subject moves in the image. A green arrow shows the movement, a dashed line the slit it needs, and a note says whether the camera should be turned by 90°.
3. Turn the camera until the angle in the corner of the image is green (under 0.15°). It is measured on the straight lines in view (rails, platform, horizon, walls), and the arrow gives the direction to turn, seen from behind the camera.
4. If no straight line is detected, add a line, drag it onto a rail or a platform edge, and turn the camera until both are parallel. The arrow keys move the selected line precisely.
5. Choose the strip of rows. The lines you placed stay at the same place on the sensor.

The angle is accurate to about 0.2°, for tilts under 10°. Aim it at still objects: the rolling shutter slants fast ones. Perspective also slants lines, for example rails that go away from the camera; facing the track avoids this. Settings are kept in the browser.

## Correct proportions

The subject keeps its natural proportions if, between two frames, it moves by as many pixels as the slit is thick:

```
frame rate × thickness = speed of the subject in the image (px/s)
```

Example: a train at 30 m/s, framed at 100 px per metre, moves at 3000 px/s. That takes 1500 fps with a 2 px slit, or 375 fps with an 8 px slit. Rate too high: stretched subject; too low: squeezed subject.

A thick slit needs a lower rate, but objects at other distances show seams. The simplest is to record a 32 or 64 row ROI as SER, then choose **real proportions** in the [Studio](STUDIO.md#proportions): it measures the speed and corrects the image. This needs at least 8 rows, and a subject that moves by less than a third of the strip between two frames.

Exposure also limits the rate: 1000 fps needs less than 1 ms, hence a lot of light, a fast lens, or gain. From gain 200 upwards, this sensor switches to its low-noise mode.

The sensor has a **rolling shutter**: rows are not exposed at the same instant. Over 2160 rows the offset reaches 21 ms and slants fast subjects; over 2 to 16 rows it is negligible.

## Camera faster than needed

If the settings allow 1000 fps but the subject only needs 100, set **Frames kept per second** to 100 on the Camera page, or on the command line:

```bash
slitcam record --line h:2 -e 500us --fps 100
```

The camera keeps its own rate and slitcam only records the frames needed, evenly spaced: 1 out of 10 here. The others are never written, so files are 10 times smaller. The exposure stays short and the subject sharp, whereas slowing the camera down with a longer exposure would blur it.

Any value works, on average over time. When the camera is less than 4 times faster than the value, gaps can be uneven (1, 2, 1, 2...): the page then suggests a regular value. If the camera is slower than the value, every frame is kept. The Studio can also skip frames afterwards ("Keep one frame out of N"): when in doubt, record more.

## Avoiding lost frames

1. **Lost (USB)**: USB 3 cable and port, no hub. Lower `--bandwidth` to 80 or 60, especially on a Raspberry Pi.
2. **Lost (buffer)**: the disk or the encoder is too slow. Record as `ser` and convert later, raise `--buffer-mb`, reduce the ROI.

RAW8 data rates to sustain: 390 MB/s for the full sensor (an NVMe SSD), 270 MB/s at 3840×128, 13 MB/s at 3840×2. A Raspberry Pi SD card only sustains a few tens of MB/s: use an SSD, or a thin ROI.

On the test PC, the full sensor (387 MB/s) was recorded to SER for 15 s, and to PNG for 5 s, without losing a frame. Raspberry Pi performance has not been measured.

The "Lost (USB)" figure comes from the SDK. With the PC overloaded in a thin ROI, it was seen to count only a part of the missing frames: also compare the frame rate with the table above. Do not run heavy programs, `slitcam render` included, during a capture.

## Hardware to plan for

- **UV/IR-cut filter**: the camera window lets near ultraviolet to near infrared through. In daylight, without a filter, colours shift (pale, pinkish foliage and washed-out blacks).
- **Lens and adapter**: M42×0.75 thread, 17.5 mm back focus with the supplied 11 mm ring, 6.5 mm without. T2 adapters exist for Canon EF and Nikon F.
- **Focal length**: the sensor is 11.1 × 6.3 mm. A 50 mm lens frames roughly like a 170 mm on full frame.
- **Sun**: never aim at it without a suitable filter.
- **Condensation**: cooling in humid weather can fog the window; turn on `dew_heater` if the camera offers it. For exposures of a few milliseconds, cooling brings almost nothing.

Sources: [ASI585MC/MM Pro manual](https://i.zwoastro.com/wp-content/uploads/2026/06/04a912015d682f11887ca758deedb947.pdf) and the SDK 1.42 documentation.
