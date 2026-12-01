//! x86-64 specialization profiles.

macro_rules! x86_profiles {
    ($generate:ident) => {
        $generate! {
            1 => ["fxsr", "sse", "sse2"],
            2 => ["fxsr", "sse", "sse2", "cmpxchg16b", "popcnt", "sse3", "sse4.1", "sse4.2", "ssse3"],
            3 => [
                "fxsr", "sse", "sse2", "cmpxchg16b", "popcnt", "sse3", "sse4.1", "sse4.2", "ssse3",
                "avx", "avx2", "bmi1", "bmi2", "f16c", "fma", "lzcnt", "movbe", "xsave"
            ],
            4 => [
                "fxsr", "sse", "sse2", "cmpxchg16b", "popcnt", "sse3", "sse4.1", "sse4.2", "ssse3",
                "avx", "avx2", "bmi1", "bmi2", "f16c", "fma", "lzcnt", "movbe", "xsave",
                "avx512bw", "avx512cd", "avx512dq", "avx512f", "avx512vl"
            ],
        }
    };
}

#[cfg(target_arch = "x86_64")]
pub(crate) use x86_profiles;

macro_rules! target_feature_lists {
    ($($level:literal => [$first:literal $(, $rest:literal)*],)+) => {
        /// Comma-separated target features for each x86-64 profile, from V1 to V4.
        /// The specialization ID is the array index plus one.
        pub const FEATURES: &[&str] = &[$(concat!($first $(, ",", $rest)*)),+];
    };
}

x86_profiles!(target_feature_lists);

// Rust target features and stable detector names from rustc 1.100.0.
macro_rules! with_target_features {
    ($consume:ident $(, $arg:ident)*) => {
        $consume! {
            $($arg)*
            runtime [
                "adx",
                "aes",
                "avx",
                "avx2",
                "avx512bf16",
                "avx512bitalg",
                "avx512bw",
                "avx512cd",
                "avx512dq",
                "avx512f",
                "avx512fp16",
                "avx512ifma",
                "avx512vbmi",
                "avx512vbmi2",
                "avx512vl",
                "avx512vnni",
                "avx512vp2intersect",
                "avx512vpopcntdq",
                "bmi1",
                "bmi2",
                "cmpxchg16b",
                "f16c",
                "fma",
                "fxsr",
                "gfni",
                "lzcnt",
                "movbe",
                "pclmulqdq",
                "popcnt",
                "rdrand",
                "rdseed",
                "sha",
                "sse",
                "sse2",
                "sse3",
                "sse4.1",
                "sse4.2",
                "sse4a",
                "ssse3",
                "tbm",
                "vaes",
                "vpclmulqdq",
                "xsave",
                "xsavec",
                "xsaveopt",
                "xsaves",
            ]
            // These std detector entries need a newer Rust. The native
            // detector already checks the corresponding CPUID and OS state.
            native [
                "avxifma",
                "avxneconvert",
                "avxvnni",
                "avxvnniint16",
                "avxvnniint8",
                "kl",
                "sha512",
                "sm3",
                "sm4",
                "widekl",
            ]
            detector_only [
                "avx512er",
                "avx512pf",
                "ermsb",
                "mmx",
                "rtm",
                "tsc",
            ]
            build []
            other [
                "amx-avx512",
                "amx-bf16",
                "amx-complex",
                "amx-fp16",
                "amx-fp8",
                "amx-int8",
                "amx-movrs",
                "amx-tile",
                "apxf",
                "avx10.1",
                "avx10.2",
                "clflushopt",
                "crt-static",
                "ermsb",
                "fma4",
                "lahfsahf",
                "movrs",
                "prfchw",
                "rtm",
                "x87",
                "xop",
            ]
        }
    };
}

with_target_features!(target_feature_catalog);

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub(crate) use with_target_features;
