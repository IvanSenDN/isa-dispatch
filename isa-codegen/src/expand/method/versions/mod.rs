//! Select the target-specific leaves needed by an annotated method.

use super::{
    MethodCall,
    MethodNames,
    VectorNames,
    VersionOutput,
    WASM_LEVEL, //
};
use crate::expand::{
    build_return::BuildReturn,
    feature_conditions::{
        FeatureTarget,
        may_change,
        specialize_fixed_body, //
    },
    function::specialize_vector_scalar_body,
    policy::{
        DispatchPolicy,
        RiscvPolicy,
        VectorPolicy, //
    },
    targets::{
        SCALAR_CONTEXT,
        specialization_cfg,
        wasm_simd_cfg,
        x86_64_simd_cfg, //
    }, //
};
use alloc::{
    string::String,
    vec::Vec, //
};
use core::option::Option;
use isa_core::profiles::x86::FEATURES;
use proc_macro2::{
    Ident,
    TokenStream, //
};
use quote::quote;
use syn::{
    Block,
    ItemFn,
    parse_quote, //
};

mod emit;

use emit::{
    FeatureProof,
    body_statements,
    emit_version, //
};

pub(super) struct MethodVersions<'names> {
    pub(super) x86_64: &'names [Ident],
    pub(super) x86_64_extra: Option<&'names Ident>,
    pub(super) aarch64_extra: Option<&'names Ident>,
    pub(super) riscv_extra: &'names Ident,
    vectors: &'names VectorNames,
    pub(super) wasm_choices: Option<TokenStream>,
    pub(super) scalar_choice: TokenStream,
    pub(super) riscv_scalar_choice: TokenStream,
    pub(super) riscv_inherited_choice: TokenStream,
}

