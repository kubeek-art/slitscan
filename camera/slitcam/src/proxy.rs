//! Small copy of the frames of a source, kept in memory: previews and measurements never wait for
//! the disk.
use crate::image::{Img, Px};
use crate::source::{ReadPlan, Source};
use anyhow::Result;
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;

pub struct Proxy {
    pub w: usize,
    pub h: usize,
    pub sx: usize,
    pub sy: usize,
    /// One source frame out of `step` is kept
    pub step: u64,
    pub frames: Vec<OnceLock<Box<[u8]>>>,
}

impl Proxy {
    pub fn new(s: &Source, budget: u64) -> Proxy {
        let factors = |max_w: usize, max_h: usize| (s.w.div_ceil(max_w), s.h.div_ceil(max_h));
        let size = |(sx, sy): (usize, usize)| ((s.w / sx).max(1), (s.h / sy).max(1));
        let bytes = |f| {
            let (w, h) = size(f);
            (w * h * 3) as u64
        };
        // Sharp if it fits, coarser otherwise, then fewer frames.
        let options = [(960, 540), (640, 360), (480, 270), (320, 180)];
        let f = options.iter().map(|(w, h)| factors(*w, *h)).find(|f| bytes(*f) * s.count <= budget).unwrap_or(factors(320, 180));
        let step = (bytes(f) * s.count).div_ceil(budget).max(1);
        let (w, h) = size(f);
        Proxy { w, h, sx: f.0, sy: f.1, step, frames: (0..s.count.div_ceil(step)).map(|_| OnceLock::new()).collect() }
    }

    /// Memory a proxy may use now.
    pub fn budget() -> u64 {
        crate::studio::available_memory().map_or(500_000_000, |m| m / 6).clamp(100_000_000, 2_000_000_000)
    }

    /// Reads the frames from `start` to `end`. `tick` is called for each one.
    pub fn load(&self, s: &Source, start: u64, end: u64, stop: &AtomicBool, tick: impl Fn()) -> Result<()> {
        let start = start / self.step * self.step;
        let plan = ReadPlan { start, end, step: self.step, rect: s.full(), reduce: Some((self.sx, self.sy)) };
        s.read(&plan, stop, |batch| {
            for (i, img) in batch {
                if let Some(Img { px: Px::U8(v), .. }) = img {
                    let _ = self.frames[(i / self.step) as usize].set(v.into());
                }
                tick();
            }
            Ok(())
        })
    }

    pub fn frame(&self, i: u64) -> Option<&[u8]> {
        self.frames.get((i / self.step) as usize)?.get().map(|f| &f[..])
    }
}
