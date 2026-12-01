//! Selects architecture-local instruction set profiles.
#![no_std]

#[cfg(feature = "std")]
extern crate std;

mod cache;
mod detection;
pub mod dispatch;
pub mod profiles;

pub use detection::{
    detect,
    supports, //
};

#[cfg(all(target_os = "linux", target_has_atomic = "8"))]
pub use detection::init_linux_auxv;

#[cfg(any(
    target_arch = "x86_64",
    all(
        any(target_arch = "aarch64", target_arch = "arm64ec"),
        not(target_abi = "softfloat"),
    ),
    all(target_family = "wasm", target_feature = "simd128"),
))]
/// Returns the architecture's supported profile ID, independently of an item's ceiling.
///
/// The ID uses the architecture's encoding. For example, on AArch64, NEON is
/// described as V1 but has the profile ID `0`.
#[inline(always)]
pub fn level() -> u8 {
    dispatch::level()
}
