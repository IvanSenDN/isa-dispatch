//! Detects the compiler support needed by generated dispatch profiles.

extern crate alloc;

use alloc::string::String;
use core::str::from_utf8;
use std::{
    env::{
        var,
        var_os, //
    },
    ffi::OsStr,
    process::{
        Command,
        Output, //
    }, //
};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RUSTC");

    println!("cargo:rustc-check-cfg=cfg(rustc_at_least_1_89)");
    println!("cargo:rustc-check-cfg=cfg(rustc_at_least_1_93)");
    println!("cargo:rustc-check-cfg=cfg(rustc_at_least_1_94)");
    println!("cargo:rustc-check-cfg=cfg(rustc_at_least_1_95)");

    register_target_feature_cfgs();

    let Some(rustc) = var_os("RUSTC") else {
        return;
    };

    let Some((major, minor, prerelease)) = compiler_release(&rustc) else {
        return;
    };

    if (major, minor) > (1, 89) || (major, minor) == (1, 89) && !prerelease {
        println!("cargo:rustc-cfg=rustc_at_least_1_89");
    } else {
        let targets: String = builtin_x86_64_targets(&rustc).unwrap_or_default();
        println!("cargo:rustc-env=ISA_BUILTIN_X86_64_TARGETS={targets}");
    }

    if (major, minor) > (1, 93) || (major, minor) == (1, 93) && !prerelease {
        println!("cargo:rustc-cfg=rustc_at_least_1_93");
    }

    if (major, minor) > (1, 94) || (major, minor) == (1, 94) && !prerelease {
        println!("cargo:rustc-cfg=rustc_at_least_1_94");
    }

    if (major, minor) > (1, 95) || (major, minor) == (1, 95) && !prerelease {
        println!("cargo:rustc-cfg=rustc_at_least_1_95");
    }
}

fn builtin_x86_64_targets(rustc: &OsStr) -> Option<String> {
    let output: Output = Command::new(rustc)
        .args(["--print", "target-list"])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let listed: &str = from_utf8(&output.stdout).ok()?;
    let mut targets: String = String::new();

    for target in listed
        .lines()
        .filter(|target: &&str| target.starts_with("x86_64"))
    {
        if !targets.is_empty() {
            targets.push(',');
        }
        targets.push_str(target);
    }

    Some(targets)
}

fn register_target_feature_cfgs() {
    // Rust 1.85 does not recognize every cfg of the newer feature catalogs.
    // Native detection can still report these features where supported.
    let features: &[&str] = match var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86" | "x86_64") => &["kl", "widekl"],
        Ok("loongarch32" | "loongarch64") => &["div32", "lam-bh", "lamcas", "ld-seq-sa", "scq"],
        Ok("riscv32" | "riscv64") => &[
            "b",
            "za128rs",
            "za64rs",
            "zacas",
            "zama16b",
            "zawrs",
            "zca",
            "zcb",
            "zcmop",
            "zic64b",
            "zicbom",
            "zicbop",
            "zicboz",
            "ziccamoa",
            "ziccif",
            "zicclsm",
            "ziccrse",
            "zicntr",
            "zicond",
            "zicsr",
            "zifencei",
            "zihintntl",
            "zihintpause",
            "zihpm",
            "zimop",
            "ztso",
        ],
        Ok("s390x") => &[
            "miscellaneous-extensions-2",
            "miscellaneous-extensions-3",
            "miscellaneous-extensions-4",
            "nnp-assist",
            "vector-enhancements-1",
            "vector-enhancements-2",
            "vector-enhancements-3",
            "vector-packed-decimal",
            "vector-packed-decimal-enhancement",
            "vector-packed-decimal-enhancement-2",
            "vector-packed-decimal-enhancement-3",
        ],
        _ => &[],
    };

    for feature in features {
        println!("cargo:rustc-check-cfg=cfg(target_feature, values({feature:?}))");
    }
}

fn compiler_release(rustc: &OsStr) -> Option<(u32, u32, bool)> {
    let info: Output = Command::new(rustc).arg("-vV").output().ok()?;

    if !info.status.success() {
        return None;
    }

    let text: &str = from_utf8(&info.stdout).ok()?;
    let release: &str = text
        .lines()
        .find_map(|line: &str| line.strip_prefix("release: "))?;
    let (version, prerelease): (&str, bool) = release
        .split_once('-')
        .map_or((release, false), |(version, _)| (version, true));
    let mut parts = version.split('.');

    Some((
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        prerelease,
    ))
}
