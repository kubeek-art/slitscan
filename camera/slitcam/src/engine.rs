//! Capture engine. One thread owns the camera: it reads frames and applies commands between two
//! frames, so SDK calls are never concurrent. Consumers only see reference-counted frames.
use crate::camera::*;
use crate::frame::{Frame, FrameMeta, Pool};
use crate::record::{free_bytes, OutFormat, RecordSpec, Recorder};
use anyhow::{anyhow, bail, Result};
use crossbeam_channel::{bounded, unbounded, Receiver, Sender};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Reply = Sender<Result<(), String>>;

/// Partial format change; missing fields keep their current value.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct FormatReq {
    pub x: Option<u32>,
    pub y: Option<u32>,
    pub w: Option<u32>,
    pub h: Option<u32>,
    pub bin: Option<u32>,
    pub kind: Option<Kind>,
}

pub enum Cmd {
    Set { key: String, value: i64, auto: bool },
    Format(FormatReq),
    Start,
    Stop,
    Record(Box<RecordSpec>),
    RecordStop,
    Shutdown,
}

#[derive(Clone, Default, Serialize)]
pub struct RecStatus {
    pub active: bool,
    /// Capture is over but the queue is still being written.
    pub finishing: bool,
    pub format: Option<OutFormat>,
    pub base: String,
    pub dry_run: bool,
    pub elapsed_s: f64,
    pub received: u64,
    pub written: u64,
    pub mb_written: f64,
    pub mb_s: f64,
    /// Frames lost during this recording (SDK + full buffer).
    pub lost: u64,
    pub error: Option<String>,
    pub outputs: Vec<PathBuf>,
}

#[derive(Clone, Serialize)]
pub struct Status {
    pub streaming: bool,
    pub format: Format,
    pub controls: BTreeMap<String, ControlValue>,
    pub fps: f64,
    pub mb_s: f64,
    pub frames: u64,
    pub interval_ms_p50: f64,
    pub interval_ms_p99: f64,
    pub interval_ms_max: f64,
    pub dropped_sdk: u64,
    pub dropped_buffer: u64,
    pub buffer_used: usize,
    pub buffer_capacity: usize,
    pub disk_free_gb: Option<f64>,
    pub record: RecStatus,
    pub error: Option<String>,
}

pub struct Shared {
    pub info: CameraInfo,
    pub caps: Vec<ControlCaps>,
    pub status: Mutex<Status>,
    pub latest: Mutex<Option<Arc<Frame>>>,
    pub recorder: Mutex<Option<Arc<crate::record::RecStats>>>,
}

#[derive(Clone)]
pub struct Engine {
    tx: Sender<(Cmd, Reply)>,
    pub shared: Arc<Shared>,
}

pub struct EngineOptions {
    pub buffer_mb: usize,
    pub bayer: Option<Bayer>,
    pub out_dir: PathBuf,
}

impl Engine {
    pub fn spawn(cam: Box<dyn Camera>, opt: EngineOptions) -> Result<(Engine, std::thread::JoinHandle<()>)> {
        let mut controls = BTreeMap::new();
        for c in cam.controls() {
            if let Ok(v) = cam.get(&c.key) {
                controls.insert(c.key.clone(), v);
            }
        }
        let shared = Arc::new(Shared {
            info: cam.info().clone(),
            caps: cam.controls().to_vec(),
            status: Mutex::new(Status {
                streaming: false,
                format: cam.format(),
                controls,
                fps: 0.0,
                mb_s: 0.0,
                frames: 0,
                interval_ms_p50: 0.0,
                interval_ms_p99: 0.0,
                interval_ms_max: 0.0,
                dropped_sdk: 0,
                dropped_buffer: 0,
                buffer_used: 0,
                buffer_capacity: 0,
                disk_free_gb: None,
                record: RecStatus::default(),
                error: None,
            }),
            latest: Mutex::new(None),
            recorder: Mutex::new(None),
        });
        let (tx, rx) = unbounded();
        let sh = shared.clone();
        let join = std::thread::Builder::new().name("capture".into()).spawn(move || {
            let pool = Pool::new(cam.format().frame_bytes(), opt.buffer_mb);
            let scratch = vec![0; cam.format().frame_bytes()];
            let bayer = current_bayer(&*cam, opt.bayer);
            let mut w = Worker {
                cam, opt, sh: sh.clone(), pool, scratch, streaming: false, seq: 0, stats: Window::new(),
                dropped_buffer: 0, dropped_sdk_base: 0, rec: None, last_poll: Instant::now(), last_frame: Instant::now(), restarts: 0,
                exposure_us: 0,
                bayer,
            };
            let r = w.run(&rx);
            w.shutdown();
            let mut st = sh.status.lock().unwrap();
            st.streaming = false;
            if let Err(e) = r {
                st.error = Some(format!("{e:#}"));
            }
        })?;
        Ok((Engine { tx, shared }, join))
    }

