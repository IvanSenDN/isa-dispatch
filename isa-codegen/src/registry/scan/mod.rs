//! Discover sources and index the declarations used by ISA dispatch.

use alloc::{
    boxed::Box,
    collections::BTreeMap,
    sync::Arc,
    vec::Vec, //
};
use core::ops::{
    Deref,
    DerefMut, //
};
use proc_macro2::{
    Span,
    TokenStream, //
};
use std::path::{
    Path,
    PathBuf, //
};
use syn::{
    Error,
    Result,
    Visibility, //
};

use super::{
    Location,
    Module,
    Names,
    Registry,
    RegistryData,
    cargo::absolute,
    syntax::SyntaxKey, //
};

mod attributes;
mod declarations;
mod items;
mod macros;
mod modules;
mod packages;
mod targets;

pub(super) use attributes::conditional;
#[cfg(test)]
pub(super) use declarations::insert_syntax;

use macros::MacroInvocation;
use packages::discover_packages;

// The builder grows location storage and shares the graph's name resolution.
pub(super) struct RegistryBuilder {
    pub(super) data: RegistryData,
    pub(super) locations: Vec<Location>,
    macro_definitions: BTreeMap<Names, TokenStream>,
    pending_macros: Vec<MacroInvocation>,
    syntax_key: SyntaxKey,
    inside_template: bool,
}

impl RegistryBuilder {
    pub(in crate::registry) fn new(data: RegistryData) -> Self {
        Self {
            data,
            locations: Vec::new(),
            macro_definitions: BTreeMap::new(),
            pending_macros: Vec::new(),
            syntax_key: SyntaxKey::new(),
            inside_template: false,
        }
    }

    fn module_scope(&mut self, module: &Names) -> Result<&mut Module> {
        self.modules
            .get_mut(module)
            .ok_or_else(|| Error::new(Span::call_site(), "Missing module scope in ISA registry"))
    }
}

impl Deref for RegistryBuilder {
    type Target = RegistryData;

    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

impl DerefMut for RegistryBuilder {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.data
    }
}

impl Registry {
    /// Discover the invoking target and libraries available through its local dependencies.
    pub(super) fn scan(source: Option<&Path>, manifest: &Path) -> Result<Self> {
        let manifest: PathBuf = absolute(manifest)?;
        let (packages, files) = discover_packages(&manifest)?;
        let mut registry: RegistryBuilder = RegistryBuilder::new(RegistryData {
            files,
            ..RegistryData::default()
        });

        registry.register_dependencies(&packages);
        registry.scan_targets(&packages, source, &manifest)?;
        registry.expand_macros()?;
        registry.data.canonicalize_method_owners();
        registry.data.locations = registry.locations.into_boxed_slice();

        Ok(Self {
            graph: Arc::new(registry.data),
            context: Arc::default(),
            generated_function: None,
        })
    }
}

fn record_visibility(scope: &mut Module, name: &str, visibility: &Visibility) {
    match visibility {
        Visibility::Public(_) => {
            scope.public_names.insert(Box::from(name));
        }
        Visibility::Restricted(visibility) if visibility.path.is_ident("crate") => {
            scope.crate_visible_names.insert(Box::from(name));
        }
        _ => {}
    }
}
