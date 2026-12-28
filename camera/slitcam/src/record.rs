//! Recording: one thread (plus encoder workers) consuming frames, never slowing down the capture.
use crate::camera::Kind;
use crate::formats::{self, SerWriter};
use crate::frame::Frame;
use crate::image::{Img, Px, Rect};
use anyhow::{anyhow, bail, Context, Result};
use crossbeam_channel::{unbounded, Receiver, Sender};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum OutFormat {
    /// Raw video with a timestamp per frame (fastest)
    Ser,
    /// Concatenated raw pixels, no header
    Raw,
    /// Colour PNG sequence (8 or 16 bits)
    Png,
    /// Uncompressed colour TIFF sequence
    Tiff,
    /// JPEG sequence
    Jpg,
    /// DNG sequence (raw mosaic)
    Dng,
    /// H.264, through ffmpeg
    Mp4,
    /// 10-bit H.265, through ffmpeg
    Hevc,
    /// ProRes 422 HQ, through ffmpeg
    Prores,
    /// FFV1 (lossless), through ffmpeg
    Ffv1,
    /// Slitscan image built live
    Slitscan,
}

impl OutFormat {
    pub fn is_video(self) -> bool {
        matches!(self, OutFormat::Mp4 | OutFormat::Hevc | OutFormat::Prores | OutFormat::Ffv1)
    }
    fn image_ext(self) -> Option<&'static str> {
        Some(match self {
            OutFormat::Png => "png",
            OutFormat::Tiff => "tiff",
            OutFormat::Jpg => "jpg",
            OutFormat::Dng => "dng",
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    /// Horizontal slit: sensor rows (short ROIs are the fastest)
    Row,
    /// Vertical slit: sensor columns
    Col,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum TimeAxis {
    /// Time runs left to right
    X,
    /// Time runs top to bottom
    Y,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum StillExt {
    Png,
    Tiff,
    Jpg,
}

#[derive(Clone, Debug, Serialize, Deserialize, clap::Args)]
#[serde(default)]
pub struct SlitSpec {
    /// Slit orientation in the captured frame
    #[arg(long = "slit-axis", value_enum, default_value = "row")]
    pub axis: Axis,
    /// Slit position, in pixels within the ROI (default: centre)
    #[arg(long = "slit-pos")]
    pub pos: Option<u32>,
    /// Final position, for a moving slit (needs --frames)
    #[arg(long = "slit-pos-end")]
    pub pos_end: Option<u32>,
    /// Slit thickness in pixels; 0 = whole ROI
    #[arg(long = "slit-size", default_value_t = 1)]
    pub size: u32,
    /// Direction of time in the final image
    #[arg(long = "time-axis", value_enum, default_value = "x")]
    pub time: TimeAxis,
    /// Maximum length of one image (time axis); a new image is started beyond it
    #[arg(long = "slit-chunk", default_value_t = 20000)]
    pub chunk: u32,
    /// File format of slitscan images
    #[arg(long = "slit-ext", value_enum, default_value = "png")]
    pub ext: StillExt,
}

impl Default for SlitSpec {
    fn default() -> Self {
        SlitSpec { axis: Axis::Row, pos: None, pos_end: None, size: 1, time: TimeAxis::X, chunk: 20000, ext: StillExt::Png }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecordSpec {
    pub format: OutFormat,
    #[serde(skip)]
    pub dir: PathBuf,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub frames: Option<u64>,
    #[serde(default)]
    pub duration_s: Option<f64>,
    /// Keep one frame out of N
    #[serde(default = "one")]
    pub every: u32,
    /// Frames to keep per second, evenly spaced (default: all)
    #[serde(default)]
    pub fps: Option<f64>,
    /// Playback rate of video files (default: measured capture rate)
    #[serde(default)]
    pub fps_out: Option<f64>,
    #[serde(default = "q")]
    pub jpeg_quality: u8,
    /// 0 = automatic
    #[serde(default)]
    pub workers: usize,
    #[serde(default)]
    pub slit: SlitSpec,
    /// Run everything but do not write any file (live slitscan preview)
    #[serde(default)]
    pub dry_run: bool,
    /// Extra ffmpeg output options. Never accepted from the web API.
    #[serde(skip_deserializing, default)]
    pub ffmpeg_args: Vec<String>,
}

fn one() -> u32 {
    1
}
fn q() -> u8 {
    92
}

/// Free space under which a recording is stopped cleanly.
const MIN_FREE: u64 = 500_000_000;

pub fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    #[allow(clippy::unnecessary_cast)]
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

/// Width of the live strip kept for the preview (time axis) and maximum slit length shown.
const STRIP_LINES: usize = 1200;
const STRIP_LEN: usize = 720;

#[derive(Default)]
pub struct RecStats {
    pub received: AtomicU64,
    pub written: AtomicU64,
    pub bytes: AtomicU64,
    pub finished: AtomicBool,
    pub error: Mutex<Option<String>>,
    pub outputs: Mutex<Vec<PathBuf>>,
    /// Latest slitscan lines, decimated, 8-bit RGB.
    pub strip: Mutex<VecDeque<Vec<u8>>>,
}

impl RecStats {
    fn fail(&self, e: anyhow::Error) {
        self.error.lock().unwrap().get_or_insert_with(|| format!("{e:#}"));
    }
    pub fn failed(&self) -> bool {
        self.error.lock().unwrap().is_some()
    }
    pub fn strip_image(&self) -> Option<Img> {
        let s = self.strip.lock().unwrap();
        let w = s.back()?.len();
        let mut v = Vec::with_capacity(s.len() * w);
        let mut n = 0;
        for l in s.iter().filter(|l| l.len() == w) {
            v.extend_from_slice(l);
            n += 1;
        }
        drop(s);
        Some(Img { w: w / 3, h: n, ch: 3, px: Px::U8(v) }.transposed())
    }
}

/// Handle owned by the producer. Dropping `tx` ends the recording.
pub struct Recorder {
    pub tx: Sender<(u64, Arc<Frame>)>,
    pub stats: Arc<RecStats>,
    pub spec: RecordSpec,
    pub base: String,
    pub started: Instant,
    skipped: u64,
    pacer: Option<Pacer>,
    /// Suspends Studio renders during the capture
    _hold: crate::source::Hold,
}

pub fn sanitize(name: &str) -> String {
    let s: String = name.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).take(80).collect();
    s.trim_matches('_').to_string()
}

/// Description of a capture, in its directory.
pub const CAPTURE_FILE: &str = "capture.json";

/// "<date>_<time>_<8 random hex digits>[_<name>]": sorts by date and never repeats.
fn unique_name(name: &str) -> String {
    use std::hash::{BuildHasher, Hasher};
    let id = std::collections::hash_map::RandomState::new().build_hasher().finish() as u32;
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
    let name = sanitize(name);
    format!("{stamp}_{id:08x}{}{name}", if name.is_empty() { "" } else { "_" })
}

/// Creates a new directory that nothing else uses. Returns it with its name.
pub fn unique_dir(parent: &Path, name: &str) -> Result<(PathBuf, String)> {
    std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    loop {
        let base = unique_name(name);
        let dir = parent.join(&base);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok((dir, base)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e).with_context(|| format!("creating {}", dir.display())),
        }
    }
}

/// The name given by the user, without the date and identifier of `unique_name`.
pub fn short_name(s: &str) -> &str {
    const PATTERN: &str = "dddd-dd-dd_dd-dd-dd_xxxxxxxx";
    let fits = s.is_char_boundary(PATTERN.len().min(s.len())) && s.len() >= PATTERN.len() && s.chars().zip(PATTERN.chars()).all(|(c, p)| match p {
        'd' => c.is_ascii_digit(),
        'x' => c.is_ascii_hexdigit(),
        _ => c == p,
    });
    if fits { s[PATTERN.len()..].trim_start_matches('_') } else { s }
}

/// Picks frames at a chosen rate among those of a faster camera.
///
/// Frames often arrive in bursts, and arrival times alone would then give uneven gaps. The regular
/// clock of the camera is followed instead: predicted from frame to frame, and gently corrected.
struct Pacer {
    /// Nanoseconds between two kept frames
    step: f64,
    /// Nanoseconds between two camera frames, once known
    period: Option<f64>,
    origin: Option<i64>,
    /// Frames seen since the period is being learned
    n: f64,
    /// Estimated time of the latest frame, and time of the next one to keep, since the origin
    t: f64,
    due: f64,
}

impl Pacer {
    fn new(rate: f64, camera_fps: Option<f64>) -> Pacer {
        Pacer { step: 1e9 / rate, period: camera_fps.map(|f| 1e9 / f), origin: None, n: if camera_fps.is_some() { 200.0 } else { 0.0 }, t: 0.0, due: 0.0 }
    }

    /// `unix_ns`: arrival time, 0 when unknown.
    fn keep(&mut self, unix_ns: i64) -> bool {
        match self.origin {
            None => self.origin = Some(unix_ns),
            Some(o) => {
                let seen = (unix_ns - o) as f64;
                let period = self.period.unwrap_or(seen - self.t).max(1.0);
                let error = if unix_ns == 0 { 0.0 } else { seen - self.t - period };
                if error.abs() > 250e6_f64.max(4.0 * period) {
                    // Interruption, new exposure time or clock change: start again from here.
                    (self.t, self.due, self.period, self.n) = (seen, seen, None, 0.0);
                } else {
                    // Straight line through the arrival times (alpha-beta filter): learns fast at
                    // first, then hardly moves, so that a burst does not shift the clock.
                    self.n += 1.0;
                    let d = (self.n + 1.0) * (self.n + 2.0);
                    let (a, b) = ((2.0 * (2.0 * self.n + 1.0) / d).max(0.02), (6.0 / d).max(0.0001));
                    let error = if self.n >= 200.0 { error.clamp(-period, period) } else { error };
                    self.t += period + a * error;
                    self.period = Some((period + b * error).max(period * 0.1));
                }
            }
        }
        let keep = self.t >= self.due - self.period.unwrap_or(0.0) / 2.0;
        if keep {
            // Never late: a gap, or a camera slower than asked, must not be caught up.
            self.due = (self.due + self.step).max(self.t);
        }
        keep
    }
}

impl Recorder {
    /// `context` is stored in the JSON sidecar (camera, settings...).
    pub fn start(spec: RecordSpec, camera: String, fps: f64, context: serde_json::Value) -> Result<Self> {
        if spec.every == 0 {
            bail!("\"every\" must be at least 1");
        }
        if spec.fps.is_some_and(|f| !f.is_finite() || f <= 0.0) {
            bail!("the number of frames to keep per second must be above 0");
        }
        if spec.slit.chunk < 16 {
            bail!("--slit-chunk is too small");
        }
        if spec.slit.pos_end.is_some() && spec.frames.is_none_or(|n| n < 2) {
            bail!("a moving slit needs a number of frames (--frames)");
        }
        if spec.duration_s.is_some_and(|d| !d.is_finite() || d <= 0.0) || spec.fps_out.is_some_and(|f| !f.is_finite() || f <= 0.0) {
            bail!("invalid duration or frame rate");
        }
        // Each capture has its own directory, holding everything about it.
        let mut spec = spec;
        let base = if spec.dry_run {
            unique_name(&spec.name)
        } else {
            let (dir, base) = unique_dir(&spec.dir, &spec.name)?;
            spec.dir = dir;
            base
        };
        // 0 when the camera has just started
        let known = Some(context["fps"].as_f64().unwrap_or(fps)).filter(|f| *f > 0.0);
        let pacer = spec.fps.map(|f| Pacer::new(f, known));
        let (tx, rx) = unbounded();
        let stats = Arc::new(RecStats::default());
        let (s, sp, b) = (stats.clone(), spec.clone(), base.clone());
        std::thread::Builder::new().name("recorder".into()).spawn(move || {
            let t0 = Instant::now();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&rx, &sp, &b, &camera, fps, &s)))
                .unwrap_or_else(|_| Err(anyhow!("internal error in the recorder")));
            if let Err(e) = r {
                s.fail(e);
            }
            // Release buffers still queued after an error.
            for _ in rx.iter() {}
            if !sp.dry_run {
                if let Err(e) = sidecar(&sp, &b, &s, t0.elapsed(), context) {
                    s.fail(e);
                }
            }
            s.finished.store(true, Relaxed);
        })?;
        Ok(Recorder { tx, stats, spec, base, started: Instant::now(), skipped: 0, pacer, _hold: crate::source::Hold::new() })
    }

    /// Hands a frame over. Returns false once the recording has reached its limit or failed.
    pub fn push(&mut self, f: &Arc<Frame>) -> bool {
        if self.done() {
            return false;
        }
        if self.skipped > 0 {
            self.skipped -= 1;
            return true;
        }
        if self.pacer.as_mut().is_some_and(|p| !p.keep(f.meta.unix_ns)) {
            return true;
        }
        self.skipped = self.spec.every as u64 - 1;
        let n = self.stats.received.fetch_add(1, Relaxed);
        let _ = self.tx.send((n, f.clone()));
        !self.done()
    }

    fn done(&self) -> bool {
        self.spec.frames.is_some_and(|n| self.stats.received.load(Relaxed) >= n)
            || self.spec.duration_s.is_some_and(|d| self.started.elapsed().as_secs_f64() >= d)
            || self.stats.failed()
    }
}

fn sidecar(spec: &RecordSpec, base: &str, s: &RecStats, took: Duration, context: serde_json::Value) -> Result<()> {
    let files: Vec<String> = s.outputs.lock().unwrap().iter()
        .filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned())).collect();
    let j = serde_json::json!({
        "slitcam": env!("CARGO_PKG_VERSION"),
        "id": base,
        "files": files,
        "frames": s.written.load(Relaxed),
        "bytes": s.bytes.load(Relaxed),
        "duration_s": took.as_secs_f64(),
        "error": *s.error.lock().unwrap(),
        "recording": spec,
        "capture": context,
    });
    std::fs::write(spec.dir.join(CAPTURE_FILE), serde_json::to_vec_pretty(&j)?).context("writing capture.json")
}