    pub fn call(&self, cmd: Cmd) -> Result<()> {
        let (tx, rx) = bounded(1);
        let dead = || anyhow!("{}", self.shared.status.lock().unwrap().error.clone().unwrap_or("capture engine stopped".into()));
        self.tx.send((cmd, tx)).map_err(|_| dead())?;
        rx.recv().map_err(|_| dead())?.map_err(|e| anyhow!(e))
    }

    pub fn status(&self) -> Status {
        self.shared.status.lock().unwrap().clone()
    }
}

/// Frame intervals over the last period.
struct Window {
    start: Instant,
    last: Option<Instant>,
    intervals: Vec<f32>,
}

impl Window {
    fn new() -> Self {
        Window { start: Instant::now(), last: None, intervals: Vec::with_capacity(8192) }
    }
}

struct Recording {
    /// None once capture is over and the queue is draining.
    rec: Option<Recorder>,
    stats: Arc<crate::record::RecStats>,
    started: Instant,
    lost_base: u64,
    /// (lost frames, duration) frozen when the capture part ends.
    end: Option<(u64, f64)>,
    last_bytes: (Instant, u64),
}

struct Worker {
    cam: Box<dyn Camera>,
    opt: EngineOptions,
    sh: Arc<Shared>,
    pool: Pool,
    scratch: Vec<u8>,
    streaming: bool,
    seq: u64,
    stats: Window,
    dropped_buffer: u64,
    /// The SDK counter restarts from zero with the stream: accumulate it here.
    dropped_sdk_base: u64,
    rec: Option<Recording>,
    last_poll: Instant,
    last_frame: Instant,
    restarts: u32,
    exposure_us: i64,
    /// Cached: reading it means SDK calls.
    bayer: Option<Bayer>,
}

const STATS_PERIOD: Duration = Duration::from_millis(500);

impl Worker {
    fn run(&mut self, rx: &Receiver<(Cmd, Reply)>) -> Result<()> {
        self.exposure_us = self.cam.get("exposure").map_or(0, |v| v.value);
        loop {
            let cmd = if self.streaming { rx.try_recv().ok() } else { rx.recv_timeout(Duration::from_millis(100)).ok() };
            if let Some((cmd, reply)) = cmd {
                if matches!(cmd, Cmd::Shutdown) {
                    let _ = reply.send(Ok(()));
                    return Ok(());
                }
                let r = self.command(cmd);
                self.bayer = current_bayer(&*self.cam, self.opt.bayer);
                self.publish();
                let _ = reply.send(r.map_err(|e| format!("{e:#}")));
                continue;
            }
            if self.streaming {
                self.grab()?;
            }
            if self.stats.start.elapsed() >= STATS_PERIOD {
                self.publish();
            }
        }
    }

