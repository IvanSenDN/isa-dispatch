//! Native feature queries shared by the std and no_std builds.

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
mod os;

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod x86;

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
mod aarch64;

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
use os::supports as native_supports;

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use x86::supports as native_supports;

pub(super) fn supports(feature: &str) -> bool {
    !cfg!(miri) && native_supports(feature)
}
