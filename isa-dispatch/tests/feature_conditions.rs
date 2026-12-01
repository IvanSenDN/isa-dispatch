//! Checks ordinary Rust conditions in x86-64 variants.

#![cfg(target_arch = "x86_64")]

use core::cell::Cell;
use isa_dispatch::{
    __private::ProfileSlot,
    isa, //
};

#[isa(x86_64(v3))]
#[inline(never)]
fn compiled_profile() -> u8 {
    #[cfg(target_feature = "avx2")]
    return 3;

    #[cfg(all(target_feature = "sse4.2", not(target_feature = "avx2")))]
    return 2;

    #[cfg(not(any(target_feature = "sse4.2", target_feature = "avx2")))]
    1
}

#[isa(x86_64(v3))]
#[inline(never)]
fn runtime_avx2() -> bool {
    std::is_x86_feature_detected!("avx2")
}

#[isa(x86_64(v3))]
#[inline(never)]
fn runtime_avx2_branch() -> bool {
    if std::arch::is_x86_feature_detected!("avx2") {
        true
    } else {
        #[cfg(target_feature = "avx2")]
        compile_error!("V3 must discard the non-AVX2 branch");

        false
    }
}

#[isa(x86_64(v1))]
#[inline(never)]
fn runtime_avx2_v1() -> bool {
    let enabled: Cell<bool> = Cell::new(false);

    if std::is_x86_feature_detected!("avx2") {
        #[cfg(not(target_feature = "avx2"))]
        compile_error!("V1 must discard the AVX2 branch unless the build enables AVX2");

        enabled.set(true);
    }

    enabled.get()
}

struct Entry;

#[isa(x86_64(v3))]
impl Entry {
    fn compiled_profile(&self) -> u8 {
        if cfg!(target_feature = "avx2") {
            3
        } else if std::is_x86_feature_detected!("sse4.2") {
            compiled_profile()
        } else {
            1
        }
    }
}

#[isa(x86_64(v2))]
impl Entry {
    #[inline(always)]
    fn runtime_avx2_v2(&self) -> bool {
        if std::is_x86_feature_detected!("avx2") {
            #[cfg(not(target_feature = "avx2"))]
            compile_error!("V2 must discard the AVX2 branch unless the build enables AVX2");

            true
        } else {
            false
        }
    }
}

#[test]
fn selects_cfg_for_the_variant() {
    let level: u8 = ProfileSlot::new().get_level().min(3);
    let expected: u8 = if cfg!(target_feature = "avx2") {
        3
    } else if option_env!("ISA_DISPATCH_X86_FIXED") == Some("1") {
        if cfg!(target_feature = "sse4.2") {
            2
        } else {
            1
        }
    } else {
        level
    };

    assert_eq!(compiled_profile(), expected);
    assert_eq!(Entry.compiled_profile(), expected);
}

#[test]
fn runtime_query_uses_the_selected_profile() {
    let level: u8 = ProfileSlot::new().get_level();
    let fixed: bool = option_env!("ISA_DISPATCH_X86_FIXED") == Some("1");
    let build_avx2: bool = cfg!(target_feature = "avx2");
    let expected: bool = build_avx2 || (!fixed && level >= 3);

    assert_eq!(runtime_avx2(), expected);
    assert_eq!(runtime_avx2_branch(), expected);
    assert_eq!(runtime_avx2_v1(), build_avx2);
    assert_eq!(Entry.runtime_avx2_v2(), build_avx2);
}
