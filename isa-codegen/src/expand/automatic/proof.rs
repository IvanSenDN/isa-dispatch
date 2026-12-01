//! Check whether the first candidate is established by the caller's ISA proof.

use alloc::vec::Vec;
use isa_core::profiles::{
    aarch64::{
        NEON,
        STABLE_FEATURES as AARCH64_FEATURES,
        SVE,
        SVE2, //
    },
    riscv::DISPATCH_EXTENSIONS,
    x86::{
        FEATURES as X86_LEVELS,
        STABLE_FEATURES as X86_FEATURES, //
    }, //
};
use proc_macro2::TokenStream as Tokens;
use quote::quote;

use super::{
    feature::Feature,
    targets::prerequisites, //
};

pub(super) fn inherited(arch: &str, required: &[Feature]) -> Option<Tokens> {
    if !matches!(
        arch,
        "x86_64" | "aarch64" | "arm64ec" | "riscv32" | "riscv64"
    ) {
        return None;
    }

    let conditions: Vec<Tokens> = required
        .iter()
        .map(|feature: &Feature| {
            let name: &str = feature.name();
            let proof: Tokens = match arch {
                "x86_64" => x86_64(name),
                "aarch64" | "arm64ec" => aarch64(name),
                _ => riscv(arch, name),
            };

            quote!(::core::cfg!(target_feature = #feature) || #proof)
        })
        .collect();

    Some(quote!(const { true #(&& (#conditions))* }))
}

pub(super) fn context(arch: &str, features: &[Feature]) -> Option<u128> {
    if !matches!(
        arch,
        "x86_64" | "aarch64" | "arm64ec" | "riscv32" | "riscv64"
    ) {
        return None;
    }

    let owns = |name: &str| {
        features
            .iter()
            .any(|feature: &Feature| feature.name() == name)
    };

    let encode = |names: &[&str], offset: usize| {
        names
            .iter()
            .enumerate()
            .fold(0, |mask: u128, (index, feature): (usize, &&str)| {
                if owns(feature) {
                    mask | (1_u128 << (index + offset))
                } else {
                    mask
                }
            })
    };

    Some(match arch {
        "x86_64" => {
            let level: usize = X86_LEVELS
                .iter()
                .rposition(|level: &&str| level.split(',').all(owns))
                .map_or(0, |index: usize| index + 1);

            u128::from(u8::try_from(level).ok()?) | encode(X86_FEATURES, u8::BITS as usize)
        }
        "aarch64" | "arm64ec" => {
            let level: u8 = if owns("sve2") {
                SVE2
            } else if owns("sve") {
                SVE
            } else {
                NEON
            };

            u128::from(level) | encode(AARCH64_FEATURES, u8::BITS as usize)
        }
        "riscv32" | "riscv64" => encode(DISPATCH_EXTENSIONS, 0),
        _ => return None,
    })
}

fn x86_64(feature: &str) -> Tokens {
    let levels = X86_LEVELS
        .iter()
        .enumerate()
        .filter(|(_, features): &(usize, &&str)| holds("x86_64", features, feature))
        .map(|(index, _): (usize, &&str)| u8::try_from(index + 1).expect("valid x86 level"));

    let in_level: Tokens = quote!(false #(|| (__ISA_DISPATCH_PROOF as u8) == #levels)*);
    let extras: Tokens = mask("x86_64", feature, X86_FEATURES, u8::BITS as usize);

    quote!((#in_level) || #extras)
}

fn aarch64(feature: &str) -> Tokens {
    let profiles: [(u8, &str); 3] = [(NEON, "neon"), (SVE, "neon,sve"), (SVE2, "neon,sve,sve2")];
    let levels = profiles
        .into_iter()
        .filter_map(|(level, features): (u8, &str)| {
            holds("aarch64", features, feature).then_some(level)
        });

    let in_level: Tokens = quote!(false #(|| (__ISA_DISPATCH_PROOF as u8) == #levels)*);
    let extras: Tokens = mask("aarch64", feature, AARCH64_FEATURES, u8::BITS as usize);

    quote!((#in_level) || #extras)
}

fn riscv(arch: &str, feature: &str) -> Tokens {
    mask(arch, feature, DISPATCH_EXTENSIONS, 0)
}

fn mask(arch: &str, feature: &str, names: &[&str], offset: usize) -> Tokens {
    let bits: u128 =
        names
            .iter()
            .enumerate()
            .fold(0, |bits: u128, (index, enabled): (usize, &&str)| {
                if holds(arch, enabled, feature) {
                    bits | (1_u128 << (index + offset))
                } else {
                    bits
                }
            });

    quote!((__ISA_DISPATCH_PROOF & #bits) != 0)
}

fn holds(arch: &str, configured: &str, feature: &str) -> bool {
    configured
        .split(',')
        .any(|enabled: &str| enabled == feature || prerequisites(arch, enabled).contains(&feature))
}
