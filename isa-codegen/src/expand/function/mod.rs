//! Generate free-function bodies and the public dispatch entry point.

use super::{
    build_return::BuildReturn,
    feature_conditions::may_change,
    helper_attribute,
    policy::{
        DispatchPolicy,
        FeatureBundle,
        VectorPolicy, //
    },
    targets::{
        specialization_cfg,
        wasm_simd_cfg,
        x86_64_simd_cfg, //
    }, //
};
use crate::{
    bridge::name as bridge_name,
    registry::Registry,
    specialize::specialize_function_body, //
};
use alloc::{
    boxed::Box,
    vec::Vec, //
};
use proc_macro2::{
    Ident,
    Span,
    TokenStream as Tokens, //
};
use quote::{
    format_ident,
    quote, //
};
use syn::{
    AttrStyle,
    Attribute,
    Block,
    Error,
    FnArg,
    ItemFn,
    Pat,
    Path,
    Result,
    ReturnType,
    Safety,
    Signature,
    Stmt,
    Type,
    parse_quote, //
};

mod bodies;
mod bridge;
mod dispatch;
mod wrapper;

pub(super) use bodies::{
    specialize_vector_body,
    specialize_vector_scalar_body,
    specialize_x86_body, //
};
use dispatch::RuntimeDispatch;

