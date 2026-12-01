//! s390x facility bits and the kernel's vector-state guarantee.

use core::arch::asm;

use crate::cache::snapshot::Cache;

use super::auxv;

struct Capabilities {
    facilities: [u64; 4],
    vector_state: bool,
}

static CAPABILITIES: Cache<Capabilities> = Cache::new();

pub(in crate::detection::no_std) fn supports(feature: &str) -> bool {
    let cpu: &Capabilities = CAPABILITIES.get_or_init(detect);

    let facility: usize = match feature {
        "miscellaneous-extensions-2" => 58,
        "miscellaneous-extensions-3" => 61,
        "miscellaneous-extensions-4" => 84,
        _ if !cpu.vector_state => return false,
        "vector" => 129,
        "vector-enhancements-1" => 135,
        "vector-enhancements-2" => 148,
        "vector-enhancements-3" => 198,
        "vector-packed-decimal" => 134,
        "vector-packed-decimal-enhancement" => 152,
        "vector-packed-decimal-enhancement-2" => 192,
        "vector-packed-decimal-enhancement-3" => 199,
        "nnp-assist" => 165,
        _ => return false,
    };

    cpu.facilities[facility / 64] & (1 << (63 - facility % 64)) != 0
}

fn detect() -> Capabilities {
    let mut facilities: [u64; 4] = [0; 4];
    let last_word: u64 = (facilities.len() - 1) as u64;

    // SAFETY: STFLE is in the compiler's s390x baseline. The pointer is aligned,
    // and r0 limits the instruction to the four writable words in facilities.
    unsafe {
        asm!(
            "stfle 0({})",
            in(reg_addr) facilities.as_mut_ptr(),
            inout("r0") last_word => _,
            options(nostack),
        );
    }

    let vector_state: bool = auxv().is_some_and(|data| data.hwcap & (1 << 11) != 0);

    Capabilities {
        facilities,
        vector_state,
    }
}
