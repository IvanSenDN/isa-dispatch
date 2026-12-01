//! LoongArch CPUCFG and kernel-managed feature flags.

use core::arch::asm;

use crate::cache::snapshot::Cache;

use super::auxv;

struct Capabilities {
    cpucfg1: usize,
    cpucfg2: usize,
    cpucfg3: usize,
    hwcap: usize,
}

static CAPABILITIES: Cache<Capabilities> = Cache::new();

pub(in crate::detection::no_std) fn supports(feature: &str) -> bool {
    let cpu: &Capabilities = CAPABILITIES.get_or_init(detect);

    match feature {
        "32s" => cpu.cpucfg1 & 0b11 != 0,
        "ual" => cpu.hwcap & (1 << 2) != 0,
        "f" => cpu.cpucfg2 & (1 << 1) != 0 && cpu.hwcap & (1 << 3) != 0,
        "d" => cpu.cpucfg2 & (1 << 2) != 0 && cpu.hwcap & (1 << 3) != 0,
        "frecipe" => cpu.cpucfg2 & (1 << 25) != 0,
        "div32" => cpu.cpucfg2 & (1 << 26) != 0,
        "lam-bh" => cpu.cpucfg2 & (1 << 27) != 0,
        "lamcas" => cpu.cpucfg2 & (1 << 28) != 0,
        "scq" => cpu.cpucfg2 & (1 << 30) != 0,
        "ld-seq-sa" => cpu.cpucfg3 & (1 << 23) != 0,
        "lsx" => cpu.hwcap & (1 << 4) != 0,
        "lasx" => cpu.hwcap & (1 << 5) != 0,
        "lvz" => cpu.hwcap & (1 << 9) != 0,
        "lbt" => {
            const TRANSLATION: usize = (1 << 10) | (1 << 11) | (1 << 12);
            cpu.hwcap & TRANSLATION == TRANSLATION
        }
        _ => false,
    }
}

fn detect() -> Capabilities {
    let cpucfg1: usize;
    let cpucfg2: usize;
    let cpucfg3: usize;

    // SAFETY: CPUCFG is available to Linux userspace on LoongArch.
    unsafe {
        asm!(
            "cpucfg {base}, {isa_index}",
            "cpucfg {capabilities}, {base_index}",
            "cpucfg {memory_ordering}, {memory_index}",
            base = out(reg) cpucfg1,
            capabilities = out(reg) cpucfg2,
            memory_ordering = out(reg) cpucfg3,
            isa_index = in(reg) 1_usize,
            base_index = in(reg) 2_usize,
            memory_index = in(reg) 3_usize,
            options(nomem, nostack, preserves_flags),
        );
    }

    let hwcap: usize = auxv().map_or(0, |data| data.hwcap);

    Capabilities {
        cpucfg1,
        cpucfg2,
        cpucfg3,
        hwcap,
    }
}
