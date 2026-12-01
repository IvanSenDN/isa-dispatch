//! PowerPC feature requirements shared by Linux auxiliary-vector readers.

#[cfg(rustc_at_least_1_95)]
pub(in crate::detection) use crate::detection::no_std::supports;

#[cfg(not(rustc_at_least_1_95))]
use crate::detection::auxv::{
    Auxv,
    cached, //
};

#[cfg(all(not(rustc_at_least_1_95), feature = "std"))]
use crate::detection::std::linux::read_auxv;

#[cfg(not(rustc_at_least_1_95))]
pub(in crate::detection) fn supports(feature: &str) -> bool {
    if cfg!(miri) {
        return false;
    }

    #[cfg(feature = "std")]
    let cpu: Option<Auxv> = cached(read_auxv);
    #[cfg(not(feature = "std"))]
    let cpu: Option<Auxv> = cached(|| None);

    cpu.is_some_and(|auxv: Auxv| supports_auxv(feature, auxv.hwcap, auxv.hwcap2))
}

// Linux UAPI: arch/powerpc/include/uapi/asm/cputable.h.
const ALTIVEC: usize = 0x1000_0000;
const VSX: usize = 0x0000_0080;
const ISA_2_07: usize = 0x8000_0000;
const ISA_3_00: usize = 0x0080_0000;
const VECTOR_CRYPTO: usize = 0x0200_0000;

pub(in crate::detection) fn supports_auxv(feature: &str, hwcap: usize, hwcap2: usize) -> bool {
    let altivec: bool = hwcap & ALTIVEC != 0;
    let vsx: bool = altivec && hwcap & VSX != 0;

    let power8: bool = hwcap2 & ISA_2_07 != 0;
    let power9: bool = hwcap2 & ISA_3_00 != 0;

    match feature {
        "altivec" => altivec,
        "vsx" => vsx,
        "power8" => power8,
        "power9" => power9,
        "power8-altivec" => altivec && power8,
        "power8-crypto" => altivec && power8 && hwcap2 & VECTOR_CRYPTO != 0,
        "power8-vector" => vsx && power8,
        "power9-altivec" => altivec && power8 && power9,
        "power9-vector" => vsx && power8 && power9,
        _ => false,
    }
}
