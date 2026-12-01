//! Optional features attached to a ranked AArch64 profile.

use isa_core::profiles::aarch64::{
    NEON,
    RUNTIME_FEATURES,
    STABLE_FEATURES,
    SVE,
    SVE2, //
};
use proc_macro2::{
    Span,
    TokenStream, //
};
use quote::quote;
use syn::{
    Error,
    Result,
    Token,
    parse::ParseStream, //
};

use super::with_feature_name;

// The low byte remains the vector level. Feature indices are part of the
// cross-package proof and must retain their order within this protocol.
const LEVEL_BITS: usize = u8::BITS as usize;
const _: () = assert!(STABLE_FEATURES.len() + LEVEL_BITS <= u64::BITS as usize);

#[derive(Clone, Copy, Default)]
pub(super) struct Aarch64Bundle(u64);

impl Aarch64Bundle {
    pub(super) const EMPTY: Self = Self(0);

    // The profile level is stored separately here, leaving its proof bits free.
    const DECLARED: u64 = 1;
    const FEATURE_MASK: u64 = !((1 << LEVEL_BITS) - 1);

    pub(super) fn parse(input: ParseStream<'_>) -> Result<(u8, Self)> {
        let mut level: u8 = NEON;
        let mut requested: u64 = 0;
        let mut mask: u64 = 0;
        let mut first: bool = true;

        while !input.is_empty() {
            with_feature_name(input, |name: &str, span: Span| {
                match name {
                    "neon" | "v1" if first => level = NEON,
                    "sve" | "v2" if first => level = SVE,
                    "sve2" | "v3" if first => level = SVE2,
                    _ => {
                        let bit: u64 = feature_bit(name).ok_or_else(|| {
                            Error::new(span, "expected a stable runtime-detectable AArch64 feature")
                        })?;

                        if requested & bit != 0 {
                            return Err(Error::new(span, "duplicate AArch64 feature"));
                        }
                        if level < required_level(name) {
                            return Err(Error::new(
                                span,
                                "this feature requires the corresponding SVE or SVE2 base profile",
                            ));
                        }

                        requested |= bit;
                        include_feature(&mut mask, name);
                    }
                }

                Ok(())
            })?;

            first = false;
            if !input.is_empty() {
                let _: Token![,] = input.parse()?;
            }
        }

        Ok((level, Self(mask | Self::DECLARED)))
    }

    pub(super) fn lift(self, level: u8, bundle: u64) -> Self {
        if self.declared() || level != bundle as u8 {
            return self;
        }

        Self(bundle & Self::FEATURE_MASK)
    }

    pub(super) fn without_features(self) -> Self {
        Self(self.0 & Self::DECLARED)
    }

    pub(super) fn is_empty(self) -> bool {
        self.mask() == 0
    }

    pub(super) fn declared(self) -> bool {
        self.0 & Self::DECLARED != 0
    }

    fn mask(self) -> u64 {
        self.0 & Self::FEATURE_MASK
    }

    pub(super) fn context(self, level: u8) -> u64 {
        self.mask() | u64::from(level)
    }

    pub(super) fn features(self) -> impl Iterator<Item = &'static str> {
        STABLE_FEATURES
            .iter()
            .enumerate()
            .filter_map(move |(index, &name): (usize, &&str)| {
                (self.0 & (1 << (LEVEL_BITS + index)) != 0).then_some(name)
            })
    }

    pub(super) fn guaranteed(self) -> TokenStream {
        let features = self.features();
        quote!(all(#(target_feature = #features),*))
    }

    pub(super) fn inherited(self, level: u8) -> TokenStream {
        let mask: u128 = u128::from(self.mask());
        let global = self.features().map(|name: &str| {
            let bit: u128 = u128::from(feature_bit(name).expect("bundle feature"));
            quote!(| if cfg!(target_feature = #name) { #bit } else { 0 })
        });

        quote!(const { (__ISA_DISPATCH_PROOF as u8) >= #level && (__ISA_DISPATCH_PROOF #(#global)*) & #mask == #mask })
    }
}

fn feature_bit(name: &str) -> Option<u64> {
    if matches!(name, "neon" | "sve" | "sve2") || !RUNTIME_FEATURES.contains(&name) {
        return None;
    }

    STABLE_FEATURES
        .iter()
        .position(|&feature: &&str| feature == name)
        .map(|index: usize| 1 << (LEVEL_BITS + index))
}

fn required_level(name: &str) -> u8 {
    match name {
        "f32mm" | "f64mm" => SVE,
        "sve2-aes" | "sve2-bitperm" | "sve2-sha3" | "sve2-sm4" => SVE2,
        _ => NEON,
    }
}

fn include_feature(mask: &mut u64, name: &str) {
    let bit: u64 = feature_bit(name).expect("validated bundle feature");

    if *mask & bit != 0 {
        return;
    }

    *mask |= bit;

    let implied: &[&str] = match name {
        "dpb2" => &["dpb"],
        "fhm" => &["fp16"],
        "paca" => &["pacg"],
        "pacg" => &["paca"],
        "rcpc2" => &["rcpc"],
        "sha3" => &["sha2"],
        "sve2-aes" => &["aes"],
        "sve2-sha3" => &["sha3"],
        "sve2-sm4" => &["sm4"],
        _ => &[],
    };

    for &prerequisite in implied {
        include_feature(mask, prerequisite);
    }
}
