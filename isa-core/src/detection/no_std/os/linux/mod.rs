//! Kernel queries shared by the native Linux and Android detectors.

mod auxv;
mod syscall;

#[cfg(target_arch = "arm")]
mod arm;

#[cfg(target_arch = "aarch64")]
mod aarch64;

#[cfg(any(target_arch = "loongarch32", target_arch = "loongarch64"))]
mod loongarch;

#[cfg(any(target_arch = "powerpc", target_arch = "powerpc64"))]
mod powerpc;

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
mod riscv;

#[cfg(target_arch = "s390x")]
mod s390x;

#[cfg(target_arch = "arm")]
pub(in crate::detection::no_std) use arm::supports;

#[cfg(target_arch = "aarch64")]
pub(in crate::detection::no_std) use aarch64::detect as detect_aarch64;

#[cfg(any(target_arch = "loongarch32", target_arch = "loongarch64"))]
pub(in crate::detection::no_std) use loongarch::supports;

#[cfg(any(target_arch = "powerpc", target_arch = "powerpc64"))]
pub(in crate::detection::no_std) use powerpc::supports;

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
pub(in crate::detection::no_std) use riscv::supports;

#[cfg(target_arch = "s390x")]
pub(in crate::detection::no_std) use s390x::supports;

#[cfg(any(
    target_arch = "arm",
    target_arch = "aarch64",
    target_arch = "powerpc",
    target_arch = "powerpc64"
))]
use crate::detection::auxv::Auxv;

use auxv::auxv;
