//! ZWO ASICamera2 SDK backend (hand-written FFI, layout checked against ASICamera2.h 1.42).
use crate::camera::*;
use anyhow::{anyhow, bail, Context, Result};
use libusb1_sys as _; // the static SDK archive needs libusb
use std::ffi::{c_char, c_int, c_long, c_uchar, CStr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[repr(C)]
struct AsiCameraInfo {
    name: [c_char; 64],
    camera_id: c_int,
    max_height: c_long,
    max_width: c_long,
    is_color: c_int,
    bayer: c_int,
    bins: [c_int; 16],
    formats: [c_int; 8],
    pixel_size: f64,
    mechanical_shutter: c_int,
    st4: c_int,
    is_cooler: c_int,
    is_usb3_host: c_int,
    is_usb3_camera: c_int,
    elec_per_adu: f32,
    bit_depth: c_int,
    is_trigger: c_int,
    unused: [c_char; 16],
}

#[repr(C)]
struct AsiControlCaps {
    name: [c_char; 64],
    description: [c_char; 128],
    max: c_long,
    min: c_long,
    default: c_long,
    is_auto: c_int,
    is_writable: c_int,
    control_type: c_int,
    unused: [c_char; 32],
}

// Offsets printed by a C program compiled against the vendor header (LP64).
const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<AsiCameraInfo>() == 248);
    assert!(offset_of!(AsiCameraInfo, max_height) == 72);
    assert!(offset_of!(AsiCameraInfo, bins) == 96);
    assert!(offset_of!(AsiCameraInfo, formats) == 160);
    assert!(offset_of!(AsiCameraInfo, pixel_size) == 192);
    assert!(offset_of!(AsiCameraInfo, elec_per_adu) == 220);
    assert!(offset_of!(AsiCameraInfo, is_trigger) == 228);
    assert!(size_of::<AsiControlCaps>() == 264);
    assert!(offset_of!(AsiControlCaps, max) == 192);
    assert!(offset_of!(AsiControlCaps, control_type) == 224);
};

extern "C" {
    fn ASIGetNumOfConnectedCameras() -> c_int;
    fn ASIGetCameraProperty(info: *mut AsiCameraInfo, index: c_int) -> c_int;
    fn ASIOpenCamera(id: c_int) -> c_int;
    fn ASIInitCamera(id: c_int) -> c_int;
    fn ASICloseCamera(id: c_int) -> c_int;
    fn ASIGetNumOfControls(id: c_int, n: *mut c_int) -> c_int;
    fn ASIGetControlCaps(id: c_int, index: c_int, caps: *mut AsiControlCaps) -> c_int;
    fn ASIGetControlValue(id: c_int, ty: c_int, v: *mut c_long, auto: *mut c_int) -> c_int;
    fn ASISetControlValue(id: c_int, ty: c_int, v: c_long, auto: c_int) -> c_int;
    fn ASISetROIFormat(id: c_int, w: c_int, h: c_int, bin: c_int, ty: c_int) -> c_int;
    fn ASIGetROIFormat(id: c_int, w: *mut c_int, h: *mut c_int, bin: *mut c_int, ty: *mut c_int) -> c_int;
    fn ASISetStartPos(id: c_int, x: c_int, y: c_int) -> c_int;
    fn ASIGetStartPos(id: c_int, x: *mut c_int, y: *mut c_int) -> c_int;
    fn ASIGetDroppedFrames(id: c_int, n: *mut c_int) -> c_int;
    fn ASIStartVideoCapture(id: c_int) -> c_int;
    fn ASIStopVideoCapture(id: c_int) -> c_int;
    fn ASIGetVideoData(id: c_int, buf: *mut c_uchar, len: c_long, wait_ms: c_int) -> c_int;
    fn ASIStartExposure(id: c_int, dark: c_int) -> c_int;
    fn ASIStopExposure(id: c_int) -> c_int;
    fn ASIGetExpStatus(id: c_int, status: *mut c_int) -> c_int;
    fn ASIGetDataAfterExp(id: c_int, buf: *mut c_uchar, len: c_long) -> c_int;
    fn ASIGetSerialNumber(id: c_int, sn: *mut [c_uchar; 8]) -> c_int;
    fn ASIGetSDKVersion() -> *const c_char;
}

const TIMEOUT: c_int = 11;

fn check(code: c_int, what: &str) -> Result<()> {
    let msg = match code {
        0 => return Ok(()),
        1 => "invalid index or no camera connected",
        2 => "invalid ID",
        3 => "unsupported control",
        4 => "camera not open (udev permissions? already in use?)",
        5 => "camera unplugged",
        8 => "ROI size rejected",
        9 => "unsupported image format",
        10 => "ROI outside the sensor",
        11 => "timeout",
        12 => "stop the capture first",
        13 => "buffer too small",
        14 => "video mode is active",
        15 => "exposure in progress",
        16 => "general error (value out of range?)",
        17 => "wrong camera mode",
        _ => "unknown error",
    };
    bail!("{what}: {msg} (SDK code {code})")
}

