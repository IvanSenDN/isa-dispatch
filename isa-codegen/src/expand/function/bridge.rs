//! Render the hidden entry called with an inherited ISA proof.

use super::super::{
    feature_conditions::{
        FeatureTarget,
        specialize_fixed_body, //
    },
    policy::{
        RiscvPolicy,
        VectorPolicy, //
    },
    targets::SCALAR_CONTEXT, //
};
use proc_macro2::{
    Ident,
    TokenStream as Tokens, //
};
use quote::quote;
use syn::{
    Block,
    Safety, //
};

use super::{
    Expansion,
    generated_cfg, //
};

impl Expansion<'_> {
    pub(super) fn bridge_body(&self) -> Tokens {
        let Expansion {
            function,
            arguments,
            policy,
            native_body,
            native_tokens,
            build_return,
            body_name,
            unranked_name,
            dispatch_name,
            x86_64,
            wasm_cfg,
            scalar_cfg,
            extra_guard,
            dynamic_guard,
            aarch64_extra,
            limit,
            dynamic_limit,
            specialize_conditions,
            ..
        } = self;
        let scalar_body: &Block = &function.block;
        let vectors = policy.emitted_vectors();
        let riscv_targets = policy.emitted_riscv();

        let vector_bridges = vectors.clone().map(|vector: VectorPolicy| {
            vector_bridge(
                vector,
                body_name,
                unranked_name,
                arguments,
                aarch64_extra.is_some(),
            )
        });

        let riscv_bridges = riscv_targets.clone().map(|riscv: RiscvPolicy| {
            let arch: Tokens = generated_cfg(&riscv.arch_guard());
            quote! {
                #arch
                {
                    unsafe { #unranked_name::<__ISA_DISPATCH_PROOF>(#(#arguments),*) }
                }
            }
        });

        let fixed_bodies = (1..=*limit).map(|level: u8| {
            let guard: Tokens = generated_cfg(&policy.fixed_guard(level));
            quote! {
                #guard
                { unsafe { #body_name::<__ISA_DISPATCH_PROOF>(#(#arguments),*) } }
            }
        });

        let x86_bridge: Option<Tokens> = dynamic_guard.as_ref().map(|dynamic: &Tokens| {
            let x86_64_cfg: Tokens = generated_cfg(x86_64);
            let dynamic_cfg: Tokens = generated_cfg(dynamic);
            let resolve_explicit: Option<Tokens> = policy.has_explicit_x86_64_policy().then(|| {
                let fallback: Tokens = generated_cfg(&quote!(not(#extra_guard)));
                let call: Tokens = if matches!(function.sig.safety, Safety::Unsafe(_)) {
                    quote!(unsafe { #dispatch_name(#(#arguments),*) })
                } else {
                    quote!(#dispatch_name(#(#arguments),*))
                };
                quote! {
                    #fallback
                    if (__ISA_DISPATCH_PROOF as u8) < #dynamic_limit {
                        return #call;
                    }
                }
            });

            quote! {
                #x86_64_cfg
                {
                    #(#fixed_bodies)*
                    #dynamic_cfg
                    {
                        #resolve_explicit
                        unsafe { #body_name::<__ISA_DISPATCH_PROOF>(#(#arguments),*) }
                    }
                }
            }
        });

        let wasm_bridge: Option<Tokens> = wasm_cfg.as_ref().map(|cfg: &Tokens| {
            let specialized: Option<Block> = (*specialize_conditions)
                .then(|| {
                    specialize_fixed_body(native_body, FeatureTarget::Wasm, policy.wasm_profiles())
                })
                .flatten();
            let body: Tokens =
                specialized.map_or_else(|| native_tokens.clone(), |body: Block| quote!(#body));

            quote!(#cfg { #body })
        });

        let bridge_body: Tokens = quote! {
            #x86_bridge
            #wasm_bridge
            #(#vector_bridges)*
            #(#riscv_bridges)*
            #scalar_cfg
            {
                #scalar_body
            }
        };

        if let Some(build_return) = build_return {
            let entry: &Ident = &function.sig.ident;
            let forward: Tokens = if matches!(function.sig.safety, Safety::Unsafe(_)) {
                quote!(unsafe { #entry(#(#arguments),*) })
            } else {
                quote!(#entry(#(#arguments),*))
            };
            build_return.select(&forward, bridge_body)
        } else {
            bridge_body
        }
    }
}

fn vector_bridge(
    policy: VectorPolicy,
    body: &Ident,
    scalar: &Ident,
    arguments: &[Ident],
    emit_aarch64_extra: bool,
) -> Tokens {
    let arch: Tokens = generated_cfg(&policy.arch_guard());
    let base: Tokens = generated_cfg(&policy.fixed_base_guard());
    let dynamic: Tokens = generated_cfg(&policy.dynamic_guard());
    let fallback: Tokens = generated_cfg(&policy.scalar_guard());
    let context: Tokens = policy.context_guard();

    let aarch64_fixed: Option<Tokens> =
        (emit_aarch64_extra && policy.has_aarch64_extra()).then(|| {
            let fixed: Tokens = generated_cfg(&policy.aarch64_extra_fixed_guard());
            quote!(#fixed { unsafe { #body::<__ISA_DISPATCH_PROOF>(#(#arguments),*) } })
        });

    let fixed = policy.profiles().map(|(level, _)| {
        let active: Tokens = generated_cfg(&policy.fixed_guard(level));
        quote! {
            #active
            { unsafe { #body::<__ISA_DISPATCH_PROOF>(#(#arguments),*) } }
        }
    });

    quote! {
        #arch
        {
            const { assert!(#context, "This ISA profile has no implementation"); }
            #base
            { unsafe { #scalar::<#SCALAR_CONTEXT>(#(#arguments),*) } }
            #aarch64_fixed
            #(#fixed)*
            #dynamic
            {
                #fallback
                if const { __ISA_DISPATCH_PROOF == #SCALAR_CONTEXT } {
                    return unsafe { #scalar::<#SCALAR_CONTEXT>(#(#arguments),*) };
                }
                unsafe { #body::<__ISA_DISPATCH_PROOF>(#(#arguments),*) }
            }
        }
    }
}
