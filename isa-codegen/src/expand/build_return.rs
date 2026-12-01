//! Recognize a whole-body selection controlled by the build target.

use alloc::vec::Vec;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Attribute,
    Block,
    Expr,
    Lit,
    Meta,
    Stmt,
    Token,
    punctuated::Punctuated, //
};

use crate::registry::is_dependency_statement;

pub(super) struct BuildReturn {
    condition: TokenStream,
    body: TokenStream,
}

impl BuildReturn {
    pub(super) fn from_block(block: &Block) -> Option<Self> {
        let prefix: usize = block
            .stmts
            .iter()
            .take_while(|statement: &&Stmt| {
                matches!(statement, Stmt::Item(_)) || is_dependency_statement(statement)
            })
            .count();
        let mut candidates: TokenStream = TokenStream::new();
        let mut predicates: Vec<Meta> = Vec::new();
        let mut remaining: &[Stmt] = &block.stmts[prefix..];

        while let Some((entry, tail)) = remaining.split_first() {
            let Some(predicate) = return_predicate(entry) else {
                break;
            };

            // More than one feature can be enabled. Keep the source order
            // and only compile the first matching return.
            let earlier: Option<TokenStream> =
                (!predicates.is_empty()).then(|| quote!(#[cfg(not(any(#(#predicates),*)))]));
            candidates.extend(quote!(#earlier #entry));
            predicates.push(predicate);
            remaining = tail;
        }

        // Later items can be visible to the selected branch. Keep normal
        // expansion if removing the rest could remove a declaration it uses.
        if predicates.is_empty()
            || remaining
                .iter()
                .any(|statement: &Stmt| matches!(statement, Stmt::Item(_) | Stmt::Macro(_)))
        {
            return None;
        }

        let declarations: &[Stmt] = &block.stmts[..prefix];
        let condition: TokenStream = match predicates.as_slice() {
            [predicate] => quote!(#predicate),
            _ => quote!(any(#(#predicates),*)),
        };

        Some(Self {
            condition,
            body: quote!(#(#declarations)* #candidates),
        })
    }

    pub(super) fn body(&self) -> &TokenStream {
        &self.body
    }

    pub(super) fn dispatch_attribute(&self) -> TokenStream {
        let condition: &TokenStream = &self.condition;
        quote!(#[cfg(not(#condition))])
    }

    pub(super) fn select(&self, selected: &TokenStream, dispatch: TokenStream) -> TokenStream {
        let condition: &TokenStream = &self.condition;
        let dispatch_attribute: TokenStream = self.dispatch_attribute();

        quote! {
            #[cfg(#condition)]
            { #selected }
            #dispatch_attribute
            { #dispatch }
        }
    }
}

fn return_predicate(entry: &Stmt) -> Option<Meta> {
    let attributes: &[Attribute] = match entry {
        Stmt::Expr(Expr::Return(exit), _) => &exit.attrs,
        Stmt::Expr(Expr::Block(block), _) if block.label.is_none() => {
            match block.block.stmts.last()? {
                Stmt::Expr(Expr::Return(exit), _) if exit.attrs.is_empty() => &block.attrs,
                _ => return None,
            }
        }
        _ => return None,
    };

    let [attribute] = attributes else { return None };
    if !attribute.path().is_ident("cfg") {
        return None;
    }

    let predicate: Meta = attribute.parse_args().ok()?;
    requires_target_feature(&predicate).then_some(predicate)
}

fn requires_target_feature(predicate: &Meta) -> bool {
    match predicate {
        Meta::NameValue(value) if value.path.is_ident("target_feature") => {
            matches!(&value.value, Expr::Lit(value) if matches!(value.lit, Lit::Str(_)))
        }
        Meta::List(list) if list.path.is_ident("all") || list.path.is_ident("any") => {
            let Ok(parts) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            else {
                return false;
            };

            if list.path.is_ident("all") {
                parts.iter().any(requires_target_feature)
            } else {
                !parts.is_empty() && parts.iter().all(requires_target_feature)
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use proc_macro2::TokenStream;
    use quote::quote;
    use syn::{
        Block,
        parse_quote, //
    };

    use super::BuildReturn;

    #[test]
    fn recognizes_a_build_time_tail_call_before_runtime_work() {
        let direct: Block = parse_quote!({
            const OFFSET: u32 = 1;

            #[cfg(target_feature = "avx2")]
            return vector(input) + OFFSET;

            scalar(input)
        });

        let guarded_block: Block = parse_quote!({
            #[cfg(target_feature = "avx2")]
            {
                let result: u32 = vector(input);
                return result;
            }
            scalar(input)
        });

        for body in [direct, guarded_block] {
            let selection: BuildReturn = BuildReturn::from_block(&body).unwrap();
            let code: String = selection.body().to_string();

            assert!(code.contains("return"));
            assert!(!code.contains("scalar"));
        }
    }

    #[test]
    fn preserves_source_priority_between_architecture_guards() {
        let body: Block = parse_quote!({
            #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
            return avx2(input);
            #[cfg(any(
                all(target_arch = "x86_64", target_feature = "aes"),
                all(target_arch = "aarch64", target_feature = "aes")
            ))]
            return aes(input);
            fallback(input)
        });

        let selection: BuildReturn = BuildReturn::from_block(&body).unwrap();
        let first_only: TokenStream = quote!(
            #[cfg(not(any(all(target_arch = "x86_64", target_feature = "avx2"))))]
        );
        let rendered: String = selection.body().to_string();

        assert!(rendered.contains(&first_only.to_string()));
        assert!(!rendered.contains("fallback"));
    }

    #[test]
    fn retains_dispatch_for_partial_and_scope_dependent_paths() {
        let preamble: Block = parse_quote!({
            let prepared: u32 = prepare(input);
            #[cfg(target_feature = "avx2")]
            return vector(prepared);
            scalar(prepared)
        });

        let conditional: Block = parse_quote!({
            #[cfg(target_feature = "avx2")]
            if enabled {
                return vector(input);
            }
            scalar(input)
        });

        let local_helper: Block = parse_quote!({
            #[cfg(target_feature = "avx2")]
            return vector(input);
            fn vector(input: u32) -> u32 {
                input
            }
            scalar(input)
        });

        let optional_feature: Block = parse_quote!({
            #[cfg(any(unix, target_feature = "avx2"))]
            return vector(input);
            scalar(input)
        });

        for body in [preamble, conditional, local_helper, optional_feature] {
            assert!(BuildReturn::from_block(&body).is_none());
        }
    }
}
