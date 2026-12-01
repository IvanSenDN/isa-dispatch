//! Emit the local helper trait used by a marked trait impl.

use super::super::{
    method::{
        MethodEntries,
        MethodScope,
        VersionOutput,
        expand_method,
        generic_arguments,
        private_method_names, //
    },
    policy::DispatchPolicy,
    targets::specialization_cfg, //
};
use crate::{
    bridge::private_entry,
    registry::DependencyInputs,
    specialize::specialize_body_in_scope,
    text::Text, //
};
use alloc::{
    boxed::Box,
    collections::BTreeSet,
    string::String,
    vec::Vec, //
};
use proc_macro2::TokenStream;
use quote::ToTokens;
use quote::quote;
use syn::{
    Attribute,
    Block,
    Error,
    ExprPath,
    FnArg,
    Generics,
    Ident,
    ImplItem,
    ImplItemFn,
    ItemFn,
    ItemImpl,
    Meta,
    Pat,
    Path,
    PathSegment,
    Result,
    Signature,
    Token,
    Type,
    Visibility,
    parse_quote,
    parse2,
    punctuated::Punctuated,
    visit_mut::{
        VisitMut,
        visit_expr_path_mut,
        visit_type_mut, //
    }, //
};

use super::{
    impl_function,
    take_function, //
};

// Use a local helper trait to hold the ISA-specific methods. Each marked trait
// impl gets its own helper names, even when another trait impl for the same
// type uses the same method names.
pub(super) fn marked_implementation(
    mut implementation: ItemImpl,
    runtime: Path,
    policy: &DispatchPolicy,
    ranked: bool,
) -> Result<TokenStream> {
    let owner: Type = (*implementation.self_ty).clone();
    let original_trait: Path = implementation
        .trait_
        .as_ref()
        .map(|(path, _)| path.clone())
        .expect("marked implementation has a trait");

    let generics: Generics = implementation.generics.clone();
    let (_, arguments, _) = generics.split_for_impl();
    let helper_trait: Path = parse_quote!(__IsaImplementation #arguments);

    let names: BTreeSet<String> = implementation
        .items
        .iter()
        .filter_map(|item: &ImplItem| {
            if let ImplItem::Fn(method) = item {
                Some(&method.sig.ident)
            } else {
                None
            }
        })
        .flat_map(|name: &Ident| private_method_names(name, policy.emission_target()))
        .map(|name: Ident| name.to_string())
        .collect();

    let mut calls: HelperCalls<'_> = HelperCalls {
        helper_trait: &helper_trait,
        names,
    };

    let mut declarations: TokenStream = TokenStream::new();
    let mut helpers: TokenStream = TokenStream::new();
    let mut overrides: Vec<ImplItem> = Vec::new();
    let mut inputs: DependencyInputs = DependencyInputs::default();
    let mut generated: Vec<ItemFn> = Vec::new();

    for item in &mut implementation.items {
        let Some(mut function) = take_function(item) else {
            continue;
        };

        function.vis = Visibility::Inherited;

        let (body, method_policy, method_ranked): (Box<Block>, DispatchPolicy, bool) =
            specialize_body_in_scope(
                &mut function,
                Some(&owner),
                &implementation.generics,
                &mut inputs,
                policy,
            )?;

        let MethodEntries { bridge, wrapper } = expand_method(
            function,
            &runtime,
            Some(body),
            VersionOutput::Ast(&mut generated),
            &method_policy,
            MethodScope::TraitImpl(&original_trait),
            ranked || method_ranked,
        )?;

        calls.names.extend(
            generated
                .iter()
                .map(|helper: &ItemFn| helper.sig.ident.to_string()),
        );

        for mut helper in generated.drain(..).map(impl_function) {
            AssociatedTypes(&original_trait).visit_impl_item_fn_mut(&mut helper);
            emit_private_helper(helper, &mut calls, &mut declarations, &mut helpers);
        }

        let mut bridge: ImplItemFn = impl_function(bridge.into_ast()?);
        AssociatedTypes(&original_trait).visit_impl_item_fn_mut(&mut bridge);
        overrides.push(helper_override(
            &bridge,
            &owner,
            Some(&helper_trait),
            policy.emission_target(),
        )?);

        // Authored method chains resolve the public trait bridge.
        // The private body entry must not be a competing candidate.
        bridge.sig.ident = private_entry(&bridge.sig.ident);
        emit_private_helper(bridge, &mut calls, &mut declarations, &mut helpers);

        // HelperCalls rewrites the wrapper's calls to the private trait.
        let mut wrapper: ImplItemFn = parse2(wrapper)?;
        calls.visit_impl_item_fn_mut(&mut wrapper);
        *item = ImplItem::Verbatim(wrapper.into_token_stream());
    }

    calls.visit_item_impl_mut(&mut implementation);
    implementation.items.extend(overrides);

    let attributes = implementation
        .attrs
        .iter()
        .filter(|attribute: &&Attribute| {
            attribute.path().is_ident("cfg") || attribute.path().is_ident("cfg_attr")
        });
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();

    let inputs: TokenStream = inputs.emit(&implementation.attrs)?;

    Ok(quote! {
        #(#attributes)*
        const _: () = {
            trait __IsaImplementation #impl_generics: #original_trait #where_clause {
                #declarations
            }

            impl #impl_generics __IsaImplementation #type_generics for #owner #where_clause {
                #helpers
            }

            #implementation
            #inputs
        };
    })
}

