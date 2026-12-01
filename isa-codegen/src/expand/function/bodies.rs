//! Specialize and emit the bodies shared by the dispatch entries.

use super::super::{
    feature_conditions::{
        FeatureTarget,
        specialize,
        specialize_fixed_body, //
    },
    policy::{
        DispatchPolicy,
        RiscvPolicy,
        VectorPolicy, //
    },
    targets::riscv_cfg, //
};
use alloc::{
    string::String,
    vec::Vec, //
};
use isa_core::profiles::x86::FEATURES as X86_FEATURES;
use proc_macro2::{
    Ident,
    TokenStream as Tokens, //
};
use quote::quote;
use syn::{
    Block,
    Signature,
    Visibility,
    parse_quote, //
};

use super::{
    Expansion,
    generated_cfg, //
};
use core::mem::take;

impl Expansion<'_> {
    pub(super) fn profile_bodies(&mut self, bridge_body: Tokens) -> Tokens {
        let Expansion {
            function,
            implementation,
            policy,
            native_body,
            native_tokens,
            dispatch_only,
            implementation_attributes,
            inner_attributes,
            safety_lint,
            body_name,
            unranked_name,
            x86_64,
            aarch64_extra,
            emits_x86_64,
            has_vectors,
            has_riscv,
            specialize_conditions,
            ..
        } = self;
        let visible: &Visibility = &function.vis;
        let vectors = policy.emitted_vectors();
        let riscv_targets = policy.emitted_riscv();

        let riscv_arch: Tokens = if policy.emission_target().is_none() {
            riscv_cfg()
        } else {
            let guards = riscv_targets.clone().map(RiscvPolicy::arch_guard);
            quote!(any(#(#guards),*))
        };
        let vector_arches = vectors.clone().map(VectorPolicy::ranked_guard);
        let vector_arch: Tokens = quote!(any(#(#vector_arches),*));
        let vector_fallbacks = vectors.clone().map(VectorPolicy::scalar_guard);
        let vector_scalar: Tokens = quote!(any(#(#vector_fallbacks),*));
        let emit_profile_body = |name: &Ident, cfg: Tokens, body: Tokens| {
            let mut signature: Signature = implementation.clone();
            signature.ident = name.clone();
            signature.generics = parse_quote!(<const __ISA_DISPATCH_PROOF: u128>);

            quote! {
                #implementation_attributes
                #dispatch_only
                #cfg
                #[inline(always)]
                #safety_lint
                #signature { #inner_attributes #body }
            }
        };

        let ranked_body: Option<Tokens> = (*emits_x86_64 || *has_vectors).then(|| {
            let body: Tokens = if *specialize_conditions {
                let x86: Option<(Tokens, Tokens)> = (*emits_x86_64)
                    .then(|| specialize_x86_body(native_body, policy))
                    .flatten()
                    .map(|body: Tokens| (x86_64.clone(), body));
                let ranked = vectors.clone().filter_map(|vector: VectorPolicy| {
                    specialize_vector_body(native_body, vector, aarch64_extra.is_some())
                        .map(|body: Tokens| (vector.arch_guard(), body))
                });

                specialize_arches(native_tokens, x86.into_iter().chain(ranked))
            } else {
                native_tokens.clone()
            };
            let cfg: Tokens = generated_cfg(&quote!(any(#x86_64, #vector_arch)));

            emit_profile_body(body_name, cfg, body)
        });

        let unranked_body: Option<Tokens> = (*has_vectors || *has_riscv).then(|| {
            let body: Tokens = if *specialize_conditions {
                let scalar: Tokens = specialize_vector_scalar_body(native_body, vectors.clone())
                    .map_or_else(|| native_tokens.clone(), |body: Block| quote!(#body));
                let riscv = riscv_targets.clone().filter_map(|riscv: RiscvPolicy| {
                    specialize_riscv_body(native_body, riscv)
                        .map(|body: Tokens| (riscv.arch_guard(), body))
                });

                specialize_arches(&scalar, riscv)
            } else {
                take(native_tokens)
            };
            let cfg: Tokens = generated_cfg(&quote!(any(#vector_scalar, #riscv_arch)));

            emit_profile_body(unranked_name, cfg, body)
        });

        quote! {
            #ranked_body
            #unranked_body

            #implementation_attributes
            #[inline(always)]
            #[doc(hidden)]
            #safety_lint
            #visible #implementation {
                #inner_attributes
                #bridge_body
            }
        }
    }
}

// Inactive generated branches can contain copies of the user's tokens. Keep
// rust-analyzer from marking those source ranges as inactive. On an active
// branch the suppression is absent, so authored cfgs still get diagnosed.
// The bridge keeps its const proof so nested annotated calls can reuse it.
// Each active profile gets its own Rust block before conditional expansion.
pub(in crate::expand) fn specialize_x86_body(
    body: &Block,
    policy: &DispatchPolicy,
) -> Option<Tokens> {
    let limit: u8 = policy.highest_x86_64_level();
    let dynamic_limit: u8 = policy.dynamic_x86_limit();
    let mut changed: bool = false;
    let mut fixed: Tokens = Tokens::new();
    let mut dynamic: Tokens = Tokens::new();

    for level in 1..=limit {
        let features: &str = X86_FEATURES[usize::from(level - 1)];
        let rewritten: Option<Block> = specialize(body, FeatureTarget::X86_64, features);
        changed |= rewritten.is_some();
        let selected: &Block = rewritten.as_ref().unwrap_or(body);

        let fixed_cfg: Tokens = generated_cfg(&policy.fixed_guard(level));
        fixed.extend(quote!(#fixed_cfg #selected));

        if level <= dynamic_limit {
            let pattern: Tokens = if level == 1 {
                quote!(0 | 1)
            } else {
                quote!(#level)
            };
            dynamic.extend(quote!(#pattern => #selected,));
        }
    }

    let extra: Option<Tokens> = policy.has_dynamic_x86_extra().then(|| {
        let base: &str = X86_FEATURES[usize::from(limit - 1)];
        let mut features: String = String::from(base);

        for feature in policy.extra_features() {
            features.push(',');
            features.push_str(feature);
        }

        let rewritten: Option<Block> = specialize(body, FeatureTarget::X86_64, &features);
        changed |= rewritten.is_some();
        let selected: &Block = rewritten.as_ref().unwrap_or(body);
        let active: Tokens = generated_cfg(&policy.extra_guard());
        let inherited: Tokens = policy.inherited_extra();
        quote! {
            #active
            if #inherited { return #selected; }
        }
    });

    changed.then(|| {
        let dynamic_cfg: Tokens = generated_cfg(&policy.dynamic_guard());
        let levels: Tokens = quote! {
            match (__ISA_DISPATCH_PROOF as u8).min(#dynamic_limit) {
                #dynamic
                _ => ::core::unreachable!(),
            }
        };
        quote! {
            #fixed
            #dynamic_cfg
            { #extra #levels }
        }
    })
}

pub(in crate::expand) fn specialize_vector_body(
    body: &Block,
    vector: VectorPolicy,
    emit_aarch64_extra: bool,
) -> Option<Tokens> {
    let target: FeatureTarget = vector.condition_target();
    let highest: u8 = vector.highest_level();
    let mut changed: bool = false;
    let mut fixed: Tokens = Tokens::new();
    let mut dynamic: Tokens = Tokens::new();

    for (level, _) in vector.profiles() {
        let rewritten: Option<Block> = specialize(body, target, vector.condition_features(level));
        changed |= rewritten.is_some();
        let selected: &Block = rewritten.as_ref().unwrap_or(body);
        let fixed_cfg: Tokens = generated_cfg(&vector.fixed_guard(level));

        let active: Tokens = vector.variant_guard(level);
        fixed.extend(quote!(#fixed_cfg #selected));
        dynamic.extend(quote!(#[cfg(#active)] #level => #selected,));
    }

    let mut extra: Tokens = Tokens::new();
    if emit_aarch64_extra && vector.has_aarch64_extra() {
        let features: String = vector.aarch64_condition_features();
        let rewritten: Option<Block> = specialize(body, target, &features);
        changed |= rewritten.is_some();
        let selected: &Block = rewritten.as_ref().unwrap_or(body);
        let fixed_cfg: Tokens = generated_cfg(&vector.aarch64_extra_fixed_guard());

        let dynamic_cfg: Tokens = generated_cfg(&vector.aarch64_extra_dynamic_guard());
        let inherited: Tokens = vector.aarch64_extra_inherited();
        fixed.extend(quote!(#fixed_cfg #selected));
        extra.extend(quote!(#dynamic_cfg if #inherited { return #selected; }));
    }

    changed.then(|| {
        let dynamic_cfg: Tokens = generated_cfg(&vector.dynamic_guard());
        quote! {
            #fixed
            #dynamic_cfg
            {
                #extra
                match (__ISA_DISPATCH_PROOF as u8).min(#highest) {
                    #dynamic
                    _ => ::core::unreachable!(),
                }
            }
        }
    })
}

pub(in crate::expand) fn specialize_vector_scalar_body(
    body: &Block,
    vectors: impl IntoIterator<Item = VectorPolicy>,
) -> Option<Block> {
    let mut variants = vectors
        .into_iter()
        .filter(|vector: &VectorPolicy| vector.rewrites_scalar())
        .filter_map(|vector: VectorPolicy| {
            specialize(body, vector.condition_target(), "")
                .map(|body: Block| (vector.scalar_guard(), quote!(#body)))
        })
        .peekable();
    variants.peek()?;

    let specialized: Tokens = specialize_arches(&quote!(#body), variants);
    Some(parse_quote!({ #specialized }))
}

fn specialize_riscv_body(body: &Block, riscv: RiscvPolicy) -> Option<Tokens> {
    if riscv.mask() == 0 {
        let body: Block =
            specialize_fixed_body(body, FeatureTarget::Riscv, riscv.vector_profiles())?;
        return Some(quote!(#body));
    }

    let features: String = riscv.condition_features();
    let selected: Block = specialize(body, FeatureTarget::Riscv, &features)?;
    let fixed: Tokens = generated_cfg(&riscv.fixed_guard());
    let dynamic: Tokens = generated_cfg(&riscv.dynamic_guard());
    let fallback: Tokens = generated_cfg(&riscv.fallback_guard());
    let inherited: Tokens = riscv.inherited();

    Some(quote! {
        #fixed
        #selected
        #dynamic
        { if #inherited #selected else #body }
        #fallback
        #body
    })
}

fn specialize_arches(body: &Tokens, variants: impl Iterator<Item = (Tokens, Tokens)>) -> Tokens {
    let mut guards: Vec<Tokens> = Vec::new();
    let mut bodies: Tokens = Tokens::new();

    for (condition, variant) in variants {
        let guard: Tokens = generated_cfg(&condition);
        bodies.extend(quote!(#guard { #variant }));
        guards.push(condition);
    }

    if guards.is_empty() {
        return body.clone();
    }

    let fallback: Tokens = generated_cfg(&quote!(not(any(#(#guards),*))));
    quote!(#bodies #fallback #body)
}
