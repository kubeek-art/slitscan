mod asi;
mod camera;
mod doctor;
mod engine;
mod formats;
mod frame;
#[cfg(test)]
mod hardware_tests;
mod image;
mod level;
mod library;
mod motion;
mod proxy;
mod record;
mod shelf;
mod sim;
mod source;
mod studio;
mod web;

use anyhow::{anyhow, bail, Context, Result};
use camera::*;
use clap::{Args, Parser, Subcommand};
use engine::{Cmd, Engine, EngineOptions};
use record::{OutFormat, RecordSpec, Recorder, SlitSpec};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// High-speed capture and slitscan for ZWO ASI cameras
#[derive(Parser)]
#[command(version, max_term_width = 100)]
struct Cli {
    /// Use a simulated camera (no hardware needed)
    #[arg(long, global = true)]
    sim: bool,
    /// Camera number (see `slitcam list`)
    #[arg(long, global = true, default_value_t = 0)]
    camera: usize,
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List connected cameras
    List,
    /// Show the capabilities and all the controls of the camera
    Info,
    /// Check the installation (udev, USB 3, permissions, ffmpeg)
    Doctor,
    /// Take one or more stills in single-exposure mode
    Snap(Snap),
    /// Record a stream: raw video, image sequence, movie or slitscan
    Record(Record),
    /// Measure the real frame rate for several ROI heights
    Bench(Bench),
    /// Start the web interface
    Serve(Serve),
    /// Convert a SER file to another format (or to a slitscan)
    Convert(Convert),
    /// Make a slitscan, an average or a frame export from a video, a folder of images or a SER file
    Render(Render),
    /// "Little planet" projection of an image
    Planet(PlanetCmd),
}

#[derive(Args, Clone)]
struct Capture {
    /// Region to read: WxH (centred) or WxH+X+Y, in pixels after binning
    #[arg(long, value_parser = parse_roi, conflicts_with = "line")]
    roi: Option<Roi>,
    /// Thin ROI over the full length of the sensor: h:N (N rows) or v:N (N columns),
    /// with an optional position, e.g. h:2, h:16@1080, v:16@1920
    #[arg(long, value_parser = parse_line)]
    line: Option<Line>,
    /// Pixel binning
    #[arg(long, default_value_t = 1)]
    bin: u32,
    /// Pixel format
    #[arg(long = "type", value_enum, default_value = "raw8")]
    kind: Kind,
    /// Exposure time: 500us, 10ms, 2s
    #[arg(long, short, value_parser = parse_duration_us, default_value = "10ms")]
    exposure: i64,
    /// Automatic exposure (video stream only)
    #[arg(long)]
    auto_exposure: bool,
    /// Gain, in 0.1 dB
    #[arg(long, short)]
    gain: Option<i64>,
    /// USB bandwidth in % (default: the maximum)
    #[arg(long)]
    bandwidth: Option<i64>,
    /// 10-bit fast readout instead of 12-bit (no faster in raw8 on the ASI585, according to ZWO)
    #[arg(long)]
    high_speed: bool,
    /// Any other control, repeatable: --set wb_r=60 (names: `slitcam info`)
    #[arg(long = "set", value_parser = parse_kv)]
    sets: Vec<(String, i64)>,
    /// Cool the sensor to this temperature (°C) and wait until it is reached (`serve` does not wait)
    #[arg(long, allow_hyphen_values = true)]
    cool: Option<i64>,
    /// Override the Bayer pattern (wrong colours, flipped image)
    #[arg(long, value_enum)]
    bayer: Option<Bayer>,
}

#[derive(Args)]
struct Output {
    /// Output directory
    #[arg(long, short, default_value = "captures")]
    out: PathBuf,
    /// File name prefix
    #[arg(long, short, default_value = "")]
    name: String,
}

#[derive(Args)]
struct Snap {
    #[command(flatten)]
    cap: Capture,
    #[command(flatten)]
    out: Output,
    /// png, tiff, jpg or dng
    #[arg(long, short, value_enum, default_value = "png")]
    format: OutFormat,
    /// Number of stills
    #[arg(long, default_value_t = 1)]
    count: u64,
    /// Interval between exposure starts (time-lapse): 5s, 500ms
    #[arg(long, value_parser = parse_duration_us)]
    interval: Option<i64>,
}

#[derive(Args)]
struct RecordOpts {
    #[command(flatten)]
    out: Output,
    /// Output format
    #[arg(long, short, value_enum, default_value = "ser")]
    format: OutFormat,
    /// Stop after N frames
    #[arg(long)]
    frames: Option<u64>,
    /// Keep only one frame out of N
    #[arg(long, default_value_t = 1)]
    every: u32,
    /// Frames to keep per second when the camera is faster than needed, evenly spaced
    #[arg(long, conflicts_with = "every")]
    fps: Option<f64>,
    /// Playback rate of movies (default: real rate; lower = slow motion)
    #[arg(long)]
    fps_out: Option<f64>,
    /// JPEG quality
    #[arg(long, default_value_t = 92, value_parser = clap::value_parser!(u8).range(1..=100))]
    quality: u8,
    /// Encoder threads for image sequences (0 = automatic)
    #[arg(long, default_value_t = 0)]
    workers: usize,
    /// Extra ffmpeg options, e.g. --ffmpeg-args "-c:v h264_nvenc -b:v 80M"
    #[arg(long, allow_hyphen_values = true, default_value = "")]
    ffmpeg_args: String,
    #[command(flatten)]
    slit: SlitSpec,
}

