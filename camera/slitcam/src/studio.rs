//! Slitscans, averages and projections computed from an existing source.
use crate::formats::write_image;
use crate::image::{Img, Px, Rect, Sample};
use crate::motion::{self, speed_at};
use crate::proxy::Proxy;
use crate::record::{free_bytes, short_name, unique_dir, Axis, StillExt};
use crate::source::{pool, ReadPlan, Source};
use anyhow::{anyhow, bail, Context, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// One slit per frame, side by side
    Slitscan,
    /// All frames merged into one
    Average,
    /// Selected frames as image files
    Frames,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Merge {
    /// Long exposure
    Mean,
    /// Removes what moves
    Median,
    /// Keeps the darkest values
    Min,
    /// Keeps the brightest values (light trails)
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Time {
    /// Left to right for a vertical slit, top to bottom for a horizontal one
    Auto,
    /// Left to right
    X,
    /// Top to bottom
    Y,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// The same number of pixels from each frame (see size)
    Off,
    /// Real proportions, for a subject at constant speed
    Steady,
    /// Real proportions, following accelerations
    Follow,
}

/// "Little planet": the image wrapped around its centre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Planet {
    /// Side of the square image (default: the smaller of the width and twice the height)
    pub size: Option<u32>,
    /// Degrees; moves the seam
    pub rotate: f64,
    /// Top of the image at the centre instead of the bottom
    pub tunnel: bool,
}

/// Everything needed to compute an image from a source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Recipe {
    pub mode: Mode,
    pub start: u64,
    /// Inclusive; None = last frame
    pub end: Option<u64>,
    /// Keep one frame out of N
    pub step: u64,
    pub reverse: bool,
    pub repeat: u32,
    pub axis: Axis,
    /// Centre of the slit; None = centre of the frame
    pub pos: Option<u32>,
    /// Position at the last frame, for a moving slit
    pub pos_end: Option<u32>,
    /// Pixels taken across the slit; 0 = everything
    pub size: u32,
    /// Real proportions: replaces `size` and the order of frames. `reverse` then mirrors the image.
    pub fit: Fit,
    /// Speed of the subject, as [frame, pixels per frame]; measured when empty
    pub curve: Vec<[f64; 2]>,
    pub time: Time,
    pub merge: Merge,
    /// Box blur applied to each frame before merging; 1 = none
    pub blur: u32,
    pub planet: Option<Planet>,
    pub ext: StillExt,
    pub quality: u8,
}

impl Default for Recipe {
    fn default() -> Self {
        Recipe {
            mode: Mode::Slitscan, start: 0, end: None, step: 1, reverse: false, repeat: 1, axis: Axis::Col, pos: None, pos_end: None,
            size: 1, fit: Fit::Off, curve: vec![], time: Time::Auto, merge: Merge::Mean, blur: 1, planet: None, ext: StillExt::Png, quality: 95,
        }
    }
}

/// A recipe checked against a source.
#[derive(Clone, Debug)]
pub struct Plan {
    pub start: u64,
    pub step: u64,
    /// Number of frames used
    pub n: u64,
    /// Pixels taken per frame, across the slit
    pub size: usize,
    across: usize,
    p0: f64,
    p1: f64,
    /// Size of the image before the planet projection
    pub w: usize,
    pub h: usize,
    /// True when time does not run in the natural direction of the slit
    pub turned: bool,
    fitted: Option<Arc<Fitted>>,
}

/// Slices as wide as the movement of the subject, so that they join up.
#[derive(Debug)]
struct Fitted {
    /// Distance travelled at each frame used
    at: Vec<f64>,
    /// Total length, in pixels
    len: usize,
    /// +1 when the subject moves to the left or upwards: its image then builds up in time order
    sign: f64,
    centre: f64,
    /// Widest slice
    widest: f64,
}

impl Fitted {
    fn new(r: &Recipe, start: u64, n: u64, across: usize, centre: f64) -> Result<Fitted> {
        if r.curve.is_empty() {
            bail!("the speed of the subject has not been measured");
        }
        if r.curve.iter().flatten().any(|v| !v.is_finite()) || r.curve.windows(2).any(|w| w[0][0] >= w[1][0]) {
            bail!("invalid speed curve");
        }
        // 0 = stopped
        let mut v: Vec<f64> = r.curve.iter().map(|p| p[1]).filter(|v| *v != 0.0).collect();
        v.sort_by(f64::total_cmp);
        let typical = v.get(v.len() / 2).copied().unwrap_or(0.0);
        if typical.abs() < 0.001 {
            bail!("the speed of the subject cannot be 0");
        }
        let advance = |i: u64| -> f64 {
            let v = if r.fit == Fit::Steady { typical } else { speed_at(&r.curve, (start + i * r.step) as f64 + r.step as f64 / 2.0) };
            // Against the main direction: the subject is held rather than drawn backwards.
            (v * typical.signum()).max(0.0) * r.step as f64
        };
        let mut at = Vec::with_capacity(n as usize + 1);
        let (mut sum, mut widest) = (0.0, 0f64);
        for i in 0..n {
            at.push(sum);
            let a = advance(i);
            widest = widest.max(a);
            sum += a;
        }
        if widest > across as f64 {
            bail!("the subject moves {widest:.0} px between two frames used, more than the {across} px available: keep more frames");
        }
        if sum > 4e9 {
            bail!("the image would be too long");
        }
        Ok(Fitted { at, len: (sum.round() as usize).max(1), sign: -typical.signum(), centre, widest })
    }

    /// Frame used and position across the slit, for a distance travelled.
    fn source(&self, q: f64) -> (usize, f64) {
        let i = self.at.partition_point(|a| *a <= q).saturating_sub(1);
        // Each frame serves the points closest to it.
        let k = if self.at.get(i + 1).is_some_and(|next| next - q < q - self.at[i]) { i + 1 } else { i };
        (k, self.centre + self.sign * (q - self.at[k]))
    }

    /// Same, for a line of the image.
    fn line(&self, u: usize, mirror: bool) -> (usize, f64) {
        let u = if (self.sign < 0.0) != mirror { self.len - 1 - u } else { u };
        self.source(u as f64)
    }
}

