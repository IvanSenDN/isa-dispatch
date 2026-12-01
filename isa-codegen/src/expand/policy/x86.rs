//! x86-64 profile selection and additional feature proofs.

use isa_core::profiles::x86::{
    FEATURES,
    RUNTIME_FEATURES,
    STABLE_FEATURES, //
};
use proc_macro2::TokenStream;
use quote::quote;

use super::DispatchPolicy;

const LEVEL_BITS: usize = u8::BITS as usize;

const _: () = assert!(STABLE_FEATURES.len() <= u128::BITS as usize - LEVEL_BITS);

// Store the level followed by the feature bits in numeric order. Keeping the
// proof as bytes internally also avoids imposing u128 alignment on the bundle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct X86Request([u8; 16]);

impl X86Request {
    pub(super) fn new(level: u8, mask: u128) -> Self {
        debug_assert_eq!(mask & u128::from(u8::MAX), 0);

        let mut bytes: [u8; 16] = (mask >> LEVEL_BITS).to_be_bytes();
        bytes[0] = level;

        Self(bytes)
    }

    pub(super) fn parts(self) -> (u8, u128) {
        (self.0[0], u128::from_be_bytes(self.0) << LEVEL_BITS)
    }
}

impl DispatchPolicy {
    pub(in crate::expand) fn highest_x86_64_level(&self) -> u8 {
        self.x86_64_ceiling
    }

    pub(in crate::expand) fn dynamic_x86_limit(&self) -> u8 {
        self.x86_64_ceiling.min(x86_ceiling(self.wide_x86_features))
    }

    pub(in crate::expand) fn fixed_only_x86_level(&self, level: u8) -> bool {
        level > self.dynamic_x86_limit()
    }

    pub(in crate::expand) fn has_explicit_x86_64_policy(&self) -> bool {
        self.x86_64_explicit
    }

    pub(in crate::expand) fn extra_mask(&self) -> u128 {
        u128::from_ne_bytes(self.x86_64_extra)
    }

    pub(in crate::expand) fn has_dynamic_x86_extra(&self) -> bool {
        !self.x86_64_fixed
            && self.extra_mask() != 0
            && !self.fixed_only_x86_level(self.x86_64_ceiling)
    }

    #[cfg(test)]
    pub(in crate::expand) fn has_declared_extra(&self) -> bool {
        self.x86_64_explicit && self.extra_mask() != 0
    }

    pub(in crate::expand) fn extra_context(&self) -> u128 {
        u128::from(self.x86_64_ceiling) | self.extra_mask()
    }

