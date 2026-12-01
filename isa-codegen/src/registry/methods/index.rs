//! Index concrete owners and canonicalize their trait relations.

use super::super::{
    MethodOwner,
    Module,
    Names,
    RegistryData,
    Symbol,
    TraitImplementation,
    resolve::{
        Matches,
        is_numeric_primitive, //
    }, //
};
use alloc::vec::Vec;
use core::mem::take;

use super::{
    trait_key,
    type_key, //
};

impl RegistryData {
    pub(in crate::registry) fn methods_named(&self, name: &str) -> &[MethodOwner] {
        let start: usize = self
            .method_owners
            .partition_point(|site: &MethodOwner| site.name.as_ref() < name);
        let remaining: &[MethodOwner] = &self.method_owners[start..];
        let length: usize =
            remaining.partition_point(|site: &MethodOwner| site.name.as_ref() == name);
        &remaining[..length]
    }

    pub(in crate::registry) fn canonicalize_method_owners(&mut self) {
        let mut sites: Vec<MethodOwner> = take(&mut self.method_owners);

        for site in &mut sites {
            let owner: Option<Box<str>> = site
                .owner_path
                .as_ref()
                .and_then(|path: &Names| self.resolve_type(&site.module, path, None));

            if let Some(owner) = owner {
                site.owner = owner;
                site.owner_path = None;
            }
        }

        // A type alias can make distinct scanned entries refer to the same owner.
        sites.sort_unstable();
        sites.dedup();
        self.method_owners = sites;

        self.from_targets.sort_unstable();
        self.from_targets.dedup();

        let mut implementations: Vec<TraitImplementation> = take(&mut self.trait_implementations);
        implementations.sort_unstable();
        implementations.dedup();

        for implementation in implementations {
            let TraitImplementation {
                module,
                target,
                trait_path,
            } = implementation;

            let Some(owner) = self.resolve_type(&module, &target, None) else {
                continue;
            };

            let matches: Matches = self.resolve_matches(&module, &trait_path, None, None);

            let Some(path) = matches.unique() else {
                continue;
            };
            let trait_owner: Box<str> = trait_key(path);

            if self.traits.contains_key(&trait_owner) {
                self.owner_traits
                    .entry(owner)
                    .or_default()
                    .insert(trait_owner);
            }
        }
    }

    pub(super) fn resolve_type(
        &self,
        module: &Names,
        path: &[Box<str>],
        scope: Option<&Module>,
    ) -> Option<Box<str>> {
        let found: Matches = self.resolve_matches(module, path, scope, None);
        let target: &Names = found.unique()?;
        let (name, parent) = target.split_last()?;

        let known: bool = if parent.is_empty() {
            is_numeric_primitive(name)
        } else {
            matches!(
                self.modules.get(parent)?.names.get(name),
                Some(Symbol::Type)
            )
        };

        known.then(|| type_key(target))
    }
}
