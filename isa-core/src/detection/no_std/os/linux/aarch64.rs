//! AArch64 ELF hardware capabilities from the running kernel.

use crate::detection::no_std::aarch64::{
    Feature,
    Features, //
};

use super::{
    Auxv,
    auxv, //
};

pub(in crate::detection::no_std) fn detect() -> Features {
    let aux: Option<Auxv> = auxv();
    aux.map_or_else(Features::default, decode)
}

fn decode(aux: Auxv) -> Features {
    let hwcap = |bit: u32| -> bool { aux.hwcap & (1_usize << bit) != 0 };
    let hwcap2 = |bit: u32| -> bool { aux.hwcap2 & (1_usize << bit) != 0 };

    // From arch/arm64/include/uapi/asm/hwcap.h in Linux. The dependencies
    // follow std_detect's Linux decoder and Rust's target_feature contracts.
    let fp: bool = hwcap(0);
    let half_float: bool = hwcap(9);
    let neon: bool = fp && hwcap(1) && (!half_float || hwcap(10));
    let pmull: bool = hwcap(4);
    let aes: bool = neon && hwcap(3) && pmull;
    let sha2: bool = neon && hwcap(5) && hwcap(6);

    let mut features: Features = Features::default();
    features.set(Feature::Fp, fp);
    features.set(Feature::Neon, neon);
    features.set(Feature::Crc, hwcap(7));
    features.set(Feature::Pmull, pmull);
    features.set(Feature::Aes, aes);
    features.set(Feature::Sha2, sha2);

    // Old Android kernels on Exynos 9810 could report extensions that were
    // only usable on some cores. std_detect identifies the SoC via Bionic's
    // property API. Without that API, keep to the extensions common to its
    // cores, plus any features guaranteed by the caller's build.
    if cfg!(target_os = "android") {
        return features;
    }

    let rcpc: bool = hwcap(15);
    let sha3: bool = sha2 && hwcap(17) && hwcap(21);
    let sm4: bool = neon && hwcap(18) && hwcap(19);
    let sve: bool = neon && hwcap(22);
    let sve2: bool = sve && hwcap2(1);

    features.set(Feature::Bf16, hwcap2(14));
    features.set(Feature::Bti, hwcap2(17));
    features.set(Feature::Dit, hwcap(24));
    features.set(Feature::Dotprod, hwcap(20));
    features.set(Feature::Dpb, hwcap(16));
    features.set(Feature::Dpb2, hwcap2(0));
    features.set(Feature::F32mm, sve && hwcap2(10));
    features.set(Feature::F64mm, sve && hwcap2(11));
    features.set(Feature::Fcma, neon && hwcap(14));
    features.set(Feature::Fhm, half_float && hwcap(23));
    features.set(Feature::Flagm, hwcap(27));
    features.set(Feature::Fp16, fp && half_float);
    features.set(Feature::Frintts, hwcap2(8));
    features.set(Feature::I8mm, hwcap2(13));
    features.set(Feature::Jsconv, fp && hwcap(13));
    features.set(Feature::Lse, hwcap(8));
    features.set(Feature::Lse2, hwcap(25));
    features.set(Feature::Mte, hwcap2(18));
    features.set(Feature::Paca, hwcap(30));
    features.set(Feature::Pacg, hwcap(31));
    features.set(Feature::Rand, hwcap2(16));
    features.set(Feature::Rcpc, rcpc);
    features.set(Feature::Rcpc2, rcpc && hwcap(26));
    features.set(Feature::Rdm, hwcap(12));
    features.set(Feature::Sb, hwcap(29));
    features.set(Feature::Sha3, sha3);
    features.set(Feature::Sm4, sm4);
    features.set(Feature::Ssbs, hwcap(28));

    features.set(Feature::Sve, sve);
    features.set(Feature::Sve2, sve2);
    features.set(Feature::Sve2Aes, sve2 && aes && hwcap2(2) && hwcap2(3));
    features.set(Feature::Sve2Bitperm, sve2 && hwcap2(4));
    features.set(Feature::Sve2Sha3, sve2 && sha3 && hwcap2(5));
    features.set(Feature::Sve2Sm4, sve2 && sm4 && hwcap2(6));

    features
}
