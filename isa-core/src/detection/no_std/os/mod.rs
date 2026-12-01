//! Operating-system sources of native feature information.

#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
pub(super) mod darwin;

#[cfg(any(
    all(
        any(target_arch = "arm", target_arch = "aarch64"),
        target_os = "android",
    ),
    all(
        target_os = "linux",
        any(
            target_arch = "arm",
            target_arch = "aarch64",
            target_arch = "loongarch32",
            target_arch = "loongarch64",
            all(
                rustc_at_least_1_95,
                any(target_arch = "powerpc", target_arch = "powerpc64"),
            ),
            target_arch = "riscv32",
            target_arch = "riscv64",
            target_arch = "s390x",
        ),
    ),
))]
pub(super) mod linux;

#[cfg(all(
    target_os = "windows",
    any(target_arch = "aarch64", target_arch = "arm64ec")
))]
pub(super) mod windows;

#[cfg(any(
    all(
        target_arch = "aarch64",
        any(target_os = "linux", target_os = "android", target_vendor = "apple",)
    ),
    all(
        target_os = "windows",
        any(target_arch = "aarch64", target_arch = "arm64ec")
    ),
))]
pub(super) use super::aarch64::supports;

#[cfg(any(
    all(target_arch = "arm", any(target_os = "linux", target_os = "android"),),
    all(
        target_os = "linux",
        any(
            target_arch = "loongarch32",
            target_arch = "loongarch64",
            all(
                rustc_at_least_1_95,
                any(target_arch = "powerpc", target_arch = "powerpc64"),
            ),
            target_arch = "riscv32",
            target_arch = "riscv64",
            target_arch = "s390x",
        ),
    ),
))]
pub(super) use linux::supports;

#[cfg(not(any(
    all(target_vendor = "apple", target_arch = "aarch64"),
    all(
        any(target_arch = "arm", target_arch = "aarch64"),
        target_os = "android",
    ),
    all(
        target_os = "windows",
        any(target_arch = "aarch64", target_arch = "arm64ec")
    ),
    all(
        target_os = "linux",
        any(
            target_arch = "arm",
            target_arch = "aarch64",
            target_arch = "loongarch32",
            target_arch = "loongarch64",
            all(
                rustc_at_least_1_95,
                any(target_arch = "powerpc", target_arch = "powerpc64"),
            ),
            target_arch = "riscv32",
            target_arch = "riscv64",
            target_arch = "s390x",
        ),
    ),
)))]
pub(super) fn supports(_: &str) -> bool {
    false
}
