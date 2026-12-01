//! Emit the public wrapper and its compile-time choices.

use super::super::{
    icf::dispatch_warning,
    policy::{
        RiscvPolicy,
        VectorPolicy, //
    },
    targets::SCALAR_CONTEXT, //
};
use proc_macro2::{
    Ident,
    Span,
    TokenStream as Tokens, //
};
use quote::quote;
use syn::{
    AttrStyle,
    Attribute,
    Signature,
    Visibility, //
};

use super::{
    Expansion,
    generated_cfg, //
};

impl Expansion<'_> {
    pub(super) fn wrapper(&self, runtime_selection: Tokens) -> Tokens {
        let Expansion {
            function: wrapper,
            runtime,
            arguments,
            implementation,
            policy,
            body_name,
            x86_64,
            wasm_cfg,
            scalar_cfg,
            aarch64_extra,
            limit,
            build_return,
            ..
        } = self;
        let vectors = policy.emitted_vectors();
        let riscv_targets = policy.emitted_riscv();

        let inner: &Ident = &implementation.ident;
        // Keep the fallback references detached from the authored signature.
        let mut fallback_inner = inner.clone();
        fallback_inner.set_span(Span::call_site());
        let fallback_arguments = arguments.iter().cloned().map(|mut argument| {
            argument.set_span(Span::call_site());
            argument
        });
        let fallback_arguments: Tokens = quote!(#(#fallback_arguments),*);

        let compile_selection = (1..=*limit).map(|level: u8| {
            let guard: Tokens = policy.fixed_guard(level);
            let fixed: Tokens = generated_cfg(&quote!(all(#x86_64, #guard)));
            let context: u128 = u128::from(level);
            quote! {
                #fixed
                { unsafe { #body_name::<#context>(#(#arguments),*) } }
            }
        });

        let vector_selection = vectors.clone().map(|vector: VectorPolicy| {
            let base: Tokens = generated_cfg(&vector.fixed_base_guard());
            let fixed = vector.profiles().map(|(level, _)| {
                let guard: Tokens = generated_cfg(&vector.fixed_guard(level));
                let context: u128 = u128::from(level);
                quote! {
                    #guard
                    { unsafe { #fallback_inner::<#context>(#fallback_arguments) } }
                }
            });

            quote! {
                #base
                { unsafe { #fallback_inner::<#SCALAR_CONTEXT>(#fallback_arguments) } }
                #(#fixed)*
            }
        });

        let aarch64_selection: Option<Tokens> = aarch64_extra.map(|aarch64: VectorPolicy| {
            let fixed: Tokens = generated_cfg(&aarch64.aarch64_extra_fixed_guard());
            let context: u128 = aarch64.aarch64_extra_context();
            quote! {
                #fixed
                { unsafe { #fallback_inner::<#context>(#fallback_arguments) } }
            }
        });

        let riscv_selection = riscv_targets.clone().map(|riscv: RiscvPolicy| {
            let fallback: Tokens = generated_cfg(&riscv.fallback_guard());
            let fixed: Option<Tokens> = (riscv.mask() != 0).then(|| {
                let active: Tokens = generated_cfg(&riscv.fixed_guard());
                let context: u128 = u128::from(riscv.mask());
                quote! {
                    #active
                    { unsafe { #fallback_inner::<#context>(#fallback_arguments) } }
                }
            });

            quote! {
                #fixed
                #fallback
                { unsafe { #fallback_inner::<0>(#fallback_arguments) } }
            }
        });

        let visible: &Visibility = &wrapper.vis;
        let signature: &Signature = &wrapper.sig;
        let outer_attributes = wrapper
            .attrs
            .iter()
            .filter(|attribute: &&Attribute| matches!(attribute.style, AttrStyle::Outer));
        let inner_attributes = wrapper
            .attrs
            .iter()
            .filter(|attribute: &&Attribute| matches!(attribute.style, AttrStyle::Inner(_)));
        let warning: Tokens =
            dispatch_warning(policy, &wrapper.attrs, runtime, build_return.is_some());
        let wasm_selection: Option<Tokens> = wasm_cfg.as_ref().map(
            |cfg: &Tokens| quote!(#cfg { unsafe { #fallback_inner::<1>(#fallback_arguments) } }),
        );
        let wrapper_body: Tokens = quote! {
            #warning
            #(#compile_selection)*
            #aarch64_selection
            #(#vector_selection)*
            #(#riscv_selection)*
            #runtime_selection
            #wasm_selection
            #scalar_cfg
            { unsafe { #fallback_inner(#fallback_arguments) } }
        };

        let wrapper_body: Tokens = if let Some(build_return) = build_return {
            build_return.select(build_return.body(), wrapper_body)
        } else {
            wrapper_body
        };

        quote! {
            #(#outer_attributes)*
            #visible #signature {
                #(#inner_attributes)*
                #wrapper_body
            }
        }
    }
}
