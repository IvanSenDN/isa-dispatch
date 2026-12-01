//! LoongArch32 and LoongArch64 feature names shared with code generation.

/// The 128-bit LSX profile ID.
pub const LSX: u8 = 1;

/// The 256-bit LASX profile ID.
pub const LASX: u8 = 2;

macro_rules! with_features {
    ($consume:ident) => {
        $consume! {
            ["lsx", "lasx"]
            ["f", "d", "frecipe", "div32", "lam-bh", "lamcas", "ld-seq-sa", "scq", "lbt", "lvz"]
        }
    };
}

macro_rules! define_profiles {
    ([$($profile:tt),+] [$($extension:tt),+]) => {
        /// SIMD profiles in ascending order. LASX implies LSX, which implies double-precision floating point.
        pub const PROFILES: &[&str] = &[$($profile),+];

        /// Additional features queryable individually alongside the SIMD profiles.
        pub const EXTENSIONS: &[&str] = &[$($extension),+];
    };
}

with_features!(define_profiles);

// Rust target features and stable detector names from rustc 1.100.0.
macro_rules! with_target_features {
    ($consume:ident $(, $arg:ident)*) => {
        $consume! {
            $($arg)*
            runtime []
            native [
                "d",
                "div32",
                "f",
                "frecipe",
                "lam-bh",
                "lamcas",
                "lasx",
                "lbt",
                "ld-seq-sa",
                "lsx",
                "lvz",
                "scq",
            ]
            detector_only ["32s", "ual"]
            build []
            other [
                "32s",
                "crt-static",
                "relax",
                "ual",
            ]
        }
    };
}

with_target_features!(target_feature_catalog);

#[cfg(any(target_arch = "loongarch32", target_arch = "loongarch64"))]
pub(crate) use with_target_features;
