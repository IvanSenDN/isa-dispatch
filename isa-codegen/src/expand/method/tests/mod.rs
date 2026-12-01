use super::expand;
use crate::{
    expand::{
        policy::{
            DispatchPolicy,
            VectorPolicy, //
        }, //
    }, //
};
use proc_macro2::TokenStream;
use syn::{
    ItemFn,
    parse_quote, //
};

mod profiles;
mod signatures;
mod wrappers;

fn expand_default(source: ItemFn) -> TokenStream {
    expand(
        source,
        parse_quote!(::isa_dispatch),
        None,
        &DispatchPolicy::for_tests(3, false),
        false,
    )
    .unwrap()
}

fn default_vector_versions() -> usize {
    DispatchPolicy::for_tests(3, false)
        .vectors()
        .into_iter()
        .map(|policy: VectorPolicy| policy.profiles().count())
        .sum()
}
