//! Darwin ARM64 hardware capabilities reported by `sysctlbyname`.

use core::{
    ffi::{
        CStr,
        c_char,
        c_int,
        c_void, //
    },
    mem::size_of_val,
    ptr::null_mut, //
};

use crate::detection::no_std::aarch64::{
    Feature,
    Features, //
};

#[link(name = "System")]
unsafe extern "C" {
    fn sysctlbyname(
        name: *const c_char,
        old_value: *mut c_void,
        old_length: *mut usize,
        new_value: *mut c_void,
        new_length: usize,
    ) -> c_int;
}

fn present(name: &CStr) -> bool {
    let mut enabled: c_int = 0;
    let expected_length: usize = size_of_val(&enabled);
    let mut length: usize = expected_length;

    // SAFETY: The key is NUL-terminated. The output buffer and its length
    // are writable. Passing no new value makes this a read-only query.
    let status: c_int = unsafe {
        sysctlbyname(
            name.as_ptr(),
            (&raw mut enabled) as *mut c_void,
            &mut length,
            null_mut(),
            0,
        )
    };

    status == 0 && length == expected_length && enabled != 0
}

pub(in crate::detection::no_std) fn detect() -> Features {
    let neon: bool = present(c"hw.optional.AdvSIMD") || present(c"hw.optional.arm.AdvSIMD");
    let crc: bool = present(c"hw.optional.armv8_crc32") || present(c"hw.optional.arm.FEAT_CRC32");
    let aes_pmull: bool =
        present(c"hw.optional.arm.FEAT_AES") && present(c"hw.optional.arm.FEAT_PMULL");
    let mte: bool = present(c"hw.optional.arm.FEAT_MTE") && present(c"hw.optional.arm.FEAT_MTE2");
    let pauth: bool = present(c"hw.optional.arm.FEAT_PAuth");
    let sha2: bool =
        neon && present(c"hw.optional.arm.FEAT_SHA1") && present(c"hw.optional.arm.FEAT_SHA256");
    let sha3: bool =
        neon && present(c"hw.optional.arm.FEAT_SHA3") && present(c"hw.optional.arm.FEAT_SHA512");

    let mut features: Features = Features::default();
    features.set(Feature::Fp, present(c"hw.optional.floatingpoint"));
    features.set(Feature::Neon, neon);
    features.set(Feature::Crc, crc);
    features.set(Feature::Aes, aes_pmull);
    features.set(Feature::Pmull, aes_pmull);
    features.set(Feature::Mte, mte);
    features.set(Feature::Paca, pauth);
    features.set(Feature::Pacg, pauth);
    features.set(Feature::Sha2, sha2);
    features.set(Feature::Sha3, sha3);

    features.set(Feature::Bf16, present(c"hw.optional.arm.FEAT_BF16"));
    features.set(Feature::Bti, present(c"hw.optional.arm.FEAT_BTI"));
    features.set(Feature::Dit, present(c"hw.optional.arm.FEAT_DIT"));
    features.set(Feature::Dotprod, present(c"hw.optional.arm.FEAT_DotProd"));
    features.set(Feature::Dpb, present(c"hw.optional.arm.FEAT_DPB"));
    features.set(Feature::Dpb2, present(c"hw.optional.arm.FEAT_DPB2"));
    features.set(Feature::Fcma, present(c"hw.optional.arm.FEAT_FCMA"));
    features.set(Feature::Fhm, present(c"hw.optional.arm.FEAT_FHM"));
    features.set(Feature::Flagm, present(c"hw.optional.arm.FEAT_FlagM"));
    features.set(Feature::Fp16, present(c"hw.optional.arm.FEAT_FP16"));
    features.set(Feature::Frintts, present(c"hw.optional.arm.FEAT_FRINTTS"));
    features.set(Feature::I8mm, present(c"hw.optional.arm.FEAT_I8MM"));
    features.set(Feature::Jsconv, present(c"hw.optional.arm.FEAT_JSCVT"));
    features.set(Feature::Lse, present(c"hw.optional.arm.FEAT_LSE"));
    features.set(Feature::Lse2, present(c"hw.optional.arm.FEAT_LSE2"));
    features.set(Feature::Rcpc, present(c"hw.optional.arm.FEAT_LRCPC"));
    features.set(Feature::Rcpc2, present(c"hw.optional.arm.FEAT_LRCPC2"));
    features.set(Feature::Rdm, present(c"hw.optional.arm.FEAT_RDM"));
    features.set(Feature::Sb, present(c"hw.optional.arm.FEAT_SB"));
    features.set(Feature::Ssbs, present(c"hw.optional.arm.FEAT_SSBS"));

    features
}
