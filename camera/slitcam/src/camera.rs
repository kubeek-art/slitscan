//! Camera abstraction shared by the real SDK backend and the simulator.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// 8-bit raw Bayer mosaic (fastest)
    Raw8,
    /// 16-bit raw Bayer mosaic (full dynamic range)
    Raw16,
    /// 24-bit colour, demosaiced by the SDK
    Rgb24,
    /// 8-bit luminance
    Y8,
}

impl Kind {
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Kind::Raw8 | Kind::Y8 => 1,
            Kind::Raw16 => 2,
            Kind::Rgb24 => 3,
        }
    }
}

/// Colour of the four pixels of the 2x2 cell, row-major. 0 = R, 1 = G, 2 = B.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Bayer {
    Rggb,
    Bggr,
    Grbg,
    Gbrg,
}

impl Bayer {
    pub fn cell(self) -> [u8; 4] {
        match self {
            Bayer::Rggb => [0, 1, 1, 2],
            Bayer::Bggr => [2, 1, 1, 0],
            Bayer::Grbg => [1, 0, 2, 1],
            Bayer::Gbrg => [1, 2, 0, 1],
        }
    }
    /// Pattern seen after mirroring the image (even dimensions).
    pub fn mirrored(self, horizontal: bool, vertical: bool) -> Bayer {
        use Bayer::*;
        let h = |b| match b {
            Rggb => Grbg,
            Grbg => Rggb,
            Bggr => Gbrg,
            Gbrg => Bggr,
        };
        let v = |b| match b {
            Rggb => Gbrg,
            Gbrg => Rggb,
            Bggr => Grbg,
            Grbg => Bggr,
        };
        let b = if horizontal { h(self) } else { self };
        if vertical { v(b) } else { b }
    }
    pub fn name(self) -> &'static str {
        match self {
            Bayer::Rggb => "rggb",
            Bayer::Bggr => "bggr",
            Bayer::Grbg => "grbg",
            Bayer::Gbrg => "gbrg",
        }
    }
}

/// The SDK accepts 8, but an ASI585MC Pro then never delivers a frame (measured, SDK 1.42).
pub const MIN_WIDTH: u32 = 16;

/// Region of interest and pixel format. Coordinates are in binned pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Format {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub bin: u32,
    pub kind: Kind,
}

impl Format {
    pub fn frame_bytes(&self) -> usize {
        self.w as usize * self.h as usize * self.kind.bytes_per_pixel()
    }

    /// Rounds the request to what works (width multiple of 8 and at least 16, height multiple of 2,
    /// even origin so the Bayer phase never changes) and keeps it inside the sensor.
    pub fn normalized(mut self, info: &CameraInfo) -> Result<Format> {
        if !info.bins.contains(&self.bin) {
            bail!("unsupported binning {} (available: {:?})", self.bin, info.bins);
        }
        if !info.kinds.contains(&self.kind) {
            bail!("unsupported format {:?} (available: {:?})", self.kind, info.kinds);
        }
        let (mw, mh) = (info.width / self.bin / 8 * 8, info.height / self.bin / 2 * 2);
        self.w = (self.w / 8 * 8).clamp(MIN_WIDTH, mw);
        self.h = (self.h / 2 * 2).clamp(2, mh);
        self.x = self.x.min(mw - self.w) / 2 * 2;
        self.y = self.y.min(mh - self.h) / 2 * 2;
        Ok(self)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CameraInfo {
    pub name: String,
    pub id: i32,
    pub serial: Option<String>,
    pub width: u32,
    pub height: u32,
    pub bayer: Option<Bayer>,
    pub bins: Vec<u32>,
    pub kinds: Vec<Kind>,
    pub pixel_um: f64,
    pub bit_depth: i32,
    pub e_per_adu: f32,
    pub cooled: bool,
    pub usb3_camera: bool,
    pub usb3_host: bool,
    pub trigger: bool,
    pub simulated: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ControlCaps {
    pub key: String,
    pub name: String,
    pub description: String,
    pub min: i64,
    pub max: i64,
    pub default: i64,
    pub auto: bool,
    pub writable: bool,
    #[serde(skip)]
    pub id: i32,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct ControlValue {
    pub value: i64,
    pub auto: bool,
}

/// All calls are made from one single thread (see engine.rs); implementations need not be Sync.
pub trait Camera: Send {
    fn info(&self) -> &CameraInfo;
    fn controls(&self) -> &[ControlCaps];
    fn get(&self, key: &str) -> Result<ControlValue>;
    fn set(&mut self, key: &str, value: i64, auto: bool) -> Result<()>;
    fn format(&self) -> Format;
    /// Must be called with the stream stopped, unless only the origin changes.
    fn set_format(&mut self, f: Format) -> Result<Format>;
    fn start(&mut self) -> Result<()>;
    fn stop(&mut self) -> Result<()>;
    /// Waits for the next frame. Ok(false) means timeout.
    fn next_frame(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<bool>;
    /// Frames dropped by the SDK since the stream was started.
    fn dropped(&self) -> u64;
    /// One single exposure outside of video mode. Ok(false) means cancelled.
    fn snap(&mut self, buf: &mut [u8], cancel: &AtomicBool) -> Result<bool>;

    fn caps(&self, key: &str) -> Option<&ControlCaps> {
        self.controls().iter().find(|c| c.key == key)
    }
}

/// Pattern of the frames currently delivered, None when they hold no mosaic.
pub fn current_bayer(cam: &dyn Camera, forced: Option<Bayer>) -> Option<Bayer> {
    let f = cam.format();
    let native = cam.info().bayer?;
    let value = |k| cam.get(k).map_or(0, |v| v.value);
    if !matches!(f.kind, Kind::Raw8 | Kind::Raw16) || (f.bin > 1 && value("mono_bin") != 0) {
        return None;
    }
    // The SDK mirrors the raw pixels, which shifts the pattern (measured on an ASI585MC Pro).
    let flip = value("flip");
    Some(forced.unwrap_or(native.mirrored(flip & 1 != 0, flip & 2 != 0)))
}

pub fn full_format(info: &CameraInfo, bin: u32, kind: Kind) -> Format {
    Format { x: 0, y: 0, w: info.width / bin.max(1), h: info.height / bin.max(1), bin, kind }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mirrored_pattern_matches_mirrored_pixels() {
        for b in [Bayer::Rggb, Bayer::Bggr, Bayer::Grbg, Bayer::Gbrg] {
            let c = b.cell();
            assert_eq!(b.mirrored(true, false).cell(), [c[1], c[0], c[3], c[2]]);
            assert_eq!(b.mirrored(false, true).cell(), [c[2], c[3], c[0], c[1]]);
            assert_eq!(b.mirrored(true, true).cell(), [c[3], c[2], c[1], c[0]]);
        }
    }

    #[test]
    fn normalize_keeps_roi_legal() {
        let info = crate::sim::SimCamera::new().info().clone();
        let n = |x, y, w, h, bin| {
            Format { x, y, w, h, bin, kind: Kind::Raw8 }.normalized(&info).unwrap()
        };
        let f = n(3839, 2159, 1, 1, 1);
        assert_eq!((f.x, f.y, f.w, f.h), (3824, 2158, 16, 2));
        let f = n(3, 5, 99999, 13, 1);
        assert_eq!((f.x, f.y, f.w, f.h), (0, 4, 3840, 12));
        let f = n(0, 0, 9999, 9999, 2);
        assert_eq!((f.w, f.h), (1920, 1080));
        assert!(Format { bin: 7, ..f }.normalized(&info).is_err());
    }
}
