//! Resolve a method helper through its owner and inherited trait methods.

use super::super::{
    BundleSource,
    MethodOwner,
    ReceiverBorrow,
    Registry, //
};
use crate::expand::policy::FeatureBundle;
use alloc::collections::BTreeSet;
use core::iter::once;

use super::trait_key;

#[derive(Default)]
pub(crate) struct MethodResolution<'graph> {
    pub(crate) has_helper: bool,
    pub(crate) parameter_count: Option<usize>,
    pub(crate) authored_safe: bool,
    pub(crate) receiver_owned: bool,
    pub(crate) receiver_borrow: Option<ReceiverBorrow>,
    pub(crate) returns_self: bool,
    unique: Option<&'graph MethodOwner>,
}

impl MethodResolution<'_> {
    pub(crate) fn bundle_source(
        &self,
        owner: &str,
        has_bundles: bool,
    ) -> (Option<FeatureBundle>, Option<BundleSource>) {
        let Some(site) = self.unique else {
            return (None, None);
        };

        // Only a unique concrete declaration can prove its extension bundle.
        if !owner.starts_with("@type::")
            || !site.has_helper
            || !site.authored_safe
            || site.owner_path.is_some()
            || site.module.iter().skip(1).any(|name| name.contains('@'))
        {
            return (None, None);
        }

        let source: Option<BundleSource> = (has_bundles
            && site.neutral_inherent_source
            && site.owner.as_ref() == owner)
            .then(|| BundleSource {
                file: site.file.clone(),
                context: site.module.clone(),
                first: site.first,
                last: site.last,
                name: site.name.clone(),
                owner: Some(site.owner.clone()),
                generics: site.generics.clone(),
            });

        (site.bundle.as_deref().copied(), source)
    }
}

impl Registry {
    // The same candidates establish visibility of the helper, signature
    // agreement and whether its receiver and extension requirements are known.
    pub(crate) fn resolve_method(&self, owner: &str, method: &str) -> MethodResolution<'_> {
        let sites: &[MethodOwner] = self.methods_named(method);

        if sites.is_empty() {
            return MethodResolution::default();
        }

        let related: BTreeSet<Box<str>> = self.related_method_owners(owner);
        let mut sites = sites.iter().filter(|site: &&MethodOwner| {
            site.owner.as_ref() == owner || related.contains(&site.owner)
        });
        let Some(first) = sites.next() else {
            return MethodResolution::default();
        };

        let mut result: MethodResolution<'_> = MethodResolution {
            authored_safe: true,
            receiver_owned: true,
            receiver_borrow: first.receiver_borrow,
            returns_self: true,
            unique: Some(first),
            ..MethodResolution::default()
        };
        let mut concrete: Option<usize> = None;
        let mut inherited: Option<&MethodOwner> = None;
        let mut concrete_agrees: bool = true;
        let mut inherited_agrees: bool = true;
        let mut inherited_owner_unique: bool = true;
        let mut count_agrees: bool = true;

        for (index, site) in once(first).chain(sites).enumerate() {
            if index != 0 {
                result.unique = None;
            }

            result.authored_safe &= site.authored_safe;
            result.receiver_owned &= site.receiver_owned;
            result.returns_self &= site.returns_self;
            if result.receiver_borrow != site.receiver_borrow {
                result.receiver_borrow = None;
            }

            if site.has_helper {
                let count: &mut usize = result.parameter_count.get_or_insert(site.parameter_count);
                count_agrees &= *count == site.parameter_count;
            }

            if site.owner.as_ref() == owner {
                let count: &mut usize = concrete.get_or_insert(site.parameter_count);
                concrete_agrees &= site.has_helper && *count == site.parameter_count;
            } else {
                let first: &MethodOwner = inherited.get_or_insert(site);
                inherited_owner_unique &= first.owner == site.owner;
                inherited_agrees &=
                    site.has_helper && first.parameter_count == site.parameter_count;
            }
        }

        result.has_helper = concrete_agrees
            && inherited_owner_unique
            && (concrete.is_some() || inherited.is_some() && inherited_agrees);
        if !count_agrees {
            result.parameter_count = None;
        }

        result
    }

    #[cfg(test)]
    pub(crate) fn has_method(&self, owner: &str, method: &str) -> bool {
        self.resolve_method(owner, method).has_helper
    }

    #[cfg(test)]
    pub(crate) fn method_parameter_count(&self, owner: &str, method: &str) -> Option<usize> {
        self.resolve_method(owner, method).parameter_count
    }

    #[cfg(test)]
    pub(crate) fn method_is_safe(&self, owner: &str, method: &str) -> bool {
        self.resolve_method(owner, method).authored_safe
    }

    #[cfg(test)]
    pub(crate) fn method_receiver_is_owned(&self, owner: &str, method: &str) -> bool {
        self.resolve_method(owner, method).receiver_owned
    }

    #[cfg(test)]
    pub(crate) fn method_bundle(&self, owner: &str, method: &str) -> Option<FeatureBundle> {
        self.method_bundle_source(owner, method).0
    }

    #[cfg(test)]
    pub(crate) fn method_bundle_source(
        &self,
        owner: &str,
        method: &str,
    ) -> (Option<FeatureBundle>, Option<BundleSource>) {
        self.resolve_method(owner, method)
            .bundle_source(owner, self.has_bundles())
    }

    fn related_method_owners(&self, owner: &str) -> BTreeSet<Box<str>> {
        let mut owners: BTreeSet<Box<str>> = BTreeSet::new();

        if self.traits.contains_key(owner) {
            self.method_trait_owners(owner, &mut owners);
        } else if let Some(traits) = self.owner_traits.get(owner) {
            for trait_owner in traits {
                self.method_trait_owners(trait_owner, &mut owners);
            }
        }

        owners
    }

    fn method_trait_owners(&self, owner: &str, owners: &mut BTreeSet<Box<str>>) {
        let Some(info) = self.traits.get(owner) else {
            return;
        };

        if !owners.insert(Box::from(owner)) {
            return;
        }

        for path in &info.supertraits {
            for parent in self.resolve(&info.module, path, None) {
                let key: Box<str> = trait_key(&parent);
                self.method_trait_owners(&key, owners);
            }
        }
    }
}