struct DiskGuard {
    dir: PathBuf,
    last: Instant,
}

impl DiskGuard {
    fn new(dir: &Path) -> Result<Self> {
        let g = DiskGuard { dir: dir.into(), last: Instant::now() };
        g.check()?;
        Ok(g)
    }
    fn check(&self) -> Result<()> {
        if free_bytes(&self.dir).is_some_and(|f| f < MIN_FREE) {
            bail!("disk almost full ({}): recording stopped", self.dir.display());
        }
        Ok(())
    }
    fn tick(&mut self) -> Result<()> {
        if self.last.elapsed() > Duration::from_millis(500) {
            self.last = Instant::now();
            self.check()?;
        }
        Ok(())
    }
}

type Rx = Receiver<(u64, Arc<Frame>)>;

fn run(rx: &Rx, spec: &RecordSpec, base: &str, camera: &str, fps: f64, s: &RecStats) -> Result<()> {
    let out = |ext: &str| spec.dir.join(format!("{base}.{ext}"));
    let count = |f: &Frame| {
        s.written.fetch_add(1, Relaxed);
        s.bytes.fetch_add(f.data.len() as u64, Relaxed);
    };
    if spec.format == OutFormat::Slitscan {
        return run_slit(rx, spec, base, s);
    }
    if spec.dry_run {
        rx.iter().for_each(|(_, f)| count(&f));
        return Ok(());
    }
    let mut disk = DiskGuard::new(&spec.dir)?;
    if let Some(ext) = spec.format.image_ext() {
        return run_sequence(rx, spec, base, ext, camera, s);
    }
    // Everything else is a single sequential stream; its header needs the first frame.
    let Ok((_, first)) = rx.recv() else { return Ok(()) };
    match spec.format {
        OutFormat::Ser => {
            let path = out("ser");
            let mut w = SerWriter::create(&path, &first.meta, camera)?;
            s.outputs.lock().unwrap().push(path);
            // On error, still finalize the file: what has been captured stays readable.
            let r = std::iter::once((0, first)).chain(rx.iter()).try_for_each(|(_, f)| {
                w.write(&f)?;
                count(&f);
                disk.tick()
            });
            r.and(w.finish())
        }
        OutFormat::Raw => {
            let path = out("raw");
            let mut w = BufWriter::with_capacity(4 << 20, File::create(&path)?);
            s.outputs.lock().unwrap().push(path);
            let mut pending = 0;
            for (_, f) in std::iter::once((0, first)).chain(rx.iter()) {
                w.write_all(&f.data)?;
                count(&f);
                pending += f.data.len();
                if pending > 64 << 20 {
                    pending = 0;
                    formats::start_writeback(w.get_ref());
                }
                disk.tick()?;
            }
            w.flush()?;
            Ok(())
        }
        _ => {
            let path = out(match spec.format {
                OutFormat::Prores => "mov",
                OutFormat::Ffv1 => "mkv",
                _ => "mp4",
            });
            run_ffmpeg(rx, first, spec, &path, fps, s, disk)
        }
    }
}

