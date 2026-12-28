//! File formats: PNG, JPEG, TIFF, DNG, SER (read and write).
use crate::camera::{Bayer, Format, Kind};
use crate::frame::{Frame, FrameMeta};
use crate::image::{Img, Px};
use anyhow::{bail, Context, Result};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

pub fn encode_jpeg(img: &Img, quality: u8) -> Result<Vec<u8>> {
    let Px::U8(v) = &img.px else { bail!("JPEG: 8-bit only") };
    if img.w > 65535 || img.h > 65535 {
        bail!("JPEG: at most 65535 px per side (image is {}x{})", img.w, img.h);
    }
    let mut out = Vec::with_capacity(v.len() / 8);
    let ct = if img.ch == 3 { jpeg_encoder::ColorType::Rgb } else { jpeg_encoder::ColorType::Luma };
    jpeg_encoder::Encoder::new(&mut out, quality).encode(v, img.w as u16, img.h as u16, ct)?;
    Ok(out)
}

fn le16(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|p| p.to_le_bytes()).collect()
}

/// Writes an image; the format comes from the extension (png, tiff, jpg).
pub fn write_image(path: &Path, img: Img, jpeg_quality: u8) -> Result<()> {
    let ctx = || format!("writing {}", path.display());
    match path.extension().and_then(|e| e.to_str()) {
        Some("jpg") => std::fs::write(path, encode_jpeg(&img.into_8bit(), jpeg_quality)?).with_context(ctx),
        Some("png") => {
            let mut e = png::Encoder::new(BufWriter::with_capacity(1 << 20, File::create(path).with_context(ctx)?), img.w as u32, img.h as u32);
            e.set_color(if img.ch == 3 { png::ColorType::Rgb } else { png::ColorType::Grayscale });
            e.set_compression(png::Compression::Fast);
            let bytes = match img.px {
                Px::U8(v) => v,
                Px::U16(v) => {
                    e.set_depth(png::BitDepth::Sixteen);
                    v.iter().flat_map(|p| p.to_be_bytes()).collect()
                }
            };
            let mut w = e.write_header()?;
            w.write_image_data(&bytes)?;
            w.finish().with_context(ctx)
        }
        Some("tiff") => {
            let (bits, bytes) = match img.px {
                Px::U8(v) => (8, v),
                Px::U16(v) => (16, le16(&v)),
            };
            let tags = base_tags(img.w, img.h, img.ch, bits, if img.ch == 3 { 2 } else { 1 });
            write_ifd(path, tags, &bytes).with_context(ctx)
        }
        e => bail!("unknown image extension: {e:?}"),
    }
}

/// One TIFF entry: tag, type, count, little-endian payload.
type Tag = (u16, u16, u32, Vec<u8>);

fn short(tag: u16, v: &[u16]) -> Tag {
    (tag, 3, v.len() as u32, le16(v))
}
fn long(tag: u16, v: u32) -> Tag {
    (tag, 4, 1, v.to_le_bytes().to_vec())
}
fn ascii(tag: u16, s: &str) -> Tag {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    (tag, 2, b.len() as u32, b)
}
fn rational(tag: u16, ty: u16, v: &[(i32, i32)]) -> Tag {
    (tag, ty, v.len() as u32, v.iter().flat_map(|(a, b)| [a.to_le_bytes(), b.to_le_bytes()].concat()).collect())
}

const STRIP_OFFSET: u16 = 273;

fn base_tags(w: usize, h: usize, ch: usize, bits: u16, photometric: u16) -> Vec<Tag> {
    vec![
        long(254, 0),
        long(256, w as u32),
        long(257, h as u32),
        short(258, &vec![bits; ch]),
        short(259, &[1]),
        short(262, &[photometric]),
        long(STRIP_OFFSET, 0), // patched below
        short(277, &[ch as u16]),
        long(278, h as u32),
        long(279, (w * h * ch * bits as usize / 8) as u32),
        short(284, &[1]),
        ascii(305, "slitcam"),
    ]
}

fn write_ifd(path: &Path, mut tags: Vec<Tag>, pixels: &[u8]) -> Result<()> {
    if pixels.len() > 4_000_000_000 {
        bail!("TIFF: image larger than 4 GB");
    }
    tags.sort_by_key(|t| t.0);
    let mut extra_at = 8 + 2 + 12 * tags.len() + 4;
    let extra_len: usize = tags.iter().map(|t| if t.3.len() > 4 { t.3.len().next_multiple_of(2) } else { 0 }).sum();
    let data_at = (extra_at + extra_len).next_multiple_of(16);
    let mut head = b"II\x2a\0\x08\0\0\0".to_vec();
    let mut extra = Vec::with_capacity(extra_len);
    head.extend((tags.len() as u16).to_le_bytes());
    for (tag, ty, count, mut payload) in tags {
        if tag == STRIP_OFFSET {
            payload = (data_at as u32).to_le_bytes().to_vec();
        }
        head.extend(tag.to_le_bytes());
        head.extend(ty.to_le_bytes());
        head.extend(count.to_le_bytes());
        if payload.len() > 4 {
            payload.resize(payload.len().next_multiple_of(2), 0);
            head.extend((extra_at as u32).to_le_bytes());
            extra_at += payload.len();
            extra.extend(payload);
        } else {
            payload.resize(4, 0);
            head.extend(payload);
        }
    }
    head.extend([0; 4]);
    head.extend(extra);
    head.resize(data_at, 0);
    let mut f = File::create(path)?;
    f.write_all(&head)?;
    f.write_all(pixels)?;
    Ok(())
}

