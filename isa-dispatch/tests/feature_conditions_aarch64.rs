//! Checks feature conditions in AArch64 functions and methods.

#![cfg(all(target_arch = "aarch64", not(target_abi = "softfloat")))]

use isa_dispatch::isa;

#[isa(aarch64(sve2))]
#[inline(never)]
fn has_sve2() -> bool {
    if std::arch::is_aarch64_feature_detected!("sve2") {
        true
    } else {
        #[cfg(target_feature = "sve2")]
        compile_error!("the SVE2 variant must discard the fallback branch");

        false
    }
}

struct Entry;

#[isa(aarch64(sve2))]
impl Entry {
    fn has_sve(&self) -> bool {
        if std::arch::is_aarch64_feature_detected!("sve") {
            true
        } else {
            #[cfg(target_feature = "sve")]
            compile_error!("the SVE and SVE2 variants must discard the fallback branch");

            false
        }
    }
}

#[test]
fn runtime_queries_match_aarch64_profile() {
    let fixed_sve: bool = cfg!(all(target_feature = "neon", target_feature = "sve"));
    let expected_sve2: bool = if fixed_sve {
        cfg!(target_feature = "sve2")
    } else {
        std::arch::is_aarch64_feature_detected!("sve2")
    };

    assert_eq!(has_sve2(), expected_sve2);
    assert_eq!(
        Entry.has_sve(),
        std::arch::is_aarch64_feature_detected!("sve")
    );
}
