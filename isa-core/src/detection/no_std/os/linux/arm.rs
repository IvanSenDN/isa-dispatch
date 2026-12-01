//! Linux and Android auxiliary-vector feature checks for AArch32.

use crate::cache::snapshot::Cache;

use super::{
    Auxv,
    auxv, //
};

// Linux UAPI: arch/arm/include/uapi/asm/hwcap.h.
const NEON: usize = 1 << 12;
const DOTPROD: usize = 1 << 24;
const I8MM: usize = 1 << 27;

const AES: usize = 1 << 0;
const PMULL: usize = 1 << 1;
const SHA1: usize = 1 << 2;
const SHA256: usize = 1 << 3;
const CRC: usize = 1 << 4;

static CAPABILITIES: Cache<Auxv> = Cache::new();

pub(in crate::detection::no_std) fn supports(feature: &str) -> bool {
    let cpu: &Auxv = CAPABILITIES.get_or_init(|| auxv().unwrap_or_default());
    let neon: bool = cpu.hwcap & NEON != 0;

    match feature {
        "neon" => neon,
        "aes" => neon && cpu.hwcap2 & (AES | PMULL) == AES | PMULL,
        "crc" => cpu.hwcap2 & CRC != 0,
        "dotprod" => neon && cpu.hwcap & DOTPROD != 0,
        "i8mm" => neon && cpu.hwcap & I8MM != 0,
        "pmull" => neon && cpu.hwcap2 & PMULL != 0,
        "sha2" => neon && cpu.hwcap2 & (SHA1 | SHA256) == SHA1 | SHA256,
        _ => false,
    }
}
