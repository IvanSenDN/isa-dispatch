//! Cached normalization of block-local imports.

use alloc::{
    boxed::Box,
    vec::Vec, //
};
use core::cell::OnceCell;
use syn::{
    ItemUse,
    Path,
    UseTree, //
};

use crate::text::Text;

use super::{
    Module,
    resolve::flatten_use,
    scan::conditional, //
};

struct BlockImport {
    tree: UseTree,
    absolute: bool,
    conditional: bool,
}

#[derive(Default)]
pub(crate) struct BlockImports {
    trees: Vec<BlockImport>,
    normalized: OnceCell<Module>,
    possible: OnceCell<Module>,
}

impl BlockImports {
    pub(crate) fn len(&self) -> usize {
        self.trees.len()
    }

    pub(crate) fn push(&mut self, item: &ItemUse) {
        self.trees.push(BlockImport {
            tree: item.tree.clone(),
            absolute: item.leading_colon.is_some(),
            conditional: conditional(&item.attrs),
        });
        self.normalized.take();
        self.possible.take();
    }

    pub(crate) fn truncate(&mut self, checkpoint: usize) {
        if checkpoint < self.trees.len() {
            self.trees.truncate(checkpoint);
            self.normalized.take();
            self.possible.take();
        }
    }

    pub(crate) fn has_conditional(&self) -> bool {
        self.trees
            .iter()
            .any(|import: &BlockImport| import.conditional)
    }

    // Rust can choose a different lexical binding after evaluating the use item's cfg.
    pub(crate) fn may_shadow(&self, path: &Path) -> bool {
        if path.leading_colon.is_some() || !self.has_conditional() {
            return false;
        }

        let Some(segment) = path.segments.first() else {
            return false;
        };
        let spelling: Text = Text::new(&segment.ident);
        let name: &str = spelling
            .as_str()
            .strip_prefix("r#")
            .unwrap_or(spelling.as_str());

        if matches!(name, "crate" | "self" | "super" | "Self") {
            return false;
        }

        let scope: &Module = self.possible.get_or_init(|| self.normalize(true));
        !scope.globs.is_empty()
            || scope.imports.contains_key(name)
            || scope
                .imports
                .keys()
                .map(Box::as_ref)
                .any(|alias: &str| alias.strip_prefix("r#") == Some(name))
    }

    pub(super) fn scope(&self) -> Option<&Module> {
        if self.trees.is_empty() {
            return None;
        }

        Some(self.normalized.get_or_init(|| self.normalize(false)))
    }

    fn normalize(&self, conditional: bool) -> Module {
        let mut scope: Module = Module::default();

        for import in &self.trees {
            if import.conditional == conditional {
                flatten_use(
                    &import.tree,
                    Vec::new(),
                    import.absolute,
                    &mut scope.imports,
                    &mut scope.globs,
                );
            }
        }

        scope
    }

    #[cfg(test)]
    pub(super) fn from_items(items: &[ItemUse]) -> Self {
        let mut imports: Self = Self::default();

        for item in items {
            imports.push(item);
        }

        imports
    }
}

#[cfg(test)]
mod tests {
    use core::ptr::eq;
    use syn::{
        ItemUse,
        parse_quote, //
    };

    use super::{
        BlockImports,
        Module, //
    };

    #[test]
    fn cache_tracks_nested_imports_and_the_scope_checkpoint() {
        let outer: ItemUse = parse_quote!(
            use outer::{value as selected, *};
        );
        let inner: ItemUse = parse_quote!(
            use inner::{other as selected, *};
        );
        let mut imports: BlockImports = BlockImports::default();

        assert!(imports.scope().is_none());
        imports.push(&outer);
        assert!(imports.normalized.get().is_none());

        let checkpoint: usize = imports.len();
        let outer_scope: &Module = imports.scope().unwrap();
        assert_eq!(outer_scope.imports["selected"][0].as_ref(), "outer");
        assert!(eq(outer_scope, imports.scope().unwrap()));
        assert_eq!(outer_scope.globs.len(), 1);
        imports.truncate(checkpoint);
        assert!(imports.normalized.get().is_some());

        imports.push(&inner);
        let inner_scope: &Module = imports.scope().unwrap();
        assert_eq!(inner_scope.imports["selected"][0].as_ref(), "inner");
        assert_eq!(inner_scope.globs.len(), 2);

        imports.truncate(checkpoint);
        assert!(imports.normalized.get().is_none());
        let restored_scope: &Module = imports.scope().unwrap();
        assert_eq!(restored_scope.imports["selected"][0].as_ref(), "outer");
        assert_eq!(restored_scope.globs.len(), 1);
    }
}
