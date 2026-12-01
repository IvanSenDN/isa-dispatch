//! AArch32 compiler and Linux/Android runtime features.

macro_rules! with_target_features {
    ($consume:ident $(, $arg:ident)*) => {
        $consume! {
            $($arg)*
            runtime []
            detector_only ["aes", "crc", "dotprod", "i8mm", "neon", "pmull", "sha2"]
            build []
            other [
                "aclass",
                "acquire-release",
                "aes",
                "crc",
                "crt-static",
                "d32",
                "dotprod",
                "dsp",
                "fp-armv8",
                "fp16",
                "fp64",
                "fpregs",
                "i8mm",
                "mclass",
                "mve",
                "mve.fp",
                "neon",
                "rclass",
                "sha2",
                "soft-float",
                "thumb-mode",
                "thumb2",
                "trustzone",
                "v5te",
                "v6",
                "v6k",
                "v6m",
                "v6t2",
                "v7",
                "v8",
                "v8.1m.main",
                "v8m",
                "v8m.main",
                "vfp2",
                "vfp2sp",
                "vfp3",
                "vfp4",
                "virtualization",
            ]
        }
    };
}

with_target_features!(target_feature_catalog);

#[cfg(target_arch = "arm")]
pub(crate) use with_target_features;
