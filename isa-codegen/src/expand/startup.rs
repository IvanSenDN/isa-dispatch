//! Optional startup registration for the same slots used by lazy dispatch.

use proc_macro2::TokenStream;
use quote::quote;
use syn::Path;

pub(super) fn register(prepare: &TokenStream) -> TokenStream {
    // The enclosing cfg removes the registrar from fixed and scalar builds.
    let elf: TokenStream = quote!(all(
        target_family = "unix",
        not(any(
            target_vendor = "apple",
            target_os = "aix",
            target_family = "wasm",
        ))
    ));

    quote! {
        #[cfg(any(#elf, target_vendor = "apple", target_os = "windows"))]
        #[cfg_attr(#elf, unsafe(link_section = ".init_array"))]
        #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func,mod_init_funcs"))]
        #[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XCU"))]
        #[used]
        static __ISA_STARTUP: extern "C" fn() = {
            extern "C" fn initialize() {
                let _selected = #prepare;
            }

            initialize
        };
    }
}

// Use the same cached profile for lazy dispatch and startup registration.
// With startup enabled, the initializer fills the slot that the wrapper reads.
pub(super) fn profile_selector(
    runtime: &Path,
    variants: &TokenStream,
    fallback: &TokenStream,
) -> (TokenStream, TokenStream) {
    let mut setup: TokenStream = quote! {
        static SELECTED: #runtime::__private::ProfileSlot = #runtime::__private::ProfileSlot::new();
    };
    let select: TokenStream = quote!(SELECTED.get(const { &[#variants] }, #fallback));

    if !cfg!(feature = "startup") {
        return (setup, select);
    }

    let call: TokenStream = quote!(__isa_prepare());
    let startup: TokenStream = register(&call);

    setup.extend(quote! {
        #[inline(always)]
        fn __isa_prepare() -> u8 {
            #select
        }

        #startup
    });

    (setup, call)
}