impl Plan {
    pub fn new(r: &Recipe, s: &Source) -> Result<Plan> {
        let last = s.count - 1;
        let end = r.end.unwrap_or(last).min(last);
        if r.start > end {
            bail!("the first frame ({}) is after the last one ({end})", r.start);
        }
        if r.step == 0 || r.repeat == 0 || r.repeat > 1000 {
            bail!("\"one frame out of N\" must be at least 1, and \"repeat\" between 1 and 1000");
        }
        let n = (end - r.start) / r.step + 1;
        let across = if r.axis == Axis::Row { s.h } else { s.w };
        let size = if r.size == 0 { across } else { (r.size as usize).min(across) };
        let p0 = r.pos.map_or(across / 2, |p| p as usize) as f64;
        let p1 = r.pos_end.map_or(p0, |p| p as f64);
        let fitted = if r.mode == Mode::Slitscan && r.fit != Fit::Off {
            if r.pos_end.is_some() {
                bail!("real proportions need a fixed slit");
            }
            Some(Arc::new(Fitted::new(r, r.start, n, across, p0)?))
        } else {
            None
        };
        let turned = matches!((r.axis, r.time), (Axis::Row, Time::X) | (Axis::Col, Time::Y));
        let (mut w, mut h) = (s.w, s.h);
        match r.mode {
            Mode::Slitscan => {
                let len = fitted.as_ref().map_or((n as usize).saturating_mul(size), |f| f.len).saturating_mul(r.repeat as usize);
                *(if r.axis == Axis::Row { &mut h } else { &mut w }) = len;
                if turned {
                    std::mem::swap(&mut w, &mut h);
                }
            }
            Mode::Average => {
                if n > 65535 {
                    bail!("{n} frames to merge, at most 65535: keep one frame out of {}", n.div_ceil(65535) * r.step);
                }
                if r.blur == 0 || r.blur as usize > s.w.min(s.h) {
                    bail!("the blur must be between 1 and {}", s.w.min(s.h));
                }
            }
            Mode::Frames => {}
        }
        if let Some(p) = r.planet {
            if !p.rotate.is_finite() || p.size.is_some_and(|s| !(16..=20000).contains(&s)) {
                bail!("the planet size must be between 16 and 20000 px");
            }
        }
        Ok(Plan { start: r.start, step: r.step, n, size, across, p0, p1, w, h, turned, fitted })
    }

    /// Limits that matter for a real render, not for a preview.
    /// Bytes held while the frames are read, then needed on top of that to finish the image.
    fn memory(&self, r: &Recipe, s: &Source) -> Result<(u64, u64)> {
        if r.ext == StillExt::Jpg && self.w.max(self.h) > 65535 {
            bail!("the image would be {}x{}: JPEG stops at 65535 px, use PNG or TIFF", self.w, self.h);
        }
        let sample = (s.ch * if s.deep { 2 } else { 1 }) as u64;
        let image = (self.w as u64).saturating_mul(self.h as u64).saturating_mul(sample);
        let values = (s.w * s.h * s.ch) as u64;
        let (held, finish) = match (r.mode, r.merge) {
            // Turning or repeating, and encoding.
            (Mode::Slitscan, _) => (image, image.saturating_mul(2)),
            (Mode::Average, Merge::Median) => (values * std::mem::size_of::<Med>() as u64, image * 2),
            _ => (values * 8, image * 2),
        };
        let planet = r.planet.as_ref().filter(|_| r.mode != Mode::Frames).map_or(0, |p| planet_bytes(self.w, self.h, sample, p));
        Ok((held, finish.saturating_add(planet)))
    }

    pub fn end(&self) -> u64 {
        self.start + (self.n - 1) * self.step
    }

    /// First pixel of the slit for the `i`-th slice of the image.
    pub fn slit(&self, i: u64) -> usize {
        let pos = if self.n > 1 { self.p0 + (self.p1 - self.p0) * (i as f64 / (self.n - 1) as f64) } else { self.p0 };
        // The slit stays inside the frame.
        (pos as usize).saturating_sub(self.size / 2).min(self.across - self.size)
    }

    /// Length of the image along time, for one repetition.
    pub fn length(&self) -> usize {
        self.fitted.as_ref().map_or(self.n as usize * self.size, |f| f.len)
    }

    /// Pixels taken per frame, on average.
    pub fn mean_size(&self) -> f64 {
        self.length() as f64 / self.n as f64
    }

    /// Frame used (in time order) and pixel across the slit behind a line of the image.
    pub fn locate(&self, line: usize, reverse: bool) -> (u64, usize) {
        if let Some(f) = &self.fitted {
            let (k, x) = f.line(line, reverse);
            return (k as u64, x.round().clamp(0.0, (self.across - 1) as f64) as usize);
        }
        let slice = (line / self.size) as u64;
        (if reverse { self.n - 1 - slice } else { slice }, self.slit(slice) + line % self.size)
    }

    fn rect(&self, r: &Recipe, s: &Source) -> Rect {
        if r.mode != Mode::Slitscan {
            return s.full();
        }
        let (at, len) = if let Some(f) = &self.fitted {
            let reach = f.widest + 2.0;
            let (a, b) = ((f.centre - reach).max(0.0) as usize, ((f.centre + reach) as usize).min(self.across - 1));
            (a, b - a + 1)
        } else {
            let (a, b) = (self.slit(0), self.slit(self.n - 1));
            (a.min(b), a.max(b) - a.min(b) + self.size)
        };
        match r.axis {
            Axis::Row => Rect { y: at, h: len, ..s.full() },
            Axis::Col => Rect { x: at, w: len, ..s.full() },
        }
    }
}

/// Refuses what would exhaust the memory: the system would then kill slitcam, capture included.
fn fits(need: u64, available: Option<u64>) -> Result<()> {
    if available.is_some_and(|m| need > m / 10 * 8) {
        bail!("this needs about {:.1} GB of memory, more than what is free: use fewer frames, a thinner slit, a smaller planet, or render fewer recipes together", need as f64 / 1e9);
    }
    Ok(())
}

pub fn available_memory() -> Option<u64> {
    let t = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb = t.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?.trim().trim_end_matches(" kB").parse::<u64>().ok()?;
    Some(kb * 1024)
}

#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    /// Frames that could not be read (left black in a slitscan)
    pub missing: AtomicU64,
}

/// Exact median in bounded memory: each pass over the source settles 4 bits per value.
#[derive(Clone, Default)]
struct Med {
    /// Histogram, or [max of the lower half, min of the upper half] once split.
    h: [u16; 16],
    /// Bits known so far, or the result
    a: u16,
    b: u16,
    below: u16,
    /// 0 = searching, 1 = the two middle values are in different bins, 2 = done
    state: u8,
}

