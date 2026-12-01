//! Selects host compiler features for diagnostics and source scanning.

use core::str::from_utf8;
use std::{
    env::{
        var,
        var_os, //
    },
    ffi::OsString,
    process::{
        Command,
        Output, //
    }, //
};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RUSTC");
    println!("cargo:rerun-if-env-changed=RUSTC_BOOTSTRAP");

    println!("cargo:rustc-check-cfg=cfg(nightly_features)");
    println!("cargo:rustc-check-cfg=cfg(portable_simd)");

    if var("RUSTC_BOOTSTRAP").as_deref() != Ok("-1") && nightly_channel() == Some(true) {
        println!("cargo:rustc-cfg=nightly_features");

        // Cargo can build the macro without optimization even in a release build.
        if var("OPT_LEVEL").as_deref() == Ok("3") {
            println!("cargo:rustc-cfg=portable_simd");
        }
    }
}

fn nightly_channel() -> Option<bool> {
    let rustc: OsString = var_os("RUSTC")?;
    let version: Output = Command::new(rustc).arg("-vV").output().ok()?;

    if !version.status.success() {
        return None;
    }

    let text: &str = from_utf8(&version.stdout).ok()?;
    let release: &str = text
        .lines()
        .find_map(|line: &str| line.strip_prefix("release: "))?;

    Some(release.ends_with("-nightly") || release.ends_with("-dev"))
}
