//! Indexed dispatch for methods with an authored feature chain.

use alloc::vec::Vec;
use core::iter::repeat_n;
use proc_macro2::{
    Ident,
    Span,
    TokenStream, //
};
use quote::{
    ToTokens,
    format_ident,
    quote, //
};
use syn::{
    AttrStyle,
    Attribute,
    Block,
    Expr,
    FnArg,
    Generics,
    ItemFn,
    Pat,
    Path,
    Safety,
    Signature,
    Token,
    parse::Parser,
    parse_quote,
    parse2,
    punctuated::Punctuated, //
};

use super::{
    MethodCall,
    MethodEntries,
    MethodScope,
    VersionOutput,
    direct::forward_direct, //
};
use crate::{
    bridge::name as bridge_name,
    expand::{
        automatic::{
            ArchPlan,
            Plan,
            Requirements,
            Variant,
            plan, //
        },
        policy::DispatchPolicy,
        startup::register,
        targets::specialization_cfg, //
    }, //
};

pub(super) fn expand(
    function: &ItemFn,
    runtime: &Path,
    call: &MethodCall,
    output: &mut VersionOutput<'_>,
    policy: &DispatchPolicy,
    scope: MethodScope<'_>,
) -> Option<MethodEntries> {
    if function.sig.constness.is_some()
        || function.modifiers.defaultness.is_some()
        || function.sig.inputs.iter().any(has_argument_attributes)
        || !function.attrs.iter().all(supported_attribute)
    {
        return None;
    }

    let plan: Plan = plan(function, policy, call.ranked)?;

    let local: Option<LocalTrait<'_>> = match scope {
        MethodScope::TraitDefault { path, generics } => Some(LocalTrait {
            name: Ident::new("__IsaMethodVariants", Span::mixed_site()),
            path,
            generics,
        }),
        _ => None,
    };
    let local_path: Option<TokenStream> = local.as_ref().map(LocalTrait::reference);
    let emitter: MethodEmitter<'_> = MethodEmitter {
        function,
        runtime,
        call,
        local_trait: local_path.as_ref(),
        emission_target: policy.emission_target(),
    };

    let mut choices: TokenStream = TokenStream::new();
    let mut bridge_choices: TokenStream = TokenStream::new();
    let mut arches: Vec<&str> = Vec::new();
    let mut local_helpers: Vec<ItemFn> = Vec::new();

    for arch in plan.arches {
        arches.push(arch.arch);
        let (body, bridge): (TokenStream, TokenStream) = if local_path.is_some() {
            emitter.emit(arch, &mut VersionOutput::Ast(&mut local_helpers))
        } else {
            emitter.emit(arch, output)
        };
        choices.extend(body);
        bridge_choices.extend(bridge);
    }

    let local_impl: Option<TokenStream> =
        local.map(|local: LocalTrait<'_>| local.implement(&local_helpers));

    let attrs = function
        .attrs
        .iter()
        .filter(|attr: &&Attribute| matches!(attr.style, AttrStyle::Outer));
    let vis = &function.vis;
    let signature: &Signature = &function.sig;
    let baseline: &TokenStream = &plan.baseline;
    let dependency: &Option<TokenStream> = &plan.dependency;

    let wrapper: TokenStream = quote! {
        #(#attrs)*
        #vis #signature {
            #dependency
            #local_impl
            #choices
            #[cfg(not(any(#(target_arch = #arches),*)))]
            #baseline
        }
    };

    let name: Ident = bridge_name(&signature.ident);
    let public_call: &TokenStream = &call.public_call;
    let bridge_body: TokenStream = quote!(#bridge_choices #public_call);
    let bridge = forward_direct(
        function.clone(),
        name,
        &bridge_body,
        scope.trait_path().is_some(),
        policy.emission_target(),
    );

    Some(MethodEntries { bridge, wrapper })
}

fn has_argument_attributes(argument: &FnArg) -> bool {
    match argument {
        FnArg::Receiver(receiver) => !receiver.attrs.is_empty(),
        FnArg::Typed(value) => !value.attrs.is_empty(),
    }
}

fn supported_attribute(attribute: &Attribute) -> bool {
    if !matches!(attribute.style, AttrStyle::Outer) {
        return false;
    }

    let Some(name) = attribute.path().get_ident() else {
        return false;
    };
    matches!(
        name.to_string().as_str(),
        "cfg"
            | "inline"
            | "doc"
            | "must_use"
            | "allow"
            | "warn"
            | "deny"
            | "forbid"
            | "expect"
            | "unsafe"
            | "no_mangle"
            | "export_name"
    )
}

// A local trait keeps generated methods off the public trait's vtable and
// prevents outside impls from overriding the target-feature entry functions.
struct LocalTrait<'a> {
    name: Ident,
    path: &'a Path,
    generics: &'a Generics,
}

