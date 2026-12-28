//! Anything a slitscan can be made from: a video, a folder of images or a SER capture.
//! Sources are only ever read.
use crate::formats::SerReader;
use crate::image::{samples16, thumbnail, Img, Px, Rect};
use anyhow::{anyhow, bail, Context, Result};
use crossbeam_channel::{bounded, Sender};
use image::{DynamicImage, ImageDecoder, ImageReader};
use rayon::prelude::*;
use serde::Serialize;
use std::cmp::Ordering;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Video,
    Images,
    Ser,
}

enum Inner {
    Video { fps: Option<(u64, u64)>, offset: f64 },
    Images(Vec<PathBuf>),
    Ser(SerReader),
}

pub struct Source {
    pub path: PathBuf,
    pub w: usize,
    pub h: usize,
    pub count: u64,
    pub ch: usize,
    /// 16-bit samples
    pub deep: bool,
    pub fps: Option<f64>,
    inner: Inner,
}

/// Which frames to read, and what to keep of each.
#[derive(Clone, Copy, Debug)]
pub struct ReadPlan {
    pub start: u64,
    /// Inclusive
    pub end: u64,
    pub step: u64,
    pub rect: Rect,
    /// Whole frame as 8-bit RGB, divided by these factors (`rect` is then ignored).
    pub reduce: Option<(usize, usize)>,
}

/// Frame number and content; None when the frame could not be read.
pub type Batch = Vec<(u64, Option<Img>)>;

/// All image processing runs here, at low priority: a capture running meanwhile must not suffer.
pub fn pool() -> &'static rayon::ThreadPool {
    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .thread_name(|i| format!("studio-{i}"))
            .start_handler(|_| lower_priority())
            .build()
            .expect("starting the worker threads")
    })
}

static HOLDS: AtomicUsize = AtomicUsize::new(0);

/// While one exists, no source is read in this process. Low priority is not enough: a render at
/// full speed was measured to slow the camera down and to lose frames in thin ROIs.
pub struct Hold(());

impl Hold {
    pub fn new() -> Hold {
        HOLDS.fetch_add(1, Relaxed);
        Hold(())
    }
}
impl Drop for Hold {
    fn drop(&mut self) {
        HOLDS.fetch_sub(1, Relaxed);
    }
}

pub fn held() -> bool {
    HOLDS.load(Relaxed) > 0
}

/// Linux applies this to the calling thread only; its child threads and processes inherit it.
pub fn lower_priority() {
    #[allow(clippy::unnecessary_cast)]
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS as _, 0, 10)
    };
}

fn extension(p: &Path) -> String {
    p.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
}

pub fn is_image(p: &Path) -> bool {
    matches!(extension(p).as_str(), "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp")
}

pub fn file_kind(p: &Path) -> Option<SourceKind> {
    match extension(p).as_str() {
        "ser" => Some(SourceKind::Ser),
        "mp4" | "mov" | "mkv" | "avi" | "m4v" | "webm" | "mts" | "m2ts" => Some(SourceKind::Video),
        _ => None,
    }
}

/// "frame_2" before "frame_10".
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
        let (na, nb) = (digits(a), digits(b));
        if na > 0 && nb > 0 {
            let strip = |s: &[u8]| s.iter().position(|c| *c != b'0').map_or(vec![], |i| s[i..].to_vec());
            let (x, y) = (strip(&a[..na]), strip(&b[..nb]));
            let o = x.len().cmp(&y.len()).then(x.cmp(&y)).then(na.cmp(&nb));
            if o != Ordering::Equal {
                return o;
            }
            (a, b) = (&a[na..], &b[nb..]);
            continue;
        }
        match (a.first(), b.first()) {
            (Some(x), Some(y)) if x == y => (a, b) = (&a[1..], &b[1..]),
            (x, y) => return x.cmp(&y),
        }
    }
}

