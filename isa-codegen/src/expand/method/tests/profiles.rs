use super::super::{
    MethodEntries,
    MethodScope,
    VersionOutput,
    expand,
    expand_method, //
};
use super::expand_default;
use crate::{
    expand::{
        policy::{
            DispatchPolicy, //
        },
        targets::SCALAR_CONTEXT, //
    },
    text::Text, //
};
use alloc::string::String;
use core::option::Option;
use isa_core::profiles::{
    aarch64::BASELINE as AARCH64_BASELINE,
    x86::FEATURES as X86_FEATURES, //
};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Attribute,
    Block,
    ImplItem,
    ItemFn,
    ItemImpl,
    Signature,
    parse_quote,
    parse2, //
};

#[test]
fn ordinary_methods_emit_only_the_known_target_and_scalar_fallback() {
    let source: ItemFn = parse_quote! {
        fn operation(&self, value: u8) -> u8 {
            value.wrapping_add(1)
        }
    };
    let policy: DispatchPolicy = DispatchPolicy::for_tests(3, false);

    for (arch, native, foreign) in [
        ("x86_64", "__operation_v1", "__operation_wasm_1"),
        ("wasm32", "__operation_wasm_1", "__operation_v1"),
    ] {
        let generated: TokenStream = expand(
            source.clone(),
            parse_quote!(::isa_dispatch),
            None,
            &policy.with_emission_target(Some(arch)),
            false,
        )
        .unwrap();
        let rendered: String = generated.to_string();

        assert!(rendered.contains(native));
        assert!(!rendered.contains(foreign));
        assert!(rendered.contains("__operation_scalar"));
        assert!(rendered.contains("const __ISA_DISPATCH_PROOF : u128"));
        assert!(!rendered.contains("target_arch = \"arm64ec\""));
    }
}