impl Med {
    #[inline]
    fn add(&mut self, v: u32, shift: u32) {
        match self.state {
            0 if v >> (shift + 4) == self.a as u32 => self.h[(v >> shift & 15) as usize] += 1,
            1 => {
                let bin = v >> (shift + 4);
                if bin == self.a as u32 {
                    self.h[0] = self.h[0].max(v as u16);
                } else if bin == self.b as u32 {
                    self.h[1] = self.h[1].min(v as u16);
                }
            }
            _ => {}
        }
    }

    fn settle(&mut self, count: u32, last: bool) {
        let mean = |a: u16, b: u16| ((a as u32 + b as u32) / 2) as u16;
        match self.state {
            0 => {
                let find = |rank: u32| {
                    let mut cum = self.below as u32;
                    for (i, c) in self.h.iter().enumerate() {
                        if cum + *c as u32 > rank {
                            return (i as u16, cum as u16);
                        }
                        cum += *c as u32;
                    }
                    (15, cum as u16)
                };
                let ((a, below), (b, _)) = (find((count - 1) / 2), find(count / 2));
                let (pa, pb) = (self.a << 4 | a, self.a << 4 | b);
                self.h = [0; 16];
                (self.a, self.b, self.below) = (pa, pb, below);
                if last {
                    self.a = mean(pa, pb);
                    self.state = 2;
                } else if a != b {
                    self.state = 1;
                    self.h[1] = u16::MAX;
                }
            }
            1 => {
                self.a = mean(self.h[0], self.h[1]);
                self.state = 2;
            }
            _ => {}
        }
    }
}

enum Work<T> {
    Slit(Vec<T>),
    Mean(Vec<u32>),
    Extreme(Vec<T>),
    Median(Vec<Med>),
    Frames(PathBuf),
}

struct Job<T> {
    recipe: Recipe,
    plan: Plan,
    name: String,
    work: Work<T>,
    count: u32,
    missing: u64,
}

const BLOCK: usize = 768;

impl<T: Sample> Job<T> {
    fn passes(&self) -> u32 {
        if matches!(self.work, Work::Median(_)) { T::BITS / 4 } else { 1 }
    }

    fn wants(&self, i: u64) -> bool {
        i >= self.plan.start && i <= self.plan.end() && (i - self.plan.start) % self.plan.step == 0
    }

    fn add(&mut self, batch: &[(u64, Option<Img>)], r: Rect, s: &Source, pass: u32) -> Result<()> {
        let mine: Vec<&(u64, Option<Img>)> = batch.iter().filter(|e| self.wants(e.0)).collect();
        if pass == 0 {
            let ok = mine.iter().filter(|e| e.1.is_some()).count();
            self.count += ok as u32;
            self.missing += (mine.len() - ok) as u64;
        }
        let (p, ch) = (&self.plan, s.ch);
        let blurred: Vec<Vec<T>>;
        let mut images: Vec<&[T]> = vec![];
        if self.recipe.mode == Mode::Average {
            images = mine.iter().filter_map(|e| e.1.as_ref()).map(|i| T::of(&i.px)).collect();
            if self.recipe.blur > 1 {
                blurred = images.par_iter().map(|v| blur(v, s.w, s.h, ch, self.recipe.blur as usize)).collect();
                images = blurred.iter().map(|v| &v[..]).collect();
            }
        }
        match &mut self.work {
            Work::Slit(out) if p.fitted.is_some() => {
                let f = p.fitted.as_ref().unwrap();
                let by_frame: HashMap<usize, &[T]> = mine.iter().filter_map(|(i, img)| Some((((i - p.start) / p.step) as usize, T::of(&img.as_ref()?.px)))).collect();
                let row = self.recipe.axis == Axis::Row;
                let (from, size) = if row { (r.y, r.h) } else { (r.x, r.w) };
                // Lines of the image served by this batch: (line, frame, pixel, fraction)
                let lines: Vec<(usize, &[T], usize, f32)> = (0..f.len).filter_map(|u| {
                    let (k, x) = f.line(u, self.recipe.reverse);
                    let v = by_frame.get(&k)?;
                    let x = (x - from as f64).clamp(0.0, (size - 1) as f64);
                    let i = (x as usize).min(size.saturating_sub(2));
                    Some((u, *v, i, (x - i as f64) as f32))
                }).collect();
                let mix = |a: T, b: T, t: f32| -> T {
                    let (a, b): (u32, u32) = (a.into(), b.into());
                    T::from32((a as f32 + (b as f32 - a as f32) * t + 0.5) as u32)
                };
                if row {
                    let line = r.w * ch;
                    for (u, v, i, t) in &lines {
                        let (a, b) = (&v[i * line..][..line], &v[(i + 1).min(size - 1) * line..][..line]);
                        out[u * line..(u + 1) * line].iter_mut().zip(a.iter().zip(b)).for_each(|(o, (a, b))| *o = mix(*a, *b, *t));
                    }
                } else {
                    out.par_chunks_mut(f.len * ch).enumerate().for_each(|(y, o)| {
                        for (u, v, i, t) in &lines {
                            let (a, b) = ((y * r.w + i) * ch, (y * r.w + (i + 1).min(size - 1)) * ch);
                            for c in 0..ch {
                                o[u * ch + c] = mix(v[a + c], v[b + c], *t);
                            }
                        }
                    });
                }
            }
            Work::Slit(out) => {
                let slices: Vec<(usize, usize, &[T])> = mine.iter().filter_map(|(i, img)| {
                    let k = (i - p.start) / p.step;
                    let k = if self.recipe.reverse { p.n - 1 - k } else { k };
                    Some((k as usize, p.slit(k), T::of(&img.as_ref()?.px)))
                }).collect();
                match self.recipe.axis {
                    Axis::Col => {
                        let (line, sz) = (p.n as usize * p.size * ch, p.size * ch);
                        out.par_chunks_mut(line).enumerate().for_each(|(y, o)| {
                            for (k, at, v) in &slices {
                                let from = (y * r.w + at - r.x) * ch;
                                o[k * sz..(k + 1) * sz].copy_from_slice(&v[from..from + sz]);
                            }
                        });
                    }
                    Axis::Row => {
                        let line = r.w * ch;
                        for (k, at, v) in &slices {
                            let from = (at - r.y) * line;
                            out[k * p.size * line..(k + 1) * p.size * line].copy_from_slice(&v[from..from + p.size * line]);
                        }
                    }
                }
            }
            Work::Mean(sum) => sum.par_chunks_mut(BLOCK).enumerate().for_each(|(b, o)| {
                for v in &images {
                    for (o, x) in o.iter_mut().zip(&v[b * BLOCK..]) {
                        *o += (*x).into();
                    }
                }
            }),
            Work::Extreme(best) => {
                let max = self.recipe.merge == Merge::Max;
                best.par_chunks_mut(BLOCK).enumerate().for_each(|(b, o)| {
                    for v in &images {
                        for (o, x) in o.iter_mut().zip(&v[b * BLOCK..]) {
                            *o = if max { (*o).max(*x) } else { (*o).min(*x) };
                        }
                    }
                })
            }
            Work::Median(m) => {
                let shift = T::BITS - 4 * (pass + 1);
                m.par_chunks_mut(BLOCK).enumerate().for_each(|(b, o)| {
                    for v in &images {
                        for (o, x) in o.iter_mut().zip(&v[b * BLOCK..]) {
                            o.add((*x).into(), shift);
                        }
                    }
                })
            }
            Work::Frames(dir) => {
                let ext = ext_name(self.recipe.ext);
                mine.par_iter().filter_map(|(i, img)| Some((i, img.as_ref()?))).try_for_each(|(i, img)| {
                    let copy = Img { w: img.w, h: img.h, ch, px: T::px(T::of(&img.px).to_vec()) };
                    write_image(&dir.join(format!("frame_{i:09}.{ext}")), copy, self.recipe.quality)
                })?;
                if free_bytes(dir).is_some_and(|f| f < 500_000_000) {
                    bail!("disk almost full: export stopped");
                }
            }
        }
        Ok(())
    }

