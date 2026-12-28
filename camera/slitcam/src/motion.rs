//! How fast the subject crosses the slit, to give a slitscan its real proportions.
//!
//! Around the slit, frame `i` is compared with frame `i + k` for every possible shift. Zones that
//! do not move (the background) are left out. `k` grows until the shift is large enough to be
//! precise, which gives the speed to a small fraction of a pixel per frame.
use crate::proxy::Proxy;
use crate::record::Axis;
use crate::source::{pool, Source};
use anyhow::{bail, Result};
use rayon::prelude::*;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Motion {
    /// Typical speed, in source pixels per source frame. Positive = to the right or downwards.
    pub speed: f64,
    /// Slowest and fastest, leaving out the 5 % extremes
    pub range: [f64; 2],
    /// [frame, speed], smoothed, to follow accelerations
    pub curve: Vec<[f64; 2]>,
    /// First and last frame where the subject is seen moving
    pub passage: [u64; 2],
    /// Share of the measurements that found a movement in this range
    pub found: f64,
    /// Angle between the movement and the perpendicular to the slit, in degrees
    pub tilt: f64,
}

/// Geometry in the proxy: `across` = direction of the movement.
struct View<'a> {
    x: &'a Proxy,
    row: bool,
    /// Centre of the comparison
    c: isize,
    /// Half-width of the comparison
    w: isize,
    /// Largest shift
    d: isize,
    along: usize,
}

/// Blocks along the slit, each judged as moving or not.
const BLOCKS: usize = 24;

struct Match {
    shift: f64,
    moving: [bool; BLOCKS],
}

