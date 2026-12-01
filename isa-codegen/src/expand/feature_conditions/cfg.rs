//! Fold cfg predicates, attributes and cfg_if branches.

use super::super::{
    automatic::literal_value, //
};
use crate::text::Text;
use alloc::{
    borrow::Cow,
    vec::Vec, //
};
use proc_macro2::TokenStream;
use quote::quote;
use syn::visit_mut::VisitMut;
use syn::{
    Attribute,
    Block,
    Expr,
    Lit,
    Meta,
    Result,
    Token,
    parse::ParseStream,
    parse_quote,
    punctuated::Punctuated, //
};

use super::Conditions;

impl Conditions<'_> {
    pub(super) fn predicate(&mut self, predicate: &mut Meta) {
        match predicate {
            Meta::NameValue(value) if value.path.is_ident("target_feature") => {
                let Expr::Lit(value) = &value.value else {
                    return;
                };

                let Lit::Str(feature) = &value.lit else {
                    return;
                };
                let mut spelling: Text = Text::new("");
                let name: Cow<'_, str> = literal_value(feature, &mut spelling);

                if self.guarantees(&name) {
                    *predicate = parse_quote!(all());
                    self.changed = true;
                }
            }
            Meta::List(list)
                if list.path.is_ident("all")
                    || list.path.is_ident("any")
                    || list.path.is_ident("not") =>
            {
                let Ok(mut arguments) =
                    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                else {
                    return;
                };

                for argument in &mut arguments {
                    self.predicate(argument);
                }

                list.tokens = quote!(#arguments);
            }
            _ => {}
        }
    }

    pub(super) fn attribute(&mut self, meta: &mut Meta) {
        let Meta::List(list) = meta else { return };

        if list.path.is_ident("cfg") {
            if let Ok(mut predicate) = list.parse_args::<Meta>() {
                self.predicate(&mut predicate);
                list.tokens = quote!(#predicate);
            }
        } else if list.path.is_ident("cfg_attr") {
            let Ok(mut arguments) =
                list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            else {
                return;
            };

            let mut arguments_iter = arguments.iter_mut();
            if let Some(predicate) = arguments_iter.next() {
                self.predicate(predicate);
                for attribute in arguments_iter {
                    self.attribute(attribute);
                }
            }

            list.tokens = quote!(#arguments);
        }
    }

    pub(super) fn cfg_if(&mut self, input: ParseStream<'_>) -> Result<TokenStream> {
        let mut tokens: TokenStream = TokenStream::new();

        loop {
            let keyword: Token![if] = input.parse()?;
            let mut attributes: Vec<Attribute> = input.call(Attribute::parse_outer)?;
            let mut body: Block = input.parse()?;

            for attribute in &mut attributes {
                self.visit_attribute_mut(attribute);
            }
            self.visit_block_mut(&mut body);
            tokens.extend(quote!(#keyword #(#attributes)* #body));

            if input.is_empty() {
                return Ok(tokens);
            }

            let otherwise: Token![else] = input.parse()?;
            tokens.extend(quote!(#otherwise));

            if !input.peek(Token![if]) {
                let mut body: Block = input.parse()?;
                self.visit_block_mut(&mut body);
                tokens.extend(quote!(#body));

                return Ok(tokens);
            }
        }
    }
}
