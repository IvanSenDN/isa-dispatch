//! Expansion of marked trait declarations and required methods.

use alloc::{
    boxed::Box,
    vec::Vec, //
};
use core::mem::take;
use proc_macro2::TokenStream;
use quote::{
    ToTokens,
    format_ident,
    quote, //
};
use syn::{
    Attribute,
    Block,
    Error,
    FnArg,
    GenericParam,
    Ident,
    ItemFn,
    ItemTrait,
    Pat,
    Path,
    Result,
    Safety,
    Signature,
    Stmt,
    TraitItem,
    TraitItemFn,
    Type,
    Visibility,
    parse_quote, //
};

use crate::{
    bridge::name as bridge_name,
    registry::{
        DependencyInputs,
        Registry, //
    },
    specialize::specialize_body_in_scope, //
};

use super::{
    helper_attribute,
    method::{
        MethodEntries,
        MethodScope,
        VersionOutput,
        expand_method,
        generic_arguments, //
    },
    policy::DispatchPolicy,
    targets::specialization_cfg, //
};

// A default method can supply its own specialized bodies. A required method
// gets a bridge declaration that an implementation can override.
pub(super) fn declaration(
    mut declaration: ItemTrait,
    runtime: Path,
    policy: &DispatchPolicy,
    ranked: bool,
) -> Result<TokenStream> {
    let name: &Ident = &declaration.ident;
    let owner: Type = parse_quote!(#name);
    let (_, arguments, _) = declaration.generics.split_for_impl();
    let trait_path: Path = parse_quote!(#name #arguments);

    let items: Vec<TraitItem> = take(&mut declaration.items);
    declaration.items = Vec::with_capacity(items.len());
    let mut inputs: DependencyInputs = DependencyInputs::default();

    for item in items {
        let TraitItem::Fn(mut method) = item else {
            declaration.items.push(item);
            continue;
        };

        let Some(body) = method.default.take() else {
            method
                .attrs
                .retain(|attribute| !attribute.path().is_ident("inline"));

            let source: ItemFn = declaration_source(&method.sig);
            let registry: Registry = Registry::load(&source)?;
            inputs.track(&registry);
            registry.strip_isa_attributes(&mut method.attrs);
            let helper: TraitItem =
                helper_declaration(&method, Some(&trait_path), policy.emission_target())?;

            declaration.items.push(TraitItem::Fn(method));
            declaration.items.push(helper);
            continue;
        };

        let mut function: ItemFn = ItemFn {
            attrs: method.attrs,
            vis: Visibility::Inherited,
            modifiers: method.modifiers,
            sig: method.sig,
            block: Box::new(body),
        };

        let (body, method_policy, method_ranked): (Box<Block>, DispatchPolicy, bool) =
            specialize_body_in_scope(
                &mut function,
                Some(&owner),
                &declaration.generics,
                &mut inputs,
                policy,
            )?;

        let mut helpers: TokenStream = TokenStream::new();
        let MethodEntries { bridge, wrapper } = expand_method(
            function,
            &runtime,
            Some(body),
            VersionOutput::Tokens(&mut helpers),
            &method_policy,
            MethodScope::TraitDefault {
                path: &trait_path,
                generics: &declaration.generics,
            },
            ranked || method_ranked,
        )?;

        bridge.to_tokens(&mut helpers);
        helpers.extend(wrapper);
        declaration.items.push(TraitItem::Verbatim(helpers));
    }

    let inputs: TokenStream = inputs.emit(&declaration.attrs)?;

    Ok(quote!(#declaration #inputs))
}

pub(super) fn required(
    mut method: TraitItemFn,
    emission_target: Option<&str>,
) -> Result<TokenStream> {
    if method.default.is_some() {
        return Err(Error::new_spanned(
            &method.sig,
            "Expected a required trait method",
        ));
    }

    method
        .attrs
        .retain(|attribute| !attribute.path().is_ident("inline"));

    let source: ItemFn = declaration_source(&method.sig);
    let registry: Registry = Registry::load(&source)?;
    registry.strip_isa_attributes(&mut method.attrs);
    let dependencies: Vec<Stmt> = registry.dependency_statements()?;

    let mut helper: TraitItem = helper_declaration(&method, None, emission_target)?;

    if let TraitItem::Fn(helper) = &mut helper {
        if let Some(body) = &mut helper.default {
            body.stmts.splice(0..0, dependencies);
        }
    }

    Ok(quote!(#method #helper))
}

fn declaration_source(signature: &Signature) -> ItemFn {
    ItemFn {
        attrs: Vec::new(),
        vis: Visibility::Inherited,
        modifiers: Default::default(),
        sig: signature.clone(),
        block: Box::new(Block {
            brace_token: Default::default(),
            stmts: Vec::new(),
        }),
    }
}

fn helper_declaration(
    method: &TraitItemFn,
    trait_path: Option<&Path>,
    emission_target: Option<&str>,
) -> Result<TraitItem> {
    let mut helper: TraitItemFn = method.clone();
    let name: &Ident = &method.sig.ident;
    helper.sig.ident = bridge_name(name);
    helper.sig.safety = parse_quote!(unsafe);
    helper.sig.constness = None;

    let lifetime_count: usize = helper
        .sig
        .generics
        .params
        .iter()
        .take_while(|parameter: &&GenericParam| matches!(parameter, GenericParam::Lifetime(_)))
        .count();
    let specialized: TokenStream = specialization_cfg(emission_target);
    helper.sig.generics.params.insert(
        lifetime_count,
        parse_quote!(
            #[cfg(#specialized)]
            const __ISA_DISPATCH_PROOF: u128
        ),
    );
    helper.sig.generics.lt_token = Some(Default::default());
    helper.sig.generics.gt_token = Some(Default::default());

    // A forwarding default preserves ordinary impls; Sized also excludes this
    // const-generic helper from an otherwise object-safe trait's vtable.
    helper
        .sig
        .generics
        .make_where_clause()
        .predicates
        .push(parse_quote!(Self: Sized));

    helper.attrs = method
        .attrs
        .iter()
        .filter(|attribute: &&Attribute| !attribute.path().is_ident("doc"))
        .filter_map(helper_attribute)
        .map(|attribute| attribute.into_owned())
        .collect();
    helper.attrs.push(parse_quote!(#[doc(hidden)]));
    helper.attrs.push(parse_quote!(#[inline(always)]));

    let mut names: Vec<Ident> = helper
        .sig
        .inputs
        .iter()
        .filter_map(|argument: &FnArg| match argument {
            FnArg::Typed(argument) => match &*argument.pat {
                Pat::Ident(pattern) => Some(pattern.ident.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let mut arguments: Vec<TokenStream> = Vec::with_capacity(helper.sig.inputs.len());

    for (index, argument) in helper.sig.inputs.iter_mut().enumerate() {
        match argument {
            FnArg::Receiver(_) => arguments.push(quote!(self)),
            FnArg::Typed(argument) => {
                if matches!(&*argument.pat, Pat::Wild(_)) {
                    let mut name: Ident = format_ident!("__isa_argument_{}", index);
                    while names.contains(&name) {
                        name = format_ident!("{}_extra", name);
                    }

                    argument.pat = Box::new(parse_quote!(#name));
                    names.push(name);
                }

                let Pat::Ident(pattern) = &*argument.pat else {
                    return Err(Error::new_spanned(
                        argument,
                        "Use named arguments or _ for required dispatch methods",
                    ));
                };

                let name: &Ident = &pattern.ident;
                arguments.push(quote!(#name));
            }
        }
    }

    let mut parameters = generic_arguments(&method.sig.generics).peekable();
    let target: TokenStream = match trait_path {
        Some(trait_path) => quote!(<Self as #trait_path>::#name),
        None => quote!(Self::#name),
    };

    let call: TokenStream = if parameters.peek().is_none() {
        quote!(#target(#(#arguments),*))
    } else {
        quote!(#target::<#(#parameters),*>(#(#arguments),*))
    };

    helper.default = Some(if matches!(method.sig.safety, Safety::Unsafe(_)) {
        parse_quote!({ unsafe { #call } })
    } else {
        parse_quote!({ #call })
    });
    helper.semi_token = None;

    Ok(TraitItem::Fn(helper))
}

#[cfg(test)]
mod tests {
    use super::helper_declaration;
    use alloc::string::String;
    use quote::quote;
    use syn::{
        TraitItem,
        TraitItemFn,
        parse_quote, //
    };

    #[test]
    fn required_helpers_preserve_method_types_consts_lifetimes_and_where() {
        let method: TraitItemFn = parse_quote! {
            fn convert<'a, T: Copy, const N: usize>(&'a self, input: &'a [T; N]) -> &'a [T; N]
            where Self: 'a;
        };

        let helper: TraitItem =
            helper_declaration(&method, Some(&parse_quote!(Original)), None).unwrap();
        let rendered: String = quote!(#helper).to_string();

        assert!(
            rendered.contains("< 'a , # [cfg (")
                && rendered
                    .contains("const __ISA_DISPATCH_PROOF : u128 , T : Copy , const N : usize >")
        );
        assert!(rendered.contains("< Self as Original > :: convert :: < T , N >"));
        assert!(rendered.contains("where Self : 'a , Self : Sized"));
    }
}
