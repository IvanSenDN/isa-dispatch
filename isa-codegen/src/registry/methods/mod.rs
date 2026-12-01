//! Name types and traits and resolve their dispatchable methods.

use super::{
    BlockImports,
    FromTarget,
    Module,
    Names,
    Registry,
    TraitInfo,
    resolve::{
        ABSOLUTE_PATH,
        Matches,
        is_numeric_primitive, //
    }, //
};
use crate::text::Text;
use alloc::string::String;
use syn::{
    Path as SyntaxPath,
    PathSegment,
    Type,
    TypeParamBound, //
};

mod index;
mod lookup;
mod sites;

pub(crate) use lookup::MethodResolution;
pub(in crate::registry) use sites::associated_signature;

pub(super) fn trait_key(path: &[Box<str>]) -> Box<str> {
    owner_key("@trait", path)
}

fn type_key(path: &[Box<str>]) -> Box<str> {
    owner_key("@type", path)
}

fn owner_key(prefix: &str, path: &[Box<str>]) -> Box<str> {
    let path_length: usize = path.iter().map(|name| 2 + name.len()).sum();
    let mut key: String = String::with_capacity(prefix.len() + path_length);
    key.push_str(prefix);

    for name in path {
        key.push_str("::");
        key.push_str(name);
    }

    key.into_boxed_str()
}

pub(super) fn trait_bound_path(bound: &TypeParamBound) -> Option<Names> {
    let TypeParamBound::Trait(bound) = bound else {
        return None;
    };

    Some(path_names(&bound.path))
}

pub(super) fn path_names(path: &SyntaxPath) -> Names {
    path.leading_colon
        .iter()
        .map(|_| Box::from(ABSOLUTE_PATH))
        .chain(
            path.segments
                .iter()
                .map(|segment: &PathSegment| Box::from(Text::new(&segment.ident).as_str())),
        )
        .collect()
}

fn standard_from_path<'a>(path: impl IntoIterator<Item = &'a Box<str>>) -> bool {
    let mut names = path.into_iter().map(|name| name.as_ref());
    let first: Option<&str> = names.next();
    let root: Option<&str> = if first == Some(ABSOLUTE_PATH) {
        names.next()
    } else {
        first
    };

    matches!(
        (root, names.next(), names.next(), names.next()),
        (Some("core" | "std"), Some("convert"), Some("From"), None)
    )
}

impl Registry {
    /// Resolve only source-known traits, preserving import, alias and module identity.
    /// Unknown external traits must never inherit a same-spelled local helper.
    pub(crate) fn trait_name(
        &self,
        path: &SyntaxPath,
        imports: Option<&BlockImports>,
    ) -> Option<Box<str>> {
        let names: Names = path_names(path);

        let found: Matches =
            self.resolve_matches(&self.context, &names, imports.and_then(BlockImports::scope));
        let key: Box<str> = trait_key(found.unique()?);
        self.traits.contains_key(&key).then_some(key)
    }

    /// Leave overload resolution for these conversions to Rust.
    pub(crate) fn has_standard_from_target(
        &self,
        ty: &Type,
        imports: Option<&BlockImports>,
    ) -> bool {
        let Type::Path(target) = ty else {
            return false;
        };

        if self.from_targets.is_empty() || target.qself.is_some() {
            return false;
        }

        let names: Names = path_names(&target.path);
        let matches: Matches =
            self.resolve_matches(&self.context, &names, imports.and_then(BlockImports::scope));
        let Some(resolved) = matches.unique() else {
            return false;
        };

        self.from_targets.iter().any(|site: &FromTarget| {
            self.is_standard_from(site)
                && self
                    .resolve_matches(&site.module, &site.target, None)
                    .unique()
                    == Some(resolved)
        })
    }

    fn is_standard_from(&self, site: &FromTarget) -> bool {
        let Some((first, tail)) = site.trait_path.split_first() else {
            return false;
        };

        if let Some(imported) = self
            .modules
            .get(&site.module)
            .and_then(|scope: &Module| scope.imports.get(first))
        {
            return standard_from_path(imported.iter().chain(tail));
        }

        if first.as_ref() == "From" && tail.is_empty() {
            return self
                .resolve_matches(&site.module, &site.trait_path, None)
                .is_empty();
        }

        standard_from_path(site.trait_path.iter())
    }

    /// A trait impl overrides helpers only for methods marked at their declaration.
    /// Inherited methods are not members of the derived trait's own impl block.
    pub(crate) fn is_dispatch_trait_method(
        &self,
        path: &SyntaxPath,
        method: &str,
        imports: Option<&BlockImports>,
    ) -> bool {
        self.trait_name(path, imports)
            .and_then(|owner: Box<str>| self.traits.get(&owner))
            .is_some_and(|info: &TraitInfo| info.methods.contains(method))
    }

    /// Resolve numeric primitive names, following source aliases.
    pub(crate) fn primitive_type_name(
        &self,
        path: &SyntaxPath,
        imports: Option<&BlockImports>,
    ) -> Option<Box<str>> {
        if path
            .segments
            .iter()
            .any(|segment: &PathSegment| !segment.arguments.is_empty())
        {
            return None;
        }

        let names: Names = path_names(path);

        let found: Matches =
            self.resolve_matches(&self.context, &names, imports.and_then(BlockImports::scope));
        let target: &Names = found.unique()?;

        if target.len() != 1 {
            return None;
        }

        let name: &str = target.first()?.as_ref();
        is_numeric_primitive(name).then(|| Box::from(name))
    }

    pub(crate) fn type_name(
        &self,
        path: &SyntaxPath,
        imports: Option<&BlockImports>,
    ) -> Option<Box<str>> {
        self.graph.resolve_type(
            &self.context,
            &path_names(path),
            imports.and_then(BlockImports::scope),
        )
    }
}
