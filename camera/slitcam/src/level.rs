//! Tilt of the lines of the scene (rails, horizon, walls), to set the camera straight.

/// Largest tilt looked for, in degrees.
const MAX: f64 = 10.0;

/// Tilt of the nearly horizontal lines, then of the nearly vertical ones, in degrees. Positive =
/// the scene looks turned clockwise. None when no direction stands out.
pub fn tilt(v: &[u8], w: usize, h: usize, ch: usize) -> [Option<f64>; 2] {
    if w < 100 || h < 100 {
        return [None; 2];
    }
    let g = ch / 2; // green, or the only channel
    let at = |x: usize, y: usize| v[(y * w + x) * ch + g] as i32;
    // Edge points: (position along the line, position across it, sign)
    let mut points: [Vec<(f32, f32, i32)>; 2] = Default::default();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let (gx, gy) = (at(x + 1, y) - at(x - 1, y), at(x, y + 1) - at(x, y - 1));
            // Positions are spread within the pixel. Without that, 0 degrees would always win
            // because all the pixels of a row fall exactly together.
            let hash = (x as u32).wrapping_mul(2_654_435_761) ^ (y as u32).wrapping_mul(1_597_334_677);
            let spread = (hash.wrapping_mul(2_246_822_519) >> 16) as f32 / 65536.0;
            let (cx, cy) = (x as f32 - w as f32 / 2.0, y as f32 - h as f32 / 2.0);
            if gy.abs() > 12 && gy.abs() > 2 * gx.abs() {
                points[0].push((cx, cy + spread, gy));
            } else if gx.abs() > 12 && gx.abs() > 2 * gy.abs() {
                points[1].push((-cy, cx + spread, gx));
            }
        }
    }
    points.map(|p| best_angle(p, (w + h) as f32))
}

fn best_angle(mut p: Vec<(f32, f32, i32)>, reach: f32) -> Option<f64> {
    if p.len() < 200 {
        return None;
    }
    // The strongest edges are enough.
    if p.len() > 20_000 {
        p.select_nth_unstable_by_key(20_000, |p| -p.2.abs());
        p.truncate(20_000);
    }
    let mut bins = vec![0i32; reach as usize * 2];
    // Edges add up in the same bins when seen along their own direction.
    let mut score = |deg: f64| -> f64 {
        bins.fill(0);
        let t = deg.to_radians().tan() as f32;
        for (along, across, g) in &p {
            bins[(across - along * t + reach) as usize] += g.signum();
        }
        bins.iter().map(|b| (*b as f64).powi(2)).sum()
    };
    let coarse: Vec<(f64, f64)> = (-40..=40).map(|i| i as f64 * MAX / 40.0).map(|a| (score(a), a)).collect();
    let (top, mut a) = coarse.iter().copied().fold((0.0, 0.0), |m, c| if c.0 > m.0 { c } else { m });
    let mut all: Vec<f64> = coarse.iter().map(|c| c.0).collect();
    all.sort_by(f64::total_cmp);
    if top < all[all.len() / 2] * 1.5 || a.abs() >= MAX {
        return None;
    }
    // Short lines fit a range of angles equally well: take its centre rather than its best point.
    for (reach, step) in [(1.5, 0.05), (0.5, 0.02)] {
        let mid = a;
        let n = (reach / step) as i32;
        let near: Vec<(f64, f64)> = (-n..=n).map(|i| mid + i as f64 * step).map(|a| (score(a), a)).collect();
        let floor = near.iter().map(|c| c.0).fold(0.0, f64::max) * 0.75;
        let (sum, w) = near.iter().map(|c| ((c.0 - floor).max(0.0), c.1)).fold((0.0, 0.0), |m, (w, a)| (m.0 + w * a, m.1 + w));
        a = sum / w;
    }
    Some(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bars of a scene turned clockwise by `deg`, with noise.
    fn scene(deg: f64, vertical: bool) -> Vec<u8> {
        let (s, c) = deg.to_radians().sin_cos();
        let mut n = 1u32;
        (0..640 * 360).map(|i| {
            let (x, y) = ((i % 640) as f64 - 320.0, (i / 640) as f64 - 180.0);
            // Back to the coordinates of the straight scene
            let (u, v) = (x * c + y * s, -x * s + y * c);
            let across = if vertical { u } else { v };
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (if (across + 1000.0) % 90.0 < 40.0 { 160 } else { 80 }) + (n >> 28) as u8
        }).collect()
    }

    #[test]
    fn measures_small_tilts() {
        for deg in [-6.3, -1.0, -0.3, 0.0, 0.2, 0.75, 3.1] {
            for vertical in [false, true] {
                let [h, v] = tilt(&scene(deg, vertical), 640, 360, 1);
                let (seen, other) = if vertical { (v, h) } else { (h, v) };
                // About one pixel over the length of the lines: 640 or 360 px
                assert!((seen.unwrap() - deg).abs() < if vertical { 0.21 } else { 0.12 }, "{deg} vertical={vertical}: {seen:?}");
                assert_eq!(other, None);
            }
        }
        // Short edges only: rows of windows, 60 px high
        let windows: Vec<u8> = (0..640 * 360).map(|i| if (150..210).contains(&(i / 640)) && i % 640 % 64 < 50 { 60 } else { 140 }).collect();
        let [h, v] = tilt(&windows, 640, 360, 1);
        assert!(h.unwrap().abs() < 0.12 && v.is_none_or(|v| v.abs() < 0.2), "{h:?} {v:?}");
        let mut n = 1u32;
        let noise: Vec<u8> = (0..640 * 360).map(|_| { n = n.wrapping_mul(1_103_515_245).wrapping_add(12345); (n >> 24) as u8 }).collect();
        assert_eq!(tilt(&noise, 640, 360, 1), [None; 2]);
    }
}
