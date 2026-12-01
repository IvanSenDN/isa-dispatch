//! Feature-based selection for generated entry points.

#[cfg(all(
    any(target_arch = "aarch64", target_arch = "arm64ec"),
    not(target_abi = "softfloat"),
))]
mod aarch64;

#[cfg(target_arch = "x86_64")]
mod x86_64;

#[cfg(all(
    any(target_arch = "aarch64", target_arch = "arm64ec"),
    not(target_abi = "softfloat"),
))]
pub(crate) use aarch64::level;

#[cfg(target_arch = "x86_64")]
pub(crate) use x86_64::level;

#[cfg(target_has_atomic = "ptr")]
pub use crate::cache::FunctionSlot;

#[cfg(target_has_atomic = "8")]
pub use crate::cache::ProfileSlot;

use crate::supports;

#[cfg(all(target_family = "wasm", target_feature = "simd128"))]
use crate::profiles::wasm::SIMD128;

#[cfg(all(target_family = "wasm", target_feature = "simd128"))]
#[inline(always)]
pub(crate) const fn level() -> u8 {
    SIMD128
}

/// A specialization and the target features required to use it.
#[derive(Clone, Copy, Debug)]
pub struct Variant<T> {
    required: &'static [&'static str],
    value: T,
}

impl<T> Variant<T> {
    /// Associates a specialization with the full set of required features.
    pub const fn new(required: &'static [&'static str], value: T) -> Self {
        Self { required, value }
    }
}

/// Selects the first variant whose required features are all available.
///
/// Declare variants in priority order. An empty requirement set always matches
/// and can serve as the last variant when a baseline implementation is available.
pub fn select<T: Copy>(variants: &[Variant<T>]) -> Option<T> {
    select_with(variants, supports)
}

fn select_with<T: Copy>(
    variants: &[Variant<T>],
    supports_feature: impl Fn(&str) -> bool,
) -> Option<T> {
    variants
        .iter()
        .find(|variant| variant.required.iter().copied().all(&supports_feature))
        .map(|variant| variant.value)
}

/// Calls the supplied zero-argument resolvers to warm their entry-point caches.
pub fn init(resolvers: &[fn()]) {
    for resolve in resolvers {
        resolve();
    }
}

#[cfg(target_has_atomic = "ptr")]
impl FunctionSlot {
    /// Selects and caches the address of the first supported variant.
    /// If no variant matches, the cache is left as it was.
    #[cold]
    #[inline(never)]
    pub fn resolve(&self, variants: &[Variant<*mut ()>]) -> Option<*mut ()> {
        let selected: *mut () = select(variants)?;
        Some(self.publish(selected))
    }
}

#[cfg(target_has_atomic = "8")]
impl ProfileSlot {
    /// Loads the cached profile, using `fallback` when no variant matches.
    /// Pass the same variants and fallback for every access to this cache.
    /// The selected profile must be less than `u8::MAX`.
    #[inline(always)]
    pub fn get(&self, variants: &[Variant<u8>], fallback: u8) -> u8 {
        self.get_or_resolve(|| self.resolve(variants, fallback))
    }

    #[cold]
    #[inline(never)]
    fn resolve(&self, variants: &[Variant<u8>], fallback: u8) -> u8 {
        let selected: u8 = select(variants).unwrap_or(fallback);
        self.publish(selected)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_has_atomic = "ptr")]
    use super::FunctionSlot;

    #[cfg(target_has_atomic = "8")]
    use super::ProfileSlot;

    use super::{
        Variant,
        select,
        select_with, //
    };

    #[test]
    fn variants_check_every_feature_in_priority_order() {
        let variants: [Variant<u8>; 4] = [
            Variant::new(&["avx512f", "avx512vbmi"], 4),
            Variant::new(&["avx512f", "aes"], 3),
            Variant::new(&["avx512f"], 2),
            Variant::new(&[], 1),
        ];

        let selected: Option<u8> =
            select_with(&variants, |name: &str| matches!(name, "avx512f" | "aes"));
        assert_eq!(selected, Some(3));

        let fallback: Option<u8> = select_with(&variants, |name: &str| name == "aes");
        assert_eq!(fallback, Some(1));
    }

    #[test]
    fn unknown_feature_without_fallback_has_no_selection() {
        let variants: [Variant<u8>; 1] = [Variant::new(&["unknown-target-feature"], 1)];

        assert_eq!(select(&variants), None);
    }

    #[cfg(target_has_atomic = "ptr")]
    #[test]
    fn function_cache_retains_resolver_until_a_variant_matches() {
        let mut resolver_data: u8 = 0;
        let mut selected_data: u8 = 0;
        let resolver: *mut () = (&raw mut resolver_data).cast();
        let selected: *mut () = (&raw mut selected_data).cast();
        let slot: FunctionSlot = FunctionSlot::new(resolver);

        assert_eq!(
            slot.resolve(&[Variant::new(&["unknown-target-feature"], selected)]),
            None
        );
        assert_eq!(slot.load(), resolver);

        assert_eq!(slot.resolve(&[Variant::new(&[], selected)]), Some(selected));
        assert_eq!(slot.load(), selected);
    }

    #[cfg(target_has_atomic = "8")]
    #[test]
    fn profile_cache_uses_explicit_fallback() {
        let slot: ProfileSlot = ProfileSlot::new();
        let variants: [Variant<u8>; 1] = [Variant::new(&["unknown-target-feature"], 1)];

        assert_eq!(slot.get(&variants, 0), 0);
        assert_eq!(slot.get(&variants, 0), 0);
    }

    #[cfg(target_has_atomic = "8")]
    #[test]
    #[should_panic(expected = "profile ID reserved for an unresolved cache")]
    fn profile_cache_rejects_the_unresolved_marker() {
        let slot: ProfileSlot = ProfileSlot::new();
        slot.get(&[], u8::MAX);
    }
}
