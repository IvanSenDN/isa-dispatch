//! Choose how to emit the helpers and wrappers of an impl block.

use super::policy::DispatchPolicy;
use crate::{
    registry::Registry,
    text::Text, //
};
use alloc::boxed::Box;
use core::mem::replace;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Error,
    ImplItem,
    ImplItemFn,
    ItemFn,
    ItemImpl,
    Path,
    Result, //
};

mod inherent;
mod owner;
mod trait_impl;

#[cfg(test)]
mod tests;

use inherent::inherent_implementation;
use owner::supports_inherent_helpers;
use trait_impl::marked_implementation;

pub(super) fn expand(
    mut implementation: ItemImpl,
    runtime: Path,
    policy: &DispatchPolicy,
    ranked: bool,
) -> Result<TokenStream> {
    if let Some((trait_path, _)) = &implementation.trait_ {
        let mut all_marked: bool = true;
        let mut methods: usize = 0;

        for item in &mut implementation.items {
            let Some(function) = take_function(item) else {
                continue;
            };

            methods += 1;
            all_marked &= Registry::load(&function)?.is_dispatch_trait_method(
                trait_path,
                Text::new(&function.sig.ident).as_str(),
                None,
            );

            *item = ImplItem::Fn(impl_function(function));
        }

        if methods == 0 {
            return Ok(quote!(#implementation));
        }

        if all_marked {
            return marked_implementation(implementation, runtime, policy, ranked);
        }

        if !supports_inherent_helpers(&implementation) {
            return Err(Error::new_spanned(
                &implementation.self_ty,
                "mark the implemented trait with #[isa] before using #[isa] impl with primitive owners or parameters not constrained by Self",
            ));
        }
    }

    inherent_implementation(implementation, runtime, policy, ranked)
}

fn take_function(item: &mut ImplItem) -> Option<ItemFn> {
    let authored: ImplItem = replace(item, ImplItem::Verbatim(TokenStream::new()));
    let ImplItem::Fn(method) = authored else {
        *item = authored;
        return None;
    };

    Some(ItemFn {
        attrs: method.attrs,
        vis: method.vis,
        modifiers: method.modifiers,
        sig: method.sig,
        block: Box::new(method.block),
    })
}

fn impl_function(function: ItemFn) -> ImplItemFn {
    ImplItemFn {
        attrs: function.attrs,
        vis: function.vis,
        modifiers: function.modifiers,
        sig: function.sig,
        block: *function.block,
    }
}
