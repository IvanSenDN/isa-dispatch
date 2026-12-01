//! Record settings and compiled dependencies in Cargo fingerprints.

use super::environment::{
    FIXED,
    MAX, //
};
use crate::{
    bridge::ENV_PREFIX,
    registry::extern_markers,
    text::Text, //
};
use alloc::string::String;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Attribute,
    Path, //
};

use super::{
    X86_FIXED,
    X86_MAX, //
};

pub(in crate::expand) fn track_settings(runtime: &Path, attrs: &[Attribute]) -> TokenStream {
    let name: Text = Text::new(&runtime.segments.last().expect("ISA runtime path").ident);
    let marker: Text = Text::new(format_args!("{ENV_PREFIX}{}", name.as_str()));
    let marker: &str = marker.as_str();

    let conditional: bool = attrs
        .iter()
        .any(|attr: &Attribute| attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr"));

    let externs: &[String] = extern_markers(conditional);
    let count: usize = 7 + externs.len();

    // Rustc records these inputs in the compiled package's dep-info. Its
    // downstream consumers can identify the exact package and used protocol.
    quote! {
        const _: [::core::option::Option<&str>; #count] = [
            ::core::option_env!(#MAX),
            ::core::option_env!(#FIXED),
            ::core::option_env!(#X86_MAX),
            ::core::option_env!(#X86_FIXED),
            ::core::option_env!("CARGO_MANIFEST_DIR"),
            ::core::option_env!("CARGO_PKG_NAME"),
            ::core::option_env!(#marker),
            #(::core::option_env!(#externs),)*
        ];
    }
}
