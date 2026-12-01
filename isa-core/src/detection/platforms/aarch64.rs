//! Arm feature checks shared by both backends.

use crate::profiles::aarch64::with_target_features;

with_target_features!(feature_queries, detected, is_aarch64_feature_detected);

pub(crate) fn supports(feature: &str) -> bool {
    match feature {
        // A Rust target_feature enables its prerequisites too. OS reports
        // can expose an SVE extension without reporting its AdvSIMD parent.
        "aes" => detected("aes") && supports("neon") && supports("pmull"),
        "dotprod" | "fcma" | "fp16" | "jsconv" | "rdm" | "sha2" | "sm4" | "sve" => {
            detected(feature) && supports("neon")
        }
        "dpb2" => detected(feature) && supports("dpb"),
        "f32mm" | "f64mm" | "sve2" => detected(feature) && supports("sve"),
        "fhm" => detected(feature) && supports("fp16"),
        "rcpc2" => detected(feature) && supports("rcpc"),
        "sha3" => detected(feature) && supports("sha2"),
        "sve2-aes" => detected(feature) && supports("sve2") && supports("aes"),
        "sve2-bitperm" => detected(feature) && supports("sve2"),
        "sve2-sha3" => detected(feature) && supports("sve2") && supports("sha3"),
        "sve2-sm4" => detected(feature) && supports("sve2") && supports("sm4"),

        "pmull" => cfg!(target_feature = "aes") || detected("pmull"),
        "fp" => cfg!(target_feature = "neon") || detected("fp"),
        "asimd" => detected("neon"),
        _ => detected(feature),
    }
}
