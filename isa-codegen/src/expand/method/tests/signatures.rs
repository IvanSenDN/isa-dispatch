use super::{
    default_vector_versions,
    expand_default, //
};
use alloc::string::String;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Block,
    ImplItem,
    ItemFn,
    ItemImpl,
    Signature,
    parse_quote,
    parse2, //
};

#[test]
fn type_const_lifetime_generics_and_where_clauses_survive_every_entry() {
    let source: ItemFn = parse_quote! {
        pub fn convert<'a, T: Copy + 'a, const N: usize>(&'a self, value: &'a [T; N]) -> &'a [T; N]
        where Self: 'a { value }
    };

    let generated: TokenStream = expand_default(source);
    let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

    let mut entries: usize = 0;

    for item in implementation.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };

        entries += 1;
        assert!(method.sig.generics.where_clause.is_some());

        let block: Block = method.block;
        let body: String = quote!(#block).to_string();

        if method.sig.ident == "__isa_bridge_convert" {
            let signature: &Signature = &method.sig;
            let signature: String = quote!(#signature).to_string();

            assert!(
                signature.contains("< 'a , # [cfg (")
                    && signature.contains(
                        "const __ISA_DISPATCH_PROOF : u128 , T : Copy + 'a , const N : usize >"
                    )
            );
            assert!(body.contains("Self :: __convert_scalar :: < __ISA_DISPATCH_PROOF , T , N >"));
        }

        if method.sig.ident == "convert" {
            assert!(body.contains("Self :: __convert_v1 :: < T , N >"));
            assert!(body.contains("Self :: __convert_scalar :: < 0 , T , N >"));
            assert!(!body.contains(":: < 'a"));
        }
    }

    assert_eq!(entries, 9 + default_vector_versions());
}

#[test]
fn original_type_and_const_parameter_order_is_kept() {
    let source: ItemFn = parse_quote! {
        fn mixed<const N: usize, T: Copy>(value: [T; N]) -> [T; N] { value }
    };

    let generated: TokenStream = expand_default(source);
    let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

    for item in implementation.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };
        if method.sig.ident == "mixed" {
            let block: Block = method.block;
            let body: String = quote!(#block).to_string();
            assert!(body.contains("Self :: __mixed_v1 :: < N , T >"));
        }
    }
}

#[test]
fn wrapper_leaves_opaque_arguments_and_receiver_elision_to_rust() {
    let source: ItemFn = parse_quote! {
        fn choose(&self, other: &u8, value: impl Into<u8>) -> &u8 {
            if *other == 0 { let _: u8 = value.into(); }
            &self.value
        }
    };

    let generated: TokenStream = expand_default(source);
    let implementation: ItemImpl = parse2(quote!(impl Example { #generated })).unwrap();

    for item in implementation.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };

        let signature: &Signature = &method.sig;
        assert!(
            quote!(#signature)
                .to_string()
                .contains("value : impl Into < u8 >")
        );

        let block: &Block = &method.block;
        let body: String = quote!(#block).to_string();

        if method.sig.ident == "choose" {
            assert!(body.contains("Self :: __choose_v1 (self , other , value)"));
            assert!(body.contains("Variant :: new (& [\"neon\"] , 0u8)"));
            assert!(body.contains("Self :: __choose_scalar"));
            assert!(!body.contains("unsafe fn"));
            assert!(!body.contains("value . into ()"));
        }

        if method.sig.ident == "__choose_v1" {
            assert!(body.contains("if * other == 0 { let _ : u8 = value . into () ; }"));
        }
    }
}
