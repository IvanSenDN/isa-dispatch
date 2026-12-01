//! Identify ISA attributes through the source module's imports and dependencies.

use alloc::{
    boxed::Box,
    vec::Vec, //
};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Attribute,
    Meta,
    Path as SyntaxPath,
    Token,
    punctuated::Punctuated, //
};

use crate::expand::policy::{
    DispatchPolicy,
    FeatureBundle, //
};

use super::{
    super::{
        BlockImports,
        Module,
        Names,
        Registry,
        RegistryData,
        methods::path_names, //
    }, //
    RegistryBuilder,
    packages::RUNTIME_KEY,
};

impl Registry {
    pub(crate) fn isa_options(&self, attributes: &[Attribute]) -> Option<TokenStream> {
        self.isa_option_tokens(&self.context, attributes, None)
            .cloned()
    }

    pub(crate) fn isa_options_in_scope(
        &self,
        attributes: &[Attribute],
        imports: &BlockImports,
    ) -> Option<TokenStream> {
        self.isa_option_tokens(&self.context, attributes, Some(imports))
            .cloned()
    }
}

impl RegistryBuilder {
    pub(super) fn is_dispatch(&self, module: &Names, attrs: &[Attribute]) -> bool {
        !conditional(attrs)
            && attrs
                .iter()
                .any(|attribute: &Attribute| self.data.is_isa_path(module, attribute.path(), None))
    }

    pub(super) fn dispatch_metadata(
        &self,
        module: &Names,
        attributes: &[Attribute],
        inherited: Option<&[Attribute]>,
    ) -> (Option<FeatureBundle>, bool) {
        let options: Option<&TokenStream> = self.data.isa_option_tokens(module, attributes, None);
        let inherited: Option<&TokenStream> = inherited.and_then(|attributes: &[Attribute]| {
            self.data.isa_option_tokens(module, attributes, None)
        });

        (
            DispatchPolicy::declared_bundle_inheriting(options, inherited),
            options.is_none() && inherited.is_none(),
        )
    }
}

impl RegistryData {
    fn isa_option_tokens<'a>(
        &self,
        module: &Names,
        attributes: &'a [Attribute],
        imports: Option<&BlockImports>,
    ) -> Option<&'a TokenStream> {
        attributes.iter().find_map(|attribute: &Attribute| {
            let Meta::List(list) = &attribute.meta else {
                return None;
            };
            (!list.tokens.is_empty() && self.is_isa_path(module, &list.path, imports))
                .then_some(&list.tokens)
        })
    }

    fn is_isa_path(
        &self,
        module: &Names,
        path: &SyntaxPath,
        imports: Option<&BlockImports>,
    ) -> bool {
        if imports.is_some_and(|imports: &BlockImports| imports.may_shadow(path)) {
            return false;
        }

        let names: Names = path_names(path);
        let Some(scope) = self.modules.get(module) else {
            return false;
        };

        let path: &[Box<str>] = if let [name] = names.as_ref() {
            let binding: Option<&Names> = imports
                .and_then(BlockImports::scope)
                .and_then(|local: &Module| local.imports.get(name))
                .or_else(|| scope.imports.get(name));

            match binding {
                Some(path) => path,
                None => return cfg!(test) && name.as_ref() == "isa",
            }
        } else {
            &names
        };

        let path: &[Box<str>] = match path.split_first() {
            Some((head, rest)) if head.as_ref() == "::" => rest,
            _ => path,
        };
        let [dependency, attribute] = path else {
            return false;
        };

        attribute.as_ref() == "isa"
            && self
                .dependencies
                .get(&module[0])
                .and_then(|dependencies| dependencies.get(dependency))
                .is_some_and(|root| root.as_ref() == RUNTIME_KEY)
    }
}

impl Registry {
    pub(crate) fn has_isa_attribute(
        &self,
        attributes: &[Attribute],
        imports: &BlockImports,
    ) -> bool {
        !conditional(attributes)
            && attributes.iter().any(|attribute: &Attribute| {
                self.is_isa_path(&self.context, attribute.path(), Some(imports))
            })
    }

    pub(crate) fn strip_isa_attributes(&self, attributes: &mut Vec<Attribute>) {
        attributes.retain_mut(|attribute: &mut Attribute| {
            self.retain_other_attribute(&mut attribute.meta)
        });
    }

    fn retain_other_attribute(&self, meta: &mut Meta) -> bool {
        if self.is_isa_path(&self.context, meta.path(), None) {
            return false;
        }

        let Meta::List(list) = meta else {
            return true;
        };
        if !list.path.is_ident("cfg_attr") {
            return true;
        }

        let Ok(arguments) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        else {
            return true;
        };

        let mut arguments = arguments.into_iter();
        let Some(condition) = arguments.next() else {
            return true;
        };

        let remaining: Vec<Meta> = arguments
            .filter_map(|mut attribute: Meta| {
                self.retain_other_attribute(&mut attribute)
                    .then_some(attribute)
            })
            .collect();

        if remaining.is_empty() {
            return false;
        }

        list.tokens = quote!(#condition, #(#remaining),*);

        true
    }
}

pub(in crate::registry) fn conditional(attrs: &[Attribute]) -> bool {
    attrs
        .iter()
        .any(|attribute: &Attribute| conditionally_present(&attribute.meta))
}

fn conditionally_present(meta: &Meta) -> bool {
    if meta.path().is_ident("cfg") {
        return true;
    }

    let Meta::List(list) = meta else {
        return false;
    };
    if !list.path.is_ident("cfg_attr") {
        return false;
    }

    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        .map_or(true, |arguments: Punctuated<Meta, Token![,]>| {
            arguments.iter().skip(1).any(|attribute: &Meta| {
                attribute.path().is_ident("path") || conditionally_present(attribute)
            })
        })
}