fn run_sequence(rx: &Rx, spec: &RecordSpec, base: &str, ext: &str, camera: &str, s: &RecStats) -> Result<()> {
    let single = spec.frames == Some(1);
    let dir = &spec.dir;
    s.outputs.lock().unwrap().push(if single { dir.join(format!("{base}.{ext}")) } else { dir.clone() });
    let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
    // The number can come from the web interface: more threads than that would only do harm.
    let workers = if spec.workers > 0 { spec.workers.min(cpus * 4) } else { cpus.saturating_sub(2).max(1) };
    std::thread::scope(|sc| {
        for _ in 0..workers {
            sc.spawn(|| {
                let work = || -> Result<()> {
                    let mut disk = DiskGuard::new(&spec.dir)?;
                    for (i, f) in rx.iter() {
                        if s.failed() {
                            return Ok(());
                        }
                        let path = dir.join(if single { format!("{base}.{ext}") } else { format!("frame_{i:09}.{ext}") });
                        if ext == "dng" {
                            formats::write_dng(&path, &f, camera)?;
                        } else {
                            formats::write_image(&path, Img::from_frame(&f, None), spec.jpeg_quality)?;
                        }
                        s.written.fetch_add(1, Relaxed);
                        s.bytes.fetch_add(f.data.len() as u64, Relaxed);
                        disk.tick()?;
                    }
                    Ok(())
                };
                if let Err(e) = work() {
                    s.fail(e);
                }
            });
        }
    });
    Ok(())
}

