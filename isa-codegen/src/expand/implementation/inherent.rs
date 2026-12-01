//! Emit helpers in an inherent impl and keep the original methods.

use super::super::{
    method::{
        MethodEntries,
        MethodScope,
        VersionOutput,
        expand_method, //
    },
    policy::DispatchPolicy, //
};
use super::trait_impl::helper_override;
use crate::{
    registry::{
        DependencyInputs,
        Registry, //
    },
    specialize::specialize_body_in_scope,
    text::Text, //
};
use alloc::{
    boxed::Box,
    vec::Vec, //
};
use proc_macro2::TokenStream;
use quote::ToTokens;
use quote::quote;
use syn::visit_mut::VisitMut;
use syn::{
    Block,
    ImplItem,
    ImplItemFn,
    ItemFn,
    ItemImpl,
    Path,
    Result,
    Type,
    parse_quote, //
};

use super::{
    impl_function,
    take_function,
    trait_impl::AssociatedTypes, //
};

// Keep the ordinary methods in the original impl and put generated helpers
// in an inherent impl. For trait methods, qualify associated types before
// moving signatures and bodies into the new impl.
pub(super) fn inherent_implementation(
    mut implementation: ItemImpl,
    runtime: Path,
    policy: &DispatchPolicy,
    ranked: bool,
) -> Result<TokenStream> {
    let mut helpers: ItemImpl = ItemImpl {
        attrs: implementation.attrs.clone(),
        modifiers: implementation.modifiers.clone(),
        unsafety: None,
        impl_token: implementation.impl_token,
        generics: implementation.generics.clone(),
        trait_: None,
        self_ty: implementation.self_ty.clone(),
        brace_token: implementation.brace_token,
        items: Vec::new(),
    };

    let owner: &Type = &implementation.self_ty;
    let trait_path: Option<&Path> = implementation.trait_.as_ref().map(|(path, _)| path);

    let mut trait_helpers: Vec<ImplItem> = Vec::new();
    let mut inputs: DependencyInputs = DependencyInputs::default();
    let mut helper_tokens: TokenStream = TokenStream::new();
    let mut generated: Vec<ItemFn> = Vec::new();

    for item in &mut implementation.items {
        let Some(mut function) = take_function(item) else {
            continue;
        };

        let marked_trait_method: bool = match trait_path {
            Some(trait_path) => Registry::load(&function)?.is_dispatch_trait_method(
                trait_path,
                Text::new(&function.sig.ident).as_str(),
                None,
            ),
            None => false,
        };

        let (body, method_policy, method_ranked): (Box<Block>, DispatchPolicy, bool) =
            specialize_body_in_scope(
                &mut function,
                Some(owner),
                &implementation.generics,
                &mut inputs,
                policy,
            )?;

        let output: VersionOutput<'_> = if trait_path.is_some() {
            VersionOutput::Ast(&mut generated)
        } else {
            VersionOutput::Tokens(&mut helper_tokens)
        };

        let scope: MethodScope<'_> =
            trait_path.map_or(MethodScope::Inherent, MethodScope::TraitImpl);
        let MethodEntries { bridge, wrapper } = expand_method(
            function,
            &runtime,
            Some(body),
            output,
            &method_policy,
            scope,
            ranked || method_ranked,
        )?;

        for helper in generated.drain(..) {
            inherent_helper(helper, trait_path).to_tokens(&mut helper_tokens);
        }

        if trait_path.is_some() {
            let bridge: ImplItemFn = inherent_helper(bridge.into_ast()?, trait_path);
            if marked_trait_method {
                trait_helpers.push(helper_override(
                    &bridge,
                    owner,
                    None,
                    policy.emission_target(),
                )?);
            }
            bridge.to_tokens(&mut helper_tokens);
        } else {
            bridge.to_tokens(&mut helper_tokens);
        }

        *item = ImplItem::Verbatim(wrapper);
    }

    implementation.items.extend(trait_helpers);
    helpers.items.push(ImplItem::Verbatim(helper_tokens));

    let inputs: TokenStream = inputs.emit(&implementation.attrs)?;

    Ok(quote!(#implementation #helpers #inputs))
}

fn inherent_helper(function: ItemFn, trait_path: Option<&Path>) -> ImplItemFn {
    let mut helper: ImplItemFn = impl_function(function);

    if let Some(trait_path) = trait_path {
        // Specialized callers can be in downstream crates.
        helper.vis = parse_quote!(pub);
        AssociatedTypes(trait_path).visit_impl_item_fn_mut(&mut helper);
    }
    helper
}