impl MethodVersions<'_> {
    pub(super) fn vector(
        &self,
        policy: VectorPolicy,
    ) -> impl DoubleEndedIterator<Item = (u8, &'static str, &Ident)> + '_ {
        self.vectors.versions(policy)
    }

    pub(super) fn vector_fixed_calls(
        &self,
        call: &MethodCall,
        policy: VectorPolicy,
    ) -> TokenStream {
        let generic_call: &TokenStream = &call.generic_call;
        let arguments: &TokenStream = &call.arguments;
        self.vector(policy)
            .map(|(level, _, version)| {
                let fixed: TokenStream = policy.fixed_guard(level);
                quote! {
                    #[cfg(#fixed)]
                    { unsafe { Self::#version #generic_call (#arguments) } }
                }
            })
            .collect()
    }

    pub(super) fn aarch64_extra_call(
        &self,
        call: &MethodCall,
        policy: VectorPolicy,
    ) -> Option<TokenStream> {
        if !policy.has_aarch64_extra() {
            return None;
        }

        let version: &Ident = self.aarch64_extra?;
        let arguments: &TokenStream = &call.arguments;
        let generic_call: &TokenStream = &call.generic_call;
        Some(quote!(unsafe { Self::#version #generic_call (#arguments) }))
    }

    pub(super) fn fixed_calls(&self, call: &MethodCall, policy: &DispatchPolicy) -> TokenStream {
        let generic_call: &TokenStream = &call.generic_call;
        let arguments: &TokenStream = &call.arguments;
        (1..=policy.highest_x86_64_level())
            .map(|level: u8| {
                let fixed: TokenStream = policy.fixed_guard(level);
                let version: &Ident = &self.x86_64[usize::from(level - 1)];
                quote! {
                    #[cfg(#fixed)]
                    { unsafe { Self::#version #generic_call (#arguments) } }
                }
            })
            .collect()
    }
}

fn x86_codegen_attributes(policy: &DispatchPolicy, level: u8, features: &str) -> TokenStream {
    if policy.fixed_only_x86_level(level) {
        return quote!(#[inline(always)]);
    }

    quote! {
        #[inline]
        #[target_feature(enable = #features)]
    }
}

pub(super) fn expand_versions<'names>(
    function: &ItemFn,
    body: &Block,
    names: &'names MethodNames,
    call: &MethodCall,
    mut output: VersionOutput<'_>,
    policy: &DispatchPolicy,
    build_return: Option<&BuildReturn>,
) -> MethodVersions<'names> {
    let dispatch_only: Option<TokenStream> = build_return.map(BuildReturn::dispatch_attribute);
    let generic_call: &TokenStream = &call.generic_call;
    let arguments: &TokenStream = &call.arguments;
    let wasm_level: u8 = WASM_LEVEL;
    let x86: Option<TokenStream> = names.x86_64.as_ref().map(|_| x86_64_simd_cfg());
    let x86_names: &[Ident] = names.x86_64.as_ref().map_or(&[], |names| names.as_slice());

    let shared_body: Option<TokenStream> =
        matches!(output, VersionOutput::Tokens(_)).then(|| body_statements(body));
    let shared_body: Option<&TokenStream> = shared_body.as_ref();
    let specialize_conditions: bool =
        shared_body.map_or_else(|| may_change(&body_statements(body)), may_change);

    for (index, version) in x86_names
        .iter()
        .take(usize::from(policy.highest_x86_64_level()))
        .enumerate()
    {
        let features: &str = FEATURES[index];
        let level: u8 = index as u8 + 1;
        let active: TokenStream = policy.variant_guard(level);
        let codegen: TokenStream = x86_codegen_attributes(policy, level, features);

        emit_version(
            &mut output,
            function,
            body,
            version,
            quote! {
                #dispatch_only
                #[doc(hidden)]
                #[cfg(all(#x86, #active))]
                #codegen
            },
            FeatureProof::Fixed(
                u128::from(level),
                specialize_conditions.then_some((FeatureTarget::X86_64, features)),
            ),
            shared_body,
        );
    }

    let extra: Option<&Ident> = names
        .x86_64_extra
        .as_ref()
        .filter(|_: &&Ident| policy.has_dynamic_x86_extra());

    if let Some(version) = extra {
        let level: u8 = policy.highest_x86_64_level();
        let mut features: String = String::from(FEATURES[usize::from(level - 1)]);

        for feature in policy.extra_features() {
            features.push(',');
            features.push_str(feature);
        }

        let active: TokenStream = policy.extra_guard();
        let codegen: TokenStream = x86_codegen_attributes(policy, level, &features);

        emit_version(
            &mut output,
            function,
            body,
            version,
            quote! {
                #dispatch_only
                #[doc(hidden)]
                #[cfg(all(#x86, #active))]
                #codegen
            },
            FeatureProof::Fixed(
                policy.extra_context(),
                specialize_conditions.then_some((FeatureTarget::X86_64, features.as_str())),
            ),
            shared_body,
        );
    }

    let aarch64: VectorPolicy = policy.aarch64();
    let aarch64_extra: Option<&Ident> =
        (policy.emits_arch("aarch64") && aarch64.has_aarch64_extra()).then(|| {
            let version: &Ident = &names.aarch64_extra;
            let features: String = aarch64.aarch64_extra_features();
            let conditions: Option<String> =
                specialize_conditions.then(|| aarch64.aarch64_condition_features());
            let fixed: TokenStream = aarch64.aarch64_extra_fixed_guard();
            let dynamic: TokenStream = aarch64.aarch64_extra_dynamic_guard();

            emit_version(
                &mut output,
                function,
                body,
                version,
                quote! {
                    #dispatch_only
                    #[cfg(any(#fixed, #dynamic))]
                    #[cfg_attr(#dynamic, target_feature(enable = #features))]
                    #[doc(hidden)]
                    #[inline]
                },
                FeatureProof::Fixed(
                    aarch64.aarch64_extra_context(),
                    conditions
                        .as_deref()
                        .map(|features: &str| (aarch64.condition_target(), features)),
                ),
                shared_body,
            );

            version
        });

    for vector in policy.emitted_vectors() {
        for (level, feature, version) in names.vectors.versions(vector) {
            let active: TokenStream = vector.variant_guard(level);
            let features: &str = vector.features(level);

            emit_version(
                &mut output,
                function,
                body,
                version,
                quote! {
                    #dispatch_only
                    #[cfg(#active)]
                    #[doc(hidden)]
                    #[inline]
                    #[cfg_attr(not(target_feature = #feature), target_feature(enable = #features))]
                },
                FeatureProof::Fixed(
                    u128::from(level),
                    specialize_conditions
                        .then_some((vector.condition_target(), vector.condition_features(level))),
                ),
                shared_body,
            );
        }
    }

    for riscv in policy
        .emitted_riscv()
        .filter(|riscv: &RiscvPolicy| riscv.mask() != 0)
    {
        let features: String = riscv.attribute_features();
        let conditions: Option<String> = specialize_conditions.then(|| riscv.condition_features());
        let fixed: TokenStream = riscv.fixed_guard();
        let dynamic: TokenStream = riscv.dynamic_guard();

        emit_version(
            &mut output,
            function,
            body,
            &names.riscv_extra,
            quote! {
                #dispatch_only
                #[cfg(any(#fixed, #dynamic))]
                #[cfg_attr(#dynamic, target_feature(enable = #features))]
                #[doc(hidden)]
                #[inline]
            },
            FeatureProof::Inherited(
                conditions
                    .as_deref()
                    .map(|features: &str| (FeatureTarget::Riscv, features)),
            ),
            shared_body,
        );
    }

    let wasm_choices: Option<TokenStream> = policy.emits_wasm().then(|| {
        let wasm_version: &Ident = &names.wasm;
        let condition: TokenStream = wasm_simd_cfg();
        let choice: TokenStream = quote! {
            #[cfg(#condition)]
            { unsafe { Self::#wasm_version #generic_call (#arguments) } }
        };

        let wasm_body: Option<Block> = specialize_conditions
            .then(|| specialize_fixed_body(body, FeatureTarget::Wasm, policy.wasm_profiles()))
            .flatten();
        let (wasm_body, wasm_tokens): (&Block, Option<&TokenStream>) = match &wasm_body {
            Some(body) => (body, None),
            None => (body, shared_body),
        };

        emit_version(
            &mut output,
            function,
            wasm_body,
            wasm_version,
            quote! {
                #dispatch_only
                #[doc(hidden)]
                #[inline(always)]
                #[cfg(#condition)]
            },
            FeatureProof::Fixed(u128::from(wasm_level), None),
            wasm_tokens,
        );

        choice
    });

    let scalar_version: &Ident = &names.scalar;
    let generic_arguments: &TokenStream = &call.generic_arguments;

    if policy.emitted_vectors().next().is_some() {
        let vector_scalar = policy.emitted_vectors().map(VectorPolicy::scalar_guard);

        let scalar_body: Option<Block> = specialize_conditions
            .then(|| specialize_vector_scalar_body(body, policy.emitted_vectors()))
            .flatten();
        let (scalar_body, scalar_tokens): (&Block, Option<&TokenStream>) = match &scalar_body {
            Some(body) => (body, None),
            None => (body, shared_body),
        };

        emit_version(
            &mut output,
            function,
            scalar_body,
            scalar_version,
            quote! {
                #dispatch_only
                #[cfg(any(#(#vector_scalar),*))]
                #[doc(hidden)]
                #[inline(always)]
            },
            FeatureProof::Fixed(SCALAR_CONTEXT, None),
            scalar_tokens,
        );
    }

    let has_riscv: bool = policy.emitted_riscv().next().is_some();

    if has_riscv {
        let mut riscv_variants: TokenStream = TokenStream::new();
        let mut riscv_arches: Vec<TokenStream> = Vec::new();
        let riscv_scalar = policy.emitted_riscv().map(|riscv: RiscvPolicy| {
            let dynamic: TokenStream = riscv.dynamic_guard();
            let fallback: TokenStream = riscv.fallback_guard();
            quote!(any(#dynamic, #fallback))
        });

        if specialize_conditions {
            for riscv in policy.emitted_riscv() {
                if let Some(body) =
                    specialize_fixed_body(body, FeatureTarget::Riscv, riscv.vector_profiles())
                {
                    let arch: TokenStream = riscv.arch_guard();
                    riscv_variants.extend(quote!(#[cfg(#arch)] #body));
                    riscv_arches.push(arch);
                }
            }
        }

        let riscv_body: Option<Block> = (!riscv_arches.is_empty()).then(|| {
            parse_quote!({
                #riscv_variants
                #[cfg(not(any(#(#riscv_arches),*)))]
                #body
            })
        });
        let (riscv_body, riscv_tokens): (&Block, Option<&TokenStream>) = match &riscv_body {
            Some(body) => (body, None),
            None => (body, shared_body),
        };

        emit_version(
            &mut output,
            function,
            riscv_body,
            scalar_version,
            quote! {
                #dispatch_only
                #[cfg(any(#(#riscv_scalar),*))]
                #[doc(hidden)]
                #[inline(always)]
            },
            FeatureProof::Inherited(None),
            riscv_tokens,
        );
    }

    let specialized: TokenStream = specialization_cfg(policy.emission_target());
    emit_version(
        &mut output,
        function,
        &function.block,
        scalar_version,
        quote! {
            #dispatch_only
            #[cfg(not(#specialized))]
            #[doc(hidden)]
            #[inline(always)]
        },
        FeatureProof::None,
        None,
    );

    let scalar_choice: TokenStream =
        quote!(unsafe { Self::#scalar_version #generic_call (#arguments) });
    let (riscv_scalar_choice, riscv_inherited_choice): (TokenStream, TokenStream) = if has_riscv {
        (
            quote!(unsafe { Self::#scalar_version::<0, #generic_arguments>(#arguments) }),
            quote!(unsafe {
                Self::#scalar_version::<__ISA_DISPATCH_PROOF, #generic_arguments>(#arguments)
            }),
        )
    } else {
        (TokenStream::new(), TokenStream::new())
    };

    MethodVersions {
        x86_64: x86_names,
        x86_64_extra: extra,
        aarch64_extra,
        riscv_extra: &names.riscv_extra,
        vectors: &names.vectors,
        wasm_choices,
        scalar_choice,
        riscv_scalar_choice,
        riscv_inherited_choice,
    }
}
