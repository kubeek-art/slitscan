//! Demosaicing and conversion from camera frames to regular images.
use crate::camera::{Bayer, Kind};
use crate::frame::Frame;
use std::borrow::Cow;

pub enum Px {
    U8(Vec<u8>),
    U16(Vec<u16>),
}

/// Interleaved image, 1 (grey) or 3 (RGB) channels.
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub ch: usize,
    pub px: Px,
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

pub trait Sample: Copy + Into<u32> + Default + Ord + Send + Sync + 'static {
    const BITS: u32;
    fn from32(v: u32) -> Self;
    /// Samples of an image known to have this depth.
    fn of(p: &Px) -> &[Self];
    fn px(v: Vec<Self>) -> Px;
}
impl Sample for u8 {
    const BITS: u32 = 8;
    fn from32(v: u32) -> u8 {
        v as u8
    }
    fn of(p: &Px) -> &[u8] {
        let Px::U8(v) = p else { panic!("8-bit image expected") };
        v
    }
    fn px(v: Vec<u8>) -> Px {
        Px::U8(v)
    }
}
impl Sample for u16 {
    const BITS: u32 = 16;
    fn from32(v: u32) -> u16 {
        v as u16
    }
    fn of(p: &Px) -> &[u16] {
        let Px::U16(v) = p else { panic!("16-bit image expected") };
        v
    }
    fn px(v: Vec<u16>) -> Px {
        Px::U16(v)
    }
}

/// Little-endian 16-bit samples; borrows when the buffer is aligned (always, in practice).
pub fn samples16(b: &[u8]) -> Cow<'_, [u16]> {
    // SAFETY: every bit pattern is a valid u16. Targets are little-endian.
    let (pre, mid, post) = unsafe { b.align_to::<u16>() };
    if pre.is_empty() && post.is_empty() && cfg!(target_endian = "little") {
        Cow::Borrowed(mid)
    } else {
        Cow::Owned(b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect())
    }
}

/// Bilinear demosaic of `r` only. Borders are mirrored, which preserves the Bayer phase, so it
/// works down to a two-line frame.
fn demosaic<T: Sample>(src: &[T], w: usize, h: usize, bayer: Bayer, r: Rect) -> Vec<T> {
    let cell = bayer.cell();
    let mut out = vec![T::default(); r.w * r.h * 3];
    for (y, row) in (r.y..r.y + r.h).zip(out.chunks_exact_mut(r.w * 3)) {
        let line = |y: usize| &src[y * w..(y + 1) * w];
        let up = line(if y == 0 { 1 } else { y - 1 });
        let mid = line(y);
        let down = line(if y + 1 == h { h - 2 } else { y + 1 });
        let colors = [cell[(y & 1) * 2], cell[(y & 1) * 2 + 1]];
        let is_red_row = colors.contains(&0);
        let put = |x: usize, l: usize, rt: usize, o: &mut [T]| {
            let g = |s: &[T], i: usize| -> u32 { s[i].into() };
            let here = g(mid, x);
            if colors[x & 1] == 1 {
                let hor = (g(mid, l) + g(mid, rt) + 1) / 2;
                let ver = (g(up, x) + g(down, x) + 1) / 2;
                let (red, blue) = if is_red_row { (hor, ver) } else { (ver, hor) };
                o[0] = T::from32(red);
                o[1] = T::from32(here);
                o[2] = T::from32(blue);
            } else {
                let cross = (g(mid, l) + g(mid, rt) + g(up, x) + g(down, x) + 2) / 4;
                let diag = (g(up, l) + g(up, rt) + g(down, l) + g(down, rt) + 2) / 4;
                let (red, blue) = if is_red_row { (here, diag) } else { (diag, here) };
                o[0] = T::from32(red);
                o[1] = T::from32(cross);
                o[2] = T::from32(blue);
            }
        };
        for (x, o) in (r.x..r.x + r.w).zip(row.chunks_exact_mut(3)) {
            let l = if x == 0 { 1 } else { x - 1 };
            let rt = if x + 1 == w { w - 2 } else { x + 1 };
            put(x, l, rt, o);
        }
    }
    out
}

pub fn crop<T: Copy>(src: &[T], w: usize, r: Rect) -> Vec<T> {
    let mut out = Vec::with_capacity(r.w * r.h);
    for y in r.y..r.y + r.h {
        out.extend_from_slice(&src[y * w + r.x..y * w + r.x + r.w]);
    }
    out
}

