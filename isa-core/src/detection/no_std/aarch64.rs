//! Cached ARM instruction-set checks for builds without std.

#[cfg(target_vendor = "apple")]
use super::os::darwin::detect_aarch64;

#[cfg(any(target_os = "linux", target_os = "android"))]
use super::os::linux::detect_aarch64;

#[cfg(target_os = "windows")]
use super::os::windows::detect_aarch64;

use crate::cache::snapshot::Cache;

static CAPABILITIES: Cache<Features> = Cache::new();

macro_rules! features {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        #[derive(Clone, Copy)]
        #[repr(u8)]
        pub(in crate::detection::no_std) enum Feature {
            $($variant),+
        }

        impl Feature {
            fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

features! {
    Aes => "aes",
    Bf16 => "bf16",
    Bti => "bti",
    Crc => "crc",
    Dit => "dit",
    Dotprod => "dotprod",
    Dpb => "dpb",
    Dpb2 => "dpb2",
    F32mm => "f32mm",
    F64mm => "f64mm",
    Fcma => "fcma",
    Fhm => "fhm",
    Flagm => "flagm",
    Fp => "fp",
    Fp16 => "fp16",
    Frintts => "frintts",
    I8mm => "i8mm",
    Jsconv => "jsconv",
    Lse => "lse",
    Lse2 => "lse2",
    Mte => "mte",
    Neon => "neon",
    Paca => "paca",
    Pacg => "pacg",
    Pmull => "pmull",
    Rand => "rand",
    Rcpc => "rcpc",
    Rcpc2 => "rcpc2",
    Rdm => "rdm",
    Sb => "sb",
    Sha2 => "sha2",
    Sha3 => "sha3",
    Sm4 => "sm4",
    Ssbs => "ssbs",
    Sve => "sve",
    Sve2 => "sve2",
    Sve2Aes => "sve2-aes",
    Sve2Bitperm => "sve2-bitperm",
    Sve2Sha3 => "sve2-sha3",
    Sve2Sm4 => "sve2-sm4",
}

#[derive(Clone, Copy, Default)]
pub(in crate::detection::no_std) struct Features(u64);

impl Features {
    fn contains(self, feature: Feature) -> bool {
        self.0 & (1 << feature as u8) != 0
    }

    pub(in crate::detection::no_std) fn set(&mut self, feature: Feature, present: bool) {
        if present {
            self.0 |= 1 << feature as u8;
        }
    }
}

pub(super) fn supports(name: &str) -> bool {
    let feature: Option<Feature> = Feature::from_name(name);
    feature
        .is_some_and(|feature: Feature| CAPABILITIES.get_or_init(detect_aarch64).contains(feature))
}
