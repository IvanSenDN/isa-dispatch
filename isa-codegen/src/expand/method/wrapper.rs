//! The authored entry chooses an instruction level or remains a const constructor.

use core::option::Option;
use isa_core::profiles::x86::FEATURES;

use proc_macro2::{
    Ident,
    TokenStream, //
};
use quote::quote;
use syn::{
    AttrStyle,
    Attribute,
    Block,
    ItemFn,
    Path,
    Signature,
    Token,
    Visibility, //
};

use crate::expand::{
    build_return::BuildReturn,
    icf::dispatch_warning,
    policy::{
        DispatchPolicy,
        RiscvPolicy,
        VectorPolicy, //
    },
    startup::profile_selector,
    targets::{
        SCALAR_CONTEXT,
        specialization_cfg,
        wasm_simd_cfg,
        x86_64_simd_cfg, //
    }, //
};

use super::{
    MethodCall,
    versions::MethodVersions, //
};

// Generate the ordinary Rust entry point. Its cfg branches choose between
// a build-time version, a cached runtime selection, and the scalar body.
pub(super) fn expand_wrapper(
    wrapper: &ItemFn,
    runtime: &Path,
    versions: &MethodVersions<'_>,
    call: &MethodCall,
    policy: &DispatchPolicy,
    build_return: Option<&BuildReturn>,
) -> TokenStream {
    let body: TokenStream = if wrapper.sig.constness.is_some() {
        // Preserve constant evaluation and ordinary compile-time construction.
        // Only calls rewritten inside dispatched algorithms use target functions.
        let body: &Block = &wrapper.block;
        quote!(#body)
    } else {
        let scalar_choice: &TokenStream = &versions.scalar_choice;
        let specialized: TokenStream = specialization_cfg(policy.emission_target());

        let vector_choices = policy.emitted_vectors().map(|vector: VectorPolicy| {
            let base: TokenStream = vector.fixed_base_guard();
            let fixed: TokenStream = versions.vector_fixed_calls(call, vector);
            let fixed_extra: Option<TokenStream> =
                versions
                    .aarch64_extra_call(call, vector)
                    .map(|call: TokenStream| {
                        let guard: TokenStream = vector.aarch64_extra_fixed_guard();
                        quote!(#[cfg(#guard)] { #call })
                    });

            let dynamic: TokenStream = vector.dynamic_guard();
            let runtime_calls: TokenStream = vector_runtime_calls(runtime, versions, call, vector);

            quote! {
                #[cfg(#base)]
                { #scalar_choice }
                #fixed
                #fixed_extra
                #[cfg(#dynamic)]
                { #runtime_calls }
            }
        });

        let riscv_choices = policy
            .emitted_riscv()
            .map(|riscv: RiscvPolicy| riscv_runtime_calls(runtime, versions, call, riscv));

        let x86_choice: Option<TokenStream> = policy.emits_arch("x86_64").then(|| {
            let x86: TokenStream = x86_64_simd_cfg();
            let dynamic: TokenStream = policy.dynamic_guard();
            let build_selection: TokenStream = versions.fixed_calls(call, policy);
            let generic_call: &TokenStream = &call.generic_call;
            let arguments: &TokenStream = &call.arguments;

            let limit: u8 = policy.dynamic_x86_limit();
            let choices = (1..=limit).map(|level: u8| {
                let active: TokenStream = policy.variant_guard(level);
                let version: &Ident = &versions.x86_64[usize::from(level - 1)];
                quote!(#[cfg(#active)] #level => unsafe { Self::#version #generic_call (#arguments) },)
            });
            let candidates = (2..=limit).rev().map(|level: u8| {
                let active: TokenStream = policy.variant_guard(level);
                let features = FEATURES[usize::from(level - 1)].split(',');
                quote!(#[cfg(#active)] #runtime::__private::Variant::new(&[#(#features),*], #level),)
            });

            let (extra_candidate, extra_choice): (TokenStream, TokenStream) = match &versions.x86_64_extra {
                Some(extra) => {
                    let slot: u8 = limit + 1;
                    let active: TokenStream = policy.extra_guard();
                    let features = FEATURES[usize::from(limit - 1)]
                        .split(',')
                        .chain(policy.extra_features());
                    (
                        quote!(#[cfg(#active)] #runtime::__private::Variant::new(&[#(#features),*], #slot),),
                        quote!(#[cfg(#active)] #slot => unsafe { Self::#extra #generic_call (#arguments) },),
                    )
                }
                _ => (TokenStream::new(), TokenStream::new()),
            };

            let variants: TokenStream = quote!(#extra_candidate #(#candidates)*);
            let (selector, selected): (TokenStream, TokenStream) =
                profile_selector(runtime, &variants, &quote!(1));

            // Method statics are shared across const arguments and generic Self.
            // Cache the level and let Rust infer the types and lifetimes at each call.
            quote! {
                #[cfg(#x86)]
                {
                    #build_selection
                    #[cfg(#dynamic)]
                    {
                        #selector
                        match #selected {
                            #extra_choice #(#choices)* _ => unreachable!(),
                        }
                    }
                }
            }
        });
        let wasm_choice: Option<TokenStream> =
            versions.wasm_choices.as_ref().map(|choices: &TokenStream| {
                let wasm: TokenStream = wasm_simd_cfg();
                quote!(#[cfg(#wasm)] { #choices })
            });

        let warning: TokenStream =
            dispatch_warning(policy, &wrapper.attrs, runtime, build_return.is_some());

        quote! {
            #warning
            #x86_choice
            #(#vector_choices)*
            #(#riscv_choices)*
            #wasm_choice
            #[cfg(not(#specialized))]
            { #scalar_choice }
        }
    };

    let body: TokenStream = if let Some(build_return) = build_return {
        build_return.select(build_return.body(), body)
    } else {
        body
    };

    let outer_attributes = wrapper
        .attrs
        .iter()
        .filter(|attribute: &&Attribute| matches!(attribute.style, AttrStyle::Outer));
    let inner_attributes = wrapper
        .attrs
        .iter()
        .filter(|attribute: &&Attribute| matches!(attribute.style, AttrStyle::Inner(_)));
    let visibility: &Visibility = &wrapper.vis;
    let defaultness: &Option<Token![default]> = &wrapper.modifiers.defaultness;
    let signature: &Signature = &wrapper.sig;

    quote! {
        #(#outer_attributes)*
        #visibility #defaultness #signature {
            #(#inner_attributes)*
            #body
        }
    }
}

fn riscv_runtime_calls(
    runtime: &Path,
    versions: &MethodVersions<'_>,
    call: &MethodCall,
    policy: RiscvPolicy,
) -> TokenStream {
    let fallback: TokenStream = policy.fallback_guard();
    let scalar_choice: &TokenStream = &versions.riscv_scalar_choice;

    if policy.mask() == 0 {
        return quote!(#[cfg(#fallback)] { #scalar_choice });
    }

    let fixed: TokenStream = policy.fixed_guard();
    let dynamic: TokenStream = policy.dynamic_guard();
    let features = policy.features();
    let version: &Ident = versions.riscv_extra;
    let context: u128 = u128::from(policy.mask());
    let generic_arguments: &TokenStream = &call.generic_arguments;
    let arguments: &TokenStream = &call.arguments;
    let extra: TokenStream =
        quote!(unsafe { Self::#version::<#context, #generic_arguments>(#arguments) });

    let variants: TokenStream = quote!(#runtime::__private::Variant::new(&[#(#features),*], 1));
    let (selector, selected): (TokenStream, TokenStream) =
        profile_selector(runtime, &variants, &quote!(0));

    quote! {
        #[cfg(#fixed)]
        { #extra }
        #[cfg(#dynamic)]
        {
            #selector
            if #selected == 1 {
                #extra
            } else {
                #scalar_choice
            }
        }
        #[cfg(#fallback)]
        { #scalar_choice }
    }
}

fn vector_runtime_calls(
    runtime: &Path,
    versions: &MethodVersions<'_>,
    call: &MethodCall,
    policy: VectorPolicy,
) -> TokenStream {
    let generic_call: &TokenStream = &call.generic_call;
    let arguments: &TokenStream = &call.arguments;
    let scalar_choice: &TokenStream = &versions.scalar_choice;
    let baseline: u8 = policy.baseline_level();
    let guaranteed: TokenStream = policy.baseline_guard();
    let scalar: TokenStream = policy.scalar_guard();
    let scalar_slot: u8 = SCALAR_CONTEXT as u8;
    let extra_slot: u8 = policy.highest_level() + 1;
    let (extra_candidate, extra_choice): (Option<TokenStream>, Option<TokenStream>) =
        versions.aarch64_extra_call(call, policy).map_or((None, None), |call: TokenStream| {
            let active: TokenStream = policy.aarch64_extra_dynamic_guard();
            let features: String = policy.aarch64_extra_features();
            let required = features.split(',');
            (
                Some(quote!(#[cfg(#active)] #runtime::__private::Variant::new(&[#(#required),*], #extra_slot),)),
                Some(quote!(#[cfg(#active)] #extra_slot => #call,)),
            )
        });

    let candidates = versions.vector(policy).rev().map(|(level, _, _)| {
        let mut active: TokenStream = policy.variant_guard(level);
        if level == baseline {
            active = quote!(all(#active, not(#guaranteed)));
        }
        let features = policy.features(level).split(',');
        quote!(#[cfg(#active)] #runtime::__private::Variant::new(&[#(#features),*], #level),)
    });
    let choices = versions.vector(policy).map(|(level, _, version)| {
        let active: TokenStream = policy.variant_guard(level);
        quote!(#[cfg(#active)] #level => unsafe { Self::#version #generic_call (#arguments) },)
    });

    let variants: TokenStream = quote!(#extra_candidate #(#candidates)*);
    let fallback: TokenStream = quote!(if cfg!(#guaranteed) { #baseline } else { #scalar_slot });
    let (selector, selected): (TokenStream, TokenStream) =
        profile_selector(runtime, &variants, &fallback);

    quote! {
        #selector
        match #selected {
            #extra_choice
            #(#choices)*
            #[cfg(#scalar)]
            #scalar_slot => #scalar_choice,
            _ => unreachable!(),
        }
    }
}
