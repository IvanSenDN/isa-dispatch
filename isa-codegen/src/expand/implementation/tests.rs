use super::{
    owner::supports_inherent_helpers,
    trait_impl::{
        HelperCalls,
        emit_private_helper,
        helper_override, //
    }, //
};
use alloc::{
    collections::BTreeSet,
    string::String, //
};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    ImplItem,
    ImplItemFn,
    ItemImpl,
    Path,
    parse_quote, //
};

#[test]
fn private_helper_declaration_keeps_only_existence_conditions() {
    let helper: ImplItemFn = parse_quote! {
        #[cfg(target_arch = "loongarch64")]
        #[cfg_attr(not(target_feature = "lsx"), target_feature(enable = "lsx"))]
        #[cfg_attr(test, cold, cfg_attr(unix, inline, cfg(feature = "test-kernel")))]
        unsafe fn kernel(&self) {}
    };
    let authored: TokenStream = quote!(#helper);

    let helper_trait: Path = parse_quote!(Private);
    let names: BTreeSet<String> = BTreeSet::new();
    let mut calls: HelperCalls<'_> = HelperCalls {
        helper_trait: &helper_trait,
        names,
    };
    let mut declarations: TokenStream = TokenStream::new();
    let mut implementations: TokenStream = TokenStream::new();

    emit_private_helper(helper, &mut calls, &mut declarations, &mut implementations);

    let expected: TokenStream = quote! {
        #[cfg(target_arch = "loongarch64")]
        #[cfg_attr(test, cfg_attr(unix, cfg(feature = "test-kernel")))]
        unsafe fn kernel(&self);
    };

    assert_eq!(declarations.to_string(), expected.to_string());
    assert_eq!(implementations.to_string(), authored.to_string());
}

#[test]
fn trait_overrides_forward_all_explicit_generic_arguments() {
    let helper: ImplItemFn = parse_quote! {
        unsafe fn __isa_bridge_convert<'a, const LEVEL: u8, T: Copy, const N: usize>(&'a self, input: &'a [T; N]) -> &'a [T; N]
        where Self: 'a { input }
    };

    let forwarding: ImplItem = helper_override(
        &helper,
        &parse_quote!(Owner<S>),
        Some(&parse_quote!(Private<S>)),
        None,
    )
    .unwrap();

    let rendered: String = quote!(#forwarding).to_string();

    assert!(
        rendered.contains(
            "< Owner < S > as Private < S > > :: __isa_entry_convert :: < LEVEL , T , N >"
        )
    );
    assert!(rendered.contains("where Self : 'a"));
}

#[test]
fn unmarked_trait_helpers_require_compatible_nominal_owners() {
    let nominal: ItemImpl = parse_quote!(
        impl<T, const N: usize> Original for Owner<T, N> {}
    );
    let associated: ItemImpl = parse_quote!(
        impl<T, U> Original<U> for Owner<T> where T: Iterator<Item = U> {}
    );
    let primitive: ItemImpl = parse_quote!(
        impl<T> Original<T> for u64 {}
    );
    let trait_only: ItemImpl = parse_quote!(
        impl<T> Original<T> for Owner {}
    );
    let projection: ItemImpl = parse_quote!(
        impl<T> Original for Owner<T::Assoc> {}
    );

    assert!(supports_inherent_helpers(&nominal));
    assert!(supports_inherent_helpers(&associated));
    assert!(!supports_inherent_helpers(&primitive));
    assert!(!supports_inherent_helpers(&trait_only));
    assert!(!supports_inherent_helpers(&projection));
}
