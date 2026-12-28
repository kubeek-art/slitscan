//! Simulated camera: same interface, timing model checked against a real ASI585MC Pro.
//!
//! Published USB3 rates, identical in 12-bit and 10-bit mode (height: fps) 2160: 46.9, 1080: 91.4, 720: 133.5, 480: 192.9,
//! 240: 347.3 are matched within 1% by `frame_time = 9.6 us * (height + 60)`. Measured on a real
//! camera, the same formula holds down to 2 rows (1680 fps), and USB tops out at 387 MB/s.
use crate::camera::*;
use anyhow::{anyhow, bail, Result};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const W: usize = 3840;
const H: usize = 2160;
pub const LINE_US: f64 = 9.6;
pub const OVERHEAD_LINES: f64 = 60.0;
const USB_BYTES_PER_US: f64 = 387.0;
/// Speed of the simulated train, in sensor pixels per second.
const TRAIN_SPEED: f64 = 3000.0;
const TRAIN_Y: std::ops::Range<usize> = 800..1500;

pub struct SimCamera {
    info: CameraInfo,
    caps: Vec<ControlCaps>,
    values: BTreeMap<String, ControlValue>,
    format: Format,
    /// Two sensor widths, so any horizontal shift is one plain copy. The train band repeats every W.
    texture: Vec<u8>,
    texture_key: (i64, i64, i64),
    epoch: Instant,
    next: Option<Instant>,
    dropped: u64,
    temp: f64,
    last_temp: Instant,
}

impl SimCamera {
    pub fn new() -> Self {
        let info = CameraInfo {
            name: "SIMULATED ASI585MC Pro".into(),
            id: 0,
            serial: Some("simulation".into()),
            width: W as u32,
            height: H as u32,
            bayer: Some(Bayer::Rggb),
            bins: vec![1, 2],
            kinds: vec![Kind::Raw8, Kind::Raw16, Kind::Rgb24, Kind::Y8],
            pixel_um: 2.9,
            bit_depth: 12,
            e_per_adu: 1.0,
            cooled: true,
            usb3_camera: true,
            usb3_host: true,
            trigger: false,
            simulated: true,
        };
        let c = |id, key: &str, name: &str, min, max, default, auto, writable| ControlCaps {
            key: key.into(), name: name.into(), description: String::new(), min, max, default, auto, writable, id,
        };
        let caps = vec![
            c(0, "gain", "Gain", 0, 600, 100, true, true),
            c(1, "exposure", "Exposure", 32, 2_000_000_000, 10_000, true, true),
            c(5, "offset", "Offset", 0, 200, 3, false, true),
            c(6, "bandwidth", "BandWidth", 40, 100, 50, true, true),
            c(14, "high_speed", "HighSpeedMode", 0, 1, 0, false, true),
            c(8, "temperature", "Temperature", -500, 1000, 200, false, false),
            c(15, "cooler_power", "CoolPowerPerc", 0, 100, 0, false, false),
            c(16, "target_temp", "TargetTemp", -40, 30, 0, false, true),
            c(17, "cooler_on", "CoolerOn", 0, 1, 0, false, true),
        ];
        let values = caps.iter().map(|c| (c.key.clone(), ControlValue { value: c.default, auto: false })).collect();
        let format = full_format(&info, 1, Kind::Raw8);
        let mut s = SimCamera {
            info, caps, values, format, texture: vec![], texture_key: (-1, 0, 0),
            epoch: Instant::now(), next: None, dropped: 0, temp: 22.0, last_temp: Instant::now(),
        };
        s.refresh_texture();
        s
    }

    fn val(&self, key: &str) -> i64 {
        self.values[key].value
    }

    pub fn frame_time(&self) -> Duration {
        let f = &self.format;
        let lines = f.h as f64 * f.bin as f64 + OVERHEAD_LINES;
        let usb = f.frame_bytes() as f64 / (USB_BYTES_PER_US * self.val("bandwidth") as f64 / 100.0);
        let us = (lines * LINE_US).max(usb).max(self.val("exposure") as f64);
        Duration::from_nanos((us * 1000.0) as u64)
    }

