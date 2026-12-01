//! Find and render a provably callable dispatch helper.

use super::super::{
    BlockImports,
    BundleSource,
    FunctionSpan,
    Module,
    Names,
    Registry,
    ResolvedHelper,
    Symbol,
    methods::path_names, //
};
use crate::{
    bridge::NAME_PREFIX,
    expand::policy::FeatureBundle, //
};
use alloc::{
    collections::BTreeSet,
    string::String, //
};
use syn::{
    Error,
    Path as SyntaxPath,
    Result,
    parse_str, //
};

use super::{
    ABSOLUTE_PATH,
    Matches, //
};

impl Registry {
    /// Resolve a call to a dispatch definition and return its specialization path.
    /// Keep the authored call when the graph cannot prove a usable specialization.
    #[cfg(test)]
    pub(crate) fn helper(
        &self,
        path: &SyntaxPath,
        imports: Option<&BlockImports>,
        shadows: &BTreeSet<Box<str>>,
    ) -> Result<Option<SyntaxPath>> {
        let resolved: Option<(SyntaxPath, Option<FeatureBundle>)> =
            self.helper_with_bundle(path, imports, shadows)?;
        Ok(resolved.map(|(path, _)| path))
    }

    #[cfg(test)]
    pub(crate) fn helper_with_bundle(
        &self,
        path: &SyntaxPath,
        imports: Option<&BlockImports>,
        shadows: &BTreeSet<Box<str>>,
    ) -> Result<Option<(SyntaxPath, Option<FeatureBundle>)>> {
        Ok(self
            .helper_with_source(path, imports, shadows)?
            .map(|(path, bundle, _)| (path, bundle)))
    }

    /// Resolve a callable helper and its available extension-bundle facts.
    // Resolve the authored call first so aliases and reexports point to the right
    // definition. Only build a bridge path for a unique, accessible helper.
    pub(crate) fn helper_with_source(
        &self,
        path: &SyntaxPath,
        imports: Option<&BlockImports>,
        shadows: &BTreeSet<Box<str>>,
    ) -> Result<Option<ResolvedHelper>> {
        if path.segments.iter().any(|s| !s.arguments.is_empty()) {
            return Ok(None);
        }

        let names: Names = path_names(path);

        if names.is_empty() || (names.len() == 1 && shadows.contains(&names[0])) {
            return Ok(None);
        }

        // Block imports supplement module imports. A local value shadows only
        // an unqualified call, not a qualified path such as module::helper().
        let matches: Matches =
            self.resolve_matches(&self.context, &names, imports.and_then(BlockImports::scope));

        if matches.len() > 1 {
            return Err(Error::new_spanned(path, "Ambiguous dispatch helper path"));
        }

        let Some(resolved) = matches.into_iter().next() else {
            return Ok(None);
        };

        let Some((name, parent)) = resolved.split_last() else {
            return Ok(None);
        };
        let name: &str = name.as_ref();

        let (bundle, anchor): (Option<FeatureBundle>, Option<FunctionSpan>) =
            match self.symbol(parent, name) {
                Some(Symbol::Function(true)) => (None, None),
                Some(Symbol::FunctionBundle(bundle)) => (Some(**bundle), None),
                Some(Symbol::AnchoredFunction(anchor)) => (None, Some(*anchor)),
                _ => return Ok(None),
            };

        if self
            .modules
            .get(parent)
            .is_some_and(|scope: &Module| scope.unsafe_functions.contains(name))
            || !self.helper_accessible(&resolved)
            || resolved[1..].iter().any(|name| name.contains('@'))
        {
            return Ok(None);
        }

        // Call the definition, not an imported alias whose generated sibling has another name.
        let same_crate: bool = resolved[0] == self.context[0];

        let root: &str = if same_crate {
            "crate"
        } else {
            let Some(dependencies) = self.dependencies.get(&self.context[0]) else {
                return Ok(None);
            };

            let mut aliases = dependencies
                .iter()
                .filter(|(_, package)| **package == resolved[0]);
            let Some((alias, _)) = aliases.next() else {
                return Ok(None);
            };

            if aliases.next().is_some() {
                let first: &str = names[usize::from(path.leading_colon.is_some())].as_ref();
                if dependencies.get(first) != Some(&resolved[0]) {
                    return Ok(None);
                }
                first
            } else {
                alias.as_ref()
            }
        };

        // Render directly from borrowed names instead of cloning a path vector
        // and allocating a replacement string for its final component.
        let bridge_stem: &str = name.strip_prefix("r#").unwrap_or(name);
        let capacity: usize = root.len()
            + parent[1..].iter().map(|name| name.len() + 2).sum::<usize>()
            + 2
            + NAME_PREFIX.len()
            + bridge_stem.len()
            + if same_crate { 0 } else { 2 };
        let mut result = String::with_capacity(capacity);

        if !same_crate {
            result.push_str(ABSOLUTE_PATH);
        }
        result.push_str(root);
        for name in &parent[1..] {
            result.push_str("::");
            result.push_str(name);
        }
        result.push_str("::");
        result.push_str(NAME_PREFIX);
        result.push_str(bridge_stem);

        let source: Option<BundleSource> = if self.has_bundles() {
            anchor
                .and_then(|anchor: FunctionSpan| self.function_bundle_source(parent, name, anchor))
        } else {
            None
        };

        Ok(Some((parse_str(&result)?, bundle, source)))
    }

    fn function_bundle_source(
        &self,
        module: &[Box<str>],
        name: &str,
        anchor: FunctionSpan,
    ) -> Option<BundleSource> {
        let mut locations = self.locations.iter().filter(|location| {
            location.module.as_ref() == module
                && location.span.first <= anchor.first
                && anchor.last <= location.span.last
        });
        let location = locations.next()?;

        if locations.next().is_some() {
            return None;
        }

        let (first, last): ((usize, usize), (usize, usize)) = anchor.coordinates()?;
        Some(BundleSource {
            file: location.file.clone(),
            context: location.module.clone(),
            first,
            last,
            name: Box::from(name),
            owner: None,
            generics: None,
        })
    }

    fn helper_accessible(&self, resolved: &[Box<str>]) -> bool {
        let same_crate: bool = resolved[0] == self.context[0];

        for (index, name) in resolved.iter().enumerate().skip(1) {
            let parent: &[Box<str>] = &resolved[..index];
            if same_crate && self.context.starts_with(parent) {
                continue;
            }

            if !self.modules.get(parent).is_some_and(|scope: &Module| {
                scope.public_names.contains(name)
                    || (same_crate && scope.crate_visible_names.contains(name))
            }) {
                return false;
            }
        }

        true
    }
}
