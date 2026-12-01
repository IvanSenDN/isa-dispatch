//! Scan the declarations and imports that belong to one module.

use alloc::{
    boxed::Box,
    vec::Vec, //
};
use std::path::Path;
use syn::{
    Item,
    ItemFn,
    ItemType,
    ItemUse,
    PathSegment,
    Result,
    Type, //
};

use crate::{
    expand::policy::FeatureBundle,
    text::Text, //
};

use super::{
    super::{
        FunctionSpan,
        Module,
        Names,
        SourceFile,
        Symbol,
        methods::path_names,
        resolve::flatten_use,
        source_position, //
    }, //
    RegistryBuilder,
    conditional,
    declarations::authored_call_safe,
    record_visibility,
};

#[cfg(test)]
use super::super::syntax::function_key;

impl RegistryBuilder {
    pub(in crate::registry) fn scan_items(
        &mut self,
        items: &[Item],
        module: &Names,
        file: &SourceFile,
        directory: &Path,
    ) -> Result<()> {
        // Imports and template definitions must be visible to later declarations.
        for item in items {
            match item {
                Item::Use(item) if !conditional(&item.attrs) => self.add_use(module, item),
                Item::Macro(item) if item.mac.path.is_ident("macro_rules") => {
                    self.record_macro(module, item)?;
                }
                _ => {}
            }
        }

        for item in items {
            match item {
                Item::Fn(item) => self.scan_function(item, module, file)?,
                Item::Trait(item) => self.scan_trait(item, module, file)?,
                Item::Impl(item) => self.scan_impl(item, module, file),
                Item::Type(item) => self.scan_type_alias(item, module)?,
                Item::Struct(item) => {
                    self.module_scope(module)?
                        .names
                        .insert(Box::from(Text::new(&item.ident).as_str()), Symbol::Type);
                }
                Item::Enum(item) => {
                    self.module_scope(module)?
                        .names
                        .insert(Box::from(Text::new(&item.ident).as_str()), Symbol::Type);
                }
                Item::Union(item) => {
                    self.module_scope(module)?
                        .names
                        .insert(Box::from(Text::new(&item.ident).as_str()), Symbol::Type);
                }
                Item::Mod(item) => self.scan_module(item, module, file, directory)?,
                Item::Macro(item) if !item.mac.path.is_ident("macro_rules") => {
                    self.queue_macro(item, module, file, directory);
                }
                Item::Const(item) => {
                    self.module_scope(module)?.names.insert(
                        Box::<str>::from(Text::new(&item.ident).as_str()),
                        Symbol::Other,
                    );
                }
                Item::Static(item) => {
                    self.module_scope(module)?.names.insert(
                        Box::<str>::from(Text::new(&item.ident).as_str()),
                        Symbol::Other,
                    );
                }
                Item::ExternCrate(item) => {
                    let name: Box<str> = item
                        .rename
                        .as_ref()
                        .map(|v| Box::<str>::from(Text::new(&v.1).as_str()))
                        .unwrap_or_else(|| Box::<str>::from(Text::new(&item.ident).as_str()));
                    self.module_scope(module)?.imports.insert(
                        name,
                        vec![Box::<str>::from(Text::new(&item.ident).as_str())].into(),
                    );
                }
                _ => {}
            }
        }

        Ok(())
    }

    fn scan_function(
        &mut self,
        function: &ItemFn,
        module: &Names,
        file: &SourceFile,
    ) -> Result<()> {
        self.record_syntax(&function.sig, Some(&function.block), module, file);

        #[cfg(test)]
        self.functions
            .entry(function_key(function))
            .or_default()
            .insert((file.clone(), module.clone()));

        let annotated: bool = self.is_dispatch(module, &function.attrs);
        let (bundle, neutral): (Option<FeatureBundle>, bool) = if annotated {
            self.dispatch_metadata(module, &function.attrs, None)
        } else {
            (None, false)
        };

        self.has_bundles |= bundle.is_some();
        let anchor: Option<FunctionSpan> = if neutral && !self.inside_template {
            FunctionSpan::new(
                source_position(function.sig.fn_token.span.start()),
                source_position(function.block.brace_token.span.close().end()),
            )
        } else {
            None
        };

        let scope: &mut Module = self.module_scope(module)?;
        let name: Box<str> = Box::from(Text::new(&function.sig.ident).as_str());
        record_visibility(scope, &name, &function.vis);

        if !authored_call_safe(&function.sig, &function.attrs) {
            scope.unsafe_functions.insert(name.clone());
        }

        let symbol: Symbol = match (bundle, anchor) {
            (Some(bundle), _) => Symbol::FunctionBundle(Box::new(bundle)),
            (None, Some(anchor)) => Symbol::AnchoredFunction(anchor),
            (None, None) => Symbol::Function(annotated),
        };

        scope.names.insert(name, symbol);

        Ok(())
    }

    fn scan_type_alias(&mut self, item: &ItemType, module: &Names) -> Result<()> {
        let target: Option<Names> = match &*item.ty {
            Type::Path(path)
                if item.generics.params.is_empty()
                    && item.generics.where_clause.is_none()
                    && path.qself.is_none()
                    && path
                        .path
                        .segments
                        .iter()
                        .all(|segment: &PathSegment| segment.arguments.is_empty()) =>
            {
                Some(path_names(&path.path))
            }
            _ => None,
        };

        let symbol: Symbol = if conditional(&item.attrs) {
            Symbol::Other
        } else {
            target.map_or(Symbol::Other, Symbol::TypeAlias)
        };

        let name: Box<str> = Box::from(Text::new(&item.ident).as_str());
        self.module_scope(module)?.names.insert(name, symbol);

        Ok(())
    }

    fn add_use(&mut self, module: &Names, item: &ItemUse) {
        let scope = self.modules.entry(module.clone()).or_default();
        flatten_use(
            &item.tree,
            Vec::new(),
            item.leading_colon.is_some(),
            &mut scope.imports,
            &mut scope.globs,
        );
    }
}