    /// Scene as a RGGB mosaic: static landscape, with a train crossing in TRAIN_Y.
    fn refresh_texture(&mut self) {
        let key = (self.val("gain"), self.val("exposure"), self.val("offset"));
        if key == self.texture_key {
            return;
        }
        self.texture_key = key;
        // gain unit is 0.1 dB; reference is gain 200 at 1 ms
        let k = 10f64.powf((key.0 - 200) as f64 / 200.0) * (key.1 as f64 / 1000.0).powf(0.5);
        let lut: Vec<u8> = (0..256).map(|v| (v as f64 * k + key.2 as f64 / 8.0).clamp(0.0, 255.0) as u8).collect();
        let mut t = vec![0u8; 2 * W * H];
        for y in 0..H {
            for x in 0..W {
                let rgb: [usize; 3] = if TRAIN_Y.contains(&y) {
                    let (tx, ty) = (x % 960, y - TRAIN_Y.start);
                    if x > 3300 {
                        [40, 60, 40] // gap between two trains
                    } else if ty > 600 {
                        if (tx % 240) < 150 { [20, 20, 22] } else { [70, 70, 70] }
                    } else if (150..380).contains(&ty) && (tx % 192) > 40 {
                        [30, 50, 80 + tx / 16] // windows
                    } else {
                        [200 - x / 40, 40 + ty / 10, 30 + x / 40]
                    }
                } else if y < TRAIN_Y.start {
                    [70 + y / 16, 110 + y / 16, 190]
                } else {
                    let g = (x / 32 + y / 32) % 2 * 30;
                    [60 + g, 100 + g, 40]
                };
                let c = Bayer::Rggb.cell()[(y & 1) * 2 + (x & 1)] as usize;
                let v = lut[rgb[c].min(255)];
                t[y * 2 * W + x] = v;
                t[y * 2 * W + x + W] = v;
            }
        }
        self.texture = t;
    }

    fn render(&self, buf: &mut [u8], t: f64) {
        let f = self.format;
        let shift = ((t * TRAIN_SPEED) as usize % W) & !1;
        let (w, bin) = (f.w as usize, f.bin as usize);
        let bpp = f.kind.bytes_per_pixel();
        for (r, out) in buf[..f.frame_bytes()].chunks_exact_mut(w * bpp).enumerate() {
            let oy = f.y as usize + r;
            // binning keeps the Bayer phase, like the SDK does
            let sy = (oy / 2 * 2 * bin + (oy & 1)).min(H - 1);
            let dx = if TRAIN_Y.contains(&sy) { shift } else { 0 };
            let line = &self.texture[sy * 2 * W..(sy + 1) * 2 * W];
            let sx = |c: usize| {
                let ox = f.x as usize + c;
                (ox / 2 * 2 * bin + (ox & 1)).min(W - 1) + dx
            };
            match f.kind {
                Kind::Raw8 | Kind::Y8 if bin == 1 => out.copy_from_slice(&line[sx(0)..sx(0) + w]),
                Kind::Raw8 | Kind::Y8 => out.iter_mut().enumerate().for_each(|(c, o)| *o = line[sx(c)]),
                Kind::Raw16 => out.chunks_exact_mut(2).enumerate().for_each(|(c, o)| {
                    o.copy_from_slice(&((line[sx(c)] as u16) << 8).to_le_bytes())
                }),
                Kind::Rgb24 => {
                    let other = &self.texture[(sy ^ 1) * 2 * W..((sy ^ 1) + 1) * 2 * W];
                    let (rg, gb) = if sy & 1 == 0 { (line, other) } else { (other, line) };
                    out.chunks_exact_mut(3).enumerate().for_each(|(c, o)| {
                        let x = sx(c) & !1;
                        o.copy_from_slice(&[gb[x + 1], rg[x + 1], rg[x]]) // B, G, R like the SDK
                    });
                }
            }
        }
    }