    fn end_pass(&mut self, pass: u32) {
        if let Work::Median(m) = &mut self.work {
            let (count, last) = (self.count, pass + 1 == T::BITS / 4);
            if count > 0 {
                m.par_iter_mut().for_each(|m| m.settle(count, last));
            }
        }
    }

    /// The image, or None for a frame export.
    fn image(work: Work<T>, count: u32, r: &Recipe, p: &Plan, s: &Source) -> Option<Img> {
        let full = |v: Vec<T>| Img { w: s.w, h: s.h, ch: s.ch, px: T::px(v) };
        Some(match work {
            Work::Slit(v) => {
                let times = r.repeat as usize;
                let len = p.length();
                let v = match (times, r.axis) {
                    (1, _) => v,
                    (_, Axis::Row) => v.repeat(times),
                    (_, Axis::Col) => v.chunks(len * s.ch).flat_map(|l| l.repeat(times)).collect(),
                };
                let (w, h) = if r.axis == Axis::Row { (s.w, len * times) } else { (len * times, s.h) };
                let i = Img { w, h, ch: s.ch, px: T::px(v) };
                if p.turned { i.transposed() } else { i }
            }
            Work::Mean(v) => full(v.into_par_iter().map(|x| T::from32(((x as u64 + count as u64 / 2) / count as u64) as u32)).collect()),
            Work::Extreme(v) => full(v),
            Work::Median(m) => full(m.into_par_iter().map(|m| T::from32(m.a as u32)).collect()),
            Work::Frames(_) => return None,
        })
    }
}

fn ext_name(e: StillExt) -> &'static str {
    match e {
        StillExt::Png => "png",
        StillExt::Tiff => "tiff",
        StillExt::Jpg => "jpg",
    }
}

/// Description of a result, in its directory: the source, the frames used and the recipe.
pub const RECIPE_FILE: &str = "recipe.json";

/// Everything needed to know where an image comes from, and to compute it again.
fn provenance(s: &Source, r: &Recipe, p: &Plan) -> serde_json::Value {
    let modified = std::fs::metadata(&s.path).and_then(|m| m.modified()).ok().map(|t| chrono::DateTime::<chrono::Local>::from(t).to_rfc3339());
    let dir = if s.path.is_dir() { Some(&*s.path) } else { s.path.parent() };
    // What slitcam recorded with the capture: camera, exposure, gain...
    let capture = dir.and_then(|d| std::fs::read(d.join(crate::record::CAPTURE_FILE)).ok()).and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    serde_json::json!({
        "slitcam": env!("CARGO_PKG_VERSION"),
        "created": chrono::Local::now().to_rfc3339(),
        "source": { "path": s.path, "kind": s.kind(), "width": s.w, "height": s.h, "frames": s.count, "fps": s.fps, "modified": modified, "capture": capture },
        "used": { "first": p.start, "last": p.end(), "one_out_of": p.step, "count": p.n, "files": s.file_names(p.start, p.end(), p.step) },
        "recipe": r,
    })
}

/// Computes all recipes while reading the source once (more for a median). Returns the files.
pub fn render(s: &Source, recipes: &[(String, Recipe)], out: &Path, progress: &Progress, stop: &AtomicBool) -> Result<Vec<PathBuf>> {
    // Not inside the pool: this thread waits for the reader, which needs the pool.
    if s.deep { render_as::<u16>(s, recipes, out, progress, stop) } else { render_as::<u8>(s, recipes, out, progress, stop) }
}

/// Measures the speed for the recipes that need it and do not have it yet.
fn measured(s: &Source, recipes: &[(String, Recipe)], stop: &AtomicBool) -> Result<Vec<(String, Recipe)>> {
    let mut all = recipes.to_vec();
    let mut proxy: Option<Proxy> = None;
    let needs = |r: &Recipe| r.mode == Mode::Slitscan && r.fit != Fit::Off && r.curve.is_empty();
    // One read covers them all.
    let plans = all.iter().filter(|r| needs(&r.1)).map(|r| Plan::new(&Recipe { fit: Fit::Off, ..r.1.clone() }, s)).collect::<Result<Vec<_>>>()?;
    let first = plans.iter().map(|p| p.start).min().unwrap_or(0);
    let last = plans.iter().map(|p| p.end()).max().unwrap_or(0);
    for (_, r) in all.iter_mut().filter(|r| needs(&r.1)) {
        if proxy.is_none() {
            let x = Proxy::new(s, Proxy::budget());
            x.load(s, first, last, stop, || {})?;
            proxy = Some(x);
        }
        let end = r.end.unwrap_or(u64::MAX).min(s.count - 1).min(last);
        r.curve = motion::measure(s, proxy.as_ref().unwrap(), r.axis, r.pos, r.start, end)?.curve;
    }
    Ok(all)
}

