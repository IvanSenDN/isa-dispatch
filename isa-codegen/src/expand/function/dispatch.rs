//! Emit the argument frame, runtime variants and cached resolver.

use super::super::{
    call_frame::FrameLifetimes,
    policy::{
        RiscvPolicy,
        VectorPolicy, //
    },
    startup::register,
    targets::SCALAR_CONTEXT, //
};
use alloc::{
    string::String,
    vec::Vec, //
};
use isa_core::profiles::x86::FEATURES as X86_FEATURES;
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
    FnArg,
    Lifetime,
    ReturnType,
    Safety,
    Signature,
    Type,
    visit_mut::VisitMut, //
};

use super::{
    Expansion,
    generated_cfg, //
};

pub(super) struct RuntimeDispatch {
    pub(super) frame_import: Tokens,
    pub(super) dispatch_function: Tokens,
    pub(super) selection: Tokens,
}

struct ArgumentFrame {
    frame_type: Ident,
    frame: Tokens,
    unpack: Tokens,
    output: ReturnType,
    generics: Tokens,
    binder: Tokens,
    function_pointer: Tokens,
}

impl ArgumentFrame {
    fn new(signature: &Signature) -> Self {
        // Private imports must not reuse the function identifier's source range:
        // rust-analyzer would treat them as definitions of that same source token.
        // Use the fn keyword's location while keeping ordinary call-site hygiene.
        let plumbing_span: Span = signature.fn_token.span;
        let mut argument_types: Vec<Type> = signature
            .inputs
            .iter()
            .filter_map(|input| match input {
                FnArg::Typed(argument) => Some((*argument.ty).clone()),
                _ => None,
            })
            .collect();
        let frame_type: Ident = format_ident!(
            "__IsaDispatchFrame_{}",
            signature.ident,
            span = plumbing_span
        );
        let argument_patterns = signature.inputs.iter().filter_map(|input| match input {
            FnArg::Typed(argument) => Some(&argument.pat),
            _ => None,
        });

        // The selected body reads the arguments once. ManuallyDrop keeps the
        // caller from dropping them a second time, including during unwinding.
        let unpack: Tokens = quote! {
            let (#(#argument_patterns,)*) = unsafe { core::ptr::read(&**__isa_arguments) };
        };

        // The frame adds an outer reference, so Rust's ordinary output lifetime
        // elision becomes ambiguous. Name input lifetimes before adding that layer.
        let mut lifetimes: FrameLifetimes = FrameLifetimes::default();

        for ty in &mut argument_types {
            lifetimes.visit_type_mut(ty);
        }

        let mut output: ReturnType = signature.output.clone();
        lifetimes.name_output(&mut output);

        let names: &[Lifetime] = &lifetimes.names;
        let generics: Tokens = if names.is_empty() {
            Tokens::new()
        } else {
            quote!(<#(#names),*>)
        };
        let binder: Tokens = if names.is_empty() {
            Tokens::new()
        } else {
            quote!(for<#(#names),*>)
        };
        let frame: Tokens = quote!(&mut #frame_type<(#(#argument_types,)*)>);
        let function_pointer: Tokens = quote!(unsafe fn(#frame) #output);

        Self {
            frame_type,
            frame,
            unpack,
            output,
            generics,
            binder,
            function_pointer,
        }
    }
}

struct RuntimeVariants {
    versions: Tokens,
    addresses: Tokens,
}

impl Expansion<'_> {
    pub(super) fn runtime_dispatch(&self) -> RuntimeDispatch {
        let Expansion {
            function,
            runtime,
            arguments,
            policy,
            dispatch_name,
            x86_64,
            dynamic_guard,
            emits_x86_64,
            has_vectors,
            has_riscv,
            implementation_attributes,
            dispatch_only,
            ..
        } = self;

        if !(*emits_x86_64 || *has_vectors || *has_riscv) {
            return RuntimeDispatch {
                frame_import: Tokens::new(),
                dispatch_function: Tokens::new(),
                selection: Tokens::new(),
            };
        }
        let signature: &Signature = &function.sig;
        let argument_frame: ArgumentFrame = ArgumentFrame::new(signature);
        let RuntimeVariants {
            versions,
            addresses,
        } = self.runtime_variants(&argument_frame);
        let ArgumentFrame {
            frame_type,
            frame,
            output,
            generics,
            binder,
            function_pointer,
            ..
        } = &argument_frame;
        let vector_dynamic = policy.emitted_vectors().map(VectorPolicy::dynamic_guard);
        let riscv_dynamic = policy.emitted_riscv().map(RiscvPolicy::dynamic_guard);
        let x86_dynamic: Option<Tokens> = dynamic_guard
            .as_ref()
            .map(|guard: &Tokens| quote!(all(#x86_64, #guard),));
        let dynamic_entry: Tokens = quote!(any(
            #x86_dynamic
            #(#vector_dynamic,)*
            #(#riscv_dynamic),*
        ));
        let dynamic_entry_cfg: Tokens = generated_cfg(&dynamic_entry);

        let mut select: Tokens = quote!(SELECTED.resolve(&[#addresses]));
        let startup: Option<Tokens> = cfg!(feature = "startup").then(|| {
            let call: Tokens = quote!(__isa_prepare());
            let registration: Tokens = register(&call);
            let preparation: Tokens = quote! {
                #[cold]
                fn __isa_prepare #generics () -> ::core::option::Option<*mut ()> {
                    #select
                }

                #registration
            };
            select = call;
            preparation
        });

        let dynamic_body: Tokens = quote! {
            #versions

            let mut __isa_arguments = #frame_type::new((#(#arguments,)*));
            static SELECTED: #runtime::__private::FunctionSlot =
                #runtime::__private::FunctionSlot::new(__isa_resolve as *mut ());
            #startup

            #[cold]
            unsafe fn __isa_resolve #generics (__isa_arguments: #frame) #output {
                let pointer: *mut () = #select
                    .expect("the target always has a baseline specialization");

                // SAFETY: The resolver only publishes a matching specialization.
                let selected: #function_pointer = unsafe { ::core::mem::transmute(pointer) };
                unsafe { selected(__isa_arguments) }
            }

            let pointer: *mut () = SELECTED.load();

            // SAFETY: The slot contains either the resolver or a matching specialization.
            let selected: #binder #function_pointer = unsafe { ::core::mem::transmute(pointer) };
            unsafe { selected(&mut __isa_arguments) }
        };

        let (dispatch_function, dispatch_body): (Tokens, Tokens) =
            if policy.has_explicit_x86_64_policy() {
                let mut dispatch_signature: Signature = signature.clone();
                dispatch_signature.ident = dispatch_name.clone();

                let dispatch_function: Tokens = quote! {
                    #implementation_attributes
                    #dispatch_only
                    #dynamic_entry_cfg
                    #[inline(always)]
                    #dispatch_signature { #dynamic_body }
                };

                let call: Tokens = quote!(unsafe { #dispatch_name(#(#arguments),*) });
                let call: Tokens = if matches!(signature.safety, Safety::Unsafe(_)) {
                    call
                } else {
                    quote!(#dispatch_name(#(#arguments),*))
                };

                (dispatch_function, call)
            } else {
                (Tokens::new(), dynamic_body)
            };

        let frame_import: Tokens = quote! {
            #dispatch_only
            #dynamic_entry_cfg
            use core::mem::ManuallyDrop as #frame_type;
        };
        let selection: Tokens = quote!(#dynamic_entry_cfg { #dispatch_body });

        RuntimeDispatch {
            frame_import,
            dispatch_function,
            selection,
        }
    }

    fn runtime_variants(&self, argument_frame: &ArgumentFrame) -> RuntimeVariants {
        let Expansion {
            runtime,
            arguments,
            policy,
            body_name,
            unranked_name,
            x86_64,
            extra_guard,
            aarch64_extra,
            has_vectors,
            limit,
            dynamic_limit,
            dynamic_extra,
            safety_lint,
            ..
        } = self;
        let ArgumentFrame {
            frame,
            unpack,
            output,
            generics,
            function_pointer,
            ..
        } = argument_frame;

        let vectors = policy.emitted_vectors();
        let vector_fallbacks = vectors.clone().map(VectorPolicy::scalar_guard);
        let vector_scalar: Tokens = quote!(any(#(#vector_fallbacks),*));
        let riscv_targets = policy.emitted_riscv();

        let mut versions: Tokens = Tokens::new();
        let mut addresses: Tokens = Tokens::new();

        if let Some(aarch64) = aarch64_extra {
            let active: Tokens = generated_cfg(&aarch64.aarch64_extra_dynamic_guard());
            let features: String = aarch64.aarch64_extra_features();
            let required = features.split(',');
            let context: u128 = aarch64.aarch64_extra_context();

            versions.extend(quote! {
                #active
                #[target_feature(enable = #features)]
                unsafe fn __isa_arm_extra #generics (__isa_arguments: #frame) #output {
                    #unpack
                    unsafe { #body_name::<#context>(#(#arguments),*) }
                }
            });
            addresses.extend(quote! {
                #active
                #runtime::__private::Variant::new(&[#(#required),*], (__isa_arm_extra as #function_pointer) as *mut ()),
            });
        }

        let extra_features: Option<String> = dynamic_extra.then(|| {
            let base: &str = X86_FEATURES[usize::from(*limit - 1)];
            let mut features: String = String::from(base);

            for feature in policy.extra_features() {
                features.push(',');
                features.push_str(feature);
            }
            features
        });

        let x86_variants = extra_features
            .as_deref()
            .map(|features: &str| (*limit, policy.extra_context(), true, features, None))
            .into_iter()
            .chain((1..=*dynamic_limit).rev().map(|level: u8| {
                (
                    level,
                    u128::from(level),
                    false,
                    X86_FEATURES[usize::from(level - 1)],
                    None,
                )
            }));

        let vector_variants = vectors.clone().flat_map(|vector: VectorPolicy| {
            vector.profiles().rev().map(move |(level, feature)| {
                (level, u128::from(level), false, feature, Some(vector))
            })
        });

        for (level, context, extra, features, vector) in x86_variants.chain(vector_variants) {
            let (name, active, features): (Ident, Tokens, &str) = if let Some(vector) = vector {
                (
                    format_ident!("__isa_{}", vector.suffix(level)),
                    vector.variant_guard(level),
                    vector.features(level),
                )
            } else if extra {
                (
                    format_ident!("__isa_extra"),
                    quote!(all(#x86_64, #extra_guard)),
                    features,
                )
            } else {
                (
                    format_ident!("__isa_level_{}", level),
                    x86_64.clone(),
                    features,
                )
            };

            let active: Tokens = generated_cfg(&active);
            versions.extend(quote! {
                #active
                #[target_feature(enable = #features)]
                unsafe fn #name #generics (__isa_arguments: #frame) #output {
                    #unpack

                    // SAFETY: the dispatcher selected a supported instruction set; the original
                    // function's unsafe obligations remain those of its caller.
                    unsafe { #body_name::<#context>(#(#arguments),*) }
                }
            });

            let required = features
                .split(',')
                .filter(|_: &&str| vector.is_some() || level != 1 || extra);
            addresses.extend(quote! {
                #active
                #runtime::__private::Variant::new(&[#(#required),*], (#name as #function_pointer) as *mut ()),
            });
        }

        if *has_vectors {
            let vector_scalar_cfg: Tokens = generated_cfg(&vector_scalar);
            versions.extend(quote! {
                #vector_scalar_cfg
                #safety_lint
                unsafe fn __isa_scalar #generics (__isa_arguments: #frame) #output {
                    #unpack
                    unsafe { #unranked_name::<#SCALAR_CONTEXT>(#(#arguments),*) }
                }
            });
            addresses.extend(quote! {
                #vector_scalar_cfg
                #runtime::__private::Variant::new(&[], (__isa_scalar as #function_pointer) as *mut ()),
            });
        }

        for riscv in riscv_targets
            .clone()
            .filter(|policy: &RiscvPolicy| policy.mask() != 0)
        {
            let dynamic: Tokens = generated_cfg(&riscv.dynamic_guard());
            let features: String = riscv.attribute_features();
            let required = riscv.features();
            let context: u128 = u128::from(riscv.mask());

            versions.extend(quote! {
                #dynamic
                #[target_feature(enable = #features)]
                unsafe fn __isa_riscv_extra #generics (__isa_arguments: #frame) #output {
                    #unpack
                    unsafe { #unranked_name::<#context>(#(#arguments),*) }
                }

                #dynamic
                unsafe fn __isa_riscv_base #generics (__isa_arguments: #frame) #output {
                    #unpack
                    unsafe { #unranked_name::<0>(#(#arguments),*) }
                }
            });
            addresses.extend(quote! {
                #dynamic
                #runtime::__private::Variant::new(&[#(#required),*], (__isa_riscv_extra as #function_pointer) as *mut ()),
                #dynamic
                #runtime::__private::Variant::new(&[], (__isa_riscv_base as #function_pointer) as *mut ()),
            });
        }

        RuntimeVariants {
            versions,
            addresses,
        }
    }
}