fn run_ffmpeg(rx: &Rx, first: Arc<Frame>, spec: &RecordSpec, path: &Path, fps: f64, s: &RecStats, mut disk: DiskGuard) -> Result<()> {
    let f = first.meta.format;
    let pix = match (f.kind, first.meta.bayer) {
        (Kind::Rgb24, _) => "bgr24".to_string(),
        (Kind::Raw16, Some(b)) => format!("bayer_{}16le", b.name()),
        (Kind::Raw16, None) => "gray16le".into(),
        (Kind::Raw8, Some(b)) => format!("bayer_{}8", b.name()),
        _ => "gray".into(),
    };
    let rate = spec.fps_out.unwrap_or(spec.fps.map_or(fps, |f| f.min(fps)) / spec.every as f64);
    let codec: &[&str] = match spec.format {
        OutFormat::Mp4 => &["-c:v", "libx264", "-preset", "veryfast", "-crf", "17", "-pix_fmt", "yuv420p", "-movflags", "+faststart"],
        OutFormat::Hevc => &["-c:v", "libx265", "-preset", "veryfast", "-crf", "18", "-pix_fmt", "yuv420p10le", "-tag:v", "hvc1"],
        OutFormat::Prores => &["-c:v", "prores_ks", "-profile:v", "3", "-pix_fmt", "yuv422p10le"],
        _ if f.kind == Kind::Raw16 => &["-c:v", "ffv1", "-level", "3", "-slices", "16", "-pix_fmt", "gbrp16le"],
        _ => &["-c:v", "ffv1", "-level", "3", "-slices", "16", "-pix_fmt", "bgr0"],
    };
    let mut child = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", &pix])
        .args(["-video_size", &format!("{}x{}", f.w, f.h), "-framerate", &format!("{rate:.4}"), "-i", "pipe:0"])
        .args(codec)
        .args(&spec.ffmpeg_args)
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        // Ctrl-C must reach us only: ffmpeg ends when its input is closed.
        .process_group(0)
        .spawn()
        .context("starting ffmpeg (is it installed? see scripts/install-deps.sh)")?;
    s.outputs.lock().unwrap().push(path.into());
    let mut stdin = child.stdin.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let log = std::thread::spawn(move || {
        let mut t = String::new();
        let _ = stderr.read_to_string(&mut t);
        t
    });
    let fed = std::iter::once((0, first)).chain(rx.iter()).try_for_each(|(_, f)| {
        stdin.write_all(&f.data).context("ffmpeg stopped")?;
        s.written.fetch_add(1, Relaxed);
        s.bytes.fetch_add(f.data.len() as u64, Relaxed);
        disk.tick()
    });
    drop(stdin);
    let status = child.wait()?;
    let log = log.join().unwrap_or_default();
    if !status.success() {
        bail!("ffmpeg: {}", log.trim());
    }
    fed
}