impl LocalTrait<'_> {
    fn reference(&self) -> TokenStream {
        let name: &Ident = &self.name;
        let (_, arguments, _) = self.generics.split_for_impl();
        quote!(#name #arguments)
    }

    fn implement(&self, methods: &[ItemFn]) -> TokenStream {
        let name: &Ident = &self.name;
        let original: &Path = self.path;
        let owner: Ident = Ident::new("__IsaMethodOwner", Span::mixed_site());
        let (parameters, arguments, where_clause) = self.generics.split_for_impl();
        let mut blanket: Generics = self.generics.clone();
        blanket
            .params
            .push(parse_quote!(#owner: ?Sized + #original));
        let (blanket_parameters, _, blanket_where) = blanket.split_for_impl();

        let declarations = methods.iter().map(|method: &ItemFn| {
            let mut signature: Signature = method.sig.clone();

            for input in &mut signature.inputs {
                if let FnArg::Typed(input) = input {
                    if let Pat::Ident(pattern) = &mut *input.pat {
                        pattern.mutability = None;
                    }
                }
            }

            let attrs = method
                .attrs
                .iter()
                .filter(|attribute: &&Attribute| attribute.path().is_ident("cfg"));
            quote!(#(#attrs)* #signature;)
        });

        quote! {
            trait #name #parameters: #original #where_clause {
                #(#declarations)*
            }

            impl #blanket_parameters #name #arguments for #owner #blanket_where {
                #(#methods)*
            }
        }
    }
}

struct MethodEmitter<'a> {
    function: &'a ItemFn,
    runtime: &'a Path,
    call: &'a MethodCall,
    local_trait: Option<&'a TokenStream>,
    emission_target: Option<&'a str>,
}

