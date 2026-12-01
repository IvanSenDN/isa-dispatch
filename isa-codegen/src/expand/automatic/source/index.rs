//! Index unique root functions and match them to authored source.

use crate::text::Text;
use alloc::{
    collections::BTreeMap,
    string::String,
    vec::Vec, //
};
use proc_macro2::{
    TokenStream,
    TokenTree, //
};
use quote::ToTokens;
use syn::{
    File,
    Item,
    ItemFn, //
};

pub(super) struct RelativeStd {
    line_starts: Vec<usize>,
    pub(super) functions: BTreeMap<String, AuthoredFunction>,
}

pub(super) struct AuthoredFunction {
    signature: String,
    body: String,
}

impl RelativeStd {
    pub(super) fn index(source: &str, syntax: &File) -> Option<Self> {
        let mut declarations: BTreeMap<String, usize> = BTreeMap::new();
        let mut spelling: Text = Text::new("");
        count_declarations(syntax.to_token_stream(), &mut declarations, &mut spelling);

        // Only uniquely named, top-level functions can establish this proof.
        // Owned text can be reused across expansions without retaining compiler spans.
        let mut functions: BTreeMap<String, AuthoredFunction> = BTreeMap::new();

        for item in &syntax.items {
            let Item::Fn(function) = item else {
                continue;
            };
            let name: String = function.sig.ident.to_string();

            if declarations.get(&name) != Some(&1) {
                continue;
            }

            functions.insert(
                name,
                AuthoredFunction {
                    signature: function.sig.to_token_stream().to_string(),
                    body: function.block.to_token_stream().to_string(),
                },
            );
        }

        if functions.is_empty() {
            return None;
        }

        let mut line_starts: Vec<usize> = Vec::new();
        let mut offset: usize = 0;

        for line in source.split_inclusive('\n') {
            line_starts.push(offset);
            offset += line.len();
        }

        Some(Self {
            line_starts,
            functions,
        })
    }

    pub(super) fn matches_location(
        &self,
        source: &str,
        line: usize,
        column: usize,
        name: &str,
    ) -> bool {
        let Some(&start) = self.line_starts.get(line) else {
            return false;
        };
        let end: usize = self
            .line_starts
            .get(line + 1)
            .copied()
            .unwrap_or(source.len());

        source
            .get(start..end)
            .and_then(|line: &str| line.get(column..))
            .is_some_and(|text: &str| text.starts_with(name))
    }

    pub(super) fn matches_function(&self, name: &str, function: &ItemFn) -> bool {
        self.functions
            .get(name)
            .is_some_and(|source: &AuthoredFunction| {
                source.signature == function.sig.to_token_stream().to_string()
                    && source.body == function.block.to_token_stream().to_string()
            })
    }
}

fn count_declarations(
    tokens: TokenStream,
    declarations: &mut BTreeMap<String, usize>,
    spelling: &mut Text,
) {
    let mut after_fn: bool = false;

    for token in tokens {
        match token {
            TokenTree::Ident(ident) => {
                spelling.set(ident);
                let name: &str = spelling.as_str();

                if after_fn {
                    if let Some(count) = declarations.get_mut(name) {
                        *count += 1;
                    } else {
                        declarations.insert(String::from(name), 1);
                    }
                }

                after_fn = name == "fn";
            }
            TokenTree::Group(group) => {
                count_declarations(group.stream(), declarations, spelling);
                after_fn = false;
            }
            _ => after_fn = false,
        }
    }
}
