//! Function specialization for processor instruction sets.

#![cfg_attr(nightly_features, feature(proc_macro_diagnostic, proc_macro_span))]
#![cfg_attr(portable_simd, feature(portable_simd))]

extern crate alloc;

use alloc::string::String;
use proc_macro::TokenStream;

#[cfg(nightly_features)]
use proc_macro::Span;

use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::{
    LitStr,
    Path,
    Result,
    parse_macro_input, //
};

mod bridge;
mod expand;
mod registry;
mod specialize;
mod text;

use self::{
    expand::expand,
    registry::runtime_path, //
};

/// Specializes synchronous functions, methods, default trait methods and impl blocks.
///
/// Calls to annotated helpers are resolved through the source module graph
/// and invoke their implementation directly at the caller's instruction level.
/// Inherent methods are supported, including constant constructors.
#[proc_macro_attribute]
pub fn isa(options: TokenStream, item: TokenStream) -> TokenStream {
    expand_for_target(options, item, None)
}

macro_rules! architecture_entries {
    ($($arch:literal => $entry:ident),+ $(,)?) => {
        const ARCHITECTURES: &[&str] = &[$($arch),+];

        $(
            #[doc(hidden)]
            #[proc_macro_attribute]
            pub fn $entry(options: TokenStream, item: TokenStream) -> TokenStream {
                expand_for_target(options, item, Some($arch))
            }
        )+
    };
}

architecture_entries! {
    "x86" => __isa_x86,
    "x86_64" => __isa_x86_64,
    "arm" => __isa_arm,
    "aarch64" => __isa_aarch64,
    "arm64ec" => __isa_arm64ec,
    "loongarch32" => __isa_loongarch32,
    "loongarch64" => __isa_loongarch64,
    "mips" => __isa_mips,
    "mips32r6" => __isa_mips32r6,
    "mips64" => __isa_mips64,
    "mips64r6" => __isa_mips64r6,
    "powerpc" => __isa_powerpc,
    "powerpc64" => __isa_powerpc64,
    "riscv32" => __isa_riscv32,
    "riscv64" => __isa_riscv64,
    "s390x" => __isa_s390x,
    "wasm32" => __isa_wasm32,
    "wasm64" => __isa_wasm64,
}

fn expand_for_target(
    options: TokenStream,
    item: TokenStream,
    target_arch: Option<&'static str>,
) -> TokenStream {
    let result: Result<Tokens> = runtime_path()
        .and_then(|runtime: Path| expand(item.into(), runtime, options.into(), target_arch));

    match result {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

/// Emits the ICF diagnostic at the selected call site.
#[doc(hidden)]
#[proc_macro]
pub fn __isa_icf_warning(input: TokenStream) -> TokenStream {
    let message: String = parse_macro_input!(input as LitStr).value();

    #[cfg(nightly_features)]
    {
        Span::call_site().source().warning(message).emit();

        TokenStream::new()
    }

    #[cfg(not(nightly_features))]
    {
        stable_icf_warning(&message).into()
    }
}

fn stable_icf_warning(message: &str) -> Tokens {
    // Rustc prints a local macro's name without its enclosing item path.
    quote! {
        #[deprecated(note = #message)]
        macro_rules! __isa_icf_configuration_warning {
            () => {};
        }

        __isa_icf_configuration_warning!();
    }
}
