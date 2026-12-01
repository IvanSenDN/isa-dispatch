//! Free-function entries for an automatic dispatch plan.

use alloc::{
    borrow::Cow,
    vec::Vec, //
};
use proc_macro2::{
    Ident,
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
    FnArg,
    ItemFn,
    Pat,
    Path,
    ReturnType,
    Safety,
    Signature,
    Type,
    Visibility,
    parse_quote, //
};

use crate::{
    bridge::name as bridge_name,
    registry::Registry,
    specialize::specialize_automatic_body, //
};

use crate::expand::{
    helper_attribute,
    policy::DispatchPolicy,
    startup::register,
    targets::specialization_cfg, //
};

use super::plan::{
    ArchPlan,
    Plan,
    Requirements,
    Variant,
    plan, //
};

pub(in crate::expand) fn expand(
    function: &ItemFn,
    runtime: &Path,
    policy: &DispatchPolicy,
    ranked: bool,
    registry: &Registry,
) -> Option<Tokens> {
    let signature: &Signature = &function.sig;

    if signature.asyncness.is_some()
        || signature.constness.is_some()
        || signature.abi.is_some()
        || signature.variadic.is_some()
        || !signature.generics.params.is_empty()
        || signature.generics.where_clause.is_some()
        || matches!(&signature.output, ReturnType::Type(_, ty) if matches!(&**ty, Type::ImplTrait(_)))
    {
        return None;
    }

    let mut arguments: Vec<&Ident> = Vec::new();
    let mut types: Vec<&Type> = Vec::new();

    for input in &signature.inputs {
        let FnArg::Typed(argument) = input else {
            return None;
        };
        let Pat::Ident(pattern) = &*argument.pat else {
            return None;
        };

        if pattern.by_ref.is_some()
            || pattern.subpat.is_some()
            || !argument.attrs.is_empty()
            || matches!(&*argument.ty, Type::ImplTrait(_))
        {
            return None;
        }

        arguments.push(&pattern.ident);
        types.push(&argument.ty);
    }

    let mut plan: Plan = plan(function, policy, ranked)?;

    for arch in &mut plan.arches {
        for variant in &mut arch.variants {
            if let Some(context) = variant.context {
                specialize_automatic_body(function, &mut variant.body, registry, context).ok()?;
            }
        }
    }

    let is_safe: bool = !matches!(signature.safety, Safety::Unsafe(_));
    let safety_lint: Option<Tokens> = is_safe.then(|| quote!(#[forbid(unsafe_op_in_unsafe_fn)]));
    let names: Vec<&str> = plan
        .arches
        .iter()
        .map(|arch: &ArchPlan| arch.arch)
        .collect();
    let call: Call<'_> = Call {
        signature,
        arguments,
        types,
    };

    let mut helper_bodies: Tokens = Tokens::new();
    let mut proof_arms: Tokens = Tokens::new();
    let specialized: Tokens = specialization_cfg(policy.emission_target());

    let bodies: Vec<Tokens> = plan
        .arches
        .iter()
        .map(|arch: &ArchPlan| {
            let name: &str = arch.arch;
            let first: Option<Ident> = first_variant(
                arch,
                signature,
                &call.arguments,
                &specialized,
                &safety_lint,
                &mut helper_bodies,
                &mut proof_arms,
            );

            let body: Tokens = emit_arch(
                arch,
                &call,
                &function.block,
                runtime,
                &safety_lint,
                first.as_ref(),
            );
            quote!(#[cfg(target_arch = #name)] { #body })
        })
        .collect();

    let baseline: &Tokens = &plan.baseline;
    let dependency: &Option<Tokens> = &plan.dependency;
    let visible: &Visibility = &function.vis;

    let mut bridge: Signature = signature.clone();
    bridge.ident = bridge_name(&signature.ident);
    bridge.safety = parse_quote!(unsafe);
    bridge.generics = parse_quote!(<#[cfg(#specialized)] const __ISA_DISPATCH_PROOF: u128>);

    let name: &Ident = &signature.ident;
    let arguments: &[&Ident] = &call.arguments;
    let authored_attrs = function
        .attrs
        .iter()
        .filter(|attr: &&Attribute| matches!(attr.style, AttrStyle::Outer));
    let bridge_attrs = authored_attrs.clone().filter_map(helper_attribute);
    let bridge_attrs: Vec<Cow<'_, Attribute>> = bridge_attrs.collect();
    let inner_attrs = function
        .attrs
        .iter()
        .filter(|attr: &&Attribute| matches!(attr.style, AttrStyle::Inner(_)));

    let bridge_call: Tokens = if is_safe {
        quote!(#name(#(#arguments),*))
    } else {
        quote!(unsafe { #name(#(#arguments),*) })
    };

    let helper_attrs = bridge_attrs.iter();

    // These helpers are used by both the runtime candidate and the inherited proof.
    Some(quote! {
        #helper_bodies
        #(#helper_attrs)*
        #[inline(always)]
        #[doc(hidden)]
        #visible #bridge {
            #proof_arms
            #bridge_call
        }

        #(#authored_attrs)*
        #visible #signature {
            #(#inner_attrs)*
            #dependency
            #(#bodies)*
            #[cfg(not(any(#(target_arch = #names),*)))]
            #baseline
        }
    })
}

fn first_variant(
    arch: &ArchPlan,
    signature: &Signature,
    arguments: &[&Ident],
    specialized: &Tokens,
    safety_lint: &Option<Tokens>,
    helpers: &mut Tokens,
    arms: &mut Tokens,
) -> Option<Ident> {
    let first: &Variant = arch.variants.first()?;
    let inherited: &Tokens = first.inherited.as_ref()?;

    let name: Ident = format_ident!("__{}_isa_first_{}", signature.ident, arch.arch);
    let inputs = &signature.inputs;
    let output: &ReturnType = &signature.output;

    let target: &str = arch.arch;
    let can_lower: &Tokens = &arch.can_lower;
    let dynamic: &Tokens = &arch.dynamic;
    let Variant {
        active,
        feature_attr,
        body,
        ..
    } = first;
    let guard: Tokens = quote!(all(target_arch = #target, #can_lower, #dynamic, #active));

    helpers.extend(quote! {
        #[cfg(#guard)]
        #feature_attr
        #safety_lint
        #[inline]
        unsafe fn #name(#inputs) #output #body
    });

    arms.extend(quote! {
        #[cfg(all(#guard, #specialized))]
        if #inherited {
            // SAFETY: the caller's proof covers the first candidate.
            return unsafe { #name(#(#arguments),*) };
        }
    });

    Some(name)
}

struct Call<'a> {
    signature: &'a Signature,
    arguments: Vec<&'a Ident>,
    types: Vec<&'a Type>,
}

fn emit_arch(
    arch: &ArchPlan,
    call: &Call<'_>,
    original: &Block,
    runtime: &Path,
    safety_lint: &Option<Tokens>,
    first: Option<&Ident>,
) -> Tokens {
    let fallback: &Tokens = &arch.fallback;
    let reachable: &Tokens = &arch.fallback_reachable;
    let dynamic: &Tokens = &arch.dynamic;
    let can_lower: &Tokens = &arch.can_lower;

    let direct = arch.variants.iter().filter_map(|variant: &Variant| {
        let condition: &Tokens = variant.direct.as_ref()?;
        let body: &Block = &variant.body;
        Some(quote!(#[cfg(#condition)] #body))
    });

    let Call {
        signature,
        arguments,
        types,
    } = call;
    let inputs = &signature.inputs;
    let output: &ReturnType = &signature.output;
    let function_pointer: Tokens = quote!(unsafe fn(#(#types),*) #output);

    let mut functions: Tokens = Tokens::new();
    let mut entries: Tokens = Tokens::new();

    for (index, variant) in arch.variants.iter().enumerate() {
        let Variant {
            active,
            feature_attr,
            requirements,
            body,
            ..
        } = variant;
        let name: Ident = if let (0, Some(first)) = (index, first) {
            first.clone()
        } else {
            let name: Ident = format_ident!("__isa_variant_{index}");

            functions.extend(quote! {
                #[cfg(#active)]
                #feature_attr
                #safety_lint
                unsafe fn #name(#inputs) #output #body
            });
            name
        };

        for Requirements { guard, features } in requirements {
            entries.extend(quote! {
                #[cfg(#guard)]
                #runtime::__private::Variant::new(#features, (#name as #function_pointer) as *mut ()),
            });
        }
    }

    let select: Tokens = quote!(SELECTED.resolve(const { &[
        #entries
        #[cfg(#reachable)]
        #runtime::__private::Variant::new(&[], (__isa_fallback as #function_pointer) as *mut ()),
    ] }));

    let startup: Option<Tokens> = cfg!(feature = "startup").then(|| {
        let registrar: Tokens = register(&quote!(__isa_prepare()));
        quote! {
            #[cold]
            fn __isa_prepare() -> ::core::option::Option<*mut ()> { #select }

            #registrar
        }
    });

    let select: Tokens = if startup.is_some() {
        quote!(__isa_prepare())
    } else {
        select
    };

    quote! {
        #[cfg(not(#can_lower))]
        #original
        #[cfg(all(#can_lower, not(#dynamic)))]
        {
            #(#direct)*
            #[cfg(#reachable)]
            #fallback
        }
        #[cfg(all(#can_lower, #dynamic))]
        {
            #functions

            #[cfg(#reachable)]
            #safety_lint
            unsafe fn __isa_fallback(#inputs) #output #fallback

            static SELECTED: #runtime::__private::FunctionSlot =
                #runtime::__private::FunctionSlot::new(__isa_resolve as *mut ());

            #startup

            #[cold]
            unsafe fn __isa_resolve(#inputs) #output {
                let pointer: *mut () = #select.expect("the target has a matching automatic ISA body");

                // SAFETY: the slot only publishes functions matching this signature and CPU.
                let implementation: #function_pointer = unsafe { ::core::mem::transmute(pointer) };

                unsafe { implementation(#(#arguments),*) }
            }

            // SAFETY: the address is either the resolver or a compatible body.
            let implementation: #function_pointer = unsafe { ::core::mem::transmute(SELECTED.load()) };
            unsafe { implementation(#(#arguments),*) }
        }
    }
}
