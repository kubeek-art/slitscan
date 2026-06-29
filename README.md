# Slitscan & Average Image Tools

This project provides a collection of Python scripts for generating artistic images from video sequences or image frames, including slitscan effects and pixel averaging composites.

## Table of Contents

- [Features](#features)
- [Requirements](#requirements)
- [Installation](#installation)
- [Usage](#usage)
    - [Slitscan Generator (`slitscan.py`)](#1-slitscan-generator-slitscanpy)
    - [Average Image Generator (`average.py`)](#2-average-image-generator-averagepy)
    - [Video Frame Extractor (`video/convert2img.py`)](#3-video-frame-extractor-videoconvert2imgpy)
    - [Blender Rendering Scripts](#4-blender-rendering-scripts)
- [Concepts & Process](#concepts--process)
- [References](#references)

## Features

- **Slitscan Generation**: Create vertical or horizontal slitscan images with fixed or moving slice positions.
- **Pixel Averaging**: Combine multiple frames into a single image using `mean`, `median`, `min`, or `max` operations.
- **Video Extraction**: Easily convert MP4 or other video formats into image sequences.
- **Blender Integration**: Scripts for automated frame rendering within Blender scenes.

## Requirements

- Python 3.x
- OpenCV (`opencv-python`)
- NumPy

## Installation

```bash
pip install opencv-python numpy
```

## Usage

### 1. Slitscan Generator (`slitscan.py`)

Generates a slitscan image by taking a slice of pixels from each frame of a sequence.

#### Command Line Arguments:
- `input_dir`: Directory containing the input image frames.
- `--output_dir`: Directory to save the output image (default: `outputs`).
- `--mode`: `vertical` (default) or `horizontal`.
- `--start`: Start frame index (default: 0).
- `--end`: End frame index (default: last frame).
- `--pos`: Position of the slice (default: center).
- `--pos_end`: End position of the slice for a **moving slitscan** (interpolates from `--pos` to `--pos_end`).
- `--size`: Size of the slice in pixels (default: 1).
- `--reverse`: Process frames in reverse order.
- `--iterations`: Number of times to repeat the frame sequence.

#### Example:
```bash
# Basic vertical slitscan at center
python3 slitscan.py path/to/frames

# Horizontal slitscan with 5px slice and 2 iterations
python3 slitscan.py path/to/frames --mode horizontal --size 5 --iterations 2

# Moving slitscan from left (0) to right (1920)
python3 slitscan.py path/to/frames --pos 0 --pos_end 1920
```

---

### 2. Average Image Generator (`average.py`)

Generates a composite image by applying statistical operations across all pixels in a frame sequence.

#### Command Line Arguments:
- `input_dir`: Directory containing the input image frames.
- `--output_dir`: Directory to save the output image (default: `outputs`).
- `--mode`:
    - `mean`: Standard average (creates a long-exposure effect).
    - `median`: Effective for removing moving objects or noise.
    - `min`: Keeps the darkest pixels (darken blend).
    - `max`: Keeps the brightest pixels (lighten blend, useful for star trails).
- `--start`: Start frame index.
- `--end`: End frame index.
- `--size`: Spatial window size for pre-processing blur (default: 1).

#### Example:
```bash
# Generate a median average image
python3 average.py path/to/frames --mode median

# Generate a "star trail" style image using max
python3 average.py path/to/frames --mode max
```

---

### 3. Video Frame Extractor (`video/convert2img.py`)

Extracts all frames from a video file into a dated folder.

#### Usage:
```bash
python3 video/convert2img.py path/to/video.mp4 --output_root video/output
```
*Note: The output folder will be named `<video_name>_<timestamp>`.*

---

### 4. Blender Rendering Scripts

Located in the `blender/` folder, these scripts can be run inside Blender to automate the rendering of frame sequences.

- `blender_script_bouquet.py`: Renders frames for the bouquet scene.
- `blender_script_train.py`: Renders frames for the train scene.

## Concepts & Process

For a detailed explanation of the slitscan technique, the rolling shutter effect, and how different averaging modes work, please refer to the [Process Documentation](docs/process.md).

## References
- [Paul Bourke - Slitscan Photography](https://www.paulbourke.net/miscellaneous/slitscan/)