impl View<'_> {
    #[inline]
    fn at(&self, f: &[u8], across: isize, along: usize) -> i32 {
        let i = if self.row { across as usize * self.x.w + along } else { along * self.x.w + across as usize };
        f[i * 3 + 1] as i32
    }

    /// Cost of shifting by (`d` across, `e` along) for the lines of one block. Both frames move by
    /// half, so that the speed is the one at the slit.
    fn cost(&self, a: &[u8], b: &[u8], block: usize, d: isize, e: isize) -> f64 {
        let (lo, hi) = (block * self.along / BLOCKS, (block + 1) * self.along / BLOCKS);
        let step = (self.along / 270).max(1);
        let (back, front) = (d.div_euclid(2), d - d.div_euclid(2));
        let (mut sum, mut n) = (0i64, 0i64);
        for y in (lo..hi).step_by(step) {
            let y2 = y as isize + e;
            if y2 < 0 || y2 >= self.along as isize {
                continue;
            }
            for x in self.c - self.w..=self.c + self.w {
                let v = self.at(a, x - back, y) - self.at(b, x + front, y2 as usize);
                sum += (v * v) as i64;
                n += 1;
            }
        }
        if n == 0 { 0.0 } else { sum as f64 / n as f64 }
    }

    fn compare(&self, a: &[u8], b: &[u8], from: isize, to: isize) -> Option<Match> {
        let (from, to) = (from.max(-self.d), to.min(self.d));
        if to - from < 2 {
            return None;
        }
        let mut total = vec![0f64; (to - from + 1) as usize];
        let mut moving = [false; BLOCKS];
        let (mut still, mut changed) = (0f64, 0f64);
        for (block, m) in moving.iter_mut().enumerate() {
            let zero = self.cost(a, b, block, 0, 0);
            // Nothing changed there but noise.
            if zero < 12.0 {
                continue;
            }
            changed += zero;
            let c: Vec<f64> = (from..=to).map(|d| self.cost(a, b, block, d, 0)).collect();
            let best = c.iter().copied().fold(f64::MAX, f64::min);
            // A shift must explain the change much better than no shift.
            if best < zero * 0.5 {
                *m = true;
                still += zero;
                total.iter_mut().zip(&c).for_each(|(t, c)| *t += c);
            }
        }
        // A shift that explains only a small part of what changes is a coincidence.
        if still == 0.0 || still < changed * 0.3 {
            return None;
        }
        let best = total.iter().copied().fold(f64::MAX, f64::min);
        // A pattern that repeats itself (train windows) fits several shifts: take the smallest.
        let fits = |i: usize| total[i] <= best * 1.3 + still * 0.02 && (i == 0 || total[i] <= total[i - 1]) && (i + 1 == total.len() || total[i] <= total[i + 1]);
        let i = (0..total.len()).filter(|i| fits(*i)).min_by_key(|i| (*i as isize + from).abs())?;
        // At the end of the range the real minimum is probably further.
        if total[i] > still * 0.5 || i == 0 || i + 1 == total.len() {
            return None;
        }
        let (l, m, r) = (total[i - 1], total[i], total[i + 1]);
        let bend = l - 2.0 * m + r;
        let sub = if bend > 0.0 { (0.5 * (l - r) / bend).clamp(-0.5, 0.5) } else { 0.0 };
        Some(Match { shift: (i as isize + from) as f64 + sub, moving })
    }

    /// Shift along the slit that goes with `m`.
    fn drift(&self, a: &[u8], b: &[u8], m: &Match) -> f64 {
        let d = m.shift.round() as isize;
        let max = (d.abs() / 4 + 2).min(self.along as isize / 4);
        let cost = |e: isize| -> f64 { (0..BLOCKS).filter(|b| m.moving[*b]).map(|k| self.cost(a, b, k, d, e)).sum() };
        let c: Vec<f64> = (-max..=max).map(cost).collect();
        let i = (0..c.len()).min_by(|a, b| c[*a].total_cmp(&c[*b])).unwrap_or(0);
        let sub = if i > 0 && i + 1 < c.len() {
            let bend = c[i - 1] - 2.0 * c[i] + c[i + 1];
            if bend > 0.0 { (0.5 * (c[i - 1] - c[i + 1]) / bend).clamp(-0.5, 0.5) } else { 0.0 }
        } else {
            0.0
        };
        (i as isize - max) as f64 + sub
    }

    fn image(&self, i: usize) -> Option<&[u8]> {
        self.x.frames.get(i)?.get().map(|f| &f[..])
    }

    fn speed(&self, i: usize, first: usize, last: usize) -> Seen {
        let enough = if self.d < 12 { 1.5 } else { 4.0 };
        // Centred on `i`, inside the range
        let from = |k: usize| i.saturating_sub(k / 2).min(last - k).max(first);
        let mut found: Option<(usize, Match)> = None;
        let mut widest = None;
        let mut k = 1usize;
        while k <= 64 && first + k <= last {
            let (Some(a), Some(b)) = (self.image(from(k)), self.image(from(k) + k)) else { break };
            widest = Some((a, b));
            let m = match &found {
                None => self.compare(a, b, -self.d, self.d),
                // Close to twice the previous shift: a repeated pattern cannot mislead.
                Some((k0, m)) => {
                    let guess = m.shift * k as f64 / *k0 as f64;
                    if guess.abs() > self.d as f64 * 0.7 {
                        break;
                    }
                    let margin = (guess.abs() * 0.15).max(2.0);
                    self.compare(a, b, (guess - margin).floor() as isize - 1, (guess + margin).ceil() as isize + 1)
                }
            };
            match m {
                Some(m) => found = Some((k, m)),
                None if found.is_some() => break,
                None => {}
            }
            k *= 2;
        }
        if let Some((k, m)) = found.filter(|f| f.1.shift.abs() >= enough) {
            let (a, b) = (self.image(from(k)).unwrap(), self.image(from(k) + k).unwrap());
            return Seen::Moving(m.shift / k as f64, self.drift(a, b, &m) / m.shift);
        }
        let Some((a, b)) = widest.filter(|_| k > 64) else { return Seen::Unclear };
        // Nothing moved over 64 frames: the best match is no shift at all.
        let cost = |d: isize| (0..BLOCKS).map(|k| self.cost(a, b, k, d, 0)).sum::<f64>();
        let zero = cost(0);
        if (-self.d..=self.d).filter(|d| d.abs() > 1).all(|d| cost(d) > zero) { Seen::Still } else { Seen::Unclear }
    }
}