// ---------------------------------------------------------------- slitscan

/// Extracts the slit for frame `i` as an image whose rows are the slit lines, oldest first.
fn extract_slit(f: &Frame, sp: &SlitSpec, i: u64, total: Option<u64>) -> Img {
    let (w, h) = (f.meta.format.w as usize, f.meta.format.h as usize);
    let across = if sp.axis == Axis::Row { h } else { w };
    let size = if sp.size == 0 { across } else { (sp.size as usize).min(across) };
    let p0 = sp.pos.map_or(across / 2, |p| p as usize) as f64;
    let pos = match (sp.pos_end, total) {
        (Some(p1), Some(n)) if n > 1 => p0 + (p1 as f64 - p0) * (i.min(n - 1) as f64 / (n - 1) as f64),
        _ => p0,
    };
    let start = (pos as usize).saturating_sub(size / 2).min(across - size);
    match sp.axis {
        Axis::Row => Img::from_frame(f, Some(Rect { x: 0, y: start, w, h: size })),
        Axis::Col => Img::from_frame(f, Some(Rect { x: start, y: 0, w: size, h })).transposed(),
    }
}

fn run_slit(rx: &Rx, spec: &RecordSpec, base: &str, s: &RecStats) -> Result<()> {
    let sp = &spec.slit;
    let ext = match sp.ext {
        StillExt::Png => "png",
        StillExt::Tiff => "tiff",
        StillExt::Jpg => "jpg",
    };
    let mut disk = if spec.dry_run { None } else { Some(DiskGuard::new(&spec.dir)?) };
    let mut acc: Option<Img> = None;
    let mut part = 0u32;
    let mut saving: Option<std::thread::JoinHandle<Result<()>>> = None;
    let mut flush = |img: Img, last: bool| -> Result<()> {
        // At most one image being written: memory use stays bounded.
        if let Some(t) = saving.take() {
            t.join().map_err(|_| anyhow!("internal error while writing"))??;
        }
        if img.h == 0 {
            return Ok(());
        }
        part += 1;
        let path = spec.dir.join(if last && part == 1 { format!("{base}.{ext}") } else { format!("{base}_{part:04}.{ext}") });
        s.outputs.lock().unwrap().push(path.clone());
        let (time, quality) = (sp.time, spec.jpeg_quality);
        let job = move || {
            let img = if time == TimeAxis::X { img.transposed() } else { img };
            formats::write_image(&path, img, quality)
        };
        if last {
            return job();
        }
        saving = Some(std::thread::spawn(job));
        Ok(())
    };
    let mut result = Ok(());
    for (i, f) in rx.iter() {
        let slit = extract_slit(&f, sp, i, spec.frames);
        s.written.fetch_add(1, Relaxed);
        s.bytes.fetch_add(f.data.len() as u64, Relaxed);
        drop(f); // give the buffer back before doing anything slow
        push_strip(s, &slit);
        if spec.dry_run {
            continue;
        }
        match &mut acc {
            Some(a) => {
                if (a.w, a.ch) != (slit.w, slit.ch) {
                    result = Err(anyhow!("format changed during the recording"));
                    break;
                }
                a.h += slit.h;
                match (&mut a.px, slit.px) {
                    (Px::U8(d), Px::U8(v)) => d.extend_from_slice(&v),
                    (Px::U16(d), Px::U16(v)) => d.extend_from_slice(&v),
                    _ => {
                        result = Err(anyhow!("format changed during the recording"));
                        break;
                    }
                }
            }
            None => acc = Some(slit),
        }
        if acc.as_ref().unwrap().h >= sp.chunk as usize {
            flush(acc.take().unwrap(), false)?;
        }
        if let Some(Err(e)) = disk.as_mut().map(|d| d.tick()) {
            result = Err(e);
            break;
        }
    }
    let end = acc.unwrap_or(Img { w: 0, h: 0, ch: 1, px: Px::U8(vec![]) });
    flush(end, true)?;
    result
}