impl RecordOpts {
    fn spec(self, duration_us: Option<i64>) -> RecordSpec {
        RecordSpec {
            format: self.format,
            dir: self.out.out,
            name: self.out.name,
            frames: self.frames,
            duration_s: duration_us.map(|d| d as f64 / 1e6),
            every: self.every,
            fps: self.fps,
            fps_out: self.fps_out,
            jpeg_quality: self.quality,
            workers: self.workers,
            slit: self.slit,
            dry_run: false,
            ffmpeg_args: self.ffmpeg_args.split_whitespace().map(String::from).collect(),
        }
    }
}

#[derive(Args)]
struct Record {
    #[command(flatten)]
    cap: Capture,
    #[command(flatten)]
    opts: RecordOpts,
    /// Stop after this duration: 30s, 500ms
    #[arg(long, short, value_parser = parse_duration_us)]
    duration: Option<i64>,
    /// Maximum buffer memory, in MB (absorbs disk hiccups)
    #[arg(long, default_value_t = 1024)]
    buffer_mb: usize,
}

#[derive(Args)]
struct Bench {
    #[command(flatten)]
    cap: Capture,
    /// Sizes to test, separated by commas
    #[arg(long, value_delimiter = ',', default_value = "2160,1080,720,480,240,128,64,32,16,8,4,2")]
    sizes: Vec<u32>,
    /// Test vertical ROIs (the width varies, the height stays at its maximum)
    #[arg(long)]
    vertical: bool,
    /// Measuring time per size, in seconds
    #[arg(long, default_value_t = 2.0)]
    seconds: f64,
}

#[derive(Args)]
struct Serve {
    #[command(flatten)]
    cap: Capture,
    /// Capture directory
    #[arg(long, short, default_value = "captures")]
    out: PathBuf,
    /// Listening address; 0.0.0.0:8080 opens it to the local network (no password!)
    #[arg(long, default_value = "127.0.0.1:8080")]
    listen: String,
    /// Extra host name accepted in the browser's address bar, repeatable (IP addresses, localhost
    /// and this machine's own name always work)
    #[arg(long = "allowed-host")]
    allowed_hosts: Vec<String>,
    /// Folder of videos and images offered in the Studio, repeatable (the capture directory always is)
    #[arg(long, value_name = "DIR")]
    library: Vec<PathBuf>,
    /// Studio only: do not use any camera
    #[arg(long)]
    no_camera: bool,
    /// Maximum buffer memory, in MB
    #[arg(long, default_value_t = 1024)]
    buffer_mb: usize,
}

#[derive(Args)]
struct Render {
    /// Video, folder of images or .ser file
    input: PathBuf,
    /// Output directory
    #[arg(long, short, default_value = "outputs")]
    out: PathBuf,
    /// Name of the result (default: name of the input)
    #[arg(long, short, default_value = "")]
    name: String,
    /// Start from a saved recipe: FILE.json (a result's recipe.json works), or FILE.json:NAME for the recipes.json of the web
    /// interface. Repeatable: all are rendered in one read. Options below override it.
    #[arg(long, short)]
    recipe: Vec<String>,
    /// Write the resulting recipe to a file
    #[arg(long, value_name = "FILE")]
    save_recipe: Option<PathBuf>,
    #[command(flatten)]
    set: RecipeArgs,
}

