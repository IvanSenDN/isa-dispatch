//! A feature spelling shared by the branches that use it.

use alloc::{
    borrow::Cow,
    rc::Rc, //
};
use proc_macro2::{
    Span,
    TokenStream, //
};
use quote::ToTokens;
use syn::LitStr;

use crate::text::Text;

#[derive(Clone)]
pub(in crate::expand) struct Feature {
    name: Name,
    literal: LitStr,
}

#[derive(Clone)]
enum Name {
    Static(&'static str),
    Parsed(Rc<str>),
}

impl Feature {
    pub(super) fn known(name: &'static str, span: Span) -> Self {
        Self {
            name: Name::Static(name),
            literal: LitStr::new(name, span),
        }
    }

    pub(super) fn parsed(literal: LitStr) -> Self {
        let mut spelling: Text = Text::new("");
        let name: Cow<'_, str> = literal_value(&literal, &mut spelling);

        Self {
            name: Name::Parsed(Rc::from(name.as_ref())),
            literal,
        }
    }

    pub(in crate::expand) fn name(&self) -> &str {
        match &self.name {
            Name::Static(name) => name,
            Name::Parsed(name) => name,
        }
    }

    pub(super) fn span(&self) -> Span {
        self.literal.span()
    }
}

impl ToTokens for Feature {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.literal.to_tokens(tokens);
    }
}

pub(in crate::expand) fn literal_value<'a>(
    literal: &LitStr,
    spelling: &'a mut Text,
) -> Cow<'a, str> {
    spelling.set(literal.token());
    if let Some(value) = spelling
        .as_str()
        .strip_prefix('"')
        .and_then(|text: &str| text.strip_suffix('"'))
        .filter(|text: &&str| !text.contains(['\\', '\r']))
    {
        return Cow::Borrowed(value);
    }

    // Syn handles raw literals, escapes, suffixes and line-ending normalization.
    Cow::Owned(literal.value())
}
