//! Tests that need a real camera. They are ignored by `cargo test`, which only uses the simulator.
//! Run them with scripts/test-hardware.sh. They never touch the cooler nor write to the camera.
use crate::asi::AsiCamera;
use crate::camera::*;
use crate::engine::{Cmd, Engine, EngineOptions, FormatReq};
use crate::formats::SerReader;
use crate::record::RecordSpec;
use crate::sim::SimCamera;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn camera(exposure_us: i64) -> AsiCamera {
    let mut c = AsiCamera::open(0).expect("a ZWO camera must be plugged in");
    for (k, v) in [("exposure", exposure_us), ("gain", 200), ("flip", 0), ("high_speed", 0)] {
        c.set(k, v, false).unwrap();
    }
    let max = c.caps("bandwidth").unwrap().max;
    c.set("bandwidth", max, false).unwrap();
    c
}

fn roi(c: &AsiCamera, w: u32, h: u32, kind: Kind) -> Format {
    let i = c.info();
    Format { x: (i.width - w) / 2, y: (i.height - h) / 2, w, h, bin: 1, kind }
}

/// Opening twice in a row catches SDK initialization deadlocks and handles left open.
#[test]
#[ignore = "needs a real camera"]
fn hardware_open_close() {
    for _ in 0..2 {
        let c = camera(1000);
        assert!(c.info().usb3_host, "not on a USB 3 port");
        assert!(c.controls().len() > 5);
    }
}

/// The simulator must stay an honest model of the camera. ASI585 only.
#[test]
#[ignore = "needs a real camera"]
fn hardware_frame_rates_match_the_model() {
    let mut c = camera(32);
    if !c.info().name.contains("ASI585") {
        eprintln!("skipped: the timing model is for the ASI585, not {}", c.info().name);
        return;
    }
    let mut sim = SimCamera::new();
    sim.set("exposure", 32, false).unwrap();
    sim.set("bandwidth", 100, false).unwrap();
    println!("{:>12} {:>7} {:>10} {:>10}", "ROI", "type", "measured", "model");
    for (w, h, kind) in [
        (3840, 2160, Kind::Raw8), (3840, 480, Kind::Raw8), (3840, 64, Kind::Raw8), (3840, 2, Kind::Raw8),
        (16, 2160, Kind::Raw8), (3840, 2160, Kind::Raw16), (3840, 64, Kind::Raw16), (3840, 2, Kind::Raw16),
    ] {
        let f = c.set_format(roi(&c, w, h, kind)).unwrap();
        assert_eq!((f.w, f.h), (w, h));
        sim.set_format(f).unwrap();
        let model = 1.0 / sim.frame_time().as_secs_f64();
        let mut buf = vec![0; f.frame_bytes()];
        c.start().unwrap();
        let (fps, _, lost) = crate::measure(&mut c, &mut buf, 1.0, &AtomicBool::new(false)).unwrap().expect("no frame");
        c.stop().unwrap();
        println!("{:>12} {:>7} {fps:>10.1} {model:>10.1}", format!("{w}x{h}"), format!("{kind:?}"));
        // Short RAW16 frames are limited by USB, which varies from run to run (743 to 760 fps seen).
        let tolerance = if (h, kind) == (64, Kind::Raw16) { 0.08 } else { 0.03 };
        assert!((fps / model - 1.0).abs() < tolerance, "{w}x{h} {kind:?}: {fps:.1} fps, model says {model:.1}");
        assert_eq!(lost, 0);
    }
}

/// Thin frames must hold live data: sensor noise makes two real frames differ.
#[test]
#[ignore = "needs a real camera"]
fn hardware_thin_rois_are_live() {
    let mut c = camera(500);
    c.set("gain", 400, false).unwrap();
    for (w, h) in [(3840, 2), (16, 2160)] {
        let f = c.set_format(roi(&c, w, h, Kind::Raw8)).unwrap();
        let (mut a, mut b) = (vec![0; f.frame_bytes()], vec![0; f.frame_bytes()]);
        c.start().unwrap();
        for _ in 0..20 {
            assert!(c.next_frame(&mut a, 1000).unwrap());
            assert!(c.next_frame(&mut b, 1000).unwrap());
            assert!(a != b, "{w}x{h}: repeated frame");
        }
        c.stop().unwrap();
    }
}

