//! Frames and the preallocated pool they come from (no allocation in the steady state).
use crate::camera::{Bayer, Format};
use crossbeam_channel::{unbounded, Receiver, Sender};

#[derive(Clone, Copy, Debug)]
pub struct FrameMeta {
    pub seq: u64,
    /// Host arrival time, UTC, nanoseconds since the Unix epoch.
    pub unix_ns: i64,
    pub format: Format,
    /// None for mono data and for already-demosaiced data.
    pub bayer: Option<Bayer>,
    pub exposure_us: i64,
}

pub struct Frame {
    pub data: Vec<u8>,
    pub meta: FrameMeta,
    home: Option<Sender<Vec<u8>>>,
}

impl Frame {
    pub fn new(data: Vec<u8>, meta: FrameMeta, home: Option<Sender<Vec<u8>>>) -> Self {
        Frame { data, meta, home }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if let Some(h) = &self.home {
            let _ = h.send(std::mem::take(&mut self.data));
        }
    }
}

pub struct Pool {
    free: Receiver<Vec<u8>>,
    pub home: Sender<Vec<u8>>,
    frame_bytes: usize,
    allocated: usize,
    pub capacity: usize,
}

impl Pool {
    pub fn new(frame_bytes: usize, budget_mb: usize) -> Self {
        let (home, free) = unbounded();
        let capacity = (budget_mb * 1_000_000 / frame_bytes.max(1)).clamp(8, 200_000);
        Pool { free, home, frame_bytes, allocated: 0, capacity }
    }

    /// Recycled buffer, or a new one while the budget allows it.
    pub fn take(&mut self) -> Option<Vec<u8>> {
        if let Ok(b) = self.free.try_recv() {
            return Some(b);
        }
        if self.allocated >= self.capacity {
            return None;
        }
        self.allocated += 1;
        Some(vec![0; self.frame_bytes])
    }

    pub fn in_use(&self) -> usize {
        self.allocated - self.free.len()
    }
}
