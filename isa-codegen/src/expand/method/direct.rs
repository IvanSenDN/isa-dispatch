//! The const-level entry used by callers that already selected a profile.

use alloc::vec::Vec;
use core::{
    mem::take,
    option::Option, //
};

use isa_core::profiles::x86::FEATURES as X86_FEATURES;
use proc_macro2::{
    Ident,
    TokenStream, //
};
use quote::{
    ToTokens,
    quote, //
};
use syn::{
    AttrStyle,
    Attribute,
    Block,
    GenericParam,
    ItemFn,
    Result,
    Safety,
    Signature,
    Stmt,
    Visibility,
    parse_quote,
    parse2, //
};

use super::{
    MethodCall,
    versions::MethodVersions, //
};
use crate::expand::{
    build_return::BuildReturn,
    feature_conditions::may_change,
    function::{
        specialize_vector_body,
        specialize_x86_body, //
    },
    helper_attribute,
    policy::{
        DispatchPolicy,
        RiscvPolicy,
        VectorPolicy,
        VectorTarget, //
    },
    targets::{
        SCALAR_CONTEXT,
        specialization_cfg,
        wasm_simd_cfg,
        x86_64_simd_cfg, //
    }, //
};

pub(in crate::expand) struct DirectMethod {
    attrs: Vec<Attribute>,
    vis: Visibility,
    sig: Signature,
    body: TokenStream,
}

impl DirectMethod {
    pub(super) fn select_build_return(
        &mut self,
        build_return: &BuildReturn,
        public_call: &TokenStream,
    ) {
        let dispatch: TokenStream = take(&mut self.body);
        self.body = build_return.select(public_call, dispatch);
    }

