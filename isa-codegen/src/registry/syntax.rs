//! Canonical token keys for matching declarations to their expansions.

use crate::text::Text;

use proc_macro2::{
    Delimiter,
    TokenStream,
    TokenTree, //
};

#[cfg(test)]
use quote::quote;

use alloc::string::String;
use core::fmt::Write;

#[cfg(test)]
use syn::ItemFn;

// Attributes differ before/after attribute expansion. The signature and body
// retain the concrete macro substitutions and distinguish same-named functions.
#[cfg(test)]
pub(super) fn function_key(function: &ItemFn) -> Box<str> {
    let signature = &function.sig;
    let body = &function.block;

    quote!(#signature #body).to_string().into_boxed_str()
}

// Invisible groups carry macro hygiene, not source delimiters. Separate entries
// keep identifiers and literals distinct even when their spelling contains spaces.
pub(super) fn syntax_tokens(tokens: TokenStream) -> Box<str> {
    let mut key: SyntaxKey = SyntaxKey::new();
    key.append(tokens);

    key.result.into_boxed_str()
}

/// Reuses token spelling and key storage across declarations in the scanner.
pub(super) struct SyntaxKey {
    result: String,
    spelling: Text,
}

impl SyntaxKey {
    pub(super) fn new() -> Self {
        Self {
            result: String::new(),
            spelling: Text::new(""),
        }
    }

    pub(super) fn clear(&mut self) {
        self.result.clear();
    }

    pub(super) fn as_str(&self) -> &str {
        &self.result
    }

    pub(super) fn append(&mut self, tokens: TokenStream) {
        for token in tokens {
            match token {
                TokenTree::Group(group) => {
                    let delimiters: Option<(char, char)> = match group.delimiter() {
                        Delimiter::Parenthesis => Some(('(', ')')),
                        Delimiter::Brace => Some(('{', '}')),
                        Delimiter::Bracket => Some(('[', ']')),
                        Delimiter::None => None,
                    };

                    if let Some((open, _)) = delimiters {
                        self.result.push(open);
                    }
                    self.append(group.stream());
                    if let Some((_, close)) = delimiters {
                        self.result.push(close);
                    }
                }
                TokenTree::Punct(punct) => {
                    self.result.push(':');
                    self.result.push(punct.as_char());
                }
                token => {
                    let kind: char = if matches!(token, TokenTree::Ident(_)) {
                        'i'
                    } else {
                        'l'
                    };

                    // Length-prefixing also handles literals containing delimiters.
                    self.spelling.set(token);
                    let spelling: &str = self.spelling.as_str();
                    write!(self.result, "{kind}{}:{spelling}", spelling.len())
                        .expect("writing the token spelling to a String is infallible");
                }
            }
        }
    }
}