/// Uncompressed DNG holding the untouched Bayer mosaic. The colour matrix is generic (sRGB
/// primaries), not a calibration of the sensor: white balance and profile are set in the raw editor.
pub fn write_dng(path: &Path, f: &Frame, camera: &str) -> Result<()> {
    let fm = f.meta.format;
    let bits = match fm.kind {
        Kind::Raw8 | Kind::Y8 => 8,
        Kind::Raw16 => 16,
        Kind::Rgb24 => bail!("DNG: use raw8 or raw16"),
    };
    let mut t = base_tags(fm.w as usize, fm.h as usize, 1, bits, if f.meta.bayer.is_some() { 32803 } else { 34892 });
    let when = chrono::DateTime::from_timestamp_nanos(f.meta.unix_ns).with_timezone(&chrono::Local);
    t.extend([
        ascii(271, "ZWO"),
        ascii(272, camera),
        short(274, &[1]),
        ascii(306, &when.format("%Y:%m:%d %H:%M:%S").to_string()),
        rational(33434, 5, &[(f.meta.exposure_us.min(i32::MAX as i64) as i32, 1_000_000)]),
        (50706, 1, 4, vec![1, 4, 0, 0]),
        (50707, 1, 4, vec![1, 1, 0, 0]),
        ascii(50708, camera),
        long(50717, (1u32 << bits) - 1),
    ]);
    if let Some(b) = f.meta.bayer {
        let m = [32405, -15371, -4985, -9693, 18760, 416, 556, -2040, 10572].map(|v| (v, 10000));
        t.extend([
            short(33421, &[2, 2]),
            (33422, 1, 4, b.cell().to_vec()),
            rational(50721, 10, &m),
            rational(50728, 5, &[(1, 1), (1, 1), (1, 1)]),
            short(50778, &[21]),
        ]);
    }
    write_ifd(path, t, &f.data).with_context(|| format!("writing {}", path.display()))
}

// ---------------------------------------------------------------- SER

const SER_HEADER: usize = 178;
/// 100 ns ticks between 0001-01-01 and 1970-01-01.
const TICKS_1970: i64 = 621_355_968_000_000_000;

fn ser_color(kind: Kind, bayer: Option<Bayer>) -> i32 {
    match (kind, bayer) {
        (Kind::Rgb24, _) => 101, // BGR
        (Kind::Y8, _) | (_, None) => 0,
        (_, Some(Bayer::Rggb)) => 8,
        (_, Some(Bayer::Grbg)) => 9,
        (_, Some(Bayer::Gbrg)) => 10,
        (_, Some(Bayer::Bggr)) => 11,
    }
}

pub struct SerWriter {
    out: BufWriter<File>,
    stamps: Vec<i64>,
    format: Format,
    since_flush: usize,
}

impl SerWriter {
    pub fn create(path: &Path, meta: &FrameMeta, camera: &str) -> Result<Self> {
        let mut out = BufWriter::with_capacity(4 << 20, File::create(path).with_context(|| path.display().to_string())?);
        let f = meta.format;
        let mut h = b"LUCAM-RECORDER".to_vec();
        let ticks = meta.unix_ns / 100 + TICKS_1970;
        let offset = chrono::Local::now().offset().local_minus_utc() as i64 * 10_000_000;
        // LittleEndian = 0 for little-endian data: contradicts the spec, but it is what every
        // capture program writes and what Siril, PIPP, AutoStakkert... expect.
        for v in [0, ser_color(f.kind, meta.bayer), 0, f.w as i32, f.h as i32, if f.kind == Kind::Raw16 { 16 } else { 8 }, 0] {
            h.extend(v.to_le_bytes());
        }
        for s in ["", camera, ""] {
            let mut b = s.as_bytes().to_vec();
            b.resize(40, 0);
            h.extend(b);
        }
        h.extend((ticks + offset).to_le_bytes());
        h.extend(ticks.to_le_bytes());
        assert_eq!(h.len(), SER_HEADER);
        out.write_all(&h)?;
        Ok(SerWriter { out, stamps: vec![], format: f, since_flush: 0 })
    }