impl Img {
    pub fn from_frame(f: &Frame, rect: Option<Rect>) -> Img {
        let (w, h) = (f.meta.format.w as usize, f.meta.format.h as usize);
        let r = rect.unwrap_or(Rect { x: 0, y: 0, w, h });
        assert!(r.x + r.w <= w && r.y + r.h <= h);
        let (ch, px) = match (f.meta.format.kind, f.meta.bayer) {
            (Kind::Rgb24, _) => {
                let mut v = Vec::with_capacity(r.w * r.h * 3);
                for y in r.y..r.y + r.h {
                    for p in f.data[(y * w + r.x) * 3..(y * w + r.x + r.w) * 3].chunks_exact(3) {
                        v.extend_from_slice(&[p[2], p[1], p[0]]); // the SDK delivers BGR
                    }
                }
                (3, Px::U8(v))
            }
            (Kind::Raw16, Some(b)) => (3, Px::U16(demosaic(&samples16(&f.data), w, h, b, r))),
            (Kind::Raw16, None) => (1, Px::U16(crop(&samples16(&f.data), w, r))),
            (Kind::Raw8, Some(b)) => (3, Px::U8(demosaic(&f.data, w, h, b, r))),
            (Kind::Raw8 | Kind::Y8, _) => (1, Px::U8(crop(&f.data, w, r))),
        };
        Img { w: r.w, h: r.h, ch, px }
    }

    pub fn into_8bit(self) -> Img {
        let px = match self.px {
            Px::U16(v) => Px::U8(v.into_iter().map(|p| (p >> 8) as u8).collect()),
            p => p,
        };
        Img { px, ..self }
    }

    pub fn cropped(self, r: Rect) -> Img {
        if (r.x, r.y, r.w, r.h) == (0, 0, self.w, self.h) {
            return self;
        }
        let line = Rect { x: r.x * self.ch, w: r.w * self.ch, ..r };
        let px = match &self.px {
            Px::U8(v) => Px::U8(crop(v, self.w * self.ch, line)),
            Px::U16(v) => Px::U16(crop(v, self.w * self.ch, line)),
        };
        Img { w: r.w, h: r.h, ch: self.ch, px }
    }

    /// 8-bit RGB copy, `sx` x `sy` times smaller (box average).
    pub fn reduced(&self, sx: usize, sy: usize) -> Img {
        let (w, h) = ((self.w / sx).max(1), (self.h / sy).max(1));
        let (sx, sy) = (sx.min(self.w), sy.min(self.h));
        let n = (sx * sy) as u32;
        let at = |i: usize| -> u32 {
            match &self.px {
                Px::U8(v) => v[i] as u32,
                Px::U16(v) => (v[i] >> 8) as u32,
            }
        };
        let mut out = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0u32; 3];
                for yy in y * sy..(y + 1) * sy {
                    for xx in x * sx..(x + 1) * sx {
                        let i = (yy * self.w + xx) * self.ch;
                        for (c, s) in sum.iter_mut().enumerate() {
                            *s += at(i + if self.ch == 3 { c } else { 0 });
                        }
                    }
                }
                out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
            }
        }
        Img { w, h, ch: 3, px: Px::U8(out) }
    }

    pub fn transposed(&self) -> Img {
        fn t<T: Copy + Default>(v: &[T], w: usize, h: usize, ch: usize) -> Vec<T> {
            let mut out = vec![T::default(); v.len()];
            const B: usize = 32; // cache blocking
            for by in (0..h).step_by(B) {
                for bx in (0..w).step_by(B) {
                    for y in by..(by + B).min(h) {
                        for x in bx..(bx + B).min(w) {
                            let (s, d) = ((y * w + x) * ch, (x * h + y) * ch);
                            out[d..d + ch].copy_from_slice(&v[s..s + ch]);
                        }
                    }
                }
            }
            out
        }
        let px = match &self.px {
            Px::U8(v) => Px::U8(t(v, self.w, self.h, self.ch)),
            Px::U16(v) => Px::U16(t(v, self.w, self.h, self.ch)),
        };
        Img { w: self.h, h: self.w, ch: self.ch, px }
    }
}

