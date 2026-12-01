//! Classifies annotated items and dispatches to their generators.

use alloc::{
    borrow::Cow,
    boxed::Box, //
};
use proc_macro2::TokenStream as Tokens;
use quote::{
    ToTokens,
    quote, //
};
use syn::{
    Attribute,
    Block,
    Error,
    FnArg,
    Item,
    ItemFn,
    Meta,
    MetaList,
    Path,
    Result,
    ReturnType,
    Token,
    TraitItemFn,
    Type,
    parse2,
    punctuated::Punctuated, //
};

mod automatic;
mod build_return;
mod call_frame;
mod feature_conditions;
mod function;
mod icf;
mod implementation;
mod method;
pub(crate) mod policy;
mod startup;
mod targets;
mod trait_decl;

use crate::{
    registry::Registry,
    specialize::specialize_body, //
};
use policy::{
    DispatchPolicy,
    FeatureBundle,
    track_settings, //
};

fn helper_attribute(attribute: &Attribute) -> Option<Cow<'_, Attribute>> {
    match helper_meta(&attribute.meta)? {
        Cow::Borrowed(_) => Some(Cow::Borrowed(attribute)),
        Cow::Owned(meta) => {
            let mut filtered: Attribute = attribute.clone();
            filtered.meta = meta;
            Some(Cow::Owned(filtered))
        }
    }
}

// Keep inlining and export attributes on the authored entry point. Filter
// them inside cfg_attr too, while preserving the condition and other attributes.
fn helper_meta(meta: &Meta) -> Option<Cow<'_, Meta>> {
    if meta.path().is_ident("inline") || is_export_attribute(meta) {
        return None;
    }

    if let Meta::List(list) = meta {
        if list.path.is_ident("cfg_attr") {
            let Ok(arguments) =
                list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            else {
                return Some(Cow::Borrowed(meta));
            };

            let mut filtered: Punctuated<Meta, Token![,]> = Punctuated::new();
            let mut changed: bool = false;

            for (index, argument) in arguments.into_iter().enumerate() {
                if index == 0 {
                    filtered.push(argument);
                    continue;
                }

                match helper_meta(&argument) {
                    Some(Cow::Borrowed(_)) => filtered.push(argument),
                    Some(Cow::Owned(replacement)) => {
                        changed = true;
                        filtered.push(replacement);
                    }
                    None => changed = true,
                }
            }

            if changed {
                if filtered.len() == 1 {
                    return None;
                }

                let mut list: MetaList = list.clone();
                list.tokens = filtered.into_token_stream();
                return Some(Cow::Owned(Meta::List(list)));
            }
        }
    }

    Some(Cow::Borrowed(meta))
}

fn is_export_attribute(meta: &Meta) -> bool {
    let path: &Path = meta.path();
    path.is_ident("no_mangle")
        || path.is_ident("export_name")
        || path.is_ident("link_section")
        || matches!(meta, Meta::List(list) if path.is_ident("unsafe")
            && list.parse_args::<Meta>().is_ok_and(|nested: Meta| is_export_attribute(&nested)))
}

pub(crate) fn expand(
    item: Tokens,
    runtime: Path,
    options: Tokens,
    target_arch: Option<&'static str>,
) -> Result<Tokens> {
    let ranked: bool = !options.is_empty();
    let policy: DispatchPolicy =
        DispatchPolicy::parse(options, DispatchPolicy::build()?)?.with_emission_target(target_arch);

    expand_item(item, runtime, &policy, ranked)
}

// A required trait method ends in a semicolon, so parse it separately
// before choosing the generator for functions, traits, or impl blocks.
fn expand_item(
    item: Tokens,
    runtime: Path,
    policy: &DispatchPolicy,
    ranked: bool,
) -> Result<Tokens> {
    let parsed: Result<Item> = parse2(item.clone());

    if matches!(parsed, Ok(Item::Verbatim(_)) | Err(_)) {
        if let Ok(method) = parse2::<TraitItemFn>(item) {
            if method.default.is_none() {
                return trait_decl::required(method, policy.emission_target());
            }
        }
    }

    let mut function: ItemFn = match parsed? {
        Item::Impl(implementation) => {
            let settings: Tokens = track_settings(&runtime, &implementation.attrs);
            let expanded: Tokens = implementation::expand(implementation, runtime, policy, ranked)?;
            return Ok(quote!(#expanded #settings));
        }
        Item::Trait(declaration) => {
            let settings: Tokens = track_settings(&runtime, &declaration.attrs);
            let expanded: Tokens = trait_decl::declaration(declaration, runtime, policy, ranked)?;
            return Ok(quote!(#expanded #settings));
        }
        Item::Fn(function) => function,
        other => {
            return Err(Error::new_spanned(
                other,
                "#[isa] supports functions, traits and impl blocks",
            ));
        }
    };

    let has_method_signature: bool = function
        .sig
        .inputs
        .iter()
        .any(|input| matches!(input, FnArg::Receiver(_)))
        || matches!(&function.sig.output, ReturnType::Type(_, ty) if matches!(&**ty, Type::Path(path) if path.path.is_ident("Self")));

    let registry: Registry = Registry::load(&function)?;
    let is_method: bool = has_method_signature || registry.method_owner(&function)?.is_some();
    let settings: Tokens = track_settings(&runtime, &function.attrs);

    if !is_method {
        if let Some(expanded) = automatic::expand(&function, &runtime, policy, ranked, &registry) {
            let inputs: Tokens = registry.dependency_item(&function.attrs)?;
            return Ok(quote!(#expanded #settings #inputs));
        }
    }

    function.block.stmts.insert(0, parse2(settings)?);

    if is_method {
        let (body, bundle): (Box<Block>, Option<FeatureBundle>) =
            specialize_body(&function, registry)?;
        return method::expand(function, runtime, Some(body), &policy.lift(bundle), ranked);
    }

    let inputs: Tokens = registry.dependency_item(&function.attrs)?;
    let expanded: Tokens = function::expand(function, runtime, registry, policy)?;

    Ok(quote!(#expanded #inputs))
}

#[cfg(test)]
mod tests {
    use super::{
        Tokens,
        expand,
        helper_attribute, //
    };
    use alloc::borrow::Cow;
    use quote::quote;
    use syn::{
        Attribute,
        parse_quote, //
    };

    #[test]
    fn attribute_rejects_structures() {
        let item: Tokens = quote!(
            struct Bytes([u8; 16]);
        );

        assert!(expand(item, parse_quote!(::isa_dispatch), quote!(), None).is_err());
    }

    #[test]
    fn helper_attributes_remove_exports_and_inline_without_removing_cfg() {
        let direct: Attribute = parse_quote!(#[unsafe(export_name = "entry")]);
        assert!(helper_attribute(&direct).is_none());

        let conditional: Attribute = parse_quote!(#[cfg_attr(
            unix,
            unsafe(no_mangle),
            inline(never),
            cfg_attr(test, unsafe(link_section = ".text.entry"), cold),
            cfg(feature = "enabled")
        )]);
        let helper: Cow<'_, Attribute> = helper_attribute(&conditional).unwrap();
        let expected: Attribute =
            parse_quote!(#[cfg_attr(unix, cfg_attr(test, cold), cfg(feature = "enabled"))]);

        assert_eq!(quote!(#helper).to_string(), quote!(#expected).to_string());
    }
}