    fn grab(&mut self) -> Result<()> {
        // Short waits keep the engine responsive during long exposures.
        const WAIT_MS: i32 = 100;
        let mut buf = self.pool.take();
        let target = buf.as_mut().unwrap_or(&mut self.scratch);
        if !self.cam.next_frame(target, WAIT_MS)? {
            if let Some(b) = buf {
                let _ = self.pool.home.send(b);
            }
            let limit = Duration::from_micros(self.exposure_us.max(0) as u64) * 2 + Duration::from_secs(3);
            if self.last_frame.elapsed() > limit {
                self.restarts += 1;
                if self.restarts > 3 {
                    bail!("no more frames despite restarting the stream 3 times (USB cable, port, power supply?)");
                }
                eprintln!("no frame for {limit:?}: restarting the stream ({}/3)", self.restarts);
                self.stop()?;
                self.start()?;
            }
            return Ok(());
        }
        let now = Instant::now();
        self.last_frame = now;
        self.restarts = 0;
        self.seq += 1;
        if let Some(l) = self.stats.last.replace(now) {
            self.stats.intervals.push((now - l).as_secs_f32() * 1000.0);
        }
        let Some(buf) = buf else {
            // Consumers are late and the memory budget is exhausted.
            self.dropped_buffer += 1;
            return Ok(());
        };
        let meta = FrameMeta {
            seq: self.seq,
            unix_ns: chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0),
            format: self.cam.format(),
            bayer: self.bayer,
            exposure_us: self.exposure_us,
        };
        let frame = Arc::new(Frame::new(buf, meta, Some(self.pool.home.clone())));
        let recorder = self.rec.as_mut().and_then(|r| r.rec.as_mut());
        if recorder.is_some_and(|x| !x.push(&frame)) {
            self.end_recording();
        }
        let old = self.sh.latest.lock().unwrap().replace(frame);
        drop(old); // outside of the lock
        Ok(())
    }

    fn start(&mut self) -> Result<()> {
        if !self.streaming {
            self.cam.start()?;
            self.streaming = true;
            self.last_frame = Instant::now();
            self.stats = Window::new();
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        if self.streaming {
            self.dropped_sdk_base += self.cam.dropped();
            self.streaming = false;
            self.cam.stop()?;
        }
        Ok(())
    }

    fn lost(&self) -> u64 {
        self.dropped_buffer + self.dropped_sdk_base + if self.streaming { self.cam.dropped() } else { 0 }
    }

    fn command(&mut self, cmd: Cmd) -> Result<()> {
        let capturing = self.rec.as_ref().is_some_and(|r| r.rec.is_some());
        match cmd {
            Cmd::Set { key, value, auto } => {
                let c = self.cam.caps(&key).ok_or_else(|| anyhow!("control \"{key}\" does not exist on this camera"))?;
                if !c.writable {
                    bail!("\"{key}\" is read-only");
                }
                if auto && !c.auto {
                    bail!("\"{key}\" has no automatic mode");
                }
                if value < c.min || value > c.max {
                    bail!("\"{key}\": {value} is out of range [{}, {}]", c.min, c.max);
                }
                if capturing && matches!(key.as_str(), "flip" | "mono_bin" | "hardware_bin") {
                    bail!("stop the recording before changing \"{key}\"");
                }
                self.cam.set(&key, value, auto)?;
                let v = self.cam.get(&key)?;
                if key == "exposure" {
                    self.exposure_us = v.value;
                    self.last_frame = Instant::now();
                }
                self.sh.status.lock().unwrap().controls.insert(key, v);
            }
            Cmd::Format(r) => {
                let old = self.cam.format();
                let bin = r.bin.unwrap_or(old.bin);
                let scale = |v: u32| v * old.bin / bin.max(1);
                let new = Format {
                    x: r.x.unwrap_or(scale(old.x)),
                    y: r.y.unwrap_or(scale(old.y)),
                    w: r.w.unwrap_or(scale(old.w)),
                    h: r.h.unwrap_or(scale(old.h)),
                    bin,
                    kind: r.kind.unwrap_or(old.kind),
                }.normalized(self.cam.info())?;
                if new == old {
                    return Ok(());
                }
                if self.streaming && (Format { x: old.x, y: old.y, ..new }) == old {
                    self.cam.set_format(new)?; // moving the ROI is allowed while streaming
                    return Ok(());
                }
                if capturing {
                    bail!("stop the recording before changing the ROI or the format");
                }
                let was = self.streaming;
                self.stop()?;
                let r = self.cam.set_format(new);
                if r.is_err() {
                    self.cam.set_format(old)?;
                }
                *self.sh.latest.lock().unwrap() = None;
                let n = self.cam.format().frame_bytes();
                self.pool = Pool::new(n, self.opt.buffer_mb);
                self.scratch = vec![0; n];
                if was {
                    self.start()?;
                }
                r?;
            }
            Cmd::Start => self.start()?,
            Cmd::Stop => {
                self.end_recording();
                self.stop()?;
            }
            Cmd::Record(spec) => {
                if self.rec.as_ref().is_some_and(|r| !r.stats.finished.load(Relaxed)) {
                    bail!("a recording is already running");
                }
                self.start()?;
                let (fps, context) = {
                    let st = self.sh.status.lock().unwrap();
                    let c = serde_json::json!({ "camera": self.sh.info, "format": st.format, "controls": st.controls, "fps": st.fps, "bayer": self.bayer });
                    (if st.fps > 0.0 { st.fps } else { 25.0 }, c)
                };
                let rec = Recorder::start(*spec, self.sh.info.name.clone(), fps, context)?;
                *self.sh.recorder.lock().unwrap() = Some(rec.stats.clone());
                self.rec = Some(Recording {
                    stats: rec.stats.clone(),
                    started: rec.started,
                    lost_base: self.lost(),
                    end: None,
                    last_bytes: (Instant::now(), 0),
                    rec: Some(rec),
                });
                self.sh.status.lock().unwrap().record = RecStatus::default();
            }
            Cmd::RecordStop => self.end_recording(),
            Cmd::Shutdown => unreachable!(),
        }
        Ok(())
    }

    /// Closes the queue; the recorder thread then drains it and finalizes the files.
    fn end_recording(&mut self) {
        let lost = self.lost();
        if let Some(r) = self.rec.as_mut() {
            if r.rec.take().is_some() {
                r.end = Some((lost - r.lost_base, r.started.elapsed().as_secs_f64()));
            }
        }
    }

    fn publish(&mut self) {
        if self.rec.as_ref().is_some_and(|r| r.rec.is_some() && r.stats.failed()) {
            self.end_recording();
        }
        let sensors = self.last_poll.elapsed() > Duration::from_secs(2);
        if sensors {
            self.last_poll = Instant::now();
        }
        let lost = self.lost();
        let sdk = lost - self.dropped_buffer;
        let mut st = self.sh.status.lock().unwrap();
        st.streaming = self.streaming;
        st.format = self.cam.format();
        // Commands also land here: only close the measuring window once it is long enough.
        let dt = self.stats.start.elapsed();
        if dt >= STATS_PERIOD {
            let iv = &mut self.stats.intervals;
            if !iv.is_empty() {
                // Mean of intervals rather than count/period: exact at low frame rates too.
                st.fps = iv.len() as f64 * 1000.0 / iv.iter().map(|v| *v as f64).sum::<f64>().max(1e-9);
                iv.sort_unstable_by(f32::total_cmp);
                st.interval_ms_p50 = iv[iv.len() / 2] as f64;
                st.interval_ms_p99 = iv[iv.len() * 99 / 100] as f64;
                st.interval_ms_max = iv[iv.len() - 1] as f64;
            } else if !self.streaming || self.last_frame.elapsed() > Duration::from_micros(self.exposure_us as u64 * 2) + Duration::from_secs(1) {
                st.fps = 0.0;
            }
            st.mb_s = st.fps * self.cam.format().frame_bytes() as f64 / 1e6;
            iv.clear();
            self.stats.start = Instant::now();
        }
        st.frames = self.seq;
        st.dropped_sdk = sdk;
        st.dropped_buffer = self.dropped_buffer;
        st.buffer_used = self.pool.in_use();
        st.buffer_capacity = self.pool.capacity;
        if sensors {
            st.disk_free_gb = free_bytes(&self.opt.out_dir).map(|b| b as f64 / 1e9);
            for c in self.cam.controls() {
                // Settings only change through us, except automatic and read-only ones.
                if !c.writable || st.controls.get(&c.key).is_some_and(|v| v.auto) {
                    if let Ok(v) = self.cam.get(&c.key) {
                        if c.key == "exposure" {
                            self.exposure_us = v.value;
                        }
                        st.controls.insert(c.key.clone(), v);
                    }
                }
            }
        }
        if let Some(r) = self.rec.as_mut() {
            let s = &r.stats;
            let bytes = s.bytes.load(Relaxed);
            let finished = s.finished.load(Relaxed);
            let sr = &mut st.record;
            let age = r.last_bytes.0.elapsed().as_secs_f64();
            if age > 0.4 {
                sr.mb_s = (bytes - r.last_bytes.1) as f64 / 1e6 / age;
                r.last_bytes = (Instant::now(), bytes);
            }
            if let Some(rec) = &r.rec {
                sr.format = Some(rec.spec.format);
                sr.base = rec.base.clone();
                sr.dry_run = rec.spec.dry_run;
            }
            sr.active = r.rec.is_some();
            (sr.lost, sr.elapsed_s) = r.end.unwrap_or((lost - r.lost_base, r.started.elapsed().as_secs_f64()));
            sr.elapsed_s = sr.elapsed_s.max(1e-3);
            sr.finishing = !sr.active && !finished;
            sr.received = s.received.load(Relaxed);
            sr.written = s.written.load(Relaxed);
            sr.mb_written = bytes as f64 / 1e6;
            sr.error = s.error.lock().unwrap().clone();
            sr.outputs = s.outputs.lock().unwrap().clone();
        }
    }

    /// Closes the recording properly, then releases the camera with the cooler off.
    fn shutdown(&mut self) {
        self.end_recording();
        if let Some(r) = &self.rec {
            while !r.stats.finished.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let _ = self.stop();
        if self.cam.get("cooler_on").is_ok_and(|v| v.value != 0) {
            let _ = self.cam.set("cooler_on", 0, false);
        }
        self.publish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::SerReader;
    use crate::sim::SimCamera;
    use std::sync::atomic::AtomicBool;

    /// Unplugged after `left` frames.
    struct Flaky(SimCamera, u32);
    impl Camera for Flaky {
        fn info(&self) -> &CameraInfo { self.0.info() }
        fn controls(&self) -> &[ControlCaps] { self.0.controls() }
        fn get(&self, k: &str) -> Result<ControlValue> { self.0.get(k) }
        fn set(&mut self, k: &str, v: i64, a: bool) -> Result<()> { self.0.set(k, v, a) }
        fn format(&self) -> Format { self.0.format() }
        fn set_format(&mut self, f: Format) -> Result<Format> { self.0.set_format(f) }
        fn start(&mut self) -> Result<()> { self.0.start() }
        fn stop(&mut self) -> Result<()> { self.0.stop() }
        fn dropped(&self) -> u64 { 0 }
        fn snap(&mut self, b: &mut [u8], c: &AtomicBool) -> Result<bool> { self.0.snap(b, c) }
        fn next_frame(&mut self, b: &mut [u8], t: i32) -> Result<bool> {
            if self.1 == 0 {
                bail!("camera unplugged");
            }
            let r = self.0.next_frame(b, t)?;
            self.1 -= r as u32;
            Ok(r)
        }
    }

    #[test]
    fn unplugging_keeps_the_recording_readable() {
        let dir = std::env::temp_dir().join(format!("slitcam-test-{}-unplug", std::process::id()));
        let mut cam = SimCamera::new();
        cam.set("exposure", 2000, false).unwrap();
        cam.set_format(Format { x: 0, y: 0, w: 64, h: 16, bin: 1, kind: Kind::Raw8 }).unwrap();
        let opt = EngineOptions { buffer_mb: 1, bayer: None, out_dir: dir.clone() };
        let (e, join) = Engine::spawn(Box::new(Flaky(cam, 100)), opt).unwrap();
        let mut spec: RecordSpec = serde_json::from_str(r#"{"format":"ser"}"#).unwrap();
        spec.dir = dir.clone();
        e.call(Cmd::Record(Box::new(spec))).unwrap();
        // Resizing would corrupt the file: refused. Moving is allowed.
        assert!(e.call(Cmd::Format(FormatReq { h: Some(8), ..Default::default() })).is_err());
        e.call(Cmd::Format(FormatReq { y: Some(100), ..Default::default() })).unwrap();
        join.join().unwrap();
        let st = e.status();
        assert_eq!(st.error.as_deref(), Some("camera unplugged"));
        assert!(e.call(Cmd::Start).is_err());
        assert_eq!((st.record.active, st.record.finishing, st.record.written), (false, false, 100));
        let r = SerReader::open(&st.record.outputs[0]).unwrap();
        assert_eq!(r.count, 100);
        assert!(r.fps().is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
