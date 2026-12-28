//! Installation diagnosis: USB link, permissions, kernel buffers, tools.
use std::fs;
use std::path::Path;

fn line(ok: Option<bool>, what: &str, detail: &str) {
    let mark = match ok {
        Some(true) => "✔",
        Some(false) => "✘",
        None => "•",
    };
    println!("{mark} {what}: {detail}");
}

/// Returns true when everything required is fine.
pub fn run() -> bool {
    let mut good = true;
    line(None, "ZWO SDK", &crate::asi::sdk_version());
    let read = |p: &Path| fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default();

    let mem: u32 = read(Path::new("/sys/module/usbcore/parameters/usbfs_memory_mb")).parse().unwrap_or(0);
    // The udev rule raises it when a camera is plugged in, so a low value alone is only a hint.
    line(Some(mem == 0 || mem >= 200), "USB buffer memory (usbfs_memory_mb)", &match mem {
        0 => "no limit".into(),
        200.. => format!("{mem} MB, enough for full speed"),
        _ => format!("{mem} MB, 200 needed (set by the udev rule when the camera is plugged in)"),
    });

    let rule = ["/etc/udev/rules.d", "/lib/udev/rules.d", "/usr/lib/udev/rules.d"].iter()
        .filter_map(|d| fs::read_dir(d).ok()).flatten().flatten().map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "rules") && { let s = read(p); s.contains("03c3") && s.contains("usbfs_memory_mb") });
    good &= rule.is_some();
    line(Some(rule.is_some()), "udev rule", &rule.map_or("missing, run scripts/install-camera.sh".into(), |p| p.display().to_string()));

    let mut found = false;
    for d in fs::read_dir("/sys/bus/usb/devices").into_iter().flatten().flatten().map(|e| e.path()) {
        if read(&d.join("idVendor")) != "03c3" {
            continue;
        }
        found = true;
        let speed: f64 = read(&d.join("speed")).parse().unwrap_or(0.0);
        let name = format!("{} (03c3:{})", read(&d.join("product")), read(&d.join("idProduct")));
        line(Some(speed >= 5000.0), &name, &format!("{speed} Mbit/s{}", if speed < 5000.0 { ", USB 2 link: try another port or cable" } else { " (USB 3)" }));
        let node = format!("/dev/bus/usb/{:0>3}/{:0>3}", read(&d.join("busnum")), read(&d.join("devnum")));
        let rw = fs::OpenOptions::new().read(true).write(true).open(&node);
        good &= rw.is_ok();
        line(Some(rw.is_ok()), "access", &match rw {
            Ok(_) => format!("{node} is accessible"),
            Err(e) => format!("{node}: {e} (udev rule installed? camera plugged in again? logged in again?)"),
        });
    }
    if !found {
        good = false;
        line(Some(false), "camera", "no ZWO device (03c3) on the USB bus");
    }
    for c in crate::asi::list() {
        line(Some(true), "seen by the SDK", &format!("{} {}x{}", c.name, c.width, c.height));
    }
    let ff = std::process::Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success());
    line(Some(ff), "ffmpeg", if ff { "found" } else { "missing (only needed for mp4, hevc, prores, ffv1)" });
    good
}
