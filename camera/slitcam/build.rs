//! Links the ZWO SDK. The static archive is used so that the result is one self-contained binary.
use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=ASI_SDK_DIR");
    let root = env::var_os("ASI_SDK_DIR").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../ASI_linux_mac_SDK_V1.42")
    });
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let sub = match (os.as_str(), arch.as_str()) {
        ("linux", "x86_64") => "x64",
        ("linux", "aarch64") => "armv8",
        _ => panic!("unsupported target: {os}/{arch} (x86_64 or aarch64 on Linux)"),
    };
    let lib = root.join("lib").join(sub);
    let archive = lib.join("libASICamera2.a");
    if !archive.exists() {
        panic!("ZWO SDK not found: {} (set ASI_SDK_DIR)", archive.display());
    }
    println!("cargo:rerun-if-changed={}", archive.display());
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static=ASICamera2");
    println!("cargo:rustc-link-lib=dylib=stdc++");
    // The archive registers its C++ constructors in the legacy .ctors section. GNU ld turns it
    // into .init_array, but rust-lld (the default on x86_64) ignores it: the SDK mutexes would
    // never be initialized and ASIInitCamera would deadlock.
    println!("cargo:rustc-link-arg=-fuse-ld=bfd");
}