fn render_as<T: Sample>(s: &Source, recipes: &[(String, Recipe)], out: &Path, progress: &Progress, stop: &AtomicBool) -> Result<Vec<PathBuf>> {
    if recipes.is_empty() {
        bail!("no recipe");
    }
    let recipes = &measured(s, recipes, stop)?[..];
    let plans = recipes.iter().map(|(name, r)| {
        let p = Plan::new(r, s).and_then(|p| Ok((p.memory(r, s)?, p)));
        p.with_context(|| if name.is_empty() { "recipe".into() } else { format!("recipe \"{name}\"") })
    }).collect::<Result<Vec<_>>>()?;
    // All the recipes are held together, then finished one by one.
    let held = plans.iter().fold(0u64, |t, p| t.saturating_add(p.0.0));
    let finish = plans.iter().map(|p| p.0.1).max().unwrap_or(0);
    fits(held.saturating_add(finish), available_memory())?;
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    if free_bytes(out).is_some_and(|f| f < 500_000_000) {
        bail!("disk almost full ({})", out.display());
    }
    let values = s.w * s.h * s.ch;
    let mut jobs: Vec<Job<T>> = vec![];
    for ((name, r), plan) in recipes.iter().zip(plans.into_iter().map(|p| p.1)) {
        let work = match (r.mode, r.merge) {
            (Mode::Slitscan, _) => Work::Slit(vec![T::default(); plan.length() * if r.axis == Axis::Row { s.w } else { s.h } * s.ch]),
            (Mode::Average, Merge::Mean) => Work::Mean(vec![0; values]),
            (Mode::Average, Merge::Min) => Work::Extreme(vec![T::from32((1 << T::BITS) - 1); values]),
            (Mode::Average, Merge::Max) => Work::Extreme(vec![T::default(); values]),
            (Mode::Average, Merge::Median) => Work::Median(vec![Med::default(); values]),
            (Mode::Frames, _) => {
                Work::Frames(unique_dir(out, name)?.0)
            }
        };
        jobs.push(Job { recipe: r.clone(), plan, name: name.clone(), work, count: 0, missing: 0 });
    }

    let r = compute(s, jobs, out, progress, stop);
    r.map_err(|(e, unfinished)| {
        // Half-exported folders, created above for this render only.
        unfinished.iter().for_each(|d| drop(std::fs::remove_dir_all(d)));
        e
    })
}

fn compute<T: Sample>(s: &Source, mut jobs: Vec<Job<T>>, out: &Path, progress: &Progress, stop: &AtomicBool) -> std::result::Result<Vec<PathBuf>, (anyhow::Error, Vec<PathBuf>)> {
    let folders = jobs.iter().filter_map(|j| if let Work::Frames(d) = &j.work { Some(d.clone()) } else { None }).collect();
    read_all(s, &mut jobs, progress, stop).and_then(|_| save_all(s, jobs, out, progress)).map_err(|e| (e, folders))
}

fn read_all<T: Sample>(s: &Source, jobs: &mut [Job<T>], progress: &Progress, stop: &AtomicBool) -> Result<()> {
    let passes = jobs.iter().map(|j| j.passes()).max().unwrap();
    let reads: Vec<ReadPlan> = (0..passes).map(|k| shared_plan(jobs.iter().filter(|j| k < j.passes()).map(|j| (&j.recipe, &j.plan)), s)).collect();
    progress.total.store(reads.iter().map(|r| (r.end - r.start) / r.step + 1).sum(), Relaxed);
    for (k, plan) in reads.iter().enumerate() {
        let k = k as u32;
        s.read(plan, stop, |batch| {
            // The reader delivers from its own thread; the work goes back to the pool.
            for j in jobs.iter_mut().filter(|j| k < j.passes()) {
                pool().install(|| j.add(&batch, plan.rect, s, k))?;
            }
            progress.done.fetch_add(batch.len() as u64, Relaxed);
            Ok(())
        })?;
        jobs.iter_mut().filter(|j| k < j.passes()).for_each(|j| pool().install(|| j.end_pass(k)));
    }

    if jobs.iter().any(|j| j.count == 0) {
        bail!("no readable frame in this range");
    }
    Ok(())
}

/// Each result gets its own directory: image, planet and recipe.json.
fn save_all<T: Sample>(s: &Source, jobs: Vec<Job<T>>, out: &Path, progress: &Progress) -> Result<Vec<PathBuf>> {
    let mut files = vec![];
    for j in jobs {
        let Job { recipe, plan, name, work, count, missing } = j;
        progress.missing.fetch_max(missing, Relaxed);
        let mut mine = vec![];
        let ext = ext_name(recipe.ext);
        let (dir, base) = match &work {
            Work::Frames(d) => (d.clone(), d.file_name().unwrap().to_string_lossy().into_owned()),
            _ => unique_dir(out, &name)?,
        };
        if let Some(img) = pool().install(|| Job::image(work, count, &recipe, &plan, s)) {
            if let Some(p) = &recipe.planet {
                let path = dir.join(format!("{base}_planet.{ext}"));
                write_image(&path, pool().install(|| planet(&img, p, None)), recipe.quality)?;
                mine.push(path);
            }
            let path = dir.join(format!("{base}.{ext}"));
            write_image(&path, img, recipe.quality)?;
            mine.insert(0, path);
        }
        let names: Vec<String> = mine.iter().filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned())).collect();
        let mut j = provenance(s, &recipe, &plan);
        j["id"] = base.into();
        j["files"] = names.into();
        j["size"] = serde_json::json!([plan.w, plan.h]);
        j["unreadable_frames"] = missing.into();
        std::fs::write(dir.join(RECIPE_FILE), serde_json::to_vec_pretty(&j)?).context("writing recipe.json")?;
        if mine.is_empty() {
            mine.push(dir); // frame export
        }
        files.extend(mine);
    }
    Ok(files)
}