/// Mirroring moves the Bayer phase as `current_bayer` says. Needs some light.
#[test]
#[ignore = "needs a real camera"]
fn hardware_flip_shifts_the_bayer_pattern() {
    let mut c = camera(40_000);
    let f = c.set_format(full_format(c.info(), 1, Kind::Raw8)).unwrap();
    let mut buf = vec![0; f.frame_bytes()];
    let mut reference = None;
    for flip in 0..4 {
        c.set("flip", flip, false).unwrap();
        assert!(c.snap(&mut buf, &AtomicBool::new(false)).unwrap());
        let cell = current_bayer(&c, None).unwrap().cell();
        let (mut sum, mut n) = ([0f64; 3], [0f64; 3]);
        for (i, v) in buf.iter().enumerate() {
            let colour = cell[(i / f.w as usize & 1) * 2 + (i & 1)] as usize;
            sum[colour] += *v as f64;
            n[colour] += 1.0;
        }
        let mean: Vec<f64> = (0..3).map(|i| sum[i] / n[i]).collect();
        println!("flip {flip}: mean R, G, B = {mean:.1?}");
        let r = reference.get_or_insert(mean.clone());
        if (r[0] - r[2]).abs() < 3.0 {
            eprintln!("inconclusive: red and blue too close, light the scene with a warm lamp");
            break;
        }
        for (a, b) in mean.iter().zip(r.iter()) {
            assert!((a - b).abs() < 1.0 + (r[0] - r[2]).abs() * 0.2, "flip {flip} mixes colours");
        }
    }
    c.set("flip", 0, false).unwrap();
}

/// Whole pipeline: full-rate recording while settings change. Writes about 1.2 GB to the
/// temporary directory (TMPDIR) and removes it.
#[test]
#[ignore = "needs a real camera"]
fn hardware_record_without_loss() {
    let dir = std::env::temp_dir().join(format!("slitcam-hw-{}", std::process::id()));
    let opt = EngineOptions { buffer_mb: 1024, bayer: None, out_dir: dir.clone() };
    let (e, join) = Engine::spawn(Box::new(camera(5000)), opt).unwrap();
    let mut spec: RecordSpec = serde_json::from_str(r#"{"format":"ser","duration_s":3}"#).unwrap();
    spec.dir = dir.clone();
    e.call(Cmd::Record(Box::new(spec))).unwrap();
    let t0 = Instant::now();
    let mut gain = 100;
    let st = loop {
        std::thread::sleep(Duration::from_millis(100));
        gain += 10;
        e.call(Cmd::Set { key: "gain".into(), value: gain, auto: false }).unwrap();
        let st = e.status();
        assert!(st.error.is_none() && t0.elapsed() < Duration::from_secs(20), "{:?}", st.error);
        if !st.record.active && !st.record.finishing {
            break st;
        }
    };
    // Thin ROI, then moving it while streaming.
    e.call(Cmd::Format(FormatReq { h: Some(2), y: Some(1000), ..Default::default() })).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    e.call(Cmd::Format(FormatReq { y: Some(500), ..Default::default() })).unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    let thin = e.status();
    e.call(Cmd::Shutdown).unwrap();
    join.join().unwrap();
    let rd = SerReader::open(&st.record.outputs[0]).unwrap();
    println!("{} frames at {:.1} fps, {} lost; thin ROI at y={}: {:.0} fps", rd.count, rd.fps().unwrap(), st.record.lost, thin.format.y, thin.fps);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!((st.record.lost, st.record.error), (0, None));
    assert_eq!(rd.count, st.record.written);
    assert_eq!((thin.format.h, thin.format.y), (2, 500));
    assert!(thin.fps > 150.0);
}
