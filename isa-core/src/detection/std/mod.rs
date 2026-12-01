//! Feature queries provided by the Rust standard library.

#[cfg(any(
    target_arch = "aarch64",
    target_arch = "arm64ec",
    all(target_arch = "s390x", rustc_at_least_1_93),
    target_arch = "x86",
    target_arch = "x86_64",
))]
macro_rules! runtime_feature {
    ($detector:ident, $feature:tt) => {
        ::std::arch::$detector!($feature)
    };
}

#[cfg(all(target_arch = "s390x", not(rustc_at_least_1_93)))]
macro_rules! runtime_feature {
    (is_s390x_feature_detected, $feature:tt) => {
        false
    };
}

#[cfg(any(
    target_arch = "aarch64",
    target_arch = "arm64ec",
    target_arch = "s390x",
    target_arch = "x86",
    target_arch = "x86_64",
))]
pub(super) use runtime_feature;

#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6",
        all(
            not(rustc_at_least_1_95),
            any(target_arch = "powerpc", target_arch = "powerpc64"),
        ),
    ),
))]
pub(in crate::detection) mod linux;
