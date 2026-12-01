//! Rewrite calls and preserve the authored evaluation of arguments.

use super::super::{
    Specialize,
    types::CallMethod, //
};
use crate::{
    bridge::name as bridge_name,
    expand::policy::{
        FeatureBundle, //
    },
    registry::{
        BundleSource,
        MethodResolution,
        ReceiverBorrow,
        ResolvedHelper, //
    },
    text::Text, //
};
use alloc::{
    boxed::Box,
    vec::Vec, //
};
use core::mem::take;
use proc_macro2::{
    Ident,
    Span,
    TokenStream as Tokens, //
};
use quote::quote;
use syn::{
    AngleBracketedGenericArguments,
    Attribute,
    Expr,
    ExprCall,
    ExprMethodCall,
    GenericArgument,
    Path,
    PathArguments,
    PathSegment,
    Result,
    Type,
    TypePath,
    parse_quote,
    punctuated::Punctuated,
    visit_mut::{
        visit_expr_call_mut,
        visit_expr_method_call_mut, //
    }, //
};

const SCOPED_RECEIVER: &str = "__isa_receiver";

pub(super) enum SpecializedMethod {
    Owned,
    Borrowed(ReceiverBorrow),
}

// The helper adds the ISA context after explicit lifetimes and before type/const
// arguments. Missing method arguments remain Rust inference placeholders.
pub(super) fn level_arguments(
    original: Option<AngleBracketedGenericArguments>,
    parameter_count: Option<usize>,
) -> AngleBracketedGenericArguments {
    let mut arguments: AngleBracketedGenericArguments =
        original.unwrap_or_else(|| AngleBracketedGenericArguments {
            colon2_token: None,
            lt_token: Default::default(),
            args: Punctuated::new(),
            gt_token: Default::default(),
        });
    let lifetimes: usize = arguments
        .args
        .iter()
        .take_while(|argument| matches!(argument, GenericArgument::Lifetime(_)))
        .count();
    let supplied: usize = arguments.args.len() - lifetimes;

    arguments.colon2_token.get_or_insert_with(Default::default);
    arguments
        .args
        .insert(lifetimes, parse_quote!({ __ISA_DISPATCH_PROOF }));

    for _ in supplied..parameter_count.unwrap_or(supplied) {
        arguments.args.push(parse_quote!(_));
    }

    arguments.args.pop_punct();
    arguments
}

fn take_angle_arguments(arguments: &mut PathArguments) -> Option<AngleBracketedGenericArguments> {
    match take(arguments) {
        PathArguments::AngleBracketed(arguments) => Some(arguments),
        _ => None,
    }
}

pub(super) fn scope_function_call(call: ExprCall) -> Expr {
    let callee: &Expr = &call.func;
    let attributes: &[Attribute] = &call.attrs;
    let arguments = &call.args;
    let function: Ident = Ident::new("__isa_function", Span::mixed_site());
    let bindings: Vec<Ident> = argument_bindings(call.args.len());

    // The safe closure gives the authored arguments the helper's expected types,
    // including the coercions and implicit reborrows of an ordinary call.
    parse_quote!(#(#attributes)* (match #callee {
        #function => (|#(#bindings),*| unsafe { #function(#(#bindings),*) })(#arguments),
    }))
}

fn argument_bindings(count: usize) -> Vec<Ident> {
    let mut spelling: Text = Text::new("");
    let span: Span = Span::mixed_site();

    (0..count)
        .map(|index: usize| {
            spelling.set(format_args!("__isa_argument_{index}"));
            Ident::new(spelling.as_str(), span)
        })
        .collect()
}

