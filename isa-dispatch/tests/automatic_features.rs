//! Exercise source-derived alternatives through the public attribute.

#![cfg(target_arch = "x86_64")]

use isa_dispatch::isa;

#[isa]
fn authored_order(seed: u16) -> u16 {
    if ::std::is_x86_feature_detected!("aes") {
        let guaranteed: bool = cfg!(target_feature = "aes");
        assert!(guaranteed, "the AES body must receive its feature proof");

        seed.wrapping_add(10)
    } else if ::std::is_x86_feature_detected!("pclmulqdq") {
        let guaranteed: bool = cfg!(target_feature = "pclmulqdq");
        assert!(
            guaranteed,
            "the PCLMULQDQ body must receive its feature proof"
        );

        seed.wrapping_add(20)
    } else {
        seed
    }
}

#[isa(x86_64(v3, pclmulqdq))]
fn mixed(seed: u16) -> u16 {
    if ::std::is_x86_feature_detected!("aes") {
        let guaranteed: bool = cfg!(target_feature = "aes");
        assert!(
            guaranteed,
            "AES must stay independent of the numbered profiles"
        );

        seed.wrapping_add(10)
    } else {
        seed
    }
}

#[isa]
fn complementary_cfg(seed: &u16) -> &u16 {
    #[cfg(all(target_arch = "x86_64", target_feature = "aes"))]
    {
        let guaranteed: bool = cfg!(target_feature = "aes");
        assert!(guaranteed, "the cfg branch must receive its feature proof");

        seed
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "aes")))]
    {
        seed
    }
}

/// Selects the same implementation for either independent CPU feature.
#[isa]
#[inline(never)]
#[unsafe(no_mangle)]
pub fn automatic_or(seed: u16) -> u16 {
    if ::std::is_x86_feature_detected!("aes") || ::std::is_x86_feature_detected!("pclmulqdq") {
        seed.wrapping_add(10)
    } else if ::std::is_x86_feature_detected!("sse4.1") {
        seed.wrapping_add(20)
    } else {
        seed
    }
}

#[isa]
fn automatic_or_common(seed: u16) -> u16 {
    if ::std::is_x86_feature_detected!("aes")
        && (::std::is_x86_feature_detected!("pclmulqdq")
            || ::std::is_x86_feature_detected!("sse4.1"))
    {
        let guaranteed: bool = cfg!(target_feature = "aes");
        assert!(guaranteed, "both alternatives guarantee AES");

        seed.wrapping_add(30)
    } else {
        seed
    }
}

#[isa]
fn automatic_cfg_any(seed: u16) -> u16 {
    #[cfg(any(target_feature = "aes", target_feature = "pclmulqdq"))]
    {
        seed.wrapping_add(10)
    }
    #[cfg(not(any(target_feature = "aes", target_feature = "pclmulqdq")))]
    {
        seed
    }
}

#[isa]
fn automatic_or_implied(seed: u16) -> u16 {
    if ::std::is_x86_feature_detected!("avx") || ::std::is_x86_feature_detected!("avx2") {
        let guaranteed: bool = cfg!(target_feature = "avx");
        assert!(guaranteed, "AVX2 also guarantees AVX");

        seed.wrapping_add(40)
    } else {
        seed
    }
}

#[test]
fn checks_features_in_source_order() {
    let fixed: bool = option_env!("ISA_DISPATCH_FIXED") == Some("1")
        || option_env!("ISA_DISPATCH_X86_FIXED") == Some("1");

    let aes: bool =
        cfg!(target_feature = "aes") || (!fixed && ::std::is_x86_feature_detected!("aes"));
    let pclmulqdq: bool = cfg!(target_feature = "pclmulqdq")
        || (!fixed && ::std::is_x86_feature_detected!("pclmulqdq"));
    let sse41: bool =
        cfg!(target_feature = "sse4.1") || (!fixed && ::std::is_x86_feature_detected!("sse4.1"));
    let avx: bool =
        cfg!(target_feature = "avx") || (!fixed && ::std::is_x86_feature_detected!("avx"));

    let disjunction: u16 = if aes || pclmulqdq {
        11
    } else if sse41 {
        21
    } else {
        1
    };

    assert_eq!(automatic_or(1), disjunction);
    assert_eq!(automatic_or(1), disjunction);
    assert_eq!(automatic_or_implied(1), if avx { 41 } else { 1 });
    assert_eq!(automatic_cfg_any(1), if aes || pclmulqdq { 11 } else { 1 });
    assert_eq!(
        automatic_or_common(1),
        if aes && (pclmulqdq || sse41) { 31 } else { 1 }
    );

    let expected: u16 = if aes {
        11
    } else if pclmulqdq {
        21
    } else {
        1
    };

    assert_eq!(authored_order(1), expected);
    assert_eq!(authored_order(1), expected);
    assert_eq!(mixed(1), if aes { 11 } else { 1 });
    assert_eq!(complementary_cfg(&1), &1);
}
