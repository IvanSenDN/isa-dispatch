//! AArch64 specialization profiles.

/// The NEON profile ID.
pub const NEON: u8 = 0;

/// The SVE profile ID.
pub const SVE: u8 = 1;

/// The SVE2 profile ID.
pub const SVE2: u8 = 2;

/// The baseline specialization for AArch64.
pub const BASELINE: u8 = NEON;

/// AArch64 profile IDs and their comma-separated target features.
/// An entry with `None` is reserved. The macro generates entries for profiles with features.
pub const PROFILES: &[(u8, Option<&str>)] = &[
    (NEON, Some("neon")),
    (SVE, Some("sve")),
    (SVE2, Some("sve2")),
];

// Rust target features and stable detector names from rustc 1.100.0.
macro_rules! with_target_features {
    ($consume:ident $(, $arg:ident)*) => {
        $consume! {
            $($arg)*
            runtime [
                "aes",
                "bf16",
                "bti",
                "crc",
                "dit",
                "dotprod",
                "dpb",
                "dpb2",
                "f32mm",
                "f64mm",
                "fcma",
                "fhm",
                "flagm",
                "fp16",
                "frintts",
                "i8mm",
                "jsconv",
                "lse",
                "mte",
                "neon",
                "paca",
                "pacg",
                "rand",
                "rcpc",
                "rcpc2",
                "rdm",
                "sb",
                "sha2",
                "sha3",
                "sm4",
                "ssbs",
                "sve",
                "sve2",
                "sve2-aes",
                "sve2-bitperm",
                "sve2-sha3",
                "sve2-sm4",
            ]
            detector_only [
                "fp",
                "lse2",
                "pmull",
                "tme",
            ]
            build [
                "lor",
                "pan",
                "pmuv3",
                "ras",
                "spe",
                "vh",
            ]
            other [
                "crt-static",
                "cssc",
                "ecv",
                "faminmax",
                "flagm2",
                "fp8",
                "fp8dot2",
                "fp8dot4",
                "fp8fma",
                "hbc",
                "lse128",
                "lse2",
                "lut",
                "mops",
                "outline-atomics",
                "pauth-lr",
                "rcpc3",
                "sme",
                "sme-b16b16",
                "sme-f16f16",
                "sme-f64f64",
                "sme-f8f16",
                "sme-f8f32",
                "sme-fa64",
                "sme-i16i64",
                "sme-lutv2",
                "sme2",
                "sme2p1",
                "ssve-fp8dot2",
                "ssve-fp8dot4",
                "ssve-fp8fma",
                "sve-b16b16",
                "sve2p1",
                "v8.1a",
                "v8.2a",
                "v8.3a",
                "v8.4a",
                "v8.5a",
                "v8.6a",
                "v8.7a",
                "v8.8a",
                "v8.9a",
                "v9.1a",
                "v9.2a",
                "v9.3a",
                "v9.4a",
                "v9.5a",
                "v9a",
                "wfxt",
            ]
        }
    };
}

with_target_features!(target_feature_catalog);

#[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
pub(crate) use with_target_features;