    pub(in crate::expand) fn into_ast(self) -> Result<ItemFn> {
        let body: TokenStream = self.body;
        Ok(ItemFn {
            attrs: self.attrs,
            vis: self.vis,
            modifiers: Default::default(),
            sig: self.sig,
            block: parse2(quote!({ #body }))?,
        })
    }
}

impl ToTokens for DirectMethod {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let outer = self
            .attrs
            .iter()
            .filter(|attribute: &&Attribute| matches!(attribute.style, AttrStyle::Outer));
        let inner = self
            .attrs
            .iter()
            .filter(|attribute: &&Attribute| matches!(attribute.style, AttrStyle::Inner(_)));
        let visibility: &Visibility = &self.vis;
        let signature: &Signature = &self.sig;
        let body: &TokenStream = &self.body;

        tokens.extend(quote! {
            #(#outer)*
            #visibility #signature {
                #(#inner)*
                #body
            }
        });
    }
}

// Generate the bridge for callers that already carry an ISA proof.
// Use the strongest compatible callee version. If the proof is too weak for
// an explicit x86 request, the wrapper can resolve that request at runtime.
pub(super) fn expand_direct(
    direct: ItemFn,
    bridge: Ident,
    versions: &MethodVersions<'_>,
    call: &MethodCall,
    dependencies: &[Stmt],
    inline_body: bool,
    policy: &DispatchPolicy,
) -> DirectMethod {
    let specialized: TokenStream = specialization_cfg(policy.emission_target());
    let direct: ItemFn = direct_entry(direct, bridge, &specialized);
    let scalar_choice: &TokenStream = &versions.scalar_choice;
    let emits_x86: bool = policy.emits_arch("x86_64");
    let emits_vectors: bool = policy.emitted_vectors().next().is_some();

    // Explicitly inlined methods may need their authored body in the bridge.
    let inline: Option<TokenStream> =
        (inline_body && (emits_x86 || emits_vectors)).then(|| direct.block.to_token_stream());
    let specialize_conditions: bool = inline.as_ref().is_some_and(may_change);

    let x86_direct: Option<TokenStream> = emits_x86.then(|| {
        let body: TokenStream = if let Some(tokens) = &inline {
            specialize_conditions
                .then(|| specialize_x86_body(&direct.block, policy))
                .flatten()
                .unwrap_or_else(|| tokens.clone())
        } else {
            x86_clamped_calls(versions, call, policy)
        };

        x86_bridge(versions, call, policy, body)
    });
    let vector_direct: Option<TokenStream> = emits_vectors.then(|| {
        let (body, aarch64_specialized): (TokenStream, bool) = if let Some(tokens) = &inline {
            if specialize_conditions {
                inline_vector_body(&direct.block, tokens.clone(), policy)
            } else {
                let body: TokenStream = match direct.block.stmts.as_slice() {
                    [Stmt::Expr(expression, None)] => expression.to_token_stream(),
                    _ => tokens.clone(),
                };
                (body, false)
            }
        } else {
            (vector_calls(versions, call, policy), false)
        };

        vector_bridge(versions, call, policy, body, aarch64_specialized)
    });
    let riscv_direct: Option<TokenStream> = policy
        .emitted_riscv()
        .next()
        .is_some()
        .then(|| riscv_direct(versions, call, policy));
    let wasm_direct: Option<TokenStream> =
        versions.wasm_choices.as_ref().map(|choices: &TokenStream| {
            let wasm: TokenStream = wasm_simd_cfg();
            quote! {
                #[cfg(#wasm)]
                {
                    const { assert!(__ISA_DISPATCH_PROOF == 1); }
                    #choices
                }
            }
        });

    let body: TokenStream = quote! {
        #(#dependencies)*
        #x86_direct
        #vector_direct
        #riscv_direct
        #wasm_direct

        #[cfg(not(#specialized))]
        {
            #scalar_choice
        }
    };

    DirectMethod {
        attrs: direct.attrs,
        vis: direct.vis,
        sig: direct.sig,
        body,
    }
}

fn x86_clamped_calls(
    versions: &MethodVersions<'_>,
    call: &MethodCall,
    policy: &DispatchPolicy,
) -> TokenStream {
    let generic_call: &TokenStream = &call.generic_call;
    let arguments: &TokenStream = &call.arguments;
    let levels = (1..=policy.dynamic_x86_limit()).rev();
    let clamped_calls = levels.map(|level: u8| {
        let active: TokenStream = policy.variant_guard(level);
        let version: &Ident = &versions.x86_64[usize::from(level - 1)];
        quote! {
            #[cfg(#active)]
            #level.. => unsafe { Self::#version #generic_call (#arguments) },
        }
    });

    quote!(match __ISA_DISPATCH_PROOF as u8 { #(#clamped_calls)* _ => unreachable!() })
}

fn x86_bridge(
    versions: &MethodVersions<'_>,
    call: &MethodCall,
    policy: &DispatchPolicy,
    body: TokenStream,
) -> TokenStream {
    let generic_call: &TokenStream = &call.generic_call;
    let arguments: &TokenStream = &call.arguments;
    let x86: TokenStream = x86_64_simd_cfg();
    let max_x86_level: u8 = X86_FEATURES.len() as u8;
    let fixed_calls: TokenStream = versions.fixed_calls(call, policy);
    let dynamic: TokenStream = policy.dynamic_guard();
    let dynamic_limit: u8 = policy.dynamic_x86_limit();
    let extra_guard: TokenStream = policy.extra_guard();

    let fallback: Option<TokenStream> = call.can_resolve.then(|| {
        let public_call: &TokenStream = &call.public_call;
        quote! {
            #[cfg(not(#extra_guard))]
            if const { (__ISA_DISPATCH_PROOF as u8) < #dynamic_limit } {
                return #public_call;
            }
        }
    });
    let extra: Option<TokenStream> = versions.x86_64_extra.map(|extra: &Ident| {
        let inherited: TokenStream = policy.inherited_extra();
        quote! {
            #[cfg(#extra_guard)]
            if #inherited {
                return unsafe { Self::#extra #generic_call (#arguments) };
            }
        }
    });

    quote! {
        #[cfg(#x86)]
        const {
            let level: u8 = __ISA_DISPATCH_PROOF as u8;
            assert!(level >= 1 && level <= #max_x86_level);
        }

        #[cfg(#x86)]
        {
            #fixed_calls
            #[cfg(#dynamic)]
            {
                #extra
                #fallback
                #body
            }
        }
    }
}

fn vector_calls(
    versions: &MethodVersions<'_>,
    call: &MethodCall,
    policy: &DispatchPolicy,
) -> TokenStream {
    let generic_call: &TokenStream = &call.generic_call;
    let arguments: &TokenStream = &call.arguments;

    policy
        .emitted_vectors()
        .map(|vector: VectorPolicy| {
            let arch: TokenStream = vector.ranked_guard();
            let selected: TokenStream = vector_selected_level(versions, vector);
            let branches = versions.vector(vector).map(|(level, _, version)| {
                let active: TokenStream = vector.variant_guard(level);
                quote!(#[cfg(#active)] #level => unsafe { Self::#version #generic_call (#arguments) },)
            });

            quote!(#[cfg(#arch)] { match #selected { #(#branches)* _ => unreachable!() } })
        })
        .collect()
}

fn vector_bridge(
    versions: &MethodVersions<'_>,
    call: &MethodCall,
    policy: &DispatchPolicy,
    body: TokenStream,
    aarch64_specialized: bool,
) -> TokenStream {
    let scalar_choice: &TokenStream = &versions.scalar_choice;
    let vector_arches = policy.emitted_vectors().map(VectorPolicy::ranked_guard);
    let fixed_base = policy.emitted_vectors().map(VectorPolicy::fixed_base_guard);
    let vector_scalar = policy.emitted_vectors().map(VectorPolicy::scalar_guard);
    let vector_valid = policy.emitted_vectors().map(|vector: VectorPolicy| {
        let arch: TokenStream = vector.arch_guard();
        let valid: TokenStream = vector.context_guard();
        quote! {
            #[cfg(#arch)]
            const { assert!(#valid, "invalid ISA profile context"); }
        }
    });

    let aarch64: VectorPolicy = policy.aarch64();
    let aarch64_extra: Option<TokenStream> = if aarch64_specialized {
        None
    } else {
        versions.aarch64_extra_call(call, aarch64)
    };
    let body: TokenStream = if let Some(call) = aarch64_extra {
        let fixed: TokenStream = aarch64.aarch64_extra_fixed_guard();
        let dynamic: TokenStream = aarch64.aarch64_extra_dynamic_guard();
        let inherited: TokenStream = aarch64.aarch64_extra_inherited();

        quote! {
            #[cfg(#fixed)]
            { #call }
            #[cfg(not(#fixed))]
            {
                #[cfg(#dynamic)]
                if #inherited {
                    return #call;
                }
                #body
            }
        }
    } else {
        body
    };

    quote! {
        #[cfg(any(#(#fixed_base),*))]
        { #scalar_choice }

        #[cfg(any(#(#vector_arches),*))]
        {
            #(#vector_valid)*
            #[cfg(any(#(#vector_scalar),*))]
            if const { __ISA_DISPATCH_PROOF == #SCALAR_CONTEXT } {
                return #scalar_choice;
            }

            #body
        }
    }
}

// Keep the published bridge signature even when its caller lacks the feature
// proof needed to bypass an authored dispatch chain.
pub(super) fn forward_direct(
    method: ItemFn,
    name: Ident,
    public_call: &TokenStream,
    trait_method: bool,
    emission_target: Option<&str>,
) -> DirectMethod {
    let specialized: TokenStream = specialization_cfg(emission_target);
    let mut method: ItemFn = direct_entry(method, name, &specialized);
    if trait_method {
        method
            .sig
            .generics
            .make_where_clause()
            .predicates
            .push(parse_quote!(Self: Sized));
    }

    DirectMethod {
        attrs: method.attrs,
        vis: method.vis,
        sig: method.sig,
        body: public_call.clone(),
    }
}

fn direct_entry(mut direct: ItemFn, bridge: Ident, specialized: &TokenStream) -> ItemFn {
    let authored_safe: bool = !matches!(direct.sig.safety, Safety::Unsafe(_));

    direct.sig.ident = bridge;
    direct.sig.safety = parse_quote!(unsafe);
    direct.sig.constness = None;

    let lifetime_count: usize = direct
        .sig
        .generics
        .params
        .iter()
        .take_while(|parameter: &&GenericParam| matches!(parameter, GenericParam::Lifetime(_)))
        .count();

    direct.sig.generics.params.insert(
        lifetime_count,
        parse_quote!(
            #[cfg(#specialized)]
            const __ISA_DISPATCH_PROOF: u128
        ),
    );
    direct.sig.generics.lt_token = Some(Default::default());
    direct.sig.generics.gt_token = Some(Default::default());

    direct.attrs = direct
        .attrs
        .iter()
        .filter(|attribute: &&Attribute| !attribute.path().is_ident("doc"))
        .filter_map(helper_attribute)
        .map(|attribute| attribute.into_owned())
        .collect();

    if authored_safe {
        direct
            .attrs
            .push(parse_quote!(#[forbid(unsafe_op_in_unsafe_fn)]));
    }

    direct.attrs.push(parse_quote!(#[doc(hidden)]));
    direct.attrs.push(parse_quote!(#[inline(always)]));

    direct
}

fn inline_vector_body(
    source: &Block,
    body: TokenStream,
    policy: &DispatchPolicy,
) -> (TokenStream, bool) {
    let mut selected: TokenStream = TokenStream::new();
    let mut fallback: Vec<TokenStream> = Vec::new();
    let mut aarch64_specialized: bool = false;

    for vector in policy.emitted_vectors() {
        let arch: TokenStream = vector.ranked_guard();
        let Some(specialized) =
            specialize_vector_body(source, vector, policy.emits_arch("aarch64"))
        else {
            fallback.push(arch);
            continue;
        };

        aarch64_specialized |= matches!(vector.target(), VectorTarget::Aarch64);
        selected.extend(quote!(#[cfg(#arch)] { #specialized }));
    }

    if selected.is_empty() {
        return (body, false);
    }

    if !fallback.is_empty() {
        selected.extend(quote!(#[cfg(any(#(#fallback),*))] #body));
    }

    (selected, aarch64_specialized)
}

fn riscv_direct(
    versions: &MethodVersions<'_>,
    call: &MethodCall,
    policy: &DispatchPolicy,
) -> TokenStream {
    let generic_arguments: &TokenStream = &call.generic_arguments;
    let arguments: &TokenStream = &call.arguments;
    let extra: &Ident = versions.riscv_extra;
    let extra_call: TokenStream =
        quote!(unsafe { Self::#extra::<__ISA_DISPATCH_PROOF, #generic_arguments>(#arguments) });

    let bundle = policy
        .emitted_riscv()
        .filter(|riscv: &RiscvPolicy| riscv.mask() != 0)
        .map(|riscv: RiscvPolicy| {
            let fixed: TokenStream = riscv.fixed_guard();
            let dynamic: TokenStream = riscv.dynamic_guard();
            let inherited: TokenStream = riscv.inherited();
            quote! {
                #[cfg(#fixed)]
                { #extra_call }
                #[cfg(#dynamic)]
                if #inherited {
                    return #extra_call;
                }
            }
        });

    let baseline = policy.emitted_riscv().map(|riscv: RiscvPolicy| {
        let dynamic: TokenStream = riscv.dynamic_guard();
        let fallback: TokenStream = riscv.fallback_guard();
        quote!(any(#dynamic, #fallback))
    });
    let baseline_call: &TokenStream = &versions.riscv_inherited_choice;

    // The baseline body may call a specialized callee even when this method
    // requests no extensions. Keep the proof from the original caller in scope.
    quote! {
        #(#bundle)*
        #[cfg(any(#(#baseline),*))]
        { #baseline_call }
    }
}

fn vector_selected_level(versions: &MethodVersions<'_>, policy: VectorPolicy) -> TokenStream {
    let dynamic: TokenStream = policy.dynamic_guard();
    let highest: u8 = policy.highest_level();
    let fixed = versions.vector(policy).map(|(level, _, _)| {
        let guard: TokenStream = policy.fixed_guard(level);
        quote!(#[cfg(#guard)] { #level })
    });

    quote!(const {
        #(#fixed)*
        #[cfg(#dynamic)]
        {
            let inherited: u8 = __ISA_DISPATCH_PROOF as u8;
            if inherited <= #highest { inherited } else { #highest }
        }
    })
}