pub(super) fn emit_private_helper(
    mut helper: ImplItemFn,
    calls: &mut HelperCalls<'_>,
    declarations: &mut TokenStream,
    implementations: &mut TokenStream,
) {
    calls.visit_impl_item_fn_mut(&mut helper);

    let attributes = helper.attrs.iter().filter_map(|attribute: &Attribute| {
        let meta: TokenStream = declaration_cfg(&attribute.meta)?;
        Some(quote!(#[#meta]))
    });
    let signature: &Signature = &helper.sig;

    declarations.extend(quote!(#(#attributes)* #signature;));
    helper.to_tokens(implementations);
}

// Required trait methods need to track their impl's presence; codegen
// attributes such as target_feature belong only on the definition.
fn declaration_cfg(meta: &Meta) -> Option<TokenStream> {
    if meta.path().is_ident("cfg") {
        return Some(quote!(#meta));
    }

    let Meta::List(list) = meta else { return None };

    if !list.path.is_ident("cfg_attr") {
        return None;
    }

    let arguments: Punctuated<Meta, Token![,]> = list
        .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        .ok()?;
    let mut arguments = arguments.iter();
    let condition: &Meta = arguments.next()?;

    let mut attributes = arguments.filter_map(declaration_cfg).peekable();
    attributes.peek()?;

    Some(quote!(cfg_attr(#condition, #(#attributes),*)))
}

pub(super) fn helper_override(
    helper: &ImplItemFn,
    owner: &Type,
    helper_trait: Option<&Path>,
    emission_target: Option<&str>,
) -> Result<ImplItem> {
    let name: &Ident = &helper.sig.ident;
    let parameters = generic_arguments(&helper.sig.generics);

    let mut arguments: Vec<TokenStream> = Vec::with_capacity(helper.sig.inputs.len());

    for argument in &helper.sig.inputs {
        match argument {
            FnArg::Receiver(_) => arguments.push(quote!(self)),
            FnArg::Typed(argument) => {
                let Pat::Ident(pattern) = &*argument.pat else {
                    return Err(Error::new_spanned(
                        argument,
                        "Use named arguments for dispatch",
                    ));
                };

                let name: &Ident = &pattern.ident;
                arguments.push(quote!(#name));
            }
        }
    }

    // Explicitly name the implementing type: Self alone can resolve back to
    // the trait helper rather than its compatible inherent entry.
    let entry: Ident = private_entry(name);
    let target: TokenStream = match helper_trait {
        Some(helper_trait) => quote!(<#owner as #helper_trait>::#entry),
        None => quote!(<#owner>::#name),
    };

    let mut scalar_parameters = parameters
        .clone()
        .filter(|name: &&Ident| *name != "__ISA_DISPATCH_PROOF")
        .peekable();

    let scalar_call: TokenStream = if scalar_parameters.peek().is_none() {
        quote!(#target(#(#arguments),*))
    } else {
        quote!(#target::<#(#scalar_parameters),*>(#(#arguments),*))
    };

    let specialized: TokenStream = specialization_cfg(emission_target);
    let body: Block = parse_quote!({
        #[cfg(#specialized)]
        { unsafe { #target::<#(#parameters),*>(#(#arguments),*) } }
        #[cfg(not(#specialized))]
        { unsafe { #scalar_call } }
    });

    Ok(ImplItem::Fn(ImplItemFn {
        attrs: helper.attrs.clone(),
        vis: Visibility::Inherited,
        modifiers: helper.modifiers.clone(),
        sig: helper.sig.clone(),
        block: body,
    }))
}

pub(super) struct AssociatedTypes<'a>(pub(super) &'a Path);

impl VisitMut for AssociatedTypes<'_> {
    fn visit_type_mut(&mut self, ty: &mut Type) {
        visit_type_mut(self, ty);

        if let Type::Path(path) = ty {
            if path.qself.is_none()
                && path.path.segments.len() > 1
                && path
                    .path
                    .segments
                    .first()
                    .is_some_and(|segment| segment.ident == "Self")
            {
                let trait_path: &Path = self.0;
                let mut suffix: Path = path.path.clone();
                suffix.segments = suffix.segments.into_iter().skip(1).collect();
                *ty = parse_quote!(<Self as #trait_path>::#suffix);
            }
        }
    }
}

// All generated names are scoped to an anonymous constant for one authored impl.
// UFCS keeps similarly named original/default trait helpers unambiguous.
pub(super) struct HelperCalls<'a> {
    pub(super) helper_trait: &'a Path,
    pub(super) names: BTreeSet<String>,
}

impl VisitMut for HelperCalls<'_> {
    fn visit_expr_path_mut(&mut self, expression: &mut ExprPath) {
        visit_expr_path_mut(self, expression);

        if expression.qself.is_none()
            && expression.path.segments.len() == 2
            && expression.path.segments[0].ident == "Self"
            && self
                .names
                .contains(Text::new(&expression.path.segments[1].ident).as_str())
        {
            let helper_trait: &Path = self.helper_trait;
            let method: &PathSegment = &expression.path.segments[1];
            *expression = parse_quote!(<Self as #helper_trait>::#method);
        }
    }
}