fn list_images(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut v: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .with_context(|| dir.display().to_string())?
        .flatten()
        .filter(|e| is_image(&e.path()) && !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    v.sort_by(|a, b| natural_cmp(&a.0, &b.0));
    Ok(v.into_iter().map(|e| e.1).collect())
}

/// Applies the EXIF orientation, like every image viewer does.
pub fn load_image(p: &Path) -> Result<DynamicImage> {
    let ctx = || p.display().to_string();
    let mut d = ImageReader::open(p).with_context(ctx)?.with_guessed_format().with_context(ctx)?.into_decoder().with_context(ctx)?;
    let o = d.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut i = DynamicImage::from_decoder(d).with_context(ctx)?;
    i.apply_orientation(o);
    Ok(i)
}

pub fn to_img(i: DynamicImage, ch: usize, deep: bool) -> Img {
    let (w, h) = (i.width() as usize, i.height() as usize);
    let px = match (ch, deep) {
        (1, false) => Px::U8(i.into_luma8().into_raw()),
        (1, true) => Px::U16(i.into_luma16().into_raw()),
        (_, false) => Px::U8(i.into_rgb8().into_raw()),
        (_, true) => Px::U16(i.into_rgb16().into_raw()),
    };
    Img { w, h, ch, px }
}

pub fn layout_of(i: &DynamicImage) -> (usize, bool) {
    let c = i.color();
    (if c.has_color() { 3 } else { 1 }, c.bytes_per_pixel() / c.channel_count() > 1)
}

/// The "file:" prefix keeps ffmpeg from reading a file name as a protocol or an option.
fn file_url(p: &Path) -> std::ffi::OsString {
    let mut u = std::ffi::OsString::from("file:");
    u.push(p);
    u
}

fn ffprobe(p: &Path, args: &[&str]) -> Result<serde_json::Value> {
    let o = Command::new("ffprobe")
        .args(["-v", "error", "-protocol_whitelist", "file", "-select_streams", "v:0", "-of", "json"])
        .args(args)
        .arg(file_url(p))
        .stdin(Stdio::null())
        .process_group(0)
        .output()
        .context("starting ffprobe (is ffmpeg installed? see scripts/install-deps.sh)")?;
    if !o.status.success() {
        bail!("{}: {}", p.display(), String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(serde_json::from_slice(&o.stdout)?)
}

/// `-fps_mode` replaced `-vsync` in ffmpeg 5.1.
fn passthrough() -> [&'static str; 2] {
    static OLD: OnceLock<bool> = OnceLock::new();
    let old = *OLD.get_or_init(|| {
        let v = Command::new("ffmpeg").arg("-version").stdin(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let major = v.split_whitespace().nth(2).unwrap_or("").trim_start_matches('n').split('.').next().and_then(|m| m.parse::<u32>().ok());
        major.is_some_and(|m| m <= 5)
    });
    if old { ["-vsync", "passthrough"] } else { ["-fps_mode", "passthrough"] }
}

impl Source {
    pub fn open(path: &Path) -> Result<Source> {
        let name = path.display();
        let s = if path.is_dir() {
            let files = list_images(path)?;
            let first = files.first().ok_or_else(|| anyhow!("{name}: no image in this folder"))?;
            let i = load_image(first)?;
            let (ch, deep) = layout_of(&i);
            let (w, h) = (i.width() as usize, i.height() as usize);
            Source { path: path.into(), w, h, count: files.len() as u64, ch, deep, fps: None, inner: Inner::Images(files) }
        } else {
            match file_kind(path) {
                Some(SourceKind::Ser) => {
                    let r = SerReader::open(path)?;
                    let f = r.format();
                    let ch = if r.has_colour() { 3 } else { 1 };
                    Source { path: path.into(), w: f.w as usize, h: f.h as usize, count: r.count, ch, deep: f.kind == crate::camera::Kind::Raw16, fps: r.fps(), inner: Inner::Ser(r) }
                }
                Some(_) => Self::open_video(path)?,
                None if path.exists() => bail!("{name}: expected a video, a .ser file or a folder of images"),
                None => bail!("{name}: no such file or folder"),
            }
        };
        if s.count == 0 || s.w == 0 || s.h == 0 {
            bail!("{name}: no frame found");
        }
        Ok(s)
    }

    fn open_video(path: &Path) -> Result<Source> {
        let j = ffprobe(path, &["-show_entries", "stream=width,height,nb_frames,pix_fmt,avg_frame_rate,r_frame_rate,start_time,duration:stream_side_data=rotation:format=start_time,duration"])?;
        let st = &j["streams"][0];
        let (Some(mut w), Some(mut h)) = (st["width"].as_u64(), st["height"].as_u64()) else { bail!("{}: no video stream", path.display()) };
        let quarter = st["side_data_list"].as_array().into_iter().flatten().filter_map(|s| s["rotation"].as_f64()).any(|r| (r / 90.0).round() as i64 % 2 != 0);
        if quarter {
            std::mem::swap(&mut w, &mut h); // ffmpeg rotates the frames it delivers
        }
        let number = |v: &serde_json::Value| v.as_str().and_then(|s| s.parse::<f64>().ok());
        let ratio = |v: &serde_json::Value| -> Option<(u64, u64)> {
            let (a, b) = v.as_str()?.split_once('/')?;
            Some((a.parse().ok()?, b.parse().ok()?)).filter(|(a, b)| *a > 0 && *b > 0)
        };
        let count = match number(&st["nb_frames"]) {
            Some(n) if n > 0.0 => n as u64,
            _ => {
                let j = ffprobe(path, &["-count_packets", "-show_entries", "stream=nb_read_packets"])?;
                number(&j["streams"][0]["nb_read_packets"]).unwrap_or(0.0) as u64
            }
        };
        let (avg, real) = (ratio(&st["avg_frame_rate"]), ratio(&st["r_frame_rate"]));
        let pix = st["pix_fmt"].as_str().unwrap_or("");
        let deep = ["p10", "p12", "p14", "p16", "gray10", "gray12", "gray16", "48", "64"].iter().any(|d| pix.contains(d));
        let offset = number(&st["start_time"]).unwrap_or(0.0) - number(&j["format"]["start_time"]).unwrap_or(0.0);
        // Seeking by time is only exact at a constant frame rate. Containers may announce one
        // wrongly, so the number of frames must also agree with the duration.
        let seconds = number(&st["duration"]).or(number(&j["format"]["duration"])).unwrap_or(0.0);
        let constant = avg.zip(real)
            .filter(|(a, r)| a.0 * r.1 == r.0 * a.1 && (seconds * a.0 as f64 / a.1 as f64 - count as f64).abs() < 1.5)
            .map(|(a, _)| a);
        Ok(Source {
            path: path.into(), w: w as usize, h: h as usize, count, ch: 3, deep,
            fps: avg.map(|(a, b)| a as f64 / b as f64),
            inner: Inner::Video { fps: constant, offset },
        })
    }

    pub fn kind(&self) -> SourceKind {
        match self.inner {
            Inner::Video { .. } => SourceKind::Video,
            Inner::Images(_) => SourceKind::Images,
            Inner::Ser(_) => SourceKind::Ser,
        }
    }

    /// Names of the images used, for a folder.
    pub fn file_names(&self, start: u64, end: u64, step: u64) -> Option<Vec<String>> {
        let Inner::Images(f) = &self.inner else { return None };
        Some(f[start as usize..=end as usize].iter().step_by(step as usize).filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned())).collect())
    }

    pub fn full(&self) -> Rect {
        Rect { x: 0, y: 0, w: self.w, h: self.h }
    }

    /// Reads the planned frames in order. Reading and `sink` overlap.
    pub fn read(&self, plan: &ReadPlan, stop: &AtomicBool, mut sink: impl FnMut(Batch) -> Result<()>) -> Result<()> {
        if plan.step == 0 || plan.start > plan.end || plan.end >= self.count {
            bail!("invalid frame range");
        }
        let indices: Vec<u64> = (plan.start..=plan.end).step_by(plan.step as usize).collect();
        let bytes = match plan.reduce {
            Some((sx, sy)) => (self.w / sx).max(1) * (self.h / sy).max(1) * 3,
            None => plan.rect.w * plan.rect.h * self.ch * if self.deep { 2 } else { 1 },
        };
        let batch = (128_000_000 / bytes.max(1)).clamp(pool().current_num_threads(), 1024);
        let quit = AtomicBool::new(false);
        std::thread::scope(|sc| {
            let (tx, rx) = bounded::<Batch>(1);
            let (idx, quit_r) = (&indices, &quit);
            let halted = move || loop {
                if stop.load(Relaxed) || quit_r.load(Relaxed) {
                    return true;
                }
                if !held() {
                    return false;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            };
            let reader = sc.spawn(move || match &self.inner {
                Inner::Video { fps, offset } => self.read_video(plan, idx, batch, *fps, *offset, &tx, &halted),
                _ => {
                    for part in idx.chunks(batch) {
                        if halted() {
                            break;
                        }
                        let b: Batch = pool().install(|| part.par_iter().map(|i| (*i, self.one(*i, plan).ok())).collect());
                        if tx.send(b).is_err() {
                            break;
                        }
                    }
                    Ok(())
                }
            });
            let mut r = Ok(());
            for b in rx.iter() {
                halted(); // waits during a recording
                r = sink(b);
                if r.is_err() || stop.load(Relaxed) {
                    break;
                }
            }
            quit.store(true, Relaxed);
            drop(rx);
            let read = reader.join().unwrap_or_else(|_| Err(anyhow!("internal error while reading")));
            if stop.load(Relaxed) {
                bail!("cancelled");
            }
            r.and(read)
        })
    }

    /// One frame of an image folder or SER file.
    fn one(&self, i: u64, plan: &ReadPlan) -> Result<Img> {
        match &self.inner {
            Inner::Images(files) => {
                let img = to_img(load_image(&files[i as usize])?, self.ch, self.deep);
                if (img.w, img.h) != (self.w, self.h) {
                    bail!("{}: size differs from the first image", files[i as usize].display());
                }
                Ok(match plan.reduce {
                    Some((sx, sy)) => img.reduced(sx, sy),
                    None => img.cropped(plan.rect),
                })
            }
            Inner::Ser(r) => {
                let f = r.frame_at(i)?;
                Ok(match plan.reduce {
                    Some((sx, sy)) => thumbnail(&f, self.full(), sx, sy).reduced(1, 1),
                    None => Img::from_frame(&f, Some(plan.rect)),
                })
            }
            Inner::Video { .. } => unreachable!(),
        }
    }

    /// A single reduced frame, for thumbnails.
    pub fn small_frame(&self, i: u64, max: usize) -> Result<Img> {
        let s = self.w.div_ceil(max).max(self.h.div_ceil(max));
        let plan = ReadPlan { start: i, end: i, step: 1, rect: self.full(), reduce: Some((s.min(self.w), if self.h <= 128 { 1 } else { s })) };
        let mut out = None;
        self.read(&plan, &AtomicBool::new(false), |b| {
            out = b.into_iter().next().and_then(|e| e.1);
            Ok(())
        })?;
        out.ok_or_else(|| anyhow!("unreadable frame"))
    }

    #[allow(clippy::too_many_arguments)]
    fn read_video(&self, plan: &ReadPlan, idx: &[u64], batch: usize, fps: Option<(u64, u64)>, offset: f64, tx: &Sender<Batch>, halted: &dyn Fn() -> bool) -> Result<()> {
        let (a, step) = (plan.start, plan.step);
        let mut filters = vec![];
        let mut seek = None;
        match fps {
            // Aim half a frame early: the first frame delivered is then exactly `start`.
            Some((num, den)) if a > 0 => seek = Some((a as f64 - 0.5) * den as f64 / num as f64 + offset),
            _ if a > 0 => filters.push(format!("select=gte(n\\,{a})*not(mod(n-{a}\\,{step}))")),
            _ => {}
        }
        if step > 1 && filters.is_empty() {
            filters.push(format!("select=not(mod(n\\,{step}))"));
        }
        // Crop before the colour conversion, with a margin for chroma, then trim exactly.
        let r = plan.rect;
        let (got, deep) = match plan.reduce {
            Some((sx, sy)) => {
                let g = Rect { x: 0, y: 0, w: (self.w / sx).max(1), h: (self.h / sy).max(1) };
                filters.push(format!("scale={}:{}:flags=area", g.w, g.h));
                (g, false)
            }
            None => {
                let (x0, y0) = (r.x.saturating_sub(16) & !15, r.y.saturating_sub(16) & !15);
                let (x1, y1) = ((r.x + r.w + 16).next_multiple_of(16).min(self.w), (r.y + r.h + 16).next_multiple_of(16).min(self.h));
                let g = Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
                if (g.w, g.h) != (self.w, self.h) {
                    filters.push(format!("crop={}:{}:{}:{}:exact=1", g.w, g.h, g.x, g.y));
                }
                (g, self.deep)
            }
        };
        let mut c = Command::new("ffmpeg");
        c.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-protocol_whitelist", "file"]);
        if let Some(t) = seek {
            c.args(["-ss", &format!("{t:.6}")]);
        }
        c.arg("-i").arg(file_url(&self.path)).args(["-map", "0:v:0", "-an", "-sn", "-dn"]);
        if !filters.is_empty() {
            c.args(["-vf", &filters.join(",")]);
        }
        let mut child = c
            .args(passthrough())
            .args(["-frames:v", &idx.len().to_string(), "-f", "rawvideo", "-pix_fmt", if deep { "rgb48le" } else { "rgb24" }, "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .context("starting ffmpeg (is it installed? see scripts/install-deps.sh)")?;
        let mut out = child.stdout.take().unwrap();
        let mut err = child.stderr.take().unwrap();
        let log = std::thread::spawn(move || {
            let mut t = String::new();
            let _ = err.read_to_string(&mut t);
            t
        });
        unsafe {
            use std::os::fd::AsRawFd;
            libc::fcntl(out.as_raw_fd(), libc::F_SETPIPE_SZ, 1 << 20); // best effort
        }
        let keep = if plan.reduce.is_some() { got } else { Rect { x: r.x - got.x, y: r.y - got.y, w: r.w, h: r.h } };
        let mut buf = vec![0u8; got.w * got.h * 3 * if deep { 2 } else { 1 }];
        let (mut ended, mut read, mut early) = (false, 0u64, false);
        'all: for part in idx.chunks(batch) {
            let mut b = Batch::with_capacity(part.len());
            for i in part {
                if halted() {
                    early = true;
                    break 'all;
                }
                if !ended && out.read_exact(&mut buf).is_err() {
                    ended = true; // containers sometimes announce a few frames too many
                }
                b.push((*i, (!ended).then(|| {
                    read += 1;
                    let line = Rect { x: keep.x * 3, w: keep.w * 3, ..keep };
                    let px = if deep { Px::U16(crate::image::crop(&samples16(&buf), got.w * 3, line)) } else { Px::U8(crate::image::crop(&buf, got.w * 3, line)) };
                    Img { w: keep.w, h: keep.h, ch: 3, px }
                })));
            }
            if tx.send(b).is_err() {
                early = true;
                break;
            }
        }
        drop(out);
        if early {
            let _ = child.kill();
        }
        let status = child.wait()?;
        let log = log.join().unwrap_or_default();
        if !early && read == 0 {
            bail!("ffmpeg could not read {} ({status}): {}", self.path.display(), log.trim());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["f_10.png", "f_9.png", "a", "f_010.png", "f_1.png", "f_2b", "f_2a"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["a", "f_1.png", "f_2a", "f_2b", "f_9.png", "f_10.png", "f_010.png"]);
    }
}