impl MethodEmitter<'_> {
    fn emit(&self, plan: ArchPlan, output: &mut VersionOutput<'_>) -> (TokenStream, TokenStream) {
        let ArchPlan {
            arch,
            variants,
            fallback,
            fallback_reachable,
            dynamic,
            can_lower,
        } = plan;
        let runtime: &Path = self.runtime;
        let enabled: TokenStream = quote!(all(#can_lower, #dynamic, target_has_atomic = "8"));

        let resolver: Ident = self.name("resolve");
        let fallback_name: Ident = self.name("fallback");
        let slot: Ident = Ident::new("__isa_method_selection", Span::mixed_site());
        let resolve: TokenStream = self.reference(&resolver);
        let fallback_ref: TokenStream = self.reference(&fallback_name);
        let function_type: TokenStream = self.pointer_type();

        let mut direct: TokenStream = TokenStream::new();
        let mut pointers: TokenStream = TokenStream::new();
        let mut entries: TokenStream = TokenStream::new();
        let mut proven: TokenStream = TokenStream::new();
        let mut earlier: Vec<TokenStream> = Vec::new();

        let specialized: TokenStream = specialization_cfg(self.emission_target);
        let mut arguments: Punctuated<Expr, Token![,]> = Punctuated::parse_terminated
            .parse2(self.call.arguments.clone())
            .expect("generated arguments are Rust expressions");
        arguments.push(parse_quote!(&#slot));

        let fallback_index: u8 = (variants.len() + 1) as u8;

        for (index, variant) in variants.into_iter().enumerate() {
            let Variant {
                active,
                feature_attr,
                requirements,
                body,
                direct: guaranteed,
                inherited,
                ..
            } = variant;

            let index: u8 = (index + 1) as u8;
            let name: Ident = self.name(&format!("variant_{index}"));
            let pointer: TokenStream = self.reference(&name);

            self.helper(
                output,
                &name,
                &slot,
                quote!(#[cfg(all(target_arch = #arch, #enabled, #active))] #feature_attr #[inline]),
                &body,
            );

            if let Some(guaranteed) = guaranteed {
                direct.extend(quote!(#[cfg(#guaranteed)] #body));
            }

            pointers.extend(quote! {
                #[cfg(#active)] { #pointer as #function_type },
                #[cfg(not(#active))] { #resolve as #function_type },
            });

            // The caller can bypass dispatch only when no earlier candidate
            // exists. Default trait bridges must honor authored overrides.
            if let Some(proof) = inherited.filter(|_: &TokenStream| self.local_trait.is_none()) {
                proven.extend(quote! {
                    #[cfg(all(target_arch = #arch, #specialized, #enabled, #active, not(any(#(#earlier),*))))]
                    {
                        if #proof {
                            static #slot: ::core::sync::atomic::AtomicU8 =
                                ::core::sync::atomic::AtomicU8::new(0);
                            // SAFETY: the inherited proof enables all the variant's instructions.
                            return unsafe { #pointer(#arguments) };
                        }
                    }
                });
            }
            earlier.push(active.clone());

            for Requirements { guard, features } in requirements {
                entries.extend(quote! {
                    #[cfg(#guard)] #runtime::__private::Variant::new(#features, #index),
                });
            }
        }

        self.helper(
            output,
            &fallback_name,
            &slot,
            quote!(#[cfg(all(target_arch = #arch, #enabled, #fallback_reachable))] #[inline]),
            &fallback,
        );

        let public_call: &TokenStream = &self.call.public_call;
        let selection: TokenStream = quote! {
            match #runtime::__private::select(const { &[#entries] }) {
                Some(index) => index,
                #[cfg(#fallback_reachable)]
                None => #fallback_index,
                #[cfg(not(#fallback_reachable))]
                None => unreachable!("the ISA table has a guaranteed implementation"),
            }
        };

        let resolver_body: Block = parse_quote!({
            let index: u8 = #selection;
            #slot.store(index, ::core::sync::atomic::Ordering::Relaxed);

            #public_call
        });

        self.helper(
            output,
            &resolver,
            &slot,
            quote!(#[cfg(all(target_arch = #arch, #enabled))] #[cold] #[inline(never)]),
            &resolver_body,
        );

        let original: &Block = &self.function.block;
        let startup: Option<TokenStream> = cfg!(feature = "startup").then(|| {
            register(&quote!({
                let index: u8 = #selection;
                #slot.store(index, ::core::sync::atomic::Ordering::Relaxed);
            }))
        });

        let wrapper: TokenStream = quote! {
            #[cfg(target_arch = #arch)]
            {
                #[cfg(any(not(#can_lower), all(#dynamic, not(target_has_atomic = "8"))))]
                #original
                #[cfg(all(#can_lower, not(#dynamic)))]
                {
                    #direct
                    #[cfg(#fallback_reachable)]
                    #fallback
                }
                #[cfg(#enabled)]
                {
                    static #slot: ::core::sync::atomic::AtomicU8 =
                        ::core::sync::atomic::AtomicU8::new(0);
                    #startup

                    let table = const { &[
                        #resolve as #function_type,
                        #pointers
                        #[cfg(#fallback_reachable)] { #fallback_ref as #function_type },
                        #[cfg(not(#fallback_reachable))] { #resolve as #function_type },
                    ] };

                    let index: u8 = #slot.load(::core::sync::atomic::Ordering::Relaxed);
                    // SAFETY: the resolver only publishes valid indices. A volatile
                    // read retains the indexed load when the compiler knows the table.
                    let selected = unsafe {
                        ::core::ptr::read_volatile(table.get_unchecked(usize::from(index)))
                    };

                    // SAFETY: the resolver index or a compatible variant is selected.
                    unsafe { selected(#arguments) }
                }
            }
        };

        (wrapper, proven)
    }

    fn helper(
        &self,
        output: &mut VersionOutput<'_>,
        name: &Ident,
        slot: &Ident,
        attributes: TokenStream,
        body: &impl ToTokens,
    ) {
        let mut signature: Signature = self.function.sig.clone();
        signature.ident = name.clone();
        signature.safety = parse_quote!(unsafe);
        signature
            .inputs
            .push(parse_quote!(#slot: &'static ::core::sync::atomic::AtomicU8));

        let cfg = self
            .function
            .attrs
            .iter()
            .filter(|attribute: &&Attribute| attribute.path().is_ident("cfg"));
        let safety: Option<TokenStream> = (!matches!(self.function.sig.safety, Safety::Unsafe(_)))
            .then(|| quote!(#[forbid(unsafe_op_in_unsafe_fn)]));

        let method: TokenStream = quote! {
            #(#cfg)*
            #attributes
            #safety
            #[doc(hidden)]
            #[allow(unused_variables)]
            #signature #body
        };

        match output {
            VersionOutput::Tokens(tokens) => tokens.extend(method),
            VersionOutput::Ast(items) => {
                items.push(parse2(method).expect("generated ISA helper is a function"));
            }
        }
    }

    fn name(&self, suffix: &str) -> Ident {
        format_ident!("__{}_isa_source_{}", self.function.sig.ident, suffix)
    }

    fn reference(&self, name: &Ident) -> TokenStream {
        let generics: &TokenStream = &self.call.generic_call;
        match self.local_trait {
            Some(path) => quote!(<Self as #path>::#name #generics),
            None => quote!(Self::#name #generics),
        }
    }

    fn pointer_type(&self) -> TokenStream {
        let inputs = repeat_n(quote!(_), self.function.sig.inputs.len() + 1);
        quote!(unsafe fn(#(#inputs),*) -> _)
    }
}