/// The smallest read that serves every recipe.
fn shared_plan<'a>(items: impl Iterator<Item = (&'a Recipe, &'a Plan)>, s: &Source) -> ReadPlan {
    fn gcd(a: u64, b: u64) -> u64 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    items.map(|(r, p)| ReadPlan { start: p.start, end: p.end(), step: p.step, rect: p.rect(r, s), reduce: None })
        .reduce(|a, b| {
            let (x, y) = (a.rect.x.min(b.rect.x), a.rect.y.min(b.rect.y));
            let (x1, y1) = ((a.rect.x + a.rect.w).max(b.rect.x + b.rect.w), (a.rect.y + a.rect.h).max(b.rect.y + b.rect.h));
            ReadPlan {
                start: a.start.min(b.start),
                end: a.end.max(b.end),
                step: gcd(gcd(a.step, b.step), a.start.abs_diff(b.start)),
                rect: Rect { x, y, w: x1 - x, h: y1 - y },
                reduce: None,
            }
        })
        .unwrap()
}

/// Box blur; borders are mirrored.
pub fn blur<T: Sample>(v: &[T], w: usize, h: usize, ch: usize, k: usize) -> Vec<T> {
    let mirror = |i: i64, n: usize| -> usize {
        let n = n as i64;
        if n == 1 {
            return 0;
        }
        let i = i.rem_euclid(2 * (n - 1));
        (if i < n { i } else { 2 * (n - 1) - i }) as usize
    };
    let half = (k / 2) as i64;
    let mut lines = vec![0u32; w * h * ch];
    for (src, dst) in v.chunks_exact(w * ch).zip(lines.chunks_exact_mut(w * ch)) {
        for c in 0..ch {
            let at = |x: i64| -> u32 { src[mirror(x, w) * ch + c].into() };
            let mut sum: u32 = (0..k as i64).map(|i| at(i - half)).sum();
            for x in 0..w as i64 {
                dst[x as usize * ch + c] = sum;
                sum = sum + at(x - half + k as i64) - at(x - half);
            }
        }
    }
    let row = |y: i64| &lines[mirror(y, h) * w * ch..][..w * ch];
    let mut sum = vec![0u64; w * ch];
    for y in 0..k as i64 {
        sum.iter_mut().zip(row(y - half)).for_each(|(s, x)| *s += *x as u64);
    }
    let area = (k * k) as u64;
    let mut out = Vec::with_capacity(v.len());
    for y in 0..h as i64 {
        out.extend(sum.iter().map(|s| T::from32(((s + area / 2) / area) as u32)));
        for ((s, add), sub) in sum.iter_mut().zip(row(y - half + k as i64)).zip(row(y - half)) {
            *s = *s + *add as u64 - *sub as u64;
        }
    }
    out
}

pub fn planet_size(w: usize, h: usize, p: &Planet) -> usize {
    p.size.map_or(w.min(h * 2), |s| s as usize).clamp(16, 20000)
}

/// Polar projection, bilinear. `force` overrides the size (preview).
/// Memory for a projection: the image and its encoding.
fn planet_bytes(w: usize, h: usize, sample: u64, p: &Planet) -> u64 {
    let side = planet_size(w, h, p) as u64;
    side * side * sample * 2
}

pub fn planet(img: &Img, p: &Planet, force: Option<usize>) -> Img {
    fn go<T: Sample>(v: &[T], img: &Img, p: &Planet, size: usize) -> Vec<T> {
        let (w, h, ch) = (img.w, img.h, img.ch);
        let radius = size as f64 / 2.0;
        let turn = p.rotate.to_radians();
        let mut out = vec![T::default(); size * size * ch];
        out.par_chunks_mut(size * ch).enumerate().for_each(|(oy, line)| {
            for (ox, o) in line.chunks_exact_mut(ch).enumerate() {
                let (x, y) = (ox as f64 - radius, oy as f64 - radius);
                let d = (x * x + y * y).sqrt();
                if d > radius {
                    continue;
                }
                let angle = (y.atan2(x) + turn).rem_euclid(std::f64::consts::TAU);
                let sx = angle / std::f64::consts::TAU * w as f64;
                let r = d / radius;
                let sy = (if p.tunnel { r } else { 1.0 - r }) * (h - 1) as f64;
                let (x0, y0) = (sx as usize % w, sy as usize);
                let (x1, y1) = ((x0 + 1) % w, (y0 + 1).min(h - 1));
                let (fx, fy) = (sx.fract(), sy.fract());
                for (c, o) in o.iter_mut().enumerate() {
                    let g = |x: usize, y: usize| -> f64 {
                        let s: u32 = v[(y * w + x) * ch + c].into();
                        s as f64
                    };
                    let top = g(x0, y0) * (1.0 - fx) + g(x1, y0) * fx;
                    let bottom = g(x0, y1) * (1.0 - fx) + g(x1, y1) * fx;
                    *o = T::from32((top * (1.0 - fy) + bottom * fy).round() as u32);
                }
            }
        });
        out
    }
    let size = force.unwrap_or_else(|| planet_size(img.w, img.h, p));
    let px = match &img.px {
        Px::U8(v) => Px::U8(go(v, img, p, size)),
        Px::U16(v) => Px::U16(go(v, img, p, size)),
    };
    Img { w: size, h: size, ch: img.ch, px }
}

