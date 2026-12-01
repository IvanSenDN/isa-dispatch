//! Extend the selected AArch64 vector profile with optional features.

use alloc::string::String;
use proc_macro2::TokenStream;
use quote::quote;

use super::VectorPolicy;

impl VectorPolicy {
    pub(in crate::expand::policy) fn aarch64_request(self) -> u64 {
        if self.aarch64_bundle.is_empty() {
            0
        } else {
            self.aarch64_bundle.context(self.highest)
        }
    }

    pub(in crate::expand::policy) fn lift_aarch64(mut self, request: u64) -> Self {
        self.aarch64_bundle = self.aarch64_bundle.lift(self.highest, request);
        self
    }

    pub(in crate::expand) fn has_aarch64_extra(self) -> bool {
        !self.aarch64_bundle.is_empty()
    }

    pub(in crate::expand) fn aarch64_extra_context(self) -> u128 {
        u128::from(self.aarch64_bundle.context(self.highest))
    }

    #[cfg(test)]
    pub(in crate::expand) fn aarch64_extra_declared(self) -> bool {
        self.aarch64_bundle.declared()
    }

    pub(in crate::expand) fn aarch64_extras(self) -> impl Iterator<Item = &'static str> {
        self.aarch64_bundle.features()
    }

    pub(in crate::expand) fn aarch64_extra_features(self) -> String {
        self.aarch64_features(self.features(self.highest))
    }

    pub(in crate::expand) fn aarch64_condition_features(self) -> String {
        self.aarch64_features(self.condition_features(self.highest))
    }

    fn aarch64_features(self, base: &str) -> String {
        let capacity: usize = base.len()
            + self
                .aarch64_bundle
                .features()
                .map(|name: &str| 1 + name.len())
                .sum::<usize>();
        let mut features: String = String::with_capacity(capacity);
        features.push_str(base);

        for feature in self.aarch64_bundle.features() {
            features.push(',');
            features.push_str(feature);
        }

        features
    }

    pub(in crate::expand) fn aarch64_extra_fixed_guard(self) -> TokenStream {
        if self.aarch64_bundle.is_empty() {
            return quote!(any());
        }

        let arch: TokenStream = self.arch_guard();
        let rank: TokenStream = self.guaranteed(self.highest);
        let features: TokenStream = self.aarch64_bundle.guaranteed();

        quote!(all(#arch, target_arch = "aarch64", #rank, #features))
    }

    pub(in crate::expand) fn aarch64_extra_dynamic_guard(self) -> TokenStream {
        if self.fixed || self.aarch64_bundle.is_empty() {
            return quote!(any());
        }

        let arch: TokenStream = self.arch_guard();
        let fixed: TokenStream = self.aarch64_extra_fixed_guard();

        quote!(all(#arch, target_arch = "aarch64", not(#fixed)))
    }

    pub(in crate::expand) fn aarch64_extra_inherited(self) -> TokenStream {
        self.aarch64_bundle.inherited(self.highest)
    }
}
