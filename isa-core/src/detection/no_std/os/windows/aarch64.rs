//! ARM64 and ARM64EC hardware capabilities from the Windows API.

use crate::detection::no_std::aarch64::{
    Feature,
    Features, //
};

// Processor feature IDs from winnt.h.
const PF_ARM_VFP_32_REGISTERS_AVAILABLE: u32 = 18;
const PF_ARM_NEON_INSTRUCTIONS_AVAILABLE: u32 = 19;
const PF_ARM_V8_CRYPTO_INSTRUCTIONS_AVAILABLE: u32 = 30;
const PF_ARM_V8_CRC32_INSTRUCTIONS_AVAILABLE: u32 = 31;
const PF_ARM_V81_ATOMIC_INSTRUCTIONS_AVAILABLE: u32 = 34;
const PF_ARM_V82_DP_INSTRUCTIONS_AVAILABLE: u32 = 43;
const PF_ARM_V83_JSCVT_INSTRUCTIONS_AVAILABLE: u32 = 44;
const PF_ARM_V83_LRCPC_INSTRUCTIONS_AVAILABLE: u32 = 45;
const PF_ARM_SVE_INSTRUCTIONS_AVAILABLE: u32 = 46;
const PF_ARM_SVE2_INSTRUCTIONS_AVAILABLE: u32 = 47;
const PF_ARM_SVE_AES_INSTRUCTIONS_AVAILABLE: u32 = 49;
const PF_ARM_SVE_PMULL128_INSTRUCTIONS_AVAILABLE: u32 = 50;
const PF_ARM_SVE_BITPERM_INSTRUCTIONS_AVAILABLE: u32 = 51;
const PF_ARM_SVE_SHA3_INSTRUCTIONS_AVAILABLE: u32 = 55;
const PF_ARM_SVE_SM4_INSTRUCTIONS_AVAILABLE: u32 = 56;
const PF_ARM_SVE_F32MM_INSTRUCTIONS_AVAILABLE: u32 = 58;
const PF_ARM_SVE_F64MM_INSTRUCTIONS_AVAILABLE: u32 = 59;
const PF_ARM_LSE2_AVAILABLE: u32 = 62;
const PF_ARM_SHA3_INSTRUCTIONS_AVAILABLE: u32 = 64;
const PF_ARM_SHA512_INSTRUCTIONS_AVAILABLE: u32 = 65;
const PF_ARM_V82_I8MM_INSTRUCTIONS_AVAILABLE: u32 = 66;
const PF_ARM_V82_FP16_INSTRUCTIONS_AVAILABLE: u32 = 67;
const PF_ARM_V86_BF16_INSTRUCTIONS_AVAILABLE: u32 = 68;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn IsProcessorFeaturePresent(processor_feature: u32) -> i32;
}

fn present(feature: u32) -> bool {
    // SAFETY: The Win32 API takes a feature ID by value and returns BOOL.
    unsafe { IsProcessorFeaturePresent(feature) != 0 }
}

pub(in crate::detection::no_std) fn detect() -> Features {
    let fp: bool = present(PF_ARM_VFP_32_REGISTERS_AVAILABLE);
    let neon: bool = present(PF_ARM_NEON_INSTRUCTIONS_AVAILABLE);
    let crypto: bool = present(PF_ARM_V8_CRYPTO_INSTRUCTIONS_AVAILABLE);
    let dotprod: bool = present(PF_ARM_V82_DP_INSTRUCTIONS_AVAILABLE);

    let sve: bool = present(PF_ARM_SVE_INSTRUCTIONS_AVAILABLE);
    let sve2: bool = sve && present(PF_ARM_SVE2_INSTRUCTIONS_AVAILABLE);

    let sha3: bool = present(PF_ARM_SHA3_INSTRUCTIONS_AVAILABLE)
        && present(PF_ARM_SHA512_INSTRUCTIONS_AVAILABLE);

    let mut features: Features = Features::default();
    features.set(Feature::Fp, fp);
    features.set(Feature::Neon, neon);
    features.set(Feature::Aes, crypto);
    features.set(Feature::Pmull, crypto);
    features.set(Feature::Sha2, crypto);
    features.set(Feature::Sha3, sha3);
    features.set(
        Feature::Crc,
        present(PF_ARM_V8_CRC32_INSTRUCTIONS_AVAILABLE),
    );
    features.set(
        Feature::Lse,
        present(PF_ARM_V81_ATOMIC_INSTRUCTIONS_AVAILABLE),
    );
    features.set(Feature::Lse2, present(PF_ARM_LSE2_AVAILABLE));
    features.set(Feature::Dotprod, dotprod);
    // As in std_detect, FEAT_DotProd implies FEAT_RDM on Windows on Arm.
    features.set(Feature::Rdm, dotprod);
    features.set(
        Feature::Jsconv,
        present(PF_ARM_V83_JSCVT_INSTRUCTIONS_AVAILABLE),
    );
    features.set(
        Feature::Rcpc,
        present(PF_ARM_V83_LRCPC_INSTRUCTIONS_AVAILABLE),
    );

    features.set(Feature::Sve, sve);
    features.set(Feature::Sve2, sve2);
    features.set(
        Feature::Sve2Aes,
        sve2 && crypto
            && present(PF_ARM_SVE_AES_INSTRUCTIONS_AVAILABLE)
            && present(PF_ARM_SVE_PMULL128_INSTRUCTIONS_AVAILABLE),
    );
    features.set(
        Feature::Sve2Bitperm,
        sve2 && present(PF_ARM_SVE_BITPERM_INSTRUCTIONS_AVAILABLE),
    );
    features.set(
        Feature::Sve2Sha3,
        sve2 && sha3 && present(PF_ARM_SVE_SHA3_INSTRUCTIONS_AVAILABLE),
    );
    features.set(
        Feature::Sve2Sm4,
        sve2 && present(PF_ARM_SVE_SM4_INSTRUCTIONS_AVAILABLE),
    );
    features.set(
        Feature::F32mm,
        sve && present(PF_ARM_SVE_F32MM_INSTRUCTIONS_AVAILABLE),
    );
    features.set(
        Feature::F64mm,
        sve && present(PF_ARM_SVE_F64MM_INSTRUCTIONS_AVAILABLE),
    );

    features.set(
        Feature::Fp16,
        present(PF_ARM_V82_FP16_INSTRUCTIONS_AVAILABLE),
    );
    features.set(
        Feature::I8mm,
        present(PF_ARM_V82_I8MM_INSTRUCTIONS_AVAILABLE),
    );
    features.set(
        Feature::Bf16,
        present(PF_ARM_V86_BF16_INSTRUCTIONS_AVAILABLE),
    );

    features
}
