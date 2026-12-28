# Studio

The Studio turns existing footage into slitscans, merged images and "little planets". It does what `slitscan.py`, `average.py`, `convert2img.py` and `tools/` do, with an instant preview and without extracting videos to PNG first.

```bash
slitcam serve --library /media/data/videos              # camera and Studio
slitcam serve --library /media/data/videos --no-camera  # Studio alone
```

Then open the **Studio** tab, or http://127.0.0.1:8080/studio. `--library` can be repeated. The capture directory is always included.

- A **set** is the source: a video, a folder of images, or a SER recording. The Studio only reads sets, it never modifies or copies them.
- A **recipe** is a group of settings with a name. It works with any set.
- A **result** is the image, stored with the recipe and the source that made it.

## Settings

| Setting | Effect |
|---|---|
| First, Last | Part of the set to use. "Start here" and "End here" take the frame shown |
| **Keep one frame out of N** | Uses every 2nd, 3rd, 4th... frame |
| **Pixels taken** | Pixels kept from each frame, across the slit. For a scan 10 px thick, enter 2 to use only 2 of them. 0 = all |
| **Proportions** | Fixed number of pixels, or real proportions from the measured speed (below) |
| Position | Centre of the slit. You can also drag it on the image |
| Moving slit | The slit travels from the first position to the second |
| Orientation, Direction of time | Vertical or horizontal slit; time to the right or downwards |
| Reverse, Repeat | Newest frame first; sequence repeated N times |
| Merged frames | Mean, median, brightest or darkest value of each pixel, with optional blur |
| Separate frames | Exports the selected frames as image files |
| Little planet | Polar projection of the result, saved as well |

## Proportions

The subject keeps its natural shape when the number of pixels taken from each frame equals the distance it moves between two frames. The **Proportions** setting offers three ways:

| Choice | Use it for |
|---|---|
| fixed number of pixels per frame | Free choice, for the artistic effect. "Measure the right number of pixels" fills in the closest whole number, and the order |
| real, subject at constant speed | Trains, cars. The speed is measured, decimals included |
| real, following speed changes | A subject that accelerates, slows down or stops, or a camera turned by hand |

In both "real" modes, the image is never mirrored, whatever the direction of the subject, and "Keep one frame out of N" is taken into account. The panel shows the measured speed, its curve, and how far the movement is from a right angle with the slit. **Keep only the passage** cuts the frames before and after the subject.

When the measurement fails or looks wrong, type the speed yourself (pixels per frame, negative = to the left or upwards). What it needs:

- a scan at least 8 px thick across the slit, and a subject that moves by less than about a third of that thickness between two frames (up to two thirds from 64 px). For 5 px per frame, record 16 px or more. **A scan 2 px thick cannot be measured**: record a thicker one, or type the speed;
- a subject with some contrast that fills a good part of the slit;
- one speed at a time: objects at other distances, or crossing the other way, keep the wrong proportions. The still background is always drawn as stripes;
- patterns that repeat (windows, sleepers) can mislead it when the subject is very fast: compare with a detail you know, such as a wheel, which must be round.

With a fixed number of pixels: if you keep one frame out of 3, take 3 times more. When the subject looks doubled or cut into strips, take fewer pixels; when it looks squeezed, take more. If each strip looks mirrored, tick "Reverse the order".

## Preview and rendering

The preview is computed from a reduced copy kept in memory (2 GB at most). The render reads the source again at full resolution, with 16-bit output for 16-bit or 10-bit sources. Checked recipes are rendered together, in a single read.

Renders and set loading **pause while the camera records**: running together, they were measured to slow the camera down and lose frames. This only works inside one `slitcam serve`: do not run `slitcam render` in a terminal during a capture.

## Managing captures and results

Two tabs next to the Studio, with the same tools:

- **Captures**: recordings, sequences and stills made with the camera, and the footage of the `--library` folders.
- **Results**: everything generated, by the Studio or live while recording (slitscan format). "Settings" opens the source in the Studio with the settings of that result.

| Action | Details |
|---|---|
| Search, filters, sorting | By name, favourite, type, origin or source; newest, oldest, name, size |
| Favourites | ★ on a card. Favourite sets come first in the Studio |
| Rename | Changes the name shown, and the name given to the next results. **Files keep their name on disk**, so results never lose their source. An empty name brings the original back |
| Delete | Moves to the trash, with "Undo". Select several cards to delete or mark them together |
| Trash | Restore, or delete for good. Items in the trash still use disk space |

Footage from `--library` folders can be renamed and marked, but never deleted by slitcam. A capture used by a render, or still being recorded, cannot be deleted. Deleting a capture keeps its results, which can then no longer be computed again.

Names and favourites are in `captures/studio/library.json`, deleted items in `captures/.trash/`.

## Using footage from another device

Any camera, phone or GoPro will do. There is nothing to import: put the files in a folder and give that folder to `--library`.

```
my-scans/                        slitcam serve --library my-scans
├── train-gopro.mp4              one set per video
├── bouquet/                     one set per folder of images
│   ├── IMG_0001.JPG
│   └── IMG_0002.JPG ...
└── 2026-06/station/clip.mov     subfolders work, 3 levels deep
```

