//! Match an expanded method to its authored declaration and impl bounds.

use super::super::{
    MethodOwner,
    Registry,
    cargo::absolute,
    source_position,
    syntax::SyntaxKey, //
};
use crate::text::Text;
use proc_macro2::{
    Span,
    TokenStream,
    TokenTree, //
};
use quote::quote;
use std::path::{
    Path,
    PathBuf, //
};
use syn::{
    Block,
    Error,
    FnArg,
    Generics,
    ItemFn,
    Result,
    Signature,
    parse_str, //
};

// Callers need the first declaration and agreement across the matching sites,
// not a newly allocated collection of references to those declarations.
#[derive(Default)]
struct MethodSites<'a> {
    first: Option<&'a MethodOwner>,
    ambiguous_owner: bool,
    ambiguous_generics: bool,
}

impl<'a> MethodSites<'a> {
    fn insert(&mut self, site: &'a MethodOwner) {
        if let Some(first) = self.first {
            self.ambiguous_owner |=
                site.owner != first.owner || site.owner_path != first.owner_path;
            self.ambiguous_generics |= site.generics != first.generics;
        } else {
            self.first = Some(site);
        }
    }
}

// Imported templates retain definition-file spans. A receiver or Self in the
// signature proves this is associated code even when source-owner matching misses.
// Such methods already receive their concrete owner from the impl-block expander.
pub(in crate::registry) fn associated_signature(signature: &Signature) -> bool {
    if signature
        .inputs
        .iter()
        .any(|argument: &FnArg| matches!(argument, FnArg::Receiver(_)))
    {
        return true;
    }

    fn mentions_self(tokens: TokenStream) -> bool {
        tokens.into_iter().any(|token: TokenTree| match token {
            TokenTree::Ident(name) => name == "Self",
            TokenTree::Group(group) => mentions_self(group.stream()),
            _ => false,
        })
    }

    mentions_self(quote!(#signature))
}

impl Registry {
    /// Resolve a method's enclosing impl or trait from the cached source graph.
    pub(crate) fn method_owner(&self, function: &ItemFn) -> Result<Option<Box<str>>> {
        Ok(self
            .method_sites(function)?
            .first
            .map(|site| site.owner.clone()))
    }

    /// Restore enclosing generic parameters and where predicates for a method attribute.
    pub(crate) fn method_generics(&self, function: &ItemFn) -> Result<Option<Generics>> {
        let sites: MethodSites<'_> = self.method_sites(function)?;

        let Some(first) = sites.first else {
            return Ok(None);
        };
        let context: Option<&str> = first.generics.as_deref();

        if sites.ambiguous_generics {
            return Err(Error::new_spanned(
                &function.sig.ident,
                "ISA method generic context is ambiguous without a source span",
            ));
        }

        let Some(context) = context else {
            return Ok(None);
        };

        let context: ItemFn = parse_str(context)?;
        Ok(Some(context.sig.generics))
    }

    fn method_sites(&self, function: &ItemFn) -> Result<MethodSites<'_>> {
        let span: Span = function.sig.ident.span();
        let source: Option<PathBuf> = span
            .local_file()
            .or_else(|| Span::call_site().local_file())
            .map(|source| absolute(&source))
            .transpose()?;
        let position: (usize, usize) = source_position(span.start());
        let source: Option<&Path> = source.as_deref().filter(|_| position.0 > 0);
        let name: Text = Text::new(&function.sig.ident);

        let candidates = || {
            self.methods_named(name.as_str())
                .iter()
                .filter(|site: &&MethodOwner| {
                    site.module == self.context
                        && source.is_none_or(|source: &Path| {
                            site.file.as_ref() == source
                                && site.first <= position
                                && position < site.last
                        })
                })
        };

        let mut sites: MethodSites<'_> = MethodSites::default();

        for site in candidates() {
            sites.insert(site);
        }

        if sites.first.is_none()
            || source.is_some() && !sites.ambiguous_owner && !sites.ambiguous_generics
        {
            return Ok(sites);
        }

        // Hosts can lose file spans, and unsaved edits can change the body.
        // Match full syntax first, then accept only an unambiguous signature.
        let signature: &Signature = &function.sig;
        let body: &Block = &function.block;
        let mut key: SyntaxKey = SyntaxKey::new();
        key.append(quote!(#signature));
        let signature_length: usize = key.as_str().len();
        key.append(quote!(#body));

        let signature: &str = &key.as_str()[..signature_length];
        let mut exact: MethodSites<'_> = MethodSites::default();
        let mut by_signature: MethodSites<'_> = MethodSites::default();

        for site in candidates() {
            if site.syntax.as_ref() == key.as_str() {
                exact.insert(site);
            }
            if site.signature.as_ref() == signature {
                by_signature.insert(site);
            }
        }

        let selected: MethodSites<'_> = if exact.first.is_some() {
            exact
        } else {
            by_signature
        };

        if selected.ambiguous_owner {
            return Err(Error::new_spanned(
                &function.sig.ident,
                "ISA method owner is ambiguous without a source span",
            ));
        }

        Ok(selected)
    }
}