pub(super) fn expand(
    function: ItemFn,
    runtime: Path,
    registry: Registry,
    policy: &DispatchPolicy,
) -> Result<Tokens> {
    let arguments: Vec<Ident> = arguments(&function.sig)?;

    let build_return: Option<BuildReturn> = BuildReturn::from_block(&function.block);
    let dispatch_only: Option<Tokens> = build_return.as_ref().map(BuildReturn::dispatch_attribute);

    // A hidden function name must not resolve at the user's identifier in the IDE.
    let generated_span: Span = function.sig.ident.span().located_at(Span::call_site());
    let mut implementation: Signature = function.sig.clone();
    implementation.ident = bridge_name(&function.sig.ident);
    implementation.ident.set_span(generated_span);
    implementation.safety = parse_quote!(unsafe);

    let wasm_cfg: Option<Tokens> = policy.emits_wasm().then(|| generated_cfg(&wasm_simd_cfg()));
    let specialized: Tokens = specialization_cfg(policy.emission_target());
    let specialized_cfg: Tokens = generated_cfg(&specialized);
    let scalar_cfg: Tokens = generated_cfg(&quote!(not(#specialized)));
    implementation.generics = parse_quote!(<
        #specialized_cfg
        const __ISA_DISPATCH_PROOF: u128
    >);

    let (native_body, bundle): (Box<Block>, Option<FeatureBundle>) =
        specialize_function_body(&function, registry)?;

    let policy: DispatchPolicy = policy.lift(bundle);
    let emits_x86_64: bool = policy.emits_arch("x86_64");
    let aarch64_extra: Option<VectorPolicy> = policy
        .emits_arch("aarch64")
        .then(|| policy.aarch64())
        .filter(|aarch64: &VectorPolicy| aarch64.has_aarch64_extra());
    let vectors = policy.emitted_vectors();
    let riscv_targets = policy.emitted_riscv();
    let has_vectors: bool = vectors.clone().next().is_some();
    let has_riscv: bool = riscv_targets.clone().next().is_some();
    let has_ranked_body: bool = emits_x86_64 || has_vectors;
    let has_unranked_body: bool = has_vectors || has_riscv;

    let x86_64: Tokens = if emits_x86_64 {
        x86_64_simd_cfg()
    } else {
        quote!(any())
    };
    let statements: &[Stmt] = &native_body.stmts;
    let mut native_tokens: Tokens = Tokens::new();
    native_body
        .brace_token
        .surround(&mut native_tokens, |body: &mut Tokens| {
            body.extend(quote!(#(#statements)*));
        });

    let implementation_attributes = function
        .attrs
        .iter()
        .filter(|attribute: &&Attribute| matches!(attribute.style, AttrStyle::Outer))
        .filter_map(helper_attribute);
    let implementation_attributes: Tokens = quote!(#(#implementation_attributes)*);
    let inner_attributes = function
        .attrs
        .iter()
        .filter(|attribute: &&Attribute| matches!(attribute.style, AttrStyle::Inner(_)))
        .filter_map(helper_attribute);
    let inner_attributes: Tokens = quote!(#(#inner_attributes)*);
    let safety_lint: Option<Tokens> = (!matches!(function.sig.safety, Safety::Unsafe(_)))
        .then(|| quote!(#[forbid(unsafe_op_in_unsafe_fn)]));

    let limit: u8 = if emits_x86_64 {
        policy.highest_x86_64_level()
    } else {
        0
    };
    let dynamic_limit: u8 = if emits_x86_64 {
        policy.dynamic_x86_limit()
    } else {
        0
    };

    let body_name: Ident =
        format_ident!("__{}_isa_body", function.sig.ident, span = generated_span);
    let unranked_name: Ident = format_ident!(
        "__{}_isa_unranked_body",
        function.sig.ident,
        span = generated_span
    );
    let dispatch_name: Ident = format_ident!(
        "__{}_isa_dispatch",
        function.sig.ident,
        span = generated_span
    );

    let dynamic_extra: bool = emits_x86_64 && policy.has_dynamic_x86_extra();
    let extra_guard: Option<Tokens> = emits_x86_64.then(|| policy.extra_guard());
    let dynamic_guard: Option<Tokens> = emits_x86_64.then(|| policy.dynamic_guard());

    let specialize_conditions: bool =
        (has_ranked_body || has_unranked_body || wasm_cfg.is_some()) && may_change(&native_tokens);
    let mut expansion: Expansion<'_> = Expansion {
        function: &function,
        runtime: &runtime,
        arguments: &arguments,
        implementation,
        policy,
        native_body: &native_body,
        native_tokens,
        build_return,
        dispatch_only,
        implementation_attributes,
        inner_attributes,
        safety_lint,
        body_name,
        unranked_name,
        dispatch_name,
        x86_64,
        wasm_cfg,
        scalar_cfg,
        extra_guard,
        dynamic_guard,
        aarch64_extra,
        emits_x86_64,
        has_vectors,
        has_riscv,
        limit,
        dynamic_limit,
        dynamic_extra,
        specialize_conditions,
    };

    let bridge: Tokens = expansion.bridge_body();
    let implementation_tokens: Tokens = expansion.profile_bodies(bridge);
    let RuntimeDispatch {
        frame_import,
        dispatch_function,
        selection,
    } = expansion.runtime_dispatch();
    let wrapper: Tokens = expansion.wrapper(selection);

    Ok(quote! {
        #frame_import
        #implementation_tokens
        #dispatch_function
        #wrapper
    })
}

fn arguments(signature: &Signature) -> Result<Vec<Ident>> {
    if signature.asyncness.is_some()
        || signature.constness.is_some()
        || signature.abi.is_some()
        || !signature.generics.params.is_empty()
    {
        return Err(Error::new_spanned(
            &signature,
            "dispatch currently supports synchronous, non-generic Rust functions",
        ));
    }

    let mut arguments: Vec<Ident> = Vec::with_capacity(signature.inputs.len());

    for input in &signature.inputs {
        match input {
            FnArg::Typed(arg) => {
                if matches!(arg.ty.as_ref(), Type::ImplTrait(_)) {
                    return Err(Error::new_spanned(
                        &arg.ty,
                        "dispatch free functions do not yet support impl Trait arguments",
                    ));
                }

                match arg.pat.as_ref() {
                    Pat::Ident(pat) if pat.subpat.is_none() && pat.by_ref.is_none() => {
                        arguments.push(pat.ident.clone())
                    }
                    _ => {
                        return Err(Error::new_spanned(
                            input,
                            "Use named arguments for dispatch",
                        ));
                    }
                }
            }
            _ => return Err(Error::new_spanned(input, "Expected a free function")),
        }
    }

    if matches!(&signature.output, ReturnType::Type(_, ty) if matches!(ty.as_ref(), Type::ImplTrait(_)))
    {
        return Err(Error::new_spanned(
            &signature.output,
            "dispatch free functions do not yet support impl Trait return types",
        ));
    }

    Ok(arguments)
}

struct Expansion<'source> {
    function: &'source ItemFn,
    runtime: &'source Path,
    arguments: &'source [Ident],
    implementation: Signature,
    policy: DispatchPolicy,
    native_body: &'source Block,
    native_tokens: Tokens,
    build_return: Option<BuildReturn>,
    dispatch_only: Option<Tokens>,
    implementation_attributes: Tokens,
    inner_attributes: Tokens,
    safety_lint: Option<Tokens>,
    body_name: Ident,
    unranked_name: Ident,
    dispatch_name: Ident,
    x86_64: Tokens,
    wasm_cfg: Option<Tokens>,
    scalar_cfg: Tokens,
    extra_guard: Option<Tokens>,
    dynamic_guard: Option<Tokens>,
    aarch64_extra: Option<VectorPolicy>,
    emits_x86_64: bool,
    has_vectors: bool,
    has_riscv: bool,
    limit: u8,
    dynamic_limit: u8,
    dynamic_extra: bool,
    specialize_conditions: bool,
}

fn generated_cfg(condition: &Tokens) -> Tokens {
    quote! {
        #[cfg_attr(not(#condition), allow(rust_analyzer::inactive_code))]
        #[cfg(#condition)]
    }
}