/// Fast 8-bit view for the preview: one sample every `sx`/`sy` pixels.
pub fn thumbnail(f: &Frame, r: Rect, sx: usize, sy: usize) -> Img {
    if sx == 1 && sy == 1 {
        return Img::from_frame(f, Some(r)).into_8bit();
    }
    let (w, h) = (f.meta.format.w as usize, f.meta.format.h as usize);
    let (ow, oh) = ((r.w / sx).max(1), (r.h / sy).max(1));
    let kind = f.meta.format.kind;
    let at = |x: usize, y: usize| -> u8 {
        match kind {
            Kind::Raw16 => f.data[(y * w + x) * 2 + 1],
            _ => f.data[y * w + x],
        }
    };
    let ch = if kind == Kind::Rgb24 || f.meta.bayer.is_some() { 3 } else { 1 };
    let mut v = Vec::with_capacity(ow * oh * ch);
    for oy in 0..oh {
        let y = r.y + oy * sy;
        for ox in 0..ow {
            let x = r.x + ox * sx;
            if kind == Kind::Rgb24 {
                let i = (y * w + x) * 3;
                v.extend_from_slice(&[f.data[i + 2], f.data[i + 1], f.data[i]]);
            } else if let Some(b) = f.meta.bayer {
                let (cx, cy) = ((x & !1).min(w - 2), (y & !1).min(h - 2));
                let mut acc = [0u16; 3];
                for (i, c) in b.cell().iter().enumerate() {
                    acc[*c as usize] += at(cx + (i & 1), cy + (i >> 1)) as u16;
                }
                v.extend_from_slice(&[acc[0] as u8, (acc[1] / 2) as u8, acc[2] as u8]);
            } else {
                v.push(at(x, y));
            }
        }
    }
    Img { w: ow, h: oh, ch, px: Px::U8(v) }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::camera::Format;
    use crate::frame::FrameMeta;

    pub fn frame(kind: Kind, bayer: Option<Bayer>, w: u32, h: u32, data: Vec<u8>) -> Frame {
        let format = Format { x: 0, y: 0, w, h, bin: 1, kind };
        Frame::new(data, FrameMeta { seq: 0, unix_ns: 0, format, bayer, exposure_us: 1000 }, None)
    }

    /// A uniformly coloured scene must come out uniform for every pattern, even on 2 lines.
    #[test]
    fn demosaic_flat_colour() {
        for b in [Bayer::Rggb, Bayer::Bggr, Bayer::Grbg, Bayer::Gbrg] {
            for (w, h) in [(8, 2), (8, 6)] {
                let rgb = [200u8, 100, 50];
                let data: Vec<u8> = (0..w * h)
                    .map(|i| rgb[b.cell()[((i / w) & 1) * 2 + (i % w & 1)] as usize]).collect();
                let f8 = frame(Kind::Raw8, Some(b), w as u32, h as u32, data.clone());
                let Px::U8(v) = Img::from_frame(&f8, None).px else { panic!() };
                assert!(v.chunks(3).all(|p| p == rgb), "{b:?} {w}x{h}");
                let Px::U8(v) = thumbnail(&f8, Rect { x: 0, y: 0, w, h }, 2, 1).px else { panic!() };
                assert!(v.chunks(3).all(|p| p == rgb), "thumb {b:?}");
                let d16: Vec<u8> = data.iter().flat_map(|v| ((*v as u16) << 8).to_le_bytes()).collect();
                let Px::U16(v) = Img::from_frame(&frame(Kind::Raw16, Some(b), w as u32, h as u32, d16), None).px else { panic!() };
                assert!(v.chunks(3).all(|p| p == [200 << 8, 100 << 8, 50 << 8]));
            }
        }
    }

    #[test]
    fn rect_equals_crop_of_full() {
        let data: Vec<u8> = (0..16 * 10).map(|i| (i * 37 % 251) as u8).collect();
        let f = frame(Kind::Raw8, Some(Bayer::Rggb), 16, 10, data);
        let Px::U8(full) = Img::from_frame(&f, None).px else { panic!() };
        let r = Rect { x: 3, y: 5, w: 7, h: 2 };
        let Px::U8(part) = Img::from_frame(&f, Some(r)).px else { panic!() };
        for y in 0..r.h {
            let s = ((r.y + y) * 16 + r.x) * 3;
            assert_eq!(part[y * r.w * 3..(y + 1) * r.w * 3], full[s..s + r.w * 3]);
        }
    }

    #[test]
    fn transpose() {
        let i = Img { w: 3, h: 2, ch: 1, px: Px::U8(vec![1, 2, 3, 4, 5, 6]) }.transposed();
        let Px::U8(v) = i.px else { panic!() };
        assert_eq!((i.w, i.h, v), (2, 3, vec![1, 4, 2, 5, 3, 6]));
    }
}
