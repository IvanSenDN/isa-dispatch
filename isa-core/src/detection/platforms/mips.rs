//! Linux MIPS OS capability checks.

use crate::detection::auxv::{
    Auxv,
    cached, //
};

#[cfg(feature = "std")]
use crate::detection::std::linux::read_auxv;

// Linux UAPI: arch/mips/include/uapi/asm/hwcap.h.
const MSA: usize = 1 << 1;

pub(in crate::detection) fn supports(feature: &str) -> bool {
    if cfg!(miri) || feature != "msa" {
        return false;
    }

    #[cfg(feature = "std")]
    let cpu: Option<Auxv> = cached(read_auxv);
    #[cfg(not(feature = "std"))]
    let cpu: Option<Auxv> = cached(|| None);

    cpu.is_some_and(|auxv: Auxv| auxv.hwcap & MSA != 0)
}
