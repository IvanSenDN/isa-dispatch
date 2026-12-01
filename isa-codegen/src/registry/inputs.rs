//! Dependency markers that make rustc track the files read by the scanner.

use super::{
    Registry,
    RegistryData,
    cache::compiler_process, //
};

use alloc::{
    collections::BTreeSet,
    sync::Arc,
    vec::Vec, //
};
use core::sync::atomic::Ordering::Relaxed;
use proc_macro2::{
    Span,
    TokenStream, //
};
use quote::quote;
use std::path::Path;
use syn::{
    Attribute,
    Error,
    Expr,
    LitStr,
    Pat,
    Path as SyntaxPath,
    Result,
    Stmt,
    Type,
    parse_quote, //
};

impl Registry {
    /// Stable rustc tracks include_bytes inputs even when their values are unused.
    /// Directory stamps stay in the registry cache.
    pub(crate) fn dependency_statements(&self) -> Result<Vec<Stmt>> {
        if !needs_markers(&self.graph, false) {
            return Ok(Vec::new());
        }

        let mut statements: Vec<Stmt> = Vec::with_capacity(self.files.len());

        for file in &self.files {
            let path: LitStr = dependency_path(file)?;
            statements.push(parse_quote!(let _: &[u8] = ::core::include_bytes!(#path);));
        }

        Ok(statements)
    }

    pub(crate) fn dependency_item(&self, attributes: &[Attribute]) -> Result<TokenStream> {
        if !needs_markers(&self.graph, unconditional(attributes)) {
            return Ok(TokenStream::new());
        }

        dependency_item(self.files.iter().map(|file| file.as_path()))
    }
}

/// One set of rustc dependency markers for an entire impl or trait expansion.
#[derive(Default)]
pub(crate) struct DependencyInputs {
    graphs: Vec<Arc<RegistryData>>,
}

impl DependencyInputs {
    pub(crate) fn track(&mut self, registry: &Registry) {
        if !self
            .graphs
            .iter()
            .any(|graph: &Arc<RegistryData>| Arc::ptr_eq(graph, &registry.graph))
        {
            self.graphs.push(Arc::clone(&registry.graph));
        }
    }

    // Emit one set of file dependencies for the whole expansion. Methods sharing
    // a registry graph share its markers, and distinct graphs can overlap in files.
    pub(crate) fn emit(&self, attributes: &[Attribute]) -> Result<TokenStream> {
        let unconditional: bool = unconditional(attributes);
        let mut graphs = self
            .graphs
            .iter()
            .filter(|graph| needs_markers(graph, unconditional));

        let Some(first) = graphs.next() else {
            return Ok(TokenStream::new());
        };
        let Some(second) = graphs.next() else {
            return dependency_item(first.files.iter().map(|file| file.as_path()));
        };

        let files: BTreeSet<&Path> = [first, second]
            .into_iter()
            .chain(graphs)
            .flat_map(|graph: &Arc<RegistryData>| graph.files.iter().map(|file| file.as_path()))
            .collect();

        dependency_item(files)
    }
}

fn unconditional(attributes: &[Attribute]) -> bool {
    !attributes.iter().any(|attribute: &Attribute| {
        attribute.path().is_ident("cfg") || attribute.path().is_ident("cfg_attr")
    })
}

fn needs_markers(graph: &RegistryData, unconditional_item: bool) -> bool {
    if !compiler_process() {
        return true;
    }

    let emitted = &graph.memo.dependency_inputs_emitted;

    // A conditional item or a single method may disappear from the expansion.
    // Only an unconditional item can satisfy dependency tracking for this graph.
    if unconditional_item {
        !emitted.swap(true, Relaxed)
    } else {
        !emitted.load(Relaxed)
    }
}

fn dependency_item<'a>(files: impl IntoIterator<Item = &'a Path>) -> Result<TokenStream> {
    let mut statements: TokenStream = TokenStream::new();

    for file in files {
        let path: LitStr = dependency_path(file)?;
        statements.extend(quote!(let _: &[u8] = ::core::include_bytes!(#path);));
    }

    Ok(quote! {
        const _: () = {
            #statements
        };
    })
}

fn dependency_path(file: &Path) -> Result<LitStr> {
    // Scan records files after reading them. rustc checks the path again
    // when it expands include_bytes, including files removed during expansion.
    let path: &str = file.to_str().ok_or_else(|| {
        Error::new(
            Span::call_site(),
            "ISA dependency paths must be valid UTF-8",
        )
    })?;

    Ok(LitStr::new(path, Span::call_site()))
}

/// Recognize only the inert dependency prefix emitted by dependency_statements.
pub(crate) fn is_dependency_statement(statement: &Stmt) -> bool {
    let Stmt::Local(local) = statement else {
        return false;
    };

    let Pat::Type(pattern) = &local.pat else {
        return false;
    };
    if !matches!(&*pattern.pat, Pat::Wild(_)) {
        return false;
    }

    let Type::Reference(reference) = &*pattern.ty else {
        return false;
    };
    if reference.mutability.is_some() {
        return false;
    }

    let Type::Slice(slice) = &*reference.elem else {
        return false;
    };
    if !matches!(&*slice.elem, Type::Path(path) if path.path.is_ident("u8")) {
        return false;
    }

    let Some(initializer) = &local.init else {
        return false;
    };

    if initializer.diverge.is_some() {
        return false;
    }

    let Expr::Macro(expression) = &*initializer.expr else {
        return false;
    };

    let path: &SyntaxPath = &expression.mac.path;
    path.leading_colon.is_some()
        && path.segments.len() == 2
        && path.segments[0].ident == "core"
        && path.segments[1].ident == "include_bytes"
}
