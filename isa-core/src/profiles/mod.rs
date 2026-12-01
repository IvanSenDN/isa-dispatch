//! Profile descriptions shared by the runtime and the procedural macro.
//!
//! The tables are available on every host, including when expanding the
//! attribute for a different target architecture.

macro_rules! target_feature_catalog {
    (
        runtime [$($runtime:tt),* $(,)?]
        $(native [$($native:tt),* $(,)?])?
        detector_only [$($detector_only:tt),* $(,)?]
        build [$($build:tt),* $(,)?]
        other [$($other:tt),* $(,)?]
    ) => {
        /// All names in the Rust section of `rustc --print target-features`.
        pub const TARGET_FEATURES: &[&str] = &[$($runtime,)* $($($native,)*)? $($build,)* $($other,)*];

        /// Names available through stable `cfg(target_feature)`.
        pub const STABLE_FEATURES: &[&str] = &[$($runtime,)* $($($native,)*)? $($build,)*];

        /// Names checked at runtime through std or native detection.
        pub const RUNTIME_FEATURES: &[&str] = &[$($runtime,)* $($($native,)*)? $($detector_only,)*];
    };
}

pub mod aarch64;
pub mod arm;
#[doc(hidden)]
pub mod compiler;
pub mod loongarch;
pub mod mips;
pub mod powerpc;
pub mod riscv;
pub mod s390x;
pub mod wasm;
pub mod x86;

/// Returns compiler feature names for an exact Rust `target_arch` value.
pub const fn target_features(architecture: &str) -> Option<&'static [&'static str]> {
    match architecture.as_bytes() {
        b"x86" | b"x86_64" => Some(x86::TARGET_FEATURES),
        b"aarch64" | b"arm64ec" => Some(aarch64::TARGET_FEATURES),
        b"arm" => Some(arm::TARGET_FEATURES),
        b"loongarch32" | b"loongarch64" => Some(loongarch::TARGET_FEATURES),
        b"mips" | b"mips32r6" | b"mips64" | b"mips64r6" => Some(mips::TARGET_FEATURES),
        b"powerpc" | b"powerpc64" => Some(powerpc::TARGET_FEATURES),
        b"riscv32" | b"riscv64" => Some(riscv::TARGET_FEATURES),
        b"s390x" => Some(s390x::TARGET_FEATURES),
        b"wasm32" | b"wasm64" => Some(wasm::TARGET_FEATURES),
        _ => None,
    }
}