Click **Refresh** after adding files.

**Accepted files**

- video: `mp4`, `mov`, `mkv`, `avi`, `m4v`, `webm`, `mts`, `m2ts`;
- images: `jpg`, `png`, `tiff`, `bmp`, 8 or 16 bits, at least two per folder;
- `ser`, from any astronomy capture program.

**Folders of images**

- One folder = one sequence. Do not mix two scenes.
- Images are used in the order of their names, and `img_9` comes before `img_10`. Beware of cameras whose counter restarts: `IMG_9999` then `IMG_0001` would be in the wrong order. Rename them by shooting date:
  ```bash
  exiftool '-FileName<DateTimeOriginal' -d '%Y%m%d_%H%M%S%%-c.%%e' my-scans/bouquet
  ```
  This renames your files: work on a copy. The date has a one-second resolution, so do not use it for bursts.
- All images must have the size of the first one. Others are left black in a slitscan, ignored in a merge, and counted as unreadable.
- Symbolic links are ignored in a library.

**Files to convert first**

```bash
# iPhone photos (HEIC), in a new folder
mkdir -p jpg && for f in *.HEIC; do heif-convert -q 95 "$f" "jpg/${f%.*}.jpg"; done     # package libheif-examples

# Camera RAW files (CR2, CR3, NEF, ARW...) to 16-bit TIFF: use darktable or RawTherapee,
# with the same development settings for every image.
```

**Shooting tips**

- Use a tripod, and turn electronic stabilization off: it moves the slit.
- Lock exposure, focus and white balance. Otherwise bands appear in the image.
- Prefer the highest frame rate (120 or 240 fps) and a short exposure. Slow-motion files work as they are: only the frames count, not the playback speed.
- Phones often film at a variable frame rate. It is supported, frames are counted one by one, but the time axis is then slightly uneven.
- Turn the camera so that the subject crosses the slit at a right angle.

## Where files go

Each capture and each result has its own directory, named `<date>_<time>_<identifier>_<name>`. The identifier is random, so two directories never share a name.

```
captures/
├── 2026-12-28_16-34-08_9cc93b42_train/
│   ├── 2026-12-28_16-34-08_9cc93b42_train.ser      (or frame_000000000.png, ... for a sequence)
│   └── capture.json                                camera, ROI, exposure, gain, frames, losses
└── studio/
    ├── 2026-12-28_16-40-51_3a93407e_train_blue/
    │   ├── 2026-12-28_16-40-51_3a93407e_train_blue.png
    │   ├── 2026-12-28_16-40-51_3a93407e_train_blue_planet.png
    │   └── recipe.json                             source, frames used, all settings
    ├── recipes.json                                saved recipes
    └── library.json                                names and favourites
```

`recipe.json` contains:

- `source`: path, size, number of frames, date, and the whole `capture.json` when the source comes from slitcam;
- `used`: first and last frame, one out of N, count, and the file names for a folder of images;
- `recipe`: every setting.

The source is referenced, not copied: keep it if you want to compute the image again. In the Studio, **Settings** on a result reopens its set with its recipe.

## Command line

```bash
slitcam render train.mp4                                          # vertical slit, centre, 1 px
slitcam render train.mp4 --start 5093 --end 6093 --size 3 --pos 900
slitcam render capture.ser --axis row --size 2 --every 3          # 2 px of the scan, 1 frame out of 3
slitcam render train.mp4 --fit steady                             # real proportions, measured speed
slitcam render turntable.mp4 --fit follow                         # same, following speed changes
slitcam render train.mp4 --speed -7.5                             # same, speed known: 7.5 px per frame to the left
slitcam render photos/ --pos 0 --pos-end 1919                     # moving slit
slitcam render train.mp4 --mode average --merge median
slitcam render train.mp4 --mode frames --every 10 -f jpg          # export frames
slitcam render train.mp4 --size 3 --planet --planet-size 3000 --planet-rotate 180
slitcam planet panorama.png --planet-rotate 90

# Recipes: from a file, from a result, or saved in the web interface. Options override them.
slitcam render a.mp4 --size 3 --every 2 --save-recipe train.json
slitcam render b.mp4 --recipe train.json --pos 700
slitcam render b.mp4 --recipe captures/studio/<result>/recipe.json
slitcam render b.mp4 --recipe captures/studio/recipes.json:blue --recipe captures/studio/recipes.json:red
```

Results go to `outputs/` (`-o`). `slitcam render --help` lists every option.

## Compared with the Python scripts

Checked on the same 60 frames: slitscans (all options), median, minimum and maximum are **identical to the pixel**. The mean is rounded instead of truncated, blur is rounded slightly differently (1 level at most), and the planet interpolation differs by up to 4 levels out of 255.

One difference: a slit too close to the edge is moved inside the frame instead of leaving black. `--pos` means the same as `slice_pos`.

Speed on the test PC: 1001 frames of a 1080p GoPro video took 3.2 s straight from the MP4, seek included.

Limits: 65,535 frames for a merged image; JPEG output up to 65,535 px per side; the image must fit in memory (checked before starting).