#[test]
fn streamed_leaves_keep_their_proof_features_and_inner_attributes() {
    let source: ItemFn = parse_quote! {
        pub fn operation(value: u8) -> u8 {
            #![allow(unused)]
            value.wrapping_add(1)
        }
    };

    let generated: TokenStream = expand(
        source,
        parse_quote!(::isa_dispatch),
        None,
        &DispatchPolicy::for_tests(4, false),
        false,
    )
    .unwrap();
    let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

    let mut checked: usize = 0;

    for item in implementation.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };

        let (level, features): (u8, Option<&str>) = match Text::new(&method.sig.ident).as_str() {
            "__operation_v1" => (1, Some(X86_FEATURES[0])),
            "__operation_wasm_1" => (1, None),
            "__operation_v4" => (4, Some(X86_FEATURES[3])),
            "__operation_neon" | "__operation_armv7_neon" => (AARCH64_BASELINE, Some("neon")),
            _ => continue,
        };

        let body: &Block = &method.block;
        let context: u128 = u128::from(level);
        let expected: String = quote!({
            const __ISA_DISPATCH_PROOF: u128 = #context;
            value.wrapping_add(1)
        })
        .to_string();

        assert_eq!(quote!(#body).to_string(), expected);

        if let Some(features) = features {
            let attributes: &[Attribute] = &method.attrs;
            let enabled: TokenStream = quote!(target_feature(enable = #features));
            assert!(
                quote!(#(#attributes)*)
                    .to_string()
                    .contains(&enabled.to_string())
            );
        }

        assert!(
            method
                .attrs
                .iter()
                .any(|attribute| attribute.path().is_ident("allow"))
        );
        assert!(
            method
                .attrs
                .iter()
                .any(|attribute| attribute.path().is_ident("forbid"))
        );

        checked += 1;
    }

    assert_eq!(checked, 4 + usize::from(cfg!(feature = "armv7_neon")));
}

#[test]
fn explicit_method_can_resolve_above_the_inherited_level() {
    let policy: DispatchPolicy =
        DispatchPolicy::parse(quote!(x86(v4)), DispatchPolicy::for_tests(3, false)).unwrap();
    let source: ItemFn = parse_quote! {
        unsafe fn operation<const N: usize>(&self, values: [u8; N]) -> u8 { values[0].wrapping_add(1) }
    };

    let mut helpers: TokenStream = TokenStream::new();
    let MethodEntries { bridge, .. } = expand_method(
        source,
        &parse_quote!(::isa_dispatch),
        None,
        VersionOutput::Tokens(&mut helpers),
        &policy,
        MethodScope::TraitImpl(&parse_quote!(Original<T>)),
        true,
    )
    .unwrap();
    let rendered: String = quote!(#bridge).to_string();

    assert!(rendered.contains("if const { (__ISA_DISPATCH_PROOF as u8) < 4u8 }"));
    assert!(rendered.contains(
        "return unsafe { < Self as Original < T > > :: operation :: < N > (self , values) }"
    ));
    assert!(rendered.contains("4u8 .. => unsafe { Self :: __operation_v4"));
}

#[test]
fn inline_kernel_has_one_x86_body_and_keeps_public_feature_leaves() {
    let source: ItemFn = parse_quote! {
        #[inline(always)]
        fn operation(self, input: u8) -> u8 {
            let mut result: u8 = input;

            for index in 0..4 { result = result.wrapping_add(index); }

            result
        }
    };

    let generated: TokenStream = expand_default(source);
    let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

    let mut x86_leaves: usize = 0;
    let mut found: bool = false;

    for item in implementation.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };

        if matches!(
            Text::new(&method.sig.ident).as_str(),
            "__operation_v1" | "__operation_v2" | "__operation_v3"
        ) {
            x86_leaves += 1;
        }

        if method.sig.ident == "__isa_bridge_operation" {
            found = true;
            let block: Block = method.block;
            let rendered: String = quote!(#block).to_string();

            assert_eq!(rendered.matches("for index in 0 .. 4").count(), 2);
            assert!(!rendered.contains("SELECTED"));
        }
    }

    assert!(found);
    assert_eq!(x86_leaves, 3);
}

#[test]
fn inline_entry_preserves_authored_const_arguments() {
    let source: ItemFn = parse_quote! {
        #[inline(always)]
        fn operation(self) -> Self { self.delegate::<{ 2 + 1 }>() }
    };

    let generated: TokenStream = expand_default(source);
    let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

    let mut found: bool = false;

    for item in implementation.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };
        if method.sig.ident != "__isa_bridge_operation" {
            continue;
        }

        found = true;
        let block: Block = method.block;
        let rendered: String = quote!(#block).to_string();
        let call: TokenStream = quote!(self.delegate::<{ 2 + 1 }>());

        assert_eq!(rendered.matches(&call.to_string()).count(), 2);
    }

    assert!(found);
}

#[test]
fn vector_method_caches_the_entry_profile_and_clamps_the_direct_call() {
    let source: ItemFn = parse_quote! {
        fn operation(self, value: u8) -> u8 { value.wrapping_add(1) }
    };
    let policy: DispatchPolicy = DispatchPolicy::parse(
        quote!(aarch64(sve2), loongarch64(lasx), x86(avx2)),
        DispatchPolicy::for_tests(3, false),
    )
    .unwrap();

    let generated: TokenStream =
        expand(source, parse_quote!(::isa_dispatch), None, &policy, true).unwrap();
    let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

    let mut entry_checked: bool = false;
    let mut direct_checked: bool = false;

    for item in implementation.items {
        let ImplItem::Fn(method) = item else { continue };

        let block: &Block = &method.block;
        let body: String = quote!(#block).to_string();

        if method.sig.ident == "operation" {
            let sve2: usize = body.find("Variant :: new (& [\"sve2\"] , 2u8)").unwrap();
            let sve: usize = body.find("Variant :: new (& [\"sve\"] , 1u8)").unwrap();
            let neon: usize = body.find("Variant :: new (& [\"neon\"] , 0u8)").unwrap();
            assert!(sve2 < sve && sve < neon);

            let lasx: usize = body.find("Variant :: new (& [\"lasx\"] , 2u8)").unwrap();
            let lsx: usize = body.find("Variant :: new (& [\"lsx\"] , 1u8)").unwrap();
            assert!(lasx < lsx);

            let avx2: TokenStream = quote!(Variant::new(
                &[
                    "sse", "sse2", "sse3", "ssse3", "sse4.1", "sse4.2", "avx", "avx2"
                ],
                3u8
            ));
            let sse42: TokenStream = quote!(Variant::new(
                &["sse", "sse2", "sse3", "ssse3", "sse4.1", "sse4.2"],
                2u8
            ));

            let avx2: usize = body.find(&avx2.to_string()).unwrap();
            let sse42: usize = body.find(&sse42.to_string()).unwrap();
            assert!(avx2 < sse42);

            assert!(body.contains("Self :: __operation_sse42"));
            assert!(body.contains("SELECTED . get"));
            assert!(body.contains("Self :: __operation_scalar"));
            entry_checked = true;
        }

        if method.sig.ident == "__isa_bridge_operation" {
            assert!(body.contains("if inherited <= 2u8"));
            assert!(body.contains("2u8 => unsafe { Self :: __operation_sve2"));

            let scalar: TokenStream = quote!(if const { __ISA_DISPATCH_PROOF == #SCALAR_CONTEXT } {
                return unsafe { Self::__operation_scalar(self, value) };
            });
            assert!(body.contains(&scalar.to_string()));
            assert!(!body.contains("SELECTED . get"));
            direct_checked = true;
        }
    }

    assert!(entry_checked && direct_checked);
}

#[test]
fn extra_features_keep_the_base_level_and_require_the_inherited_bundle() {
    let policy: DispatchPolicy =
        DispatchPolicy::parse(quote!(x86(v3, aes)), DispatchPolicy::for_tests(3, false)).unwrap();
    let source: ItemFn = parse_quote! {
        fn operation(&self) -> u8 { 17 }
    };

    let generated: TokenStream =
        expand(source, parse_quote!(::isa_dispatch), None, &policy, true).unwrap();
    let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

    let extra_context: u128 = policy.extra_context();
    let extra_mask: u128 = policy.extra_mask();
    let mut extras: usize = 0;

    for item in implementation.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };

        let block: &Block = &method.block;
        let rendered: String = quote!(#block).to_string();

        if method.sig.ident == "__operation_extra" {
            let marker: TokenStream = quote!(const __ISA_DISPATCH_PROOF: u128 = #extra_context;);
            assert!(rendered.contains(&marker.to_string()));
            assert!(rendered.ends_with("17 }"));

            let attributes: &[Attribute] = &method.attrs;
            let features: String = format!("{},aes", X86_FEATURES[2]);
            let enabled: TokenStream = quote!(target_feature(enable = #features));
            let globally_enabled: TokenStream = quote!(not(all(target_feature = "aes")));
            let rendered_attributes: String = quote!(#(#attributes)*).to_string();

            assert!(rendered_attributes.contains(&enabled.to_string()));
            assert!(rendered_attributes.contains(&globally_enabled.to_string()));
            extras += 1;
        } else if method.sig.ident == "__isa_bridge_operation" {
            let guard: TokenStream =
                quote!((__ISA_DISPATCH_PROOF | baseline) & #extra_mask == #extra_mask);
            assert!(rendered.contains(&guard.to_string()));
            assert!(rendered.contains("return unsafe { Self :: __operation_extra (self ,) }"));

            let active: TokenStream = policy.extra_guard();
            let fallback: TokenStream = quote! {
                #[cfg(not(#active))]
                if const { (__ISA_DISPATCH_PROOF as u8) < 3u8 } {
                    return Self::operation(self,);
                }
            };

            assert!(rendered.contains(&fallback.to_string()));
        }
    }

    assert_eq!(extras, 1);
}

#[test]
fn riscv_methods_select_one_bundle_and_forward_the_inherited_proof() {
    let policy: DispatchPolicy = DispatchPolicy::parse(
        quote!(riscv32(zba), riscv64(zbb, zbs)),
        DispatchPolicy::for_tests(3, false),
    )
    .unwrap();
    let source: ItemFn = parse_quote! {
        fn operation(&self, value: u32) -> u32 { value.rotate_left(5) }
    };

    let generated: TokenStream =
        expand(source, parse_quote!(::isa_dispatch), None, &policy, true).unwrap();
    let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

    let mut bundle_leaves: usize = 0;

    for item in implementation.items {
        let ImplItem::Fn(method) = item else { continue };

        let block: &Block = &method.block;
        let body: String = quote!(#block).to_string();

        if method.sig.ident == "__operation_riscv_extra" {
            let signature: &Signature = &method.sig;
            assert!(
                quote!(#signature)
                    .to_string()
                    .contains("const __ISA_DISPATCH_PROOF : u128")
            );
            assert_eq!(body, quote!({ value.rotate_left(5) }).to_string());
            bundle_leaves += 1;
        } else if method.sig.ident == "operation" {
            assert!(body.contains("Variant :: new (& [\"zba\"] , 1)"));
            assert!(body.contains("Variant :: new (& [\"zbb\" , \"zbs\"] , 1)"));
            assert!(body.contains("Self :: __operation_riscv_extra :: < 10u128 , >"));
            assert!(body.contains("Self :: __operation_scalar :: < 0 , >"));
        } else if method.sig.ident == "__isa_bridge_operation" {
            let proof: TokenStream = policy.riscv()[1].inherited();
            assert!(body.contains(&proof.to_string()));
            assert!(body.contains("Self :: __operation_riscv_extra :: < __ISA_DISPATCH_PROOF , >"));
            assert!(body.contains("Self :: __operation_scalar :: < __ISA_DISPATCH_PROOF , >"));
            assert!(!body.contains("SELECTED"));
        }
    }

    assert_eq!(bundle_leaves, 2);
}