    pub fn write(&mut self, f: &Frame) -> Result<()> {
        if f.meta.format.frame_bytes() != self.format.frame_bytes() {
            bail!("format changed during the recording");
        }
        self.out.write_all(&f.data)?;
        self.stamps.push(f.meta.unix_ns / 100 + TICKS_1970);
        self.since_flush += f.data.len();
        if self.since_flush >= 64 << 20 {
            self.since_flush = 0;
            start_writeback(self.out.get_ref());
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        for s in &self.stamps {
            self.out.write_all(&s.to_le_bytes())?;
        }
        self.out.seek(SeekFrom::Start(38))?;
        self.out.write_all(&(self.stamps.len() as i32).to_le_bytes())?;
        self.out.flush()?;
        Ok(())
    }
}

/// Asks the kernel to write dirty pages now, so they do not pile up into one long stall.
pub fn start_writeback(f: &File) {
    use std::os::fd::AsRawFd;
    unsafe { libc::sync_file_range(f.as_raw_fd(), 0, 0, libc::SYNC_FILE_RANGE_WRITE) };
}

pub struct SerReader {
    input: BufReader<File>,
    pub count: u64,
    pub camera: String,
    format: Format,
    bayer: Option<Bayer>,
    stamps: Vec<i64>,
    next: u64,
}

impl SerReader {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| path.display().to_string())?;
        let len = file.metadata()?.len();
        let mut input = BufReader::with_capacity(4 << 20, file);
        let mut h = [0u8; SER_HEADER];
        input.read_exact(&mut h).context("SER file too short")?;
        if !h.starts_with(b"LUCAM-RECORDER") {
            bail!("{} is not a SER file", path.display());
        }
        let i = |o: usize| i32::from_le_bytes(h[o..o + 4].try_into().unwrap());
        let (color, w, hh, depth, count) = (i(18), i(26), i(30), i(34), i(38));
        let (bayer, kind) = match (color, depth) {
            (101, 8) => (None, Kind::Rgb24),
            (0, 8) => (None, Kind::Y8),
            (0, 9..=16) => (None, Kind::Raw16),
            (8..=11, 8 | 16) => (
                Some([Bayer::Rggb, Bayer::Grbg, Bayer::Gbrg, Bayer::Bggr][color as usize - 8]),
                if depth == 8 { Kind::Raw8 } else { Kind::Raw16 },
            ),
            _ => bail!("unsupported SER file (colour {color}, {depth} bits)"),
        };
        if !(2..=65536).contains(&w) || !(2..=65536).contains(&hh) {
            bail!("invalid SER dimensions: {w}x{hh}");
        }
        let format = Format { x: 0, y: 0, w: w as u32, h: hh as u32, bin: 1, kind };
        let fb = format.frame_bytes() as u64;
        let available = (len - SER_HEADER as u64) / fb;
        // An interrupted recording has a zero count: recover what is there.
        let count = if count <= 0 { available } else { (count as u64).min(available) };
        let mut stamps = vec![];
        let trailer = SER_HEADER as u64 + count * fb;
        if len >= trailer + count * 8 {
            input.seek(SeekFrom::Start(trailer))?;
            let mut b = vec![0u8; count as usize * 8];
            input.read_exact(&mut b)?;
            stamps = b.chunks_exact(8).map(|c| i64::from_le_bytes(c.try_into().unwrap())).collect();
            input.seek(SeekFrom::Start(SER_HEADER as u64))?;
        }
        let camera = String::from_utf8_lossy(&h[82..122]).trim_end_matches(['\0', ' ']).to_string();
        Ok(SerReader { input, count, camera, format, bayer, stamps, next: 0 })
    }

    pub fn fps(&self) -> Option<f64> {
        let (a, b) = (self.stamps.first()?, self.stamps.last()?);
        (b > a).then(|| (self.stamps.len() - 1) as f64 * 1e7 / (b - a) as f64)
    }

    pub fn format(&self) -> Format {
        self.format
    }

    pub fn has_colour(&self) -> bool {
        self.bayer.is_some() || self.format.kind == Kind::Rgb24
    }

    /// Random access, usable from several threads at once.
    pub fn frame_at(&self, i: u64) -> Result<Frame> {
        use std::os::unix::fs::FileExt;
        if i >= self.count {
            bail!("frame {i} is past the end");
        }
        let mut data = vec![0; self.format.frame_bytes()];
        self.input.get_ref().read_exact_at(&mut data, SER_HEADER as u64 + i * self.format.frame_bytes() as u64)?;
        let meta = FrameMeta { seq: i, unix_ns: 0, format: self.format, bayer: self.bayer, exposure_us: 0 };
        Ok(Frame::new(data, meta, None))
    }

    pub fn next_frame(&mut self) -> Result<Option<Frame>> {
        if self.next >= self.count {
            return Ok(None);
        }
        let mut data = vec![0; self.format.frame_bytes()];
        self.input.read_exact(&mut data)?;
        let unix_ns = self.stamps.get(self.next as usize).map_or(0, |t| (t - TICKS_1970).saturating_mul(100));
        let meta = FrameMeta { seq: self.next, unix_ns, format: self.format, bayer: self.bayer, exposure_us: 0 };
        self.next += 1;
        Ok(Some(Frame::new(data, meta, None)))
    }
}
