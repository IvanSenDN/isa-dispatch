//! CPU feature detection and platform selection.

#[cfg(any(
    all(target_os = "linux", target_has_atomic = "8"),
    all(
        target_os = "android",
        any(target_arch = "arm", target_arch = "aarch64")
    ),
))]
mod auxv;

#[cfg(all(target_os = "linux", target_has_atomic = "8"))]
pub use auxv::init_linux_auxv;

#[cfg(all(
    feature = "std",
    any(
        target_arch = "aarch64",
        target_arch = "arm64ec",
        target_arch = "s390x",
        target_arch = "x86",
        target_arch = "x86_64",
        all(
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
        ),
    ),
))]
mod std;

#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    target_arch = "arm",
    target_arch = "aarch64",
    target_arch = "arm64ec",
    target_arch = "loongarch32",
    target_arch = "loongarch64",
    target_arch = "riscv32",
    target_arch = "riscv64",
    target_arch = "s390x",
    all(
        rustc_at_least_1_95,
        target_os = "linux",
        any(target_arch = "powerpc", target_arch = "powerpc64"),
    ),
))]
mod no_std;

mod platforms;

/// Initializes the current platform's CPU feature detection cache.
///
/// Call this to perform feature detection before the first dispatched call.
/// Individual entry points still resolve their choice when first called unless
/// the startup initializer has already resolved it. Targets that use only
/// build-time feature guarantees need no runtime detection.
pub fn detect() {
    if cfg!(miri) {
        return;
    }

    // One query initializes the native snapshot independently of whether the
    // feature is guaranteed by compiler flags or reported by std.
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    let _ = no_std::supports("mmx");
    #[cfg(any(target_arch = "arm", target_arch = "aarch64", target_arch = "arm64ec"))]
    let _ = no_std::supports("neon");
    #[cfg(any(target_arch = "loongarch32", target_arch = "loongarch64"))]
    let _ = no_std::supports("lsx");
    #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
    let _ = no_std::supports("zbb");
    #[cfg(target_arch = "s390x")]
    let _ = no_std::supports("vector");

    #[cfg(all(
        target_os = "linux",
        any(target_arch = "powerpc", target_arch = "powerpc64")
    ))]
    let _ = supports("altivec");
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "mips",
            target_arch = "mips32r6",
            target_arch = "mips64",
            target_arch = "mips64r6",
        ),
    ))]
    let _ = supports("msa");

    // std maintains its own cache on targets with a stable detector.
    #[cfg(all(feature = "std", any(target_arch = "x86", target_arch = "x86_64")))]
    let _ = std::runtime_feature!(is_x86_feature_detected, "mmx");
    #[cfg(all(feature = "std", any(target_arch = "aarch64", target_arch = "arm64ec")))]
    let _ = std::runtime_feature!(is_aarch64_feature_detected, "lse2");
    #[cfg(all(feature = "std", target_arch = "s390x", rustc_at_least_1_93))]
    let _ = std::runtime_feature!(is_s390x_feature_detected, "vector-enhancements-3");
}

/// Checks a feature by its Rust `target_feature` name on the current target.
///
/// Returns `false` if this crate does not recognize the feature, or the
/// operating system and processor do not establish its availability. Build-time
/// guarantees apply on every target. Native detection is used where available,
/// including when a standard-library query cannot confirm support.
pub fn supports(feature: &str) -> bool {
    platforms::supports(feature)
}