/// All optional, so that only what is given overrides a recipe.
#[derive(Args)]
struct RecipeArgs {
    /// What to compute [default: slitscan]
    #[arg(long, value_enum)]
    mode: Option<studio::Mode>,
    /// First frame, counted from 0
    #[arg(long)]
    start: Option<u64>,
    /// Last frame, included [default: the last one]
    #[arg(long)]
    end: Option<u64>,
    /// Keep one frame out of N
    #[arg(long, value_name = "N")]
    every: Option<u64>,
    /// Newest frame first
    #[arg(long)]
    reverse: bool,
    /// Repeat the sequence N times (slitscan)
    #[arg(long, value_name = "N")]
    repeat: Option<u32>,
    /// Slit orientation: col = vertical, row = horizontal [default: col]
    #[arg(long, value_enum)]
    axis: Option<record::Axis>,
    /// Centre of the slit, in pixels [default: centre of the frame]
    #[arg(long)]
    pos: Option<u32>,
    /// Position at the last frame, for a moving slit
    #[arg(long)]
    pos_end: Option<u32>,
    /// Pixels taken per frame across the slit; 0 = the whole frame [default: 1]
    #[arg(long)]
    size: Option<u32>,
    /// Real proportions: measure the speed of the subject instead of using --size. "follow" also
    /// corrects accelerations. --reverse then mirrors the image [default: off]
    #[arg(long, value_enum)]
    fit: Option<studio::Fit>,
    /// Speed of the subject in pixels per frame, when it cannot be measured; negative = to the
    /// left or upwards. Implies --fit steady
    #[arg(long, allow_negative_numbers = true, conflicts_with = "fit")]
    speed: Option<f64>,
    /// Direction of time in the image [default: auto]
    #[arg(long, value_enum)]
    time: Option<studio::Time>,
    /// How to merge frames, with --mode average [default: mean]
    #[arg(long, value_enum)]
    merge: Option<studio::Merge>,
    /// Box blur of each frame before merging, in pixels
    #[arg(long)]
    blur: Option<u32>,
    #[command(flatten)]
    planet: PlanetArgs,
    /// Also save a "little planet" projection of the result
    #[arg(long = "planet")]
    planet_too: bool,
    /// File format [default: png]
    #[arg(long, short = 'f', value_enum)]
    ext: Option<record::StillExt>,
    /// JPEG quality [default: 95]
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=100))]
    quality: Option<u8>,
}

#[derive(Args)]
struct PlanetArgs {
    /// Side of the planet image, in pixels [default: min(width, 2 x height)]
    #[arg(long)]
    planet_size: Option<u32>,
    /// Planet rotation in degrees: moves the seam
    #[arg(long, allow_negative_numbers = true)]
    planet_rotate: Option<f64>,
    /// Put the top of the image at the centre instead of the bottom
    #[arg(long)]
    planet_tunnel: bool,
}

#[derive(Args)]
struct PlanetCmd {
    /// PNG, JPEG or TIFF image
    input: PathBuf,
    /// Output directory
    #[arg(long, short, default_value = "outputs")]
    out: PathBuf,
    #[command(flatten)]
    planet: PlanetArgs,
    /// File format
    #[arg(long, short = 'f', value_enum, default_value = "png")]
    ext: record::StillExt,
}

impl PlanetArgs {
    fn apply(&self, p: &mut studio::Planet) {
        p.size = self.planet_size.or(p.size);
        p.rotate = self.planet_rotate.unwrap_or(p.rotate);
        p.tunnel |= self.planet_tunnel;
    }
    fn given(&self) -> bool {
        self.planet_size.is_some() || self.planet_rotate.is_some() || self.planet_tunnel
    }
}

impl RecipeArgs {
    fn apply(&self, r: &mut studio::Recipe) {
        macro_rules! take { ($($f:ident <- $a:ident),*) => { $(if let Some(v) = self.$a { r.$f = v; })* } }
        take!(mode <- mode, start <- start, step <- every, repeat <- repeat, axis <- axis, size <- size, fit <- fit, time <- time, merge <- merge, blur <- blur, ext <- ext, quality <- quality);
        r.end = self.end.or(r.end);
        r.pos = self.pos.or(r.pos);
        r.pos_end = self.pos_end.or(r.pos_end);
        r.reverse |= self.reverse;
        if self.fit.is_some() {
            r.curve.clear(); // measured again, on this source
        }
        if let Some(v) = self.speed {
            r.fit = studio::Fit::Steady;
            r.curve = vec![[0.0, v]];
        }
        if self.planet_too || self.planet.given() {
            self.planet.apply(r.planet.get_or_insert_with(Default::default));
        }
    }
}