    fn update_temp(&mut self) {
        let dt = self.last_temp.elapsed().as_secs_f64();
        self.last_temp = Instant::now();
        let on = self.val("cooler_on") == 1;
        let target = if on { (self.val("target_temp") as f64).max(-13.0) } else { 22.0 };
        self.temp += (target - self.temp).clamp(-dt, dt);
        let power = if on { ((22.0 - self.temp) / 35.0 * 100.0).clamp(0.0, 100.0) } else { 0.0 };
        self.values.get_mut("temperature").unwrap().value = (self.temp * 10.0).round() as i64;
        self.values.get_mut("cooler_power").unwrap().value = power as i64;
    }
}

impl Camera for SimCamera {
    fn info(&self) -> &CameraInfo {
        &self.info
    }
    fn controls(&self) -> &[ControlCaps] {
        &self.caps
    }
    fn get(&self, key: &str) -> Result<ControlValue> {
        self.values.get(key).copied().ok_or_else(|| anyhow!("control \"{key}\" does not exist on this camera"))
    }
    fn set(&mut self, key: &str, value: i64, auto: bool) -> Result<()> {
        self.update_temp();
        let c = self.caps(key).ok_or_else(|| anyhow!("control \"{key}\" does not exist on this camera"))?;
        if !c.writable {
            bail!("{key} is read-only");
        }
        if value < c.min || value > c.max {
            bail!("{key}: {value} is out of range [{}, {}]", c.min, c.max);
        }
        self.values.insert(key.into(), ControlValue { value, auto });
        self.refresh_texture();
        Ok(())
    }
    fn format(&self) -> Format {
        self.format
    }
    fn set_format(&mut self, f: Format) -> Result<Format> {
        self.format = f.normalized(&self.info)?;
        Ok(self.format)
    }
    fn start(&mut self) -> Result<()> {
        self.dropped = 0;
        self.next = Some(Instant::now() + self.frame_time());
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        self.next = None;
        Ok(())
    }
    fn next_frame(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<bool> {
        let Some(due) = self.next else { bail!("stream stopped") };
        let now = Instant::now();
        let wait = due.saturating_duration_since(now);
        let timeout = Duration::from_millis(timeout_ms.max(0) as u64);
        if wait > timeout {
            std::thread::sleep(timeout);
            return Ok(false);
        }
        std::thread::sleep(wait);
        self.update_temp();
        self.render(buf, due.duration_since(self.epoch).as_secs_f64());
        let ft = self.frame_time();
        let mut next = due + ft;
        // Like the real SDK, keep a few frames in flight, then drop.
        let late = Instant::now().saturating_duration_since(next);
        if late > (ft * 8).max(Duration::from_millis(30)) {
            let lost = (late.as_nanos() / ft.as_nanos()) as u32;
            self.dropped += lost as u64;
            next += ft * lost;
        }
        self.next = Some(next);
        Ok(true)
    }
    fn dropped(&self) -> u64 {
        self.dropped
    }
    fn snap(&mut self, buf: &mut [u8], cancel: &AtomicBool) -> Result<bool> {
        let end = Instant::now() + Duration::from_micros(self.val("exposure") as u64);
        while Instant::now() < end {
            if cancel.load(Ordering::Relaxed) {
                return Ok(false);
            }
            std::thread::sleep((end - Instant::now()).min(Duration::from_millis(20)));
        }
        self.render(buf, self.epoch.elapsed().as_secs_f64());
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timing_model_matches_published_table() {
        let mut s = SimCamera::new();
        s.set("bandwidth", 100, false).unwrap();
        s.set("exposure", 32, false).unwrap();
        for (w, h, fps) in [(3840, 2160, 46.9), (1920, 1080, 91.4), (1280, 720, 133.5), (640, 480, 192.9), (320, 240, 347.3)] {
            s.set_format(Format { x: 0, y: 0, w, h, bin: 1, kind: Kind::Raw8 }).unwrap();
            let got = 1.0 / s.frame_time().as_secs_f64();
            assert!((got / fps - 1.0f64).abs() < 0.01, "{h}: {got} vs {fps}");
        }
    }
}