    // The proof stores the x86 level in its low byte. Include the baseline features
    // of that level when checking whether it covers the callee's extra bundle.
    pub(in crate::expand) fn inherited_extra(&self) -> TokenStream {
        let required: u128 = self.extra_mask();
        let level: u8 = self.x86_64_ceiling;

        let base: TokenStream = (level..=FEATURES.len() as u8)
            .map(|level: u8| {
                let mask: u128 = level_features(level) & required;
                quote!(#level => #mask,)
            })
            .collect();

        quote! {
            const {
                let level: u8 = __ISA_DISPATCH_PROOF as u8;
                let baseline: u128 = match level { #base _ => 0 };
                level >= #level && (__ISA_DISPATCH_PROOF | baseline) & #required == #required
            }
        }
    }

    pub(in crate::expand) fn extra_features(&self) -> impl Iterator<Item = &'static str> + '_ {
        let mask: u128 = self.extra_mask();

        STABLE_FEATURES
            .iter()
            .enumerate()
            .filter_map(move |(index, &feature)| {
                (mask & (1u128 << (LEVEL_BITS + index)) != 0).then_some(feature)
            })
    }

    pub(in crate::expand) fn extra_guard(&self) -> TokenStream {
        if !self.has_dynamic_x86_extra() {
            return quote!(any());
        }

        let dynamic: TokenStream = self.dynamic_guard();
        let guaranteed: TokenStream = self.guaranteed_extra();

        quote!(all(#dynamic, not(#guaranteed)))
    }

    // Make fixed guards disjoint by excluding the next guaranteed level.
    // The configured ceiling also covers builds that guarantee a higher level.
    pub(in crate::expand) fn fixed_guard(&self, level: u8) -> TokenStream {
        if level == 1 && self.x86_64_ceiling == 1 {
            if self.has_dynamic_versions() {
                let v2: TokenStream = guaranteed(2);
                let extra: TokenStream = self.guaranteed_extra();
                return quote!(any(#v2, #extra));
            }

            return quote!(all());
        }

        if level == 1 && !self.x86_64_fixed {
            return quote!(any());
        }

        let minimum: TokenStream = if level == 1 {
            quote!(all())
        } else {
            self.guaranteed_level(level)
        };

        if level == self.x86_64_ceiling {
            return minimum;
        }

        let next: TokenStream = self.guaranteed_level(level + 1);

        quote!(all(#minimum, not(#next)))
    }

    fn guaranteed_level(&self, level: u8) -> TokenStream {
        // The rustc arguments prove the AVX-512 part. Let cfg confirm V3.
        let cfg_level: u8 = if level == 4 && self.legacy_v4 {
            3
        } else {
            level
        };
        guaranteed(cfg_level)
    }

    pub(in crate::expand) fn dynamic_guard(&self) -> TokenStream {
        if !self.has_dynamic_versions() {
            return quote!(any());
        }

        let v2: TokenStream = guaranteed(2);

        if self.x86_64_ceiling == 1 {
            let extra: TokenStream = self.guaranteed_extra();
            return quote!(not(any(#v2, #extra)));
        }

        quote!(not(#v2))
    }

    pub(in crate::expand) fn has_dynamic_versions(&self) -> bool {
        !self.x86_64_fixed && (self.x86_64_ceiling > 1 || self.extra_mask() != 0)
    }

    pub(in crate::expand) fn variant_guard(&self, level: u8) -> TokenStream {
        let fixed: TokenStream = self.fixed_guard(level);

        if self.fixed_only_x86_level(level) {
            return fixed;
        }

        let dynamic: TokenStream = self.dynamic_guard();

        quote!(any(#fixed, #dynamic))
    }

    fn guaranteed_extra(&self) -> TokenStream {
        let conditions = self
            .extra_features()
            .map(|feature: &str| quote!(target_feature = #feature));
        quote!(all(#(#conditions),*))
    }

    pub(super) fn x86_bundle_mask(&self, level: u8, requested: u128) -> u128 {
        if self.wide_x86_features {
            return requested;
        }

        let supported: bool = (level <= 3 || self.legacy_v4)
            && STABLE_FEATURES.iter().enumerate().all(|(index, &feature)| {
                requested & (1 << (LEVEL_BITS + index)) == 0 || x86_feature_before_1_89(feature)
            });

        if supported { requested } else { 0 }
    }
}

pub(super) fn x86_ceiling(wide_features: bool) -> u8 {
    if wide_features { 4 } else { 3 }
}

// Stable names in the Rust 1.85 compiler that this macro accepts at runtime.
pub(in crate::expand) fn x86_feature_before_1_89(feature: &str) -> bool {
    matches!(
        feature,
        "adx"
            | "aes"
            | "avx"
            | "avx2"
            | "bmi1"
            | "bmi2"
            | "cmpxchg16b"
            | "f16c"
            | "fma"
            | "fxsr"
            | "lzcnt"
            | "movbe"
            | "pclmulqdq"
            | "popcnt"
            | "rdrand"
            | "rdseed"
            | "sha"
            | "sse"
            | "sse2"
            | "sse3"
            | "sse4.1"
            | "sse4.2"
            | "ssse3"
            | "xsave"
            | "xsavec"
            | "xsaveopt"
            | "xsaves"
    )
}

pub(super) fn include_feature(mask: &mut u128, selected: u8, feature: &str) -> Option<()> {
    // The runtime catalog also lists features stabilized after Rust 1.89.
    if matches!(feature, "sse4a" | "tbm") || !RUNTIME_FEATURES.contains(&feature) {
        return None;
    }

    let index: usize = STABLE_FEATURES
        .iter()
        .position(|&name: &&str| name == feature)?;
    let baseline: &str = FEATURES[usize::from(selected - 1)];

    if baseline.split(',').any(|name: &str| name == feature) {
        return Some(());
    }

    let bit: u128 = 1u128 << (LEVEL_BITS + index);

    if *mask & bit == 0 {
        *mask |= bit;

        for &required in implied_features(feature) {
            include_feature(mask, selected, required)?;
        }
    }

    Some(())
}

// Rust 1.89's x86 target-feature implication graph. Each requested feature
// can enable instructions from its prerequisites in the specialized body.
pub(in crate::expand) fn implied_features(feature: &str) -> &'static [&'static str] {
    match feature {
        "aes" | "gfni" | "kl" | "pclmulqdq" | "sha" | "sse3" => &["sse2"],
        "sse2" => &["sse"],
        "ssse3" | "sse4a" => &["sse3"],
        "sse4.1" => &["ssse3"],
        "sse4.2" => &["sse4.1"],
        "avx" => &["sse4.2"],
        "avx2" | "f16c" | "fma" | "sm3" => &["avx"],
        "avxifma" | "avxneconvert" | "avxvnni" | "avxvnniint16" | "avxvnniint8" | "sha512"
        | "sm4" => &["avx2"],
        "avx512f" => &["avx2", "fma", "f16c"],
        "avx512bw" | "avx512cd" | "avx512dq" | "avx512ifma" | "avx512vl" | "avx512vnni"
        | "avx512vp2intersect" | "avx512vpopcntdq" => &["avx512f"],
        "avx512bf16" | "avx512bitalg" | "avx512fp16" | "avx512vbmi" | "avx512vbmi2" => {
            &["avx512bw"]
        }
        "vaes" => &["avx2", "aes"],
        "vpclmulqdq" => &["avx", "pclmulqdq"],
        "widekl" => &["kl"],
        "xsavec" | "xsaveopt" | "xsaves" => &["xsave"],
        _ => &[],
    }
}

pub(super) fn level(version: &str) -> Option<u8> {
    match version {
        "v1" => Some(1),
        "v2" => Some(2),
        "v3" => Some(3),
        "v4" => Some(4),
        _ => None,
    }
}

pub(super) fn level_features(level: u8) -> u128 {
    let baseline: &str = FEATURES[usize::from(level - 1)];

    STABLE_FEATURES
        .iter()
        .enumerate()
        .fold(0, |mask: u128, (index, feature): (usize, &&str)| {
            if baseline.split(',').any(|name: &str| name == *feature) {
                mask | (1u128 << (LEVEL_BITS + index))
            } else {
                mask
            }
        })
}

fn guaranteed(level: u8) -> TokenStream {
    let features: &str = FEATURES[usize::from(level - 1)];
    let conditions = features
        .split(',')
        .map(|feature: &str| quote!(target_feature = #feature));

    quote!(all(#(#conditions),*))
}
