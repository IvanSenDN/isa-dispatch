use alloc::string::String;
use proc_macro2::{
    Ident,
    Span,
    TokenStream, //
};
use quote::quote;
use syn::{
    Block,
    Expr,
    Stmt,
    parse_quote, //
};

use super::{
    FeatureTarget,
    may_change,
    specialize, //
};

fn rendered(body: &Block, target: FeatureTarget, features: &str) -> String {
    let specialized: Block =
        specialize(body, target, features).expect("expected a feature rewrite");
    quote!(#specialized).to_string()
}

fn assert_specialized_pair(
    body: &Block,
    target: FeatureTarget,
    features: &str,
    expected: [Expr; 2],
) {
    let specialized: Block =
        specialize(body, target, features).expect("expected a feature rewrite");
    let [Stmt::Expr(Expr::Tuple(tuple), None)] = specialized.stmts.as_slice() else {
        panic!("expected a tuple as the block result");
    };

    assert_eq!(tuple.elems.len(), expected.len());

    for (actual, expected) in tuple.elems.iter().zip(expected) {
        assert_eq!(quote!(#actual).to_string(), quote!(#expected).to_string());
    }
}

#[test]
fn ranked_detectors_select_the_branch_for_the_profile() {
    let cases: [(FeatureTarget, &str, &str); 6] = [
        (FeatureTarget::X86_32, "is_x86_feature_detected", "sse4.2"),
        (FeatureTarget::X86_64, "is_x86_feature_detected", "avx2"),
        (FeatureTarget::Arm, "is_arm_feature_detected", "neon"),
        (FeatureTarget::Aarch64, "is_aarch64_feature_detected", "sve"),
        (
            FeatureTarget::Loongarch64,
            "is_loongarch_feature_detected",
            "lasx",
        ),
        (
            FeatureTarget::S390x,
            "is_s390x_feature_detected",
            "vector-enhancements-2",
        ),
    ];

    for (target, detector, feature) in cases {
        let detector: Ident = Ident::new(detector, Span::call_site());
        let tokens: TokenStream =
            quote!({ if ::std::arch::#detector!(#feature,) { 1 } else { 2 } });
        let body: Block = parse_quote!(#tokens);

        assert!(may_change(&tokens));
        assert_eq!(
            rendered(&body, target, feature),
            quote!({ { 1 } }).to_string()
        );
        assert_eq!(
            rendered(&body, target, ""),
            quote!({
                {
                    #[cfg(target_feature = #feature)]
                    {
                        1
                    }
                    #[cfg(not(target_feature = #feature))]
                    {
                        2
                    }
                }
            })
            .to_string(),
        );
    }
}

#[test]
fn detector_aliases_follow_the_canonical_feature() {
    let x86: Block = parse_quote!({ std::is_x86_feature_detected!("abm") });
    let arm: Block = parse_quote!({
        (
            std::arch::is_aarch64_feature_detected!("asimd"),
            std::arch::is_aarch64_feature_detected!("fp"),
            std::arch::is_aarch64_feature_detected!("pmull"),
        )
    });

    assert_eq!(
        rendered(&x86, FeatureTarget::X86_64, "lzcnt"),
        quote!({ true }).to_string()
    );
    assert_eq!(
        rendered(&x86, FeatureTarget::X86_64, ""),
        quote!({ ::core::cfg!(target_feature = "lzcnt") }).to_string(),
    );
    assert_eq!(
        rendered(&arm, FeatureTarget::Aarch64, "neon,aes"),
        quote!({ (true, true, true,) }).to_string(),
    );
}

#[test]
fn unsupported_and_unproven_runtime_queries_stay_dynamic() {
    let riscv: Block = parse_quote!({
        (
            std::arch::is_riscv_feature_detected!("zba"),
            std::arch::is_riscv_feature_detected!("zbb"),
        )
    });
    let arm: Block = parse_quote!({
        (
            std::arch::is_aarch64_feature_detected!("aes"),
            std::arch::is_aarch64_feature_detected!("sme"),
            std::arch::is_arm_feature_detected!("neon"),
        )
    });

    assert_specialized_pair(
        &riscv,
        FeatureTarget::Riscv,
        "zba",
        [
            parse_quote!(true),
            parse_quote!(std::arch::is_riscv_feature_detected!("zbb")),
        ],
    );
    assert!(specialize(&arm, FeatureTarget::Aarch64, "neon,sve,sve2").is_none());
}

#[test]
fn cfg_predicates_keep_unproven_build_features() {
    let body: Block = parse_quote!({
        (
            core::cfg!(target_feature = "simd128"),
            cfg!(target_feature = "relaxed-simd"),
        )
    });

    assert_specialized_pair(
        &body,
        FeatureTarget::Wasm,
        "simd128",
        [
            parse_quote!(core::cfg!(all())),
            parse_quote!(cfg!(target_feature = "relaxed-simd")),
        ],
    );
}