fn push_strip(s: &RecStats, slit: &Img) {
    let step = slit.w.div_ceil(STRIP_LEN);
    let n = slit.w / step;
    let mut strip = s.strip.lock().unwrap();
    for y in 0..slit.h {
        // Recycle the oldest line instead of allocating.
        let mut line = if strip.len() >= STRIP_LINES { strip.pop_front().unwrap() } else { Vec::new() };
        line.clear();
        for x in 0..n {
            let i = (y * slit.w + x * step) * slit.ch;
            for c in 0..3 {
                let j = i + if slit.ch == 3 { c } else { 0 };
                line.push(match &slit.px {
                    Px::U8(v) => v[j],
                    Px::U16(v) => (v[j] >> 8) as u8,
                });
            }
        }
        strip.push_back(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Bayer;
    use crate::formats::SerReader;
    use crate::image::tests::frame;

    fn spec(dir: &Path, format: OutFormat) -> RecordSpec {
        let mut s: RecordSpec = serde_json::from_value(serde_json::json!({ "format": format, "name": "../é t" })).unwrap();
        s.dir = dir.into();
        s
    }
    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("slitcam-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn wait(r: Recorder) -> Arc<RecStats> {
        let Recorder { tx, stats, .. } = r;
        drop(tx);
        while !stats.finished.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(2));
        }
        stats
    }

    #[test]
    fn ser_round_trip() {
        let d = tmp("ser");
        let mut r = Recorder::start(spec(&d, OutFormat::Ser), "cam".into(), 10.0, serde_json::Value::Null).unwrap();
        assert!(!r.base.contains(['/', '.', ' ']));
        for i in 0..5u8 {
            let mut f = frame(Kind::Raw8, Some(Bayer::Gbrg), 8, 2, vec![i; 16]);
            f.meta.unix_ns = 1_700_000_000_000_000_000 + i as i64 * 100_000_000;
            r.push(&Arc::new(f));
        }
        let s = wait(r);
        assert_eq!(*s.error.lock().unwrap(), None);
        let p = s.outputs.lock().unwrap()[0].clone();
        let mut rd = SerReader::open(&p).unwrap();
        assert_eq!((rd.count, rd.camera.as_str()), (5, "cam"));
        assert!((rd.fps().unwrap() - 10.0).abs() < 1e-6);
        for i in 0..5u8 {
            let f = rd.next_frame().unwrap().unwrap();
            assert_eq!((f.data[3], f.meta.bayer), (i, Some(Bayer::Gbrg)));
            assert_eq!(f.meta.unix_ns, 1_700_000_000_000_000_000 + i as i64 * 100_000_000);
        }
        assert!(rd.next_frame().unwrap().is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn captures_have_their_own_directory() {
        let d = tmp("unique");
        let names: Vec<String> = (0..200).map(|_| unique_dir(&d, "my train").unwrap().1).collect();
        let distinct: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(distinct.len(), 200);
        assert_eq!(short_name(&names[0]), "my_train");
        assert_eq!((short_name(&unique_name("")), short_name("GX010539"), short_name("é2026-12-28_16-29-33_00")), ("", "GX010539", "é2026-12-28_16-29-33_00"));
        let r = Recorder::start(spec(&d, OutFormat::Ser), "cam".into(), 10.0, serde_json::Value::Null).unwrap();
        r.tx.send((0, Arc::new(frame(Kind::Y8, None, 8, 2, vec![1; 16])))).unwrap();
        let base = r.base.clone();
        wait(r);
        assert!(d.join(&base).join(CAPTURE_FILE).is_file() && d.join(&base).join(format!("{base}.ser")).is_file());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn slit_orientation_order_and_chunks() {
        for axis in [Axis::Row, Axis::Col] {
            let d = tmp(&format!("slit{axis:?}"));
            let mut sp = spec(&d, OutFormat::Slitscan);
            sp.slit = SlitSpec { axis, chunk: 16, ..Default::default() };
            let mut r = Recorder::start(sp, "cam".into(), 10.0, serde_json::Value::Null).unwrap();
            for i in 0..20u8 {
                r.push(&Arc::new(frame(Kind::Y8, None, 8, 4, vec![i; 32])));
            }
            let s = wait(r);
            let outs = s.outputs.lock().unwrap().clone();
            assert_eq!(outs.len(), 2, "{:?}", s.error.lock().unwrap());
            let len = if axis == Axis::Row { 8 } else { 4 };
            for (k, n, first) in [(0, 16, 0), (1, 4, 16u8)] {
                let mut rd = png::Decoder::new(std::io::BufReader::new(File::open(&outs[k]).unwrap())).read_info().unwrap();
                let mut b = vec![0; rd.output_buffer_size().unwrap()];
                let info = rd.next_frame(&mut b).unwrap();
                assert_eq!((info.width, info.height), (n, len));
                assert_eq!(b[..3], [first, first + 1, first + 2]); // time runs left to right
            }
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn moving_slit_positions() {
        let data: Vec<u8> = (0..32).map(|i| (i / 8) as u8).collect();
        let f = frame(Kind::Y8, None, 8, 4, data);
        let sp = SlitSpec { pos: Some(0), pos_end: Some(3), ..Default::default() };
        for i in 0..4 {
            let Px::U8(v) = extract_slit(&f, &sp, i, Some(4)).px else { panic!() };
            assert_eq!(v, vec![i as u8; 8]);
        }
    }

    #[test]
    fn chosen_frame_rate() {
        // Frames of a camera at `fps`, read late by a random delay, with a stall of 40 ms.
        let kept = |fps: f64, rate: f64, known: bool| -> Vec<i64> {
            let mut p = Pacer::new(rate, known.then_some(fps));
            let mut n = 1u32;
            let mut last = 0i64;
            (0..8000i64).filter(|i| {
                n = n.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let real = *i as f64 * 1e9 / fps;
                let late = (n >> 16) as f64 / 65536.0 * 0.6e9 / fps;
                let stall = if real > 3.0e9 && real < 3.04e9 { 3.04e9 - real } else { 0.0 };
                last = last.max(1_700_000_000_000_000_000 + (real + late + stall) as i64);
                p.keep(last)
            }).collect()
        };
        for (fps, rate, known) in [(1000.0, 100.0, true), (1000.0, 100.0, false), (840.0, 100.0, true), (1680.0, 7.5, true), (200.0, 60.0, false)] {
            let k = kept(fps, rate, known);
            let ratio = fps / rate;
            assert!((k.len() as f64 * ratio / 8000.0 - 1.0).abs() < 0.02, "{fps} -> {rate}: {}", k.len());
            // Even gaps, after the first moments when the rate has to be discovered
            for g in k.windows(2).filter(|g| known || g[0] > 200) {
                let off = ((g[1] - g[0]) as f64 - ratio).abs();
                assert!(off <= if g[0] as f64 / fps > 2.9 && (g[0] as f64 / fps) < 3.3 { ratio * 0.5 + 1.0 } else { 1.01 }, "{fps} -> {rate}: {g:?}");
            }
        }
        assert_eq!(kept(100.0, 250.0, true).len(), 8000);
        // No time stamps: counted
        let mut p = Pacer::new(5.0, Some(20.0));
        assert_eq!((0..12).filter(|_| p.keep(0)).count(), 3);
    }

    #[test]
    fn frame_limit_and_decimation() {
        let d = tmp("limit");
        let mut sp = spec(&d, OutFormat::Raw);
        (sp.frames, sp.every) = (Some(3), 2);
        let mut r = Recorder::start(sp, "cam".into(), 10.0, serde_json::Value::Null).unwrap();
        let mut n = 0;
        while r.push(&Arc::new(frame(Kind::Y8, None, 8, 2, vec![n; 16]))) {
            n += 1;
        }
        assert_eq!(n, 4); // frames 0, 2, 4
        let s = wait(r);
        assert_eq!(s.written.load(Relaxed), 3);
        std::fs::remove_dir_all(d).unwrap();
    }
}