/// Projects an existing image file. Returns the new file.
pub fn planet_file(input: &Path, p: &Planet, out: &Path, ext: StillExt, quality: u8) -> Result<PathBuf> {
    if !p.rotate.is_finite() || p.size.is_some_and(|s| !(16..=20000).contains(&s)) {
        bail!("the planet size must be between 16 and 20000 px");
    }
    let i = crate::source::load_image(input)?;
    let (ch, deep) = crate::source::layout_of(&i);
    let img = crate::source::to_img(i, ch, deep);
    fits(planet_bytes(img.w, img.h, (ch * if deep { 2 } else { 1 }) as u64, p), available_memory())?;
    let stem = input.file_stem().ok_or_else(|| anyhow!("no file name"))?.to_string_lossy();
    let (dir, base) = unique_dir(out, &format!("{}_planet", short_name(&stem)))?;
    let path = dir.join(format!("{base}.{}", ext_name(ext)));
    write_image(&path, pool().install(|| planet(&img, p, None)), quality)?;
    let j = serde_json::json!({ "slitcam": env!("CARGO_PKG_VERSION"), "created": chrono::Local::now().to_rfc3339(),
        "id": base, "source": { "path": input, "width": img.w, "height": img.h }, "planet": p, "files": [path.file_name().unwrap().to_string_lossy()] });
    std::fs::write(dir.join(RECIPE_FILE), serde_json::to_vec_pretty(&j)?)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 12;
    const H: usize = 8;

    /// 9 images whose pixels say which frame, column and row they come from; one is broken.
    fn folder(name: &str, broken: Option<usize>) -> PathBuf {
        let d = std::env::temp_dir().join(format!("slitcam-studio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for i in 0..9 {
            let v = (0..W * H).flat_map(|p| [value(i), (p % W) as u8, (p / W) as u8]).collect();
            // No leading zeros: relies on the natural order (img_10 after img_9).
            let f = d.join(format!("img_{}.png", i + 5));
            write_image(&f, Img { w: W, h: H, ch: 3, px: Px::U8(v) }, 90).unwrap();
            if broken == Some(i) {
                std::fs::write(&f, b"not an image").unwrap();
            }
        }
        d
    }
    fn value(i: usize) -> u8 {
        (i * 37 % 100) as u8 + 1
    }

    fn run(d: &Path, r: Recipe) -> (Img, u64) {
        let s = Source::open(d).unwrap();
        let p = Progress::default();
        let f = render(&s, &[("t".into(), r)], &d.join("out"), &p, &AtomicBool::new(false)).unwrap();
        let i = crate::source::to_img(crate::source::load_image(&f[0]).unwrap(), 3, false);
        (i, p.missing.load(Relaxed))
    }
    fn at(i: &Img, x: usize, y: usize) -> [u8; 3] {
        u8::of(&i.px)[(y * i.w + x) * 3..][..3].try_into().unwrap()
    }

    /// Taking 2 pixels of a thicker scan and one frame out of 3.
    #[test]
    fn subset_of_frames_and_pixels() {
        let d = folder("subset", None);
        let base = Recipe { start: 1, step: 3, size: 2, pos: Some(5), ..Default::default() };
        let (i, _) = run(&d, base.clone());
        assert_eq!((i.w, i.h), (6, H));
        for (k, f) in [1, 4, 7].into_iter().enumerate() {
            assert_eq!([at(&i, k * 2, 3), at(&i, k * 2 + 1, 3)], [[value(f), 4, 3], [value(f), 5, 3]]);
        }
        let (i, _) = run(&d, Recipe { axis: Axis::Row, reverse: true, repeat: 2, ..base.clone() });
        assert_eq!((i.w, i.h), (W, 12));
        assert_eq!([at(&i, 9, 0), at(&i, 9, 1), at(&i, 9, 6)], [[value(7), 9, 4], [value(7), 9, 5], [value(7), 9, 4]]);
        // Time across the natural direction: same pixels, transposed.
        let (t, _) = run(&d, Recipe { time: Time::Y, ..base });
        assert_eq!((t.w, t.h, at(&t, 3, 2)), (H, 6, [value(4), 4, 3]));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn result_directory_says_where_it_comes_from() {
        let d = folder("origin", None);
        let s = Source::open(&d).unwrap();
        let r = Recipe { start: 5, step: 2, planet: Some(Default::default()), ..Default::default() };
        let frames = Recipe { mode: Mode::Frames, ..r.clone() };
        let out = d.join("out");
        let f = render(&s, &[("a".into(), r.clone()), ("a".into(), frames)], &out, &Default::default(), &AtomicBool::new(false)).unwrap();
        let dir = f[0].parent().unwrap();
        assert_eq!((f.len(), std::fs::read_dir(&out).unwrap().count(), std::fs::read_dir(dir).unwrap().count()), (3, 2, 3));
        let j: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join(RECIPE_FILE)).unwrap()).unwrap();
        assert_eq!(serde_json::from_value::<Recipe>(j["recipe"].clone()).unwrap(), r);
        assert_eq!(j["used"], serde_json::json!({ "first": 5, "last": 7, "one_out_of": 2, "count": 2, "files": ["img_10.png", "img_12.png"] }));
        assert_eq!(j["source"]["path"], d.to_str().unwrap());
        // A failed export leaves nothing behind.
        let bad = render(&s, &[("b".into(), Recipe { mode: Mode::Frames, ..Default::default() })], &out, &Default::default(), &AtomicBool::new(true));
        assert!(bad.is_err() && std::fs::read_dir(&out).unwrap().count() == 2);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn moving_slit_and_unreadable_frame() {
        let d = folder("moving", Some(4));
        let (i, missing) = run(&d, Recipe { pos: Some(0), pos_end: Some(8), ..Default::default() });
        for f in 0..9 {
            assert_eq!(at(&i, f, 1), if f == 4 { [0; 3] } else { [value(f), f as u8, 1] });
        }
        assert_eq!(missing, 1);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn merges_match_a_plain_computation() {
        let d = folder("merge", None);
        for end in [7, 8] {
            let mut v: Vec<u32> = (0..=end).map(|i| value(i) as u32).collect();
            v.sort();
            let n = v.len();
            let expect = [
                (Merge::Min, v[0]), (Merge::Max, v[n - 1]), (Merge::Median, (v[(n - 1) / 2] + v[n / 2]) / 2),
                (Merge::Mean, (v.iter().sum::<u32>() + n as u32 / 2) / n as u32),
            ];
            for (merge, e) in expect {
                let (i, _) = run(&d, Recipe { mode: Mode::Average, merge, end: Some(end as u64), ..Default::default() });
                assert_eq!(at(&i, 7, 2), [e as u8, 7, 2], "{merge:?} of {n}");
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    /// The bounded-memory median against sorting, over the full 16-bit range.
    #[test]
    fn median_16_bits() {
        let mut x = 12345u32;
        for n in 1..60u32 {
            let mut v: Vec<u32> = (0..n).map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                // Few distinct values half of the time, to get ties and wide gaps.
                if n % 2 == 0 { x >> 16 } else { (x >> 30) * 20000 }
            }).collect();
            let mut m = Med::default();
            for pass in 0..4 {
                v.iter().for_each(|v| m.add(*v, 16 - 4 * (pass + 1)));
                m.settle(n, pass == 3);
            }
            v.sort();
            assert_eq!(m.a as u32, (v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2);
        }
    }

    #[test]
    fn several_recipes_in_one_read() {
        let d = folder("several", None);
        let s = Source::open(&d).unwrap();
        let a = Recipe { start: 0, step: 4, pos: Some(1), ..Default::default() };
        let b = Recipe { start: 2, step: 2, end: Some(6), pos: Some(10), axis: Axis::Col, ..Default::default() };
        let (pa, pb) = (Plan::new(&a, &s).unwrap(), Plan::new(&b, &s).unwrap());
        let r = shared_plan([(&a, &pa), (&b, &pb)].into_iter(), &s);
        assert_eq!((r.start, r.end, r.step, r.rect.x, r.rect.w), (0, 8, 2, 1, 10));
        let f = render(&s, &[("a".into(), a), ("b".into(), b)], &d.join("out"), &Default::default(), &AtomicBool::new(false)).unwrap();
        let i = crate::source::to_img(crate::source::load_image(&f[1]).unwrap(), 3, false);
        assert_eq!((i.w, at(&i, 0, 0), at(&i, 2, 0)), (3, [value(2), 10, 0], [value(6), 10, 0]));
        std::fs::remove_dir_all(d).unwrap();
    }

    fn noise(x: i64, y: i64) -> f64 {
        let cell = |x: i64, y: i64| {
            let h = (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)) as u64;
            ((h ^ (h >> 13)).wrapping_mul(1_274_126_177) >> 16 & 255) as f64
        };
        // Patches of 6 px: visible at the scale of the proxy
        cell(x.div_euclid(6), y.div_euclid(6))
    }
    fn subject(x: f64, y: i64) -> f64 {
        let (i, t) = (x.floor(), x - x.floor());
        noise(i as i64, y) * (1.0 - t) + noise(i as i64 + 1, y) * t
    }

    /// The subject must come out as it is, whatever its speed, direction and the frames kept.
    #[test]
    fn real_proportions() {
        let (w, h, n) = (160usize, 48usize, 90usize);
        for (axis, v0, accel, step, fit) in [
            (Axis::Col, -3.4, 0.0, 1, Fit::Steady), (Axis::Col, 2.7, 0.0, 2, Fit::Steady),
            (Axis::Col, -2.0, -0.03, 1, Fit::Follow), (Axis::Row, 3.3, 0.02, 1, Fit::Follow),
        ] {
            let d = std::env::temp_dir().join(format!("slitcam-fit-{}-{axis:?}{v0}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            let path = |t: f64| v0 * t + accel * t * t / 2.0;
            for t in 0..n {
                let v = (0..w * h).map(|p| {
                    let (x, y) = ((p % w) as i64, (p / w) as i64);
                    // The lower third is a still background.
                    if y * 3 > 2 * h as i64 { noise(x + 7777, y) as u8 } else { subject(x as f64 - path(t as f64), y) as u8 }
                }).collect();
                let i = Img { w, h, ch: 1, px: Px::U8(v) };
                write_image(&d.join(format!("{t}.png")), if axis == Axis::Row { i.transposed() } else { i }, 90).unwrap();
            }
            let (i, _) = run(&d, Recipe { axis, step, fit, ..Default::default() });
            let i = if axis == Axis::Row { i.transposed() } else { i };
            let expected = path(n as f64).abs();
            assert!((i.w as f64 / expected - 1.0).abs() < 0.03, "{axis:?} {v0}: {} px, expected {expected:.0}", i.w);
            // Compared with the subject itself, unmirrored; the error in length moves it by little.
            let left = if v0 < 0.0 { (w / 2) as f64 } else { (w / 2) as f64 - i.w as f64 };
            let err = (-8..=8).map(|o| {
                let at0 = left + o as f64;
                let (mut sum, mut m) = (0.0, 0.0);
                for y in 0..h / 2 {
                    for x in i.w / 4..i.w * 3 / 4 {
                        sum += (at(&i, x, y)[1] as f64 - subject(x as f64 + at0, y as i64)).abs();
                        m += 1.0;
                    }
                }
                sum / m
            }).fold(f64::MAX, f64::min);
            assert!(err < 25.0, "{axis:?} {v0}: mean error {err:.1}"); // unrelated noise gives 85
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    /// A subject that slows down, stops and leaves again is not stretched; its pattern repeats.
    #[test]
    fn stop_and_repeated_pattern() {
        let (w, h) = (240usize, 48usize);
        let d = std::env::temp_dir().join(format!("slitcam-stop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mut p = 0.0f64;
        for t in 0..400i32 {
            let v = (0..w * h).map(|i| subject(((i % w) as f64 + p).rem_euclid(90.0), (i / w) as i64) as u8).collect();
            write_image(&d.join(format!("{t}.png")), Img { w, h, ch: 1, px: Px::U8(v) }, 90).unwrap();
            // 3 px/frame, down to 0 at 100-120, still until 280, back to 3 at 300
            p += if t < 200 { 3.0 * ((120 - t) as f64 / 20.0).clamp(0.0, 1.0) } else { 3.0 * ((t - 280) as f64 / 20.0).clamp(0.0, 1.0) };
        }
        let (i, _) = run(&d, Recipe { fit: Fit::Follow, ..Default::default() });
        assert!((i.w as f64 / p - 1.0).abs() < 0.06, "{} px, expected {p:.0}", i.w);
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Memory is counted for all recipes together, planets included.
    #[test]
    fn memory_is_counted() {
        let d = folder("memory", None);
        let s = Source::open(&d).unwrap();
        let need = |r: &Recipe| Plan::new(r, &s).unwrap().memory(r, &s).unwrap();
        let one = Recipe { size: 2, ..Default::default() };
        assert_eq!(need(&one), ((9 * 2 * H * 3) as u64, (9 * 2 * H * 3 * 2) as u64));
        let planet = Recipe { planet: Some(Planet { size: Some(20000), rotate: 0.0, tunnel: false }), ..one.clone() };
        assert_eq!(need(&planet).1 - need(&one).1, 20000 * 20000 * 3 * 2);
        assert!(fits(81, Some(100)).is_err() && fits(80, Some(100)).is_ok() && fits(u64::MAX, None).is_ok());
        // Accepted alone, refused together, before anything is written
        let big = Recipe { repeat: 1000, size: 0, ..Default::default() };
        let (held, finish) = need(&big);
        let many = available_memory().unwrap() / held + 1;
        assert!(fits(held + finish, available_memory()).is_ok());
        if many <= 200_000 {
            let all = vec![("a".to_string(), big); many as usize];
            assert!(render(&s, &all, &d.join("none"), &Default::default(), &AtomicBool::new(false)).unwrap_err().to_string().contains("memory"));
            assert!(!d.join("none").exists());
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