fn cstr(s: &[c_char]) -> String {
    let bytes: Vec<u8> = s.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

const CONTROL_KEYS: [&str; 29] = [
    "gain", "exposure", "gamma", "wb_r", "wb_b", "offset", "bandwidth", "overclock", "temperature",
    "flip", "auto_max_gain", "auto_max_exp", "auto_target", "hardware_bin", "high_speed",
    "cooler_power", "target_temp", "cooler_on", "mono_bin", "fan_on", "pattern_adjust",
    "dew_heater", "fan_adjust", "power_led", "usbhub_reset", "gps_support", "gps_start", "gps_end",
    "rolling_interval",
];

fn kind_from(code: c_int) -> Option<Kind> {
    Some(match code {
        0 => Kind::Raw8,
        1 => Kind::Rgb24,
        2 => Kind::Raw16,
        3 => Kind::Y8,
        _ => return None,
    })
}

fn kind_code(k: Kind) -> c_int {
    match k {
        Kind::Raw8 => 0,
        Kind::Rgb24 => 1,
        Kind::Raw16 => 2,
        Kind::Y8 => 3,
    }
}

pub fn sdk_version() -> String {
    unsafe { CStr::from_ptr(ASIGetSDKVersion()) }.to_string_lossy().replace(", ", ".")
}

pub fn list() -> Vec<CameraInfo> {
    let n = unsafe { ASIGetNumOfConnectedCameras() };
    (0..n)
        .filter_map(|i| {
            let mut raw: AsiCameraInfo = unsafe { std::mem::zeroed() };
            check(unsafe { ASIGetCameraProperty(&mut raw, i) }, "reading camera properties").ok()?;
            Some(CameraInfo {
                name: cstr(&raw.name),
                id: raw.camera_id,
                serial: None,
                width: raw.max_width as u32,
                height: raw.max_height as u32,
                bayer: (raw.is_color != 0).then(|| match raw.bayer {
                    1 => Bayer::Bggr,
                    2 => Bayer::Grbg,
                    3 => Bayer::Gbrg,
                    _ => Bayer::Rggb,
                }),
                bins: raw.bins.iter().take_while(|b| **b > 0).map(|b| *b as u32).collect(),
                kinds: raw.formats.iter().map_while(|f| kind_from(*f)).collect(),
                pixel_um: raw.pixel_size,
                bit_depth: raw.bit_depth,
                e_per_adu: raw.elec_per_adu,
                cooled: raw.is_cooler != 0,
                usb3_camera: raw.is_usb3_camera != 0,
                usb3_host: raw.is_usb3_host != 0,
                trigger: raw.is_trigger != 0,
                simulated: false,
            })
        })
        .collect()
}

pub struct AsiCamera {
    info: CameraInfo,
    caps: Vec<ControlCaps>,
    format: Format,
    streaming: bool,
}

impl AsiCamera {
    pub fn open(index: usize) -> Result<Self> {
        let cams = list();
        if cams.is_empty() {
            bail!("no ZWO camera found; run `slitcam doctor` to diagnose, or add --sim to use the simulator");
        }
        let count = cams.len();
        let mut info = cams.into_iter().nth(index)
            .ok_or_else(|| anyhow!("no camera number {index} ({count} found)"))?;
        let id = info.id;
        check(unsafe { ASIOpenCamera(id) }, "opening the camera")
            .context("check the udev rules with `slitcam doctor`")?;
        // From here on, Drop closes the camera.
        let format = full_format(&info, 1, Kind::Raw8);
        let mut cam = AsiCamera { info: info.clone(), caps: vec![], format, streaming: false };
        check(unsafe { ASIInitCamera(id) }, "initialization")?;
        let mut sn = [0u8; 8];
        if unsafe { ASIGetSerialNumber(id, &mut sn) } == 0 {
            info.serial = Some(sn.iter().map(|b| format!("{b:02x}")).collect());
        }
        // Bandwidth reported before opening may be stale; re-reading is harmless.
        cam.info = info;
        let mut n = 0;
        check(unsafe { ASIGetNumOfControls(id, &mut n) }, "listing controls")?;
        for i in 0..n {
            let mut c: AsiControlCaps = unsafe { std::mem::zeroed() };
            check(unsafe { ASIGetControlCaps(id, i, &mut c) }, "reading a control")?;
            let key = CONTROL_KEYS.get(c.control_type as usize).map(|s| s.to_string())
                .unwrap_or_else(|| format!("ctrl_{}", c.control_type));
            cam.caps.push(ControlCaps {
                key,
                name: cstr(&c.name),
                description: cstr(&c.description),
                min: c.min as i64,
                max: c.max as i64,
                default: c.default as i64,
                auto: c.is_auto != 0,
                writable: c.is_writable != 0,
                id: c.control_type,
            });
        }
        cam.set_format(format)?;
        Ok(cam)
    }

    fn control_id(&self, key: &str) -> Result<c_int> {
        self.caps(key).map(|c| c.id).ok_or_else(|| anyhow!("control \"{key}\" does not exist on this camera"))
    }

    fn read_format(&self) -> Result<Format> {
        let (mut w, mut h, mut bin, mut ty, mut x, mut y) = (0, 0, 0, 0, 0, 0);
        let id = self.info.id;
        check(unsafe { ASIGetROIFormat(id, &mut w, &mut h, &mut bin, &mut ty) }, "reading the ROI")?;
        check(unsafe { ASIGetStartPos(id, &mut x, &mut y) }, "reading the ROI position")?;
        let kind = kind_from(ty).ok_or_else(|| anyhow!("unknown SDK format {ty}"))?;
        Ok(Format { x: x as u32, y: y as u32, w: w as u32, h: h as u32, bin: bin as u32, kind })
    }
}

impl Camera for AsiCamera {
    fn info(&self) -> &CameraInfo {
        &self.info
    }
    fn controls(&self) -> &[ControlCaps] {
        &self.caps
    }
    fn get(&self, key: &str) -> Result<ControlValue> {
        let (mut v, mut auto) = (0, 0);
        check(unsafe { ASIGetControlValue(self.info.id, self.control_id(key)?, &mut v, &mut auto) }, key)?;
        Ok(ControlValue { value: v as i64, auto: auto != 0 })
    }
    fn set(&mut self, key: &str, value: i64, auto: bool) -> Result<()> {
        let id = self.control_id(key)?;
        check(unsafe { ASISetControlValue(self.info.id, id, value as c_long, auto as c_int) }, key)
    }
    fn format(&self) -> Format {
        self.format
    }
    fn set_format(&mut self, f: Format) -> Result<Format> {
        let f = f.normalized(&self.info)?;
        let id = self.info.id;
        let moved_only = Format { x: self.format.x, y: self.format.y, ..f } == self.format;
        if !(moved_only && self.streaming) {
            let r = unsafe { ASISetROIFormat(id, f.w as c_int, f.h as c_int, f.bin as c_int, kind_code(f.kind)) };
            check(r, &format!("ROI {}x{} bin{} {:?}", f.w, f.h, f.bin, f.kind))?;
        }
        // ASISetROIFormat recentres the ROI, so the origin always has to be set again.
        check(unsafe { ASISetStartPos(id, f.x as c_int, f.y as c_int) }, "ROI position")?;
        self.format = self.read_format()?;
        Ok(self.format)
    }
    fn start(&mut self) -> Result<()> {
        check(unsafe { ASIStartVideoCapture(self.info.id) }, "starting the stream")?;
        self.streaming = true;
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        self.streaming = false;
        check(unsafe { ASIStopVideoCapture(self.info.id) }, "stopping the stream")
    }
    fn next_frame(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<bool> {
        // The SDK does not protect itself against short buffers.
        assert!(buf.len() >= self.format.frame_bytes());
        match unsafe { ASIGetVideoData(self.info.id, buf.as_mut_ptr(), buf.len() as c_long, timeout_ms) } {
            0 => Ok(true),
            TIMEOUT => Ok(false),
            e => check(e, "reading a frame").map(|_| false),
        }
    }
    fn dropped(&self) -> u64 {
        let mut n = 0;
        unsafe { ASIGetDroppedFrames(self.info.id, &mut n) };
        n.max(0) as u64
    }
    fn snap(&mut self, buf: &mut [u8], cancel: &AtomicBool) -> Result<bool> {
        assert!(buf.len() >= self.format.frame_bytes());
        let id = self.info.id;
        check(unsafe { ASIStartExposure(id, 0) }, "starting the exposure")?;
        loop {
            let mut status = 0;
            check(unsafe { ASIGetExpStatus(id, &mut status) }, "exposure status")?;
            match status {
                2 => break,
                1 => {}
                _ => bail!("the exposure failed (USB cable, power supply?)"),
            }
            if cancel.load(Ordering::Relaxed) {
                unsafe { ASIStopExposure(id) };
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        check(unsafe { ASIGetDataAfterExp(id, buf.as_mut_ptr(), buf.len() as c_long) }, "reading the exposure")?;
        Ok(true)
    }
}

impl Drop for AsiCamera {
    fn drop(&mut self) {
        unsafe {
            if self.streaming {
                ASIStopVideoCapture(self.info.id);
            }
            ASICloseCamera(self.info.id);
        }
    }
}