enum Seen {
    /// Shift per proxy frame, and shift along the slit for one pixel across
    Moving(f64, f64),
    Still,
    Unclear,
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Measures the movement at position `pos` (source pixels) between two frames.
pub fn measure(s: &Source, x: &Proxy, axis: Axis, pos: Option<u32>, start: u64, end: u64) -> Result<Motion> {
    let row = axis == Axis::Row;
    let (len, along, source) = if row { (x.h, x.w, s.h) } else { (x.w, x.h, s.w) };
    if len < 8 {
        bail!("the movement cannot be measured in {source} px: it takes at least 8 px across the slit, and more is better");
    }
    let scale = source as f64 / len as f64;
    let w = (len as isize / 8).clamp(1, 40);
    let d = (len as isize - 2 * w - 3).min(160);
    // Far enough from the edges for every shift.
    let room = w + d / 2 + 1;
    let c = (pos.map_or(len as f64 / 2.0, |p| p as f64 / scale) as isize).clamp(room, len as isize - 1 - room);
    let view = View { x, row, c, w, d, along };

    let (first, last) = ((start / x.step) as usize, (end / x.step) as usize);
    let step = ((last - first) / 240).max(1);
    let at: Vec<usize> = (first..=last).step_by(step).collect();
    let raw: Vec<Seen> = pool().install(|| at.par_iter().map(|i| view.speed(*i, first, last)).collect());
    let unit = scale / x.step as f64;
    let mut good: Vec<(u64, f64, f64)> = at.iter().zip(&raw).filter_map(|(i, r)| if let Seen::Moving(v, t) = r { Some((*i as u64 * x.step, v * unit, *t)) } else { None }).collect();
    if good.len() < 3 {
        bail!("no clear movement across the slit: check the range of frames and the position, or enter the speed yourself");
    }
    // One direction only: the main one.
    let typical = median(&mut good.iter().map(|g| g.1).collect::<Vec<_>>());
    good.retain(|g| g.1 * typical > 0.0);
    // Isolated mistakes: compare each value with its neighbours.
    let local = |g: &[(u64, f64, f64)], i: usize| median(&mut g[i.saturating_sub(4)..(i + 5).min(g.len())].iter().map(|g| g.1).collect::<Vec<_>>());
    let keep: Vec<bool> = (0..good.len()).map(|i| { let m = local(&good, i); (good[i].1 - m).abs() <= m.abs() * 0.15 + typical.abs() * 0.1 }).collect();
    let near = 5 * step as u64 * x.step;
    let alone: Vec<bool> = good.iter().map(|g| good.iter().filter(|o| o.0.abs_diff(g.0) <= near).count() < 3).collect();
    let keep: Vec<bool> = keep.iter().zip(alone).map(|(k, a)| *k && !a).collect();
    let mut k = keep.iter();
    good.retain(|_| *k.next().unwrap());
    // A few points that agree by chance are typical of a subject too fast for a thin scan.
    if good.len() < 6 {
        bail!("too few reliable measurements (the subject may be too fast for the thickness of the scan): narrow the range of frames to the passage, or enter the speed yourself");
    }
    let mut v: Vec<f64> = good.iter().map(|g| g.1).collect();
    let speed = median(&mut v);
    let range = [v[v.len() / 20], v[v.len() - 1 - v.len() / 20]];
    let ratio = (source as f64 / len as f64) / (if row { s.w } else { s.h } as f64 / along as f64);
    let tilt = (median(&mut good.iter().map(|g| g.2).collect::<Vec<_>>()) / ratio).atan().to_degrees();
    // Mean of the neighbours: removes the jitter, keeps accelerations.
    let mut curve: Vec<[f64; 2]> = (0..good.len()).map(|i| {
        let r = i.min(good.len() - 1 - i).min(3);
        let n = &good[i - r..=i + r];
        [good[i].0 as f64, n.iter().map(|g| g.1).sum::<f64>() / n.len() as f64]
    }).collect();
    // Still before or after the passage: nothing to draw. Still in the middle: the subject has
    // stopped, if it was slowing down before or speeds up after. Otherwise it may be a plain part
    // of the subject, in front of a background that does not move.
    let moving = curve.clone();
    for (i, seen) in at.iter().zip(&raw) {
        let f = *i as f64 * x.step as f64;
        let j = moving.partition_point(|p| p[0] < f);
        let slow = |p: Option<&[f64; 2]>| p.is_some_and(|p| p[1].abs() < speed.abs() * 0.6);
        let outside = j == 0 || j == moving.len();
        let far = outside && moving.iter().all(|p| (p[0] - f).abs() > near as f64);
        if far && !matches!(seen, Seen::Moving(..)) || matches!(seen, Seen::Still) && (outside || slow(moving.get(j)) || slow(j.checked_sub(1).and_then(|j| moving.get(j)))) {
            curve.push([f, 0.0]);
        }
    }
    curve.sort_by(|a, b| a[0].total_cmp(&b[0]));
    curve.dedup_by(|a, b| a[0] == b[0]);
    Ok(Motion { speed, range, curve, passage: [good[0].0, good[good.len() - 1].0], found: good.len() as f64 / at.len() as f64, tilt })
}

/// Speed at a frame: straight lines between the points, constant beyond them.
pub fn speed_at(curve: &[[f64; 2]], frame: f64) -> f64 {
    let i = curve.partition_point(|p| p[0] <= frame);
    match (i.checked_sub(1).map(|i| curve[i]), curve.get(i)) {
        (Some(a), Some(b)) => a[1] + (b[1] - a[1]) * (frame - a[0]) / (b[0] - a[0]),
        (Some(a), None) => a[1],
        (None, Some(b)) => b[1],
        (None, None) => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_between_points() {
        let c = [[10.0, 2.0], [20.0, 4.0]];
        assert_eq!([0.0, 10.0, 15.0, 20.0, 99.0].map(|f| speed_at(&c, f)), [2.0, 2.0, 3.0, 4.0, 4.0]);
    }
}