#[derive(Args)]
struct Convert {
    /// .ser file
    input: PathBuf,
    #[command(flatten)]
    opts: RecordOpts,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Roi {
    w: u32,
    h: u32,
    pos: Option<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Line {
    horizontal: bool,
    size: u32,
    center: Option<u32>,
}

fn parse_roi(s: &str) -> Result<Roi, String> {
    let err = || format!("\"{s}\": expected WxH or WxH+X+Y");
    let mut p = s.split('+');
    let (w, h) = p.next().and_then(|d| d.split_once('x')).ok_or_else(err)?;
    let num = |v: &str| v.parse::<u32>().map_err(|_| err());
    let pos = match (p.next(), p.next(), p.next()) {
        (None, ..) => None,
        (Some(x), Some(y), None) => Some((num(x)?, num(y)?)),
        _ => return Err(err()),
    };
    Ok(Roi { w: num(w)?, h: num(h)?, pos })
}

fn parse_line(s: &str) -> Result<Line, String> {
    let err = || format!("\"{s}\": expected h:N, v:N, h:N@position or v:N@position");
    let (o, rest) = s.split_once(':').ok_or_else(err)?;
    let horizontal = match o {
        "h" => true,
        "v" => false,
        _ => return Err(err()),
    };
    let (n, c) = rest.split_once('@').map_or((rest, None), |(n, c)| (n, Some(c)));
    Ok(Line {
        horizontal,
        size: n.parse().map_err(|_| err())?,
        center: c.map(|c| c.parse()).transpose().map_err(|_| err())?,
    })
}

fn parse_duration_us(s: &str) -> Result<i64, String> {
    let split = s.find(|c: char| c.is_ascii_alphabetic() || c == 'µ').unwrap_or(s.len());
    let v: f64 = s[..split].trim().parse().map_err(|_| format!("invalid duration: {s}"))?;
    let k = match &s[split..] {
        "us" | "µs" => 1.0,
        "ms" => 1e3,
        "s" => 1e6,
        "min" => 6e7,
        _ => return Err(format!("\"{s}\": a unit is required (us, ms, s, min)")),
    };
    if !v.is_finite() || v < 0.0 {
        return Err(format!("invalid duration: {s}"));
    }
    Ok((v * k).round() as i64)
}

fn parse_kv(s: &str) -> Result<(String, i64), String> {
    let (k, v) = s.split_once('=').ok_or("expected name=value")?;
    Ok((k.into(), v.parse().map_err(|_| format!("integer value expected: {s}"))?))
}

impl Capture {
    fn format(&self, info: &CameraInfo) -> Result<Format> {
        let mut f = full_format(info, self.bin, self.kind);
        let (mw, mh) = (f.w, f.h);
        if let Some(r) = self.roi {
            (f.w, f.h) = (r.w, r.h);
            (f.x, f.y) = r.pos.unwrap_or((mw.saturating_sub(r.w) / 2, mh.saturating_sub(r.h) / 2));
        }
        if let Some(l) = self.line {
            // Round up to what the sensor accepts, so that a requested line is never lost.
            if l.horizontal {
                f.h = l.size.next_multiple_of(2);
                f.y = l.center.unwrap_or(mh / 2).saturating_sub(f.h / 2);
            } else {
                f.w = l.size.next_multiple_of(8).max(MIN_WIDTH);
                f.x = l.center.unwrap_or(mw / 2).saturating_sub(f.w / 2);
            }
        }
        f.normalized(info)
    }

    /// Applies everything to a stopped camera.
    fn apply(&self, cam: &mut dyn Camera, stop: &AtomicBool, wait_cooling: bool) -> Result<()> {
        let want = self.format(cam.info())?;
        let got = cam.set_format(want)?;
        if got != want {
            eprintln!("ROI adjusted by the camera: {}x{}+{}+{}", got.w, got.h, got.x, got.y);
        }
        if cam.caps("high_speed").is_some() {
            cam.set("high_speed", self.high_speed as i64, false)?;
        }
        if let Some(c) = cam.caps("bandwidth") {
            let v = self.bandwidth.unwrap_or(c.max);
            cam.set("bandwidth", v, false)?;
        }
        cam.set("exposure", self.exposure, self.auto_exposure)?;
        if let Some(g) = self.gain {
            cam.set("gain", g, false)?;
        }
        for (k, v) in &self.sets {
            cam.set(k, *v, false)?;
        }
        if let Some(t) = self.cool {
            cam.set("target_temp", t, false)?;
            cam.set("cooler_on", 1, false)?;
            if wait_cooling {
                wait_temperature(cam, t, stop)?;
            }
        }
        Ok(())
    }
}

fn wait_temperature(cam: &mut dyn Camera, target: i64, stop: &AtomicBool) -> Result<()> {
    let t0 = Instant::now();
    loop {
        // The simulator only refreshes its sensors on writes; harmless with the SDK.
        cam.set("target_temp", target, false)?;
        let now = cam.get("temperature")?.value as f64 / 10.0;
        eprint!("\rCooling: {now:.1} °C (target {target} °C)   ");
        if (now - target as f64).abs() <= 1.0 {
            eprintln!();
            return Ok(());
        }
        if stop.load(Relaxed) {
            bail!("interrupted");
        }
        if t0.elapsed() > Duration::from_secs(900) {
            bail!("temperature not reached within 15 min (12 V supply plugged in? about 35 °C below ambient at best)");
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Turns the cooler off on scope exit: it is never left running unattended.
struct CoolerGuard(Option<Box<dyn Camera>>);

impl CoolerGuard {
    fn cam(&mut self) -> &mut dyn Camera {
        &mut **self.0.as_mut().expect("camera already handed over")
    }
}

impl Drop for CoolerGuard {
    fn drop(&mut self) {
        if let Some(c) = self.0.as_mut() {
            if c.get("cooler_on").is_ok_and(|v| v.value != 0) {
                let _ = c.set("cooler_on", 0, false);
            }
        }
    }
}

fn open(cli: &Cli) -> Result<Box<dyn Camera>> {
    Ok(if cli.sim { Box::new(sim::SimCamera::new()) } else { Box::new(asi::AsiCamera::open(cli.camera)?) })
}

/// First Ctrl-C: clean stop. Second one: immediate exit.
fn stop_flag() -> Result<Arc<AtomicBool>> {
    let flag = Arc::new(AtomicBool::new(false));
    let f = flag.clone();
    ctrlc::set_handler(move || {
        if f.swap(true, Relaxed) {
            std::process::exit(130);
        }
    })?;
    Ok(flag)
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("Error: {e:#}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<()> {
    let cli = Cli::parse();
    match &cli.cmd {
        Command::List => {
            let cams = if cli.sim { vec![open(&cli)?.info().clone()] } else { asi::list() };
            if cams.is_empty() {
                bail!("no ZWO camera found (to diagnose: `slitcam doctor`)");
            }
            for (i, c) in cams.iter().enumerate() {
                println!("{i}: {}  {}x{}  {} µm  {} bits", c.name, c.width, c.height, c.pixel_um, c.bit_depth);
            }
            Ok(())
        }
        Command::Info => info(&*open(&cli)?),
        Command::Doctor => {
            if !doctor::run() {
                std::process::exit(1);
            }
            Ok(())
        }
        Command::Bench(b) => bench(open(&cli)?, b),
        Command::Snap(s) => snap(open(&cli)?, s),
        Command::Render(r) => render(r),
        Command::Planet(p) => {
            let mut pl = studio::Planet::default();
            p.planet.apply(&mut pl);
            println!("{}", studio::planet_file(&p.input, &pl, &p.out, p.ext, 95)?.display());
            Ok(())
        }
        Command::Serve(_) | Command::Record(_) | Command::Convert(_) => match cli {
            Cli { cmd: Command::Convert(c), .. } => convert(c),
            Cli { cmd: Command::Record(_), .. } => record_cmd(cli),
            _ => serve(cli),
        },
    }
}

fn info(cam: &dyn Camera) -> Result<()> {
    let i = cam.info();
    println!("{}  (serial number {})", i.name, i.serial.as_deref().unwrap_or("?"));
    println!("Sensor: {}x{}, {} µm pixels, {}-bit ADC, Bayer {}", i.width, i.height, i.pixel_um, i.bit_depth, i.bayer.map_or("none (mono)", |b| b.name()));
    println!("Binning: {:?}   Formats: {:?}", i.bins, i.kinds);
    println!("USB 3: camera {}, port {}   Cooled: {}   External trigger: {}", yes_no(i.usb3_camera), yes_no(i.usb3_host), yes_no(i.cooled), yes_no(i.trigger));
    println!("\n{:<18}{:>12}{:>12}{:>14}{:>12}  auto  writable  description", "control", "value", "min", "max", "default");
    for c in cam.controls() {
        let v = cam.get(&c.key).map_or("?".into(), |v| format!("{}{}", v.value, if v.auto { "A" } else { "" }));
        println!("{:<18}{v:>12}{:>12}{:>14}{:>12}  {:<4}  {:<8}  {}", c.key, c.min, c.max, c.default, yes_no(c.auto), yes_no(c.writable), if c.description.is_empty() { &c.name } else { &c.description });
    }
    Ok(())
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

fn bench(cam: Box<dyn Camera>, b: &Bench) -> Result<()> {
    let stop = stop_flag()?;
    let mut guard = CoolerGuard(Some(cam));
    let cam = guard.cam();
    b.cap.apply(cam, &stop, true)?;
    let base = cam.format();
    let min = cam.caps("exposure").map_or(32, |c| c.min);
    println!("{}: {:?}, requested exposure {} µs, high_speed={}", cam.info().name, base.kind, b.cap.exposure, cam.get("high_speed").map_or(0, |v| v.value));
    if b.cap.exposure > min {
        println!("The exposure limits the rate to {:.0} fps; add -e {min}us to measure the maximum.", 1e6 / b.cap.exposure as f64);
    }
    println!("{:>12} {:>10} {:>10} {:>12} {:>9} {:>12}", "ROI", "fps", "MB/s", "rows/s", "lost", "p99 (ms)");
    for size in &b.sizes {
        if stop.load(Relaxed) {
            break;
        }
        let full = full_format(cam.info(), base.bin, base.kind);
        let want = if b.vertical {
            Format { w: *size, x: full.w.saturating_sub(*size) / 2, h: full.h, y: 0, ..base }
        } else {
            Format { h: *size, y: full.h.saturating_sub(*size) / 2, ..base }
        };
        let f = match want.normalized(cam.info()).and_then(|f| cam.set_format(f)) {
            Ok(f) => f,
            Err(e) => {
                println!("{:>12} rejected: {e:#}", if b.vertical { format!("{size}x{}", full.h) } else { format!("{}x{size}", base.w) });
                continue;
            }
        };
        let mut buf = vec![0; f.frame_bytes()];
        cam.start()?;
        let r = measure(cam, &mut buf, b.seconds, &stop);
        cam.stop()?;
        match r? {
            Some((fps, p99, lost)) => println!("{:>12} {fps:>10.1} {:>10.1} {:>12.0} {lost:>9} {p99:>12.2}", format!("{}x{}", f.w, f.h), fps * f.frame_bytes() as f64 / 1e6, fps * f.h as f64),
            None => println!("{:>12} no frame received", format!("{}x{}", f.w, f.h)),
        }
    }
    Ok(())
}

fn measure(cam: &mut dyn Camera, buf: &mut [u8], seconds: f64, stop: &AtomicBool) -> Result<Option<(f64, f64, u64)>> {
    let warm = Instant::now() + Duration::from_millis(500);
    while Instant::now() < warm {
        cam.next_frame(buf, 100)?;
    }
    let lost0 = cam.dropped();
    let (t0, mut last, mut iv) = (Instant::now(), None::<Instant>, vec![]);
    while t0.elapsed().as_secs_f64() < seconds && !stop.load(Relaxed) {
        if cam.next_frame(buf, 500)? {
            let now = Instant::now();
            if let Some(l) = last.replace(now) {
                iv.push((now - l).as_secs_f64());
            }
        }
    }
    if iv.is_empty() {
        return Ok(None);
    }
    let fps = iv.len() as f64 / iv.iter().sum::<f64>();
    iv.sort_unstable_by(f64::total_cmp);
    Ok(Some((fps, iv[iv.len() * 99 / 100] * 1e3, cam.dropped().saturating_sub(lost0))))
}

fn snap(cam: Box<dyn Camera>, s: &Snap) -> Result<()> {
    if !matches!(s.format, OutFormat::Png | OutFormat::Tiff | OutFormat::Jpg | OutFormat::Dng) {
        bail!("snap: the format must be png, tiff, jpg or dng (the others are for `record`)");
    }
    if s.cap.auto_exposure {
        bail!("automatic exposure only works on a video stream: use `record --frames 1` or the web interface");
    }
    let stop = stop_flag()?;
    let mut guard = CoolerGuard(Some(cam));
    let cam = guard.cam();
    s.cap.apply(cam, &stop, true)?;
    let format = cam.format();
    let info = cam.info().clone();
    let bayer = current_bayer(cam, s.cap.bayer);
    let controls: std::collections::BTreeMap<_, _> = cam.controls().iter().filter_map(|c| Some((c.key.clone(), cam.get(&c.key).ok()?))).collect();
    let spec = RecordSpec {
        format: s.format,
        dir: s.out.out.clone(),
        name: s.out.name.clone(),
        frames: Some(s.count),
        duration_s: None,
        every: 1,
        fps: None,
        fps_out: None,
        jpeg_quality: 95,
        workers: 0,
        slit: SlitSpec::default(),
        dry_run: false,
        ffmpeg_args: vec![],
    };
    let ctx = serde_json::json!({ "camera": info, "format": format, "controls": controls, "bayer": bayer });
    let mut rec = Recorder::start(spec, info.name.clone(), 1.0, ctx)?;
    let t0 = Instant::now();
    let mut outcome = Ok(());
    for i in 0..s.count {
        if let Some(iv) = s.interval {
            let due = t0 + Duration::from_micros(iv as u64 * i);
            while !stop.load(Relaxed) && Instant::now() < due {
                std::thread::sleep((due - Instant::now()).min(Duration::from_millis(50)));
            }
        }
        if stop.load(Relaxed) {
            break;
        }
        let mut buf = vec![0; format.frame_bytes()];
        match cam.snap(&mut buf, &stop) {
            Ok(true) => {}
            Ok(false) => break,
            Err(e) => {
                outcome = Err(e);
                break;
            }
        }
        let meta = frame::FrameMeta { seq: i, unix_ns: chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0), format, bayer, exposure_us: s.cap.exposure };
        // Long series: let the encoders catch up instead of filling the memory.
        while rec.tx.len() > 16 && !rec.stats.failed() {
            std::thread::sleep(Duration::from_millis(2));
        }
        rec.push(&Arc::new(frame::Frame::new(buf, meta, None)));
        if s.count > 1 {
            eprint!("\r{}/{}", i + 1, s.count);
        }
    }
    drop(guard);
    let r = finish(rec);
    outcome.and(r)
}

/// Waits for the recorder thread and reports what was written.
fn finish(rec: Recorder) -> Result<()> {
    let Recorder { tx, stats, .. } = rec;
    drop(tx);
    while !stats.finished.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!();
    for p in stats.outputs.lock().unwrap().iter() {
        println!("{}", p.display());
    }
    let error = stats.error.lock().unwrap().take();
    match error {
        Some(e) => bail!(e),
        None => Ok(()),
    }
}

fn start_engine(cli: &Cli, cap: &Capture, buffer_mb: usize, out: PathBuf, stop: Option<&AtomicBool>) -> Result<(Engine, std::thread::JoinHandle<()>)> {
    let mut guard = CoolerGuard(Some(open(cli)?));
    // The web interface shows the temperature: no need to wait there.
    cap.apply(guard.cam(), stop.unwrap_or(&AtomicBool::new(false)), stop.is_some())?;
    // Success: the engine now owns the camera (and turns the cooler off itself).
    let cam = guard.0.take().unwrap();
    Engine::spawn(cam, EngineOptions { buffer_mb, bayer: cap.bayer, out_dir: out })
}

fn record_cmd(cli: Cli) -> Result<()> {
    let Command::Record(ref r) = cli.cmd else { unreachable!() };
    let stop = stop_flag()?;
    let (cap, buffer, out) = (r.cap.clone(), r.buffer_mb, r.opts.out.out.clone());
    std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
    let (engine, join) = start_engine(&cli, &cap, buffer, out, Some(&stop))?;
    let Command::Record(r) = cli.cmd else { unreachable!() };
    let spec = r.opts.spec(r.duration);
    engine.call(Cmd::Start)?;
    // The first frame takes about 0.1 s to arrive: do not count it in the duration.
    while !stop.load(Relaxed) && engine.status().error.is_none() && engine.shared.latest.lock().unwrap().is_none() {
        std::thread::sleep(Duration::from_millis(1));
    }
    if spec.format.is_video() && spec.fps_out.is_none() || spec.fps.is_some() {
        // Needed in the header of movies and to space the kept frames: measure it first.
        let t0 = Instant::now();
        while !stop.load(Relaxed) && t0.elapsed() < Duration::from_secs(30) {
            let st = engine.status();
            if st.error.is_some() || (st.fps > 0.0 && t0.elapsed() > Duration::from_millis(1200)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    engine.call(Cmd::Record(Box::new(spec)))?;
    let mut stopping = false;
    let live = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let st = loop {
        std::thread::sleep(Duration::from_millis(100));
        if stop.load(Relaxed) && !stopping {
            stopping = true;
            eprintln!("\nStopping, writing the remaining frames...");
            let _ = engine.call(Cmd::RecordStop);
        }
        let st = engine.status();
        let rs = &st.record;
        if live {
            eprint!("\r{:7.1} fps {:7.1} MB/s | {:8} frames, {:8} written, {} lost | buffer {}/{} ", st.fps, st.mb_s, rs.received, rs.written, rs.lost, st.buffer_used, st.buffer_capacity);
        }
        if st.error.is_some() || (!rs.active && !rs.finishing && rs.elapsed_s > 0.0) {
            break st;
        }
    };
    let _ = engine.call(Cmd::Shutdown);
    join.join().map_err(|_| anyhow!("the capture thread crashed"))?;
    let rs = engine.status().record;
    eprintln!();
    println!("{} frames in {:.2} s, {} lost", rs.written, rs.elapsed_s, rs.lost);
    for p in &rs.outputs {
        println!("{}", p.display());
    }
    if rs.lost > 0 {
        eprintln!("Frames were lost: see \"Avoiding lost frames\" in docs/PERFORMANCE.md");
    }
    match st.error.or(rs.error) {
        Some(e) => bail!(e),
        None => Ok(()),
    }
}

fn serve(cli: Cli) -> Result<()> {
    let Command::Serve(ref s) = cli.cmd else { unreachable!() };
    std::fs::create_dir_all(&s.out).with_context(|| format!("creating {}", s.out.display()))?;
    let camera = if s.no_camera {
        None
    } else {
        let (engine, join) = start_engine(&cli, &s.cap, s.buffer_mb, s.out.clone(), None).context("opening the camera (--no-camera starts the Studio alone)")?;
        engine.call(Cmd::Start)?;
        Some((engine, join))
    };
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let r = rt.block_on(web::serve(camera.as_ref().map(|c| c.0.clone()), s.out.clone(), s.library.clone(), s.listen.clone(), s.allowed_hosts.clone()));
    // Do not wait for a long request (thumbnail, set being opened) at exit.
    rt.shutdown_background();
    let Some((engine, join)) = camera else { return r };
    let _ = engine.call(Cmd::Shutdown);
    let _ = join.join();
    r?;
    match engine.status().error {
        Some(e) => bail!(e),
        None => Ok(()),
    }
}

fn render(a: &Render) -> Result<()> {
    let stop = stop_flag()?;
    let s = source::Source::open(&a.input.canonicalize().with_context(|| a.input.display().to_string())?)?;
    let stem = a.input.canonicalize()?.file_stem().map_or(String::new(), |s| record::short_name(&s.to_string_lossy()).to_string());
    let name = if a.name.is_empty() { stem } else { a.name.clone() };
    let mut recipes = vec![];
    for spec in &a.recipe {
        recipes.push(load_recipe(spec, &s.path)?);
    }
    if recipes.is_empty() {
        recipes.push((String::new(), Default::default()));
    }
    for (n, r) in &mut recipes {
        a.set.apply(r);
        *n = if n.is_empty() { name.clone() } else { format!("{name}_{n}") };
    }
    if let Some(f) = &a.save_recipe {
        if recipes.len() > 1 {
            bail!("--save-recipe takes a single recipe");
        }
        std::fs::write(f, serde_json::to_vec_pretty(&recipes[0].1)?).with_context(|| f.display().to_string())?;
    }
    eprintln!("{}x{}, {} frames, {} bits", s.w, s.h, s.count, if s.deep { 16 } else { 8 });
    let progress = Arc::new(studio::Progress::default());
    let (p, over) = (progress.clone(), Arc::new(AtomicBool::new(false)));
    let o = over.clone();
    let shown = std::thread::spawn(move || while !o.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(200));
        eprint!("\r{}/{}  ", p.done.load(Relaxed), p.total.load(Relaxed));
    });
    let r = studio::render(&s, &recipes, &a.out, &progress, &stop);
    over.store(true, Relaxed);
    let _ = shown.join();
    eprintln!();
    let missing = progress.missing.load(Relaxed);
    if missing > 0 {
        eprintln!("Warning: {missing} frames could not be read (black in a slitscan)");
    }
    for f in r? {
        println!("{}", f.display());
    }
    Ok(())
}

/// "file.json" or "file.json:name". The name is empty for a single recipe.
fn load_recipe(spec: &str, source: &std::path::Path) -> Result<(String, studio::Recipe)> {
    let (file, name) = match spec.rsplit_once(".json:") {
        Some((f, n)) => (format!("{f}.json"), Some(n)),
        None => (spec.to_string(), None),
    };
    let text = std::fs::read(&file).with_context(|| file.clone())?;
    let Some(name) = name else {
        // The recipe.json of a result holds more than its recipe.
        let j: serde_json::Value = serde_json::from_slice(&text).with_context(|| file.clone())?;
        let r = j.get("recipe").unwrap_or(&j).clone();
        let mut r: studio::Recipe = serde_json::from_value(r).with_context(|| format!("{file} is not a recipe (for a file with several recipes, use {file}:NAME)"))?;
        // A measured speed is only right for the source it comes from.
        if r.curve.len() > 1 && j["source"]["path"].as_str().map(std::path::Path::new) != Some(source) {
            r.curve.clear();
        }
        return Ok((String::new(), r));
    };
    let mut all = library::read_recipes(std::path::Path::new(&file))?;
    let names = all.keys().cloned().collect::<Vec<_>>().join(", ");
    let r = all.remove(name).with_context(|| format!("no recipe \"{name}\" in {file} (found: {names})"))?;
    Ok((name.into(), r))
}

fn convert(c: Convert) -> Result<()> {
    let stop = stop_flag()?;
    let mut rd = formats::SerReader::open(&c.input)?;
    let mut opts = c.opts;
    if opts.out.name.is_empty() {
        opts.out.name = c.input.file_stem().map_or(String::new(), |s| record::short_name(&s.to_string_lossy()).to_string());
    }
    let mut spec = opts.spec(None);
    // Known length: a moving slit covers the whole file by default.
    let kept = match (spec.fps, rd.fps()) {
        (Some(f), Some(source)) => (rd.count as f64 * (f / source).min(1.0)).ceil() as u64,
        _ => rd.count.div_ceil(spec.every.max(1) as u64),
    };
    // With a rate, the exact count is only known at the end.
    if spec.fps.is_none() || spec.slit.pos_end.is_some() {
        spec.frames = Some(spec.frames.unwrap_or(kept).min(kept));
    }
    let ctx = serde_json::json!({ "source": c.input, "camera": rd.camera });
    let camera = if rd.camera.is_empty() { "SER".into() } else { rd.camera.clone() };
    let (total, fps) = (rd.count, rd.fps().unwrap_or(25.0));
    let mut rec = Recorder::start(spec, camera, fps, ctx)?;
    let mut n = 0;
    while let Some(f) = rd.next_frame()? {
        while rec.tx.len() > 32 && !rec.stats.failed() {
            std::thread::sleep(Duration::from_millis(1));
        }
        n += 1;
        if n % 50 == 0 {
            eprint!("\r{n}/{total}");
        }
        if !rec.push(&Arc::new(f)) || stop.load(Relaxed) {
            break;
        }
    }
    finish(rec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_is_consistent() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn parsers() {
        assert_eq!(parse_duration_us("500us"), Ok(500));
        assert_eq!(parse_duration_us("1.5ms"), Ok(1500));
        assert_eq!(parse_duration_us("2s"), Ok(2_000_000));
        assert!(parse_duration_us("10").is_err());
        assert_eq!(parse_roi("640x480+8+4"), Ok(Roi { w: 640, h: 480, pos: Some((8, 4)) }));
        assert!(parse_roi("640x480+8").is_err());
        assert_eq!(parse_line("v:8@100"), Ok(Line { horizontal: false, size: 8, center: Some(100) }));
        assert!(parse_line("x:8").is_err());
    }

    #[test]
    fn thin_roi_in_both_directions() {
        let info = sim::SimCamera::new().info().clone();
        let f = |a: &[&str]| match Cli::parse_from([&["slitcam", "bench"], a].concat()).cmd {
            Command::Bench(b) => b.cap.format(&info).unwrap(),
            _ => unreachable!(),
        };
        let h = f(&["--line", "h:1"]);
        assert_eq!((h.w, h.h, h.x, h.y), (3840, 2, 0, 1078));
        let v = f(&["--line", "v:2@100"]);
        assert_eq!((v.w, v.h, v.x, v.y), (16, 2160, 92, 0));
    }
}
