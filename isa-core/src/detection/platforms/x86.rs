//! x86 feature checks shared by both backends.

use crate::profiles::x86::with_target_features;

with_target_features!(feature_queries, detected, is_x86_feature_detected);

pub(crate) fn supports(feature: &str) -> bool {
    match feature {
        // The instruction is only available in 64-bit mode.
        "cmpxchg16b" => cfg!(target_arch = "x86_64") && detected("cmpxchg16b"),

        // The compiler can use prerequisites of the requested feature too.
        "avx2" | "f16c" | "fma" | "sm3" => detected(feature) && detected("avx"),
        "avxifma" | "avxneconvert" | "avxvnni" | "avxvnniint16" | "avxvnniint8" | "sha512"
        | "sm4" => detected(feature) && supports("avx2"),
        "avx512f" => detected(feature) && supports("avx2") && supports("f16c") && supports("fma"),
        "avx512bw" | "avx512cd" | "avx512dq" | "avx512ifma" | "avx512vl" | "avx512vnni"
        | "avx512vp2intersect" | "avx512vpopcntdq" => detected(feature) && supports("avx512f"),
        "avx512bf16" | "avx512bitalg" | "avx512fp16" | "avx512vbmi" | "avx512vbmi2" => {
            detected(feature) && supports("avx512bw")
        }
        "vaes" => detected("vaes") && supports("avx2") && detected("aes"),
        "vpclmulqdq" => detected("vpclmulqdq") && detected("avx") && detected("pclmulqdq"),
        "widekl" => detected("widekl") && detected("kl"),
        _ => detected(feature),
    }
}
