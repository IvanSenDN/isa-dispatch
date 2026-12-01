use super::super::expand;
use super::{
    default_vector_versions,
    expand_default, //
};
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
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Block,
    ImplItem,
    ItemFn,
    ItemImpl,
    Stmt,
    parse_quote,
    parse2, //
};

#[test]
fn scalar_method_preserves_authored_cfg_and_body() {
    let source: ItemFn = parse_quote! {
        pub fn operation(value: u8) -> u8 {
            #[cfg(target_feature = "simd128")]
            let value: u8 = value.rotate_left(3);

            value.wrapping_add(1)
        }
    };

    let generated: TokenStream = expand_default(source);
    let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

    let mut scalars = implementation
        .items
        .into_iter()
        .filter_map(|item: ImplItem| match item {
            ImplItem::Fn(method) if method.sig.ident == "__operation_scalar" => Some(method.block),
            _ => None,
        });

    let inherited_scalar: Block = scalars.next().unwrap();
    let riscv_scalar: Block = scalars.next().unwrap();
    let scalar: Block = scalars.next().unwrap();
    assert!(scalars.next().is_none());

    let expected: Block = parse_quote!({
        #[cfg(target_feature = "simd128")]
        let value: u8 = value.rotate_left(3);

        value.wrapping_add(1)
    });

    assert_eq!(quote!(#scalar).to_string(), quote!(#expected).to_string());
    assert_eq!(
        quote!(#riscv_scalar).to_string(),
        quote!(#expected).to_string()
    );

    let statements: &[Stmt] = &expected.stmts;
    assert_eq!(
        quote!(#inherited_scalar).to_string(),
        quote!({
            const __ISA_DISPATCH_PROOF: u128 = #SCALAR_CONTEXT;
            #(#statements)*
        })
        .to_string()
    );
}

#[test]
fn const_wrapper_and_profile_versions_keep_the_authored_body() {
    let source: ItemFn = parse_quote! {
        pub const fn splat(value: u8) -> Self { Self([value; 16]) }
    };

    let generated: TokenStream = expand_default(source);
    let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

    let mut wrappers: usize = 0;
    let mut versions: usize = 0;

    for item in implementation.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };

        let block: Block = method.block;
        let body: String = quote!(#block).to_string();

        if method.sig.ident == "splat" {
            assert!(method.sig.constness.is_some());
            assert!(body.contains("[value ; 16]"));
            wrappers += 1;
        } else if Text::new(&method.sig.ident)
            .as_str()
            .starts_with("__splat_")
        {
            assert!(body.contains("[value ; 16]"));
            versions += 1;
        }
    }

    assert_eq!(wrappers, 1);
    assert_eq!(versions, 7 + default_vector_versions());
}

#[test]
fn public_wrapper_preserves_authored_inline_policy() {
    for attribute in [
        quote!(),
        quote!(#[inline]),
        quote!(#[inline(always)]),
        quote!(#[inline(never)]),
    ] {
        let source: ItemFn = parse_quote! {
            #attribute
            pub fn operation(self, value: u8) -> u8 { value.wrapping_add(1) }
        };

        let generated: TokenStream = expand_default(source);
        let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

        let mut wrappers: usize = 0;

        for item in implementation.items {
            let ImplItem::Fn(method) = item else {
                continue;
            };
            if method.sig.ident != "operation" {
                continue;
            }

            let actual: TokenStream = method
                .attrs
                .iter()
                .filter(|attribute| attribute.path().is_ident("inline"))
                .map(|attribute| quote!(#attribute))
                .collect();
            assert_eq!(actual.to_string(), attribute.to_string());
            wrappers += 1;
        }

        assert_eq!(wrappers, 1);
    }
}

#[test]
fn inline_always_supplies_the_body_to_the_direct_entry() {
    for always in [false, true] {
        let attribute: TokenStream = if always {
            quote!(#[inline(always)])
        } else {
            quote!()
        };
        let source: ItemFn = parse_quote! {
            #attribute
            pub fn operation(self, value: u8) -> u8 { value.wrapping_add(1) }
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
            let body: String = quote!(#block).to_string();

            assert_eq!(
                body.contains("3u8 .. => unsafe { Self :: __operation_v3"),
                !always
            );
            assert!(!body.contains("Self :: __operation_v4"));
            assert_eq!(body.contains("value . wrapping_add (1)"), always);
            assert_eq!(body.contains("Self :: __operation_neon"), !always);
        }

        assert!(found);
    }
}

#[test]
fn explicit_const_method_keeps_the_inherited_level_instead_of_const_fallback() {
    let policy: DispatchPolicy =
        DispatchPolicy::parse(quote!(x86(v4)), DispatchPolicy::for_tests(3, false)).unwrap();
    let source: ItemFn = parse_quote! {
        const fn operation(&self) -> u8 { 29 }
    };

    let generated: TokenStream =
        expand(source, parse_quote!(::isa_dispatch), None, &policy, true).unwrap();
    let rendered: String = generated.to_string();

    assert!(!rendered.contains("if const { (__ISA_DISPATCH_PROOF as u8) < 4u8 }"));
    assert!(rendered.contains("4u8 .. => unsafe { Self :: __operation_v4"));
}
