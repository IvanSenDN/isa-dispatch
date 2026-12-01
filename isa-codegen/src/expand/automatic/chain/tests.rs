use super::{
    Chain,
    Condition,
    Feature,
    MAX_ALTERNATIVES,
    read_cfg_chain,
    read_condition,
    read_runtime_chain, //
};
use alloc::vec::Vec;
use syn::{
    Expr,
    Macro,
    parse_quote, //
};

use core::iter::{
    RepeatN,
    repeat_n, //
};
use proc_macro2::TokenStream;
use quote::quote;

use crate::expand::{
    automatic::plan::{
        Plan,
        plan_chain, //
    },
    policy::DispatchPolicy, //
};

#[test]
fn leaves_opaque_runtime_predicates_to_the_original_function() {
    let source: Expr = parse_quote! {
        if ::std::is_x86_feature_detected!("aes") || local_condition {
            1
        } else {
            2
        }
    };

    let mut relative: bool = false;

    assert!(read_runtime_chain(&source, &mut relative).is_none());
    assert!(!relative);
}

#[test]
fn records_arch_and_preserves_authored_feature_order() {
    let source: Expr = parse_quote! {
        if ::std::is_x86_feature_detected!("aes")
            && std::is_x86_feature_detected!(r"pclmulqdq")
            && ::std::is_x86_feature_detected!("\x61es")
        {
            1
        } else if ::std::is_x86_feature_detected!("aes") {
            2
        } else {
            3
        }
    };

    let mut relative: bool = false;
    let Some(chain) = read_runtime_chain(&source, &mut relative) else {
        panic!("feature chain should parse");
    };

    assert!(relative);
    assert!(chain.runtime_source);
    assert_eq!(chain.branches.len(), 2);

    let [combined, aes] = chain.branches.as_slice() else {
        unreachable!()
    };
    assert!(combined.applies("x86_64"));
    assert!(!combined.applies("aarch64"));
    assert_eq!(features(&combined.alternatives[0]), ["aes", "pclmulqdq"]);
    assert_eq!(features(&aes.alternatives[0]), ["aes"]);
}

fn features(term: &Condition) -> Vec<&str> {
    term.features.iter().map(Feature::name).collect()
}

#[test]
fn runtime_disjunction_keeps_one_body_and_composes_conjunctions() {
    let source: Expr = parse_quote! {
        if ::std::is_x86_feature_detected!("avx2") && (
            ::std::is_x86_feature_detected!("aes") || std::is_x86_feature_detected!("pclmulqdq")
        ) {
            1
        } else {
            2
        }
    };

    let mut relative: bool = false;
    let Some(chain) = read_runtime_chain(&source, &mut relative) else {
        panic!("feature chain should parse");
    };

    assert!(relative);
    let [branch] = chain.branches.as_slice() else {
        panic!("expected one authored body")
    };
    let [left, right] = branch.alternatives.as_slice() else {
        panic!("expected two alternatives")
    };

    assert_eq!(features(left), ["avx2", "aes"]);
    assert_eq!(features(right), ["avx2", "pclmulqdq"]);
    assert!(branch.applies("x86_64"));
    assert!(!branch.applies("aarch64"));
}

#[test]
fn oversized_disjunction_product_keeps_original_rust() {
    let mut source: Expr = parse_quote! {
        (::std::is_x86_feature_detected!("aes") || ::std::is_x86_feature_detected!("pclmulqdq"))
    };

    let pair: Expr = source.clone();
    let mut relative: bool = false;

    for _ in 0..MAX_ALTERNATIVES.ilog2() {
        source = parse_quote!(#source && #pair);
    }

    assert!(read_condition(&source, &mut relative).is_none());
}

#[test]
fn cfg_if_accepts_arch_conjunctions() {
    let source: Macro = parse_quote! {
        ::cfg_if::cfg_if! {
            if #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "avx2"))] {
                1
            } else {
                2
            }
        }
    };

    let Some(Chain {
        branches,
        runtime_source: false,
        ..
    }) = read_cfg_chain(&source)
    else {
        panic!("cfg_if feature chain should parse");
    };
    let [branch] = branches.as_slice() else {
        unreachable!()
    };

    assert!(branch.applies("x86") && branch.applies("x86_64"));
    assert!(!branch.applies("aarch64"));
}

#[test]
fn cfg_if_accepts_feature_alternatives() {
    let source: Macro = parse_quote! {
        ::cfg_if::cfg_if! {
            if #[cfg(all(
                target_arch = "x86_64",
                any(target_feature = "aes", target_feature = "pclmulqdq")
            ))] {
                1
            } else {
                2
            }
        }
    };

    let Some(Chain {
        branches,
        runtime_source: false,
        ..
    }) = read_cfg_chain(&source)
    else {
        panic!("cfg_if feature chain should parse");
    };
    let [branch] = branches.as_slice() else {
        panic!("expected one authored body")
    };
    let [left, right] = branch.alternatives.as_slice() else {
        panic!("expected two alternatives")
    };

    assert_eq!(features(left), ["aes"]);
    assert_eq!(features(right), ["pclmulqdq"]);
    assert!(branch.applies("x86_64"));
    assert!(!branch.applies("x86"));
}

#[test]
fn foreign_alternatives_still_count_toward_the_resolver_limit() {
    let policy: DispatchPolicy =
        DispatchPolicy::for_tests(3, false).with_emission_target(Some("x86_64"));
    let condition: TokenStream = quote!(all(target_arch = "aarch64", target_feature = "neon"));
    let conditions: RepeatN<&TokenStream> = repeat_n(&condition, 64);
    let branch: TokenStream = quote!(if #[cfg(any(#(#conditions),*))] { 1 } else);

    for last in [62, 63] {
        let branches: RepeatN<&TokenStream> = repeat_n(&branch, 3);
        let conditions: RepeatN<&TokenStream> = repeat_n(&condition, last);
        let source: Macro = parse_quote! {
            ::cfg_if::cfg_if! {
                #(#branches)*
                if #[cfg(any(#(#conditions),*))] { 2 } else { 0 }
            }
        };
        let chain: Chain = read_cfg_chain(&source).expect("valid cfg_if chain");
        let unranked: Option<Plan> = plan_chain(chain, &policy, false);

        if last == 62 {
            let accepted: Plan = unranked.expect("254 source alternatives fit");
            assert!(accepted.arches.is_empty());
        } else {
            assert!(unranked.is_none());
        }

        let chain: Chain = read_cfg_chain(&source).expect("valid cfg_if chain");
        assert!(plan_chain(chain, &policy, true).is_none());
    }
}