impl Specialize<'_> {
    pub(super) fn rewrite_method_call(
        &mut self,
        call: &mut ExprMethodCall,
    ) -> Option<SpecializedMethod> {
        // A conditional trait import can change method resolution on any receiver.
        if self.imports.has_conditional() {
            visit_expr_method_call_mut(self, call);
            return None;
        }

        // Infer from authored syntax before recursive rewriting changes names
        // and inserts safety/lifetime staging around nested calls.
        let owner: Option<Box<str>> = self.receiver_type(&call.receiver);
        visit_expr_method_call_mut(self, call);

        let owner: Box<str> = owner?;
        let spelling: Text = Text::new(&call.method);
        let name: &str = spelling.as_str();

        let target: CallMethod<'_> = self.call_method(&owner, name)?;
        let declaration: MethodResolution<'_> = target.declaration?;

        if !declaration.authored_safe {
            return None;
        }

        let receiver: SpecializedMethod = match declaration.receiver_borrow {
            Some(ReceiverBorrow::Mutable) if !call.args.is_empty() => {
                // Explicitly borrowing this receiver before its arguments would
                // break two-phase calls such as value.update(value.len()).
                return None;
            }
            Some(borrow) => SpecializedMethod::Borrowed(borrow),
            None if declaration.receiver_owned => SpecializedMethod::Owned,
            None => return None,
        };

        let (bundle, source): (Option<FeatureBundle>, Option<BundleSource>) =
            declaration.bundle_source(&owner, self.registry.has_bundles());
        let parameter_count: Option<usize> = target.parameter_count;

        call.method = bridge_name(&call.method);
        call.turbofish = Some(level_arguments(call.turbofish.take(), parameter_count));
        self.record_requirements(bundle, source);

        Some(receiver)
    }

    // A path in call position can name an associated function or a free function.
    // Resolve the associated form first and look up local and module helpers afterwards.
    pub(super) fn rewrite_function_call(&mut self, call: &mut ExprCall) -> bool {
        visit_expr_call_mut(self, call);

        if let Expr::Path(expr) = &mut *call.func {
            if self.imports.may_shadow(&expr.path) {
                return false;
            }

            if expr.path.segments.len() > 1 && !self.imports.has_conditional() {
                let mut owner_path = expr.path.clone();
                owner_path.segments.pop();
                owner_path.segments.pop_punct();

                if let Some(owner) = self.owner_type(&owner_path) {
                    if let Some(segment) = expr.path.segments.last_mut() {
                        let spelling: Text = Text::new(&segment.ident);
                        let method: &str = spelling.as_str();

                        if let Some(target) = self.call_method(&owner, method) {
                            if method == "from"
                                && self.registry.has_standard_from_target(
                                    &Type::Path(TypePath {
                                        attrs: Vec::new(),
                                        qself: None,
                                        path: owner_path,
                                    }),
                                    Some(&self.imports),
                                )
                            {
                                // Rust resolves From overloads from the source type.
                                return false;
                            }

                            let Some(declaration) = target.declaration else {
                                return false;
                            };
                            if !declaration.authored_safe {
                                return false;
                            }

                            let (bundle, source): (Option<FeatureBundle>, Option<BundleSource>) =
                                if expr.qself.is_none() {
                                    declaration.bundle_source(&owner, self.registry.has_bundles())
                                } else {
                                    (None, None)
                                };

                            segment.ident = bridge_name(&segment.ident);
                            let original: Option<AngleBracketedGenericArguments> =
                                take_angle_arguments(&mut segment.arguments);
                            segment.arguments = PathArguments::AngleBracketed(level_arguments(
                                original,
                                target.parameter_count,
                            ));
                            self.record_requirements(bundle, source);

                            return true;
                        }
                    }
                }
            }

            let local: Option<(&Ident, Option<FeatureBundle>)> =
                expr.path.get_ident().and_then(|name: &Ident| {
                    let spelling: Text = Text::new(name);
                    if self.shadows.contains(spelling.as_str()) {
                        return None;
                    }

                    let bundle: Option<FeatureBundle> =
                        *self.local_helpers.get(spelling.as_str())?;
                    Some((name, bundle))
                });

            let resolved: Result<Option<ResolvedHelper>> = if let Some((name, bundle)) = local {
                let name: Ident = bridge_name(name);
                Ok(Some((Path::from(name), bundle, None)))
            } else {
                self.registry
                    .helper_with_source(&expr.path, Some(&self.imports), &self.shadows)
            };

            match resolved {
                Ok(Some((mut path, bundle, source))) => {
                    let original: Option<&mut PathSegment> = expr.path.segments.last_mut();
                    let helper: Option<&mut PathSegment> = path.segments.last_mut();
                    let (Some(original), Some(helper)) = (original, helper) else {
                        return false;
                    };

                    // Resolving aliases builds a new path from text. Retain the
                    // source call's identifier span so IDE navigation can map it
                    // into the generated helper call instead of losing the token.
                    helper.ident.set_span(original.ident.span());

                    let arguments: Option<AngleBracketedGenericArguments> =
                        take_angle_arguments(&mut original.arguments);
                    helper.arguments =
                        PathArguments::AngleBracketed(level_arguments(arguments, None));
                    expr.path = path;
                    self.record_requirements(bundle, source);

                    return true;
                }
                Ok(None) => {}
                Err(error) => match &mut self.errors {
                    Some(errors) => errors.combine(error),
                    None => self.errors = Some(error),
                },
            }
        }

        false
    }
}

pub(super) fn scope_method_call(call: ExprMethodCall, receiver: SpecializedMethod) -> Expr {
    let binding: Ident = Ident::new(SCOPED_RECEIVER, Span::mixed_site());
    let attributes: &[Attribute] = &call.attrs;
    let authored: &Expr = &call.receiver;
    let method: &Ident = &call.method;
    let generics: Option<&AngleBracketedGenericArguments> = call.turbofish.as_ref();
    let arguments = &call.args;
    let bindings: Vec<Ident> = argument_bindings(call.args.len());

    let receiver: Tokens = match receiver {
        SpecializedMethod::Owned => quote!(#authored),
        SpecializedMethod::Borrowed(ReceiverBorrow::Shared) => quote!(&(#authored)),
        SpecializedMethod::Borrowed(ReceiverBorrow::Mutable) => quote!(&mut (#authored)),
    };

    // As with free calls, authored evaluation happens outside generated unsafe.
    // Match scrutinee temporaries also survive the method invocation in the arm.
    if call.args.is_empty() {
        return parse_quote!(#(#attributes)* (match #receiver {
            #binding => unsafe { #binding.#method #generics() },
        }));
    }

    parse_quote!(#(#attributes)* (match #receiver {
        #binding => (move |#(#bindings),*| {
            // Move the receiver out of the capture so a returned reference can borrow it.
            let #binding = #binding;
            unsafe { #binding.#method #generics(#(#bindings),*) }
        })(#arguments),
    }))
}
