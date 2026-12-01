//! Compiler and runtime support for feature checks in authored branches.

use super::feature::Feature;
use isa_core::profiles::{
    aarch64::{
        RUNTIME_FEATURES as AARCH64_FEATURES,
        STABLE_FEATURES as AARCH64_STABLE_FEATURES, //
    },
    compiler::{
        AT_LEAST_1_89,
        AT_LEAST_1_93,
        AT_LEAST_1_94, //
    },
    loongarch::{
        RUNTIME_FEATURES as LOONGARCH_FEATURES,
        STABLE_FEATURES as LOONGARCH_STABLE_FEATURES, //
    },
    riscv::{
        DISPATCH_EXTENSIONS,
        DISPATCH_EXTENSIONS_BEFORE_1_94,
        dispatch_requirements,
        dispatch_runtime_detectable, //
    },
    s390x::RUNTIME_FEATURES as S390X_FEATURES,
    target_features,
    x86::{
        RUNTIME_FEATURES as X86_RUNTIME_FEATURES,
        STABLE_FEATURES as X86_STABLE_FEATURES, //
    }, //
};
use proc_macro2::{
    Span,
    TokenStream, //
};
use quote::quote;

use alloc::{
    string::String,
    vec::Vec, //
};

use crate::expand::policy::{
    x86_feature_before_1_89,
    x86_implied_features, //
};

pub(super) use crate::ARCHITECTURES;

pub(super) fn detector_architectures(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "is_x86_feature_detected" => &["x86", "x86_64"],
        "is_arm_feature_detected" => &["arm"],
        "is_aarch64_feature_detected" => &["aarch64", "arm64ec"],
        "is_loongarch_feature_detected" => &["loongarch64"],
        "is_riscv_feature_detected" => &["riscv32", "riscv64"],
        "is_powerpc_feature_detected" => &["powerpc"],
        "is_powerpc64_feature_detected" => &["powerpc64"],
        "is_mips_feature_detected" => &["mips", "mips32r6"],
        "is_mips64_feature_detected" => &["mips64", "mips64r6"],
        "is_s390x_feature_detected" => &["s390x"],
        _ => return None,
    })
}

pub(super) fn knows_feature(arch: &str, feature: &str) -> bool {
    target_features(arch).is_some_and(|catalog: &[&str]| catalog.contains(&feature))
}

pub(super) fn prerequisites(arch: &str, feature: &str) -> Vec<&'static str> {
    let mut required: Vec<&str> = Vec::new();
    collect_prerequisites(arch, feature, feature, &mut required);
    required
}

fn collect_prerequisites(
    arch: &str,
    feature: &str,
    requested: &str,
    required: &mut Vec<&'static str>,
) {
    for &name in direct_prerequisites(arch, feature) {
        if name != requested && !required.contains(&name) {
            required.push(name);
            collect_prerequisites(arch, name, requested, required);
        }
    }
}

fn direct_prerequisites(arch: &str, feature: &str) -> &'static [&'static str] {
    match (arch, feature) {
        ("x86" | "x86_64", _) => x86_implied_features(feature),
        ("aarch64" | "arm64ec", _) => aarch64_prerequisites(feature),
        ("arm", "neon") => &["d32", "fp64", "fpregs", "vfp3"],
        ("riscv32" | "riscv64", _) => dispatch_requirements(feature),
        ("loongarch32" | "loongarch64", "d") => &["f"],
        ("loongarch32" | "loongarch64", "lsx") => &["d"],
        ("loongarch32" | "loongarch64", "lasx") => &["lsx"],
        ("mips" | "mips32r6" | "mips64" | "mips64r6", "msa") => &["fp64"],
        ("powerpc" | "powerpc64", "vsx") => &["altivec"],
        ("powerpc" | "powerpc64", "power8-altivec") => &["altivec"],
        ("powerpc" | "powerpc64", "power8-crypto" | "power9-altivec") => &["power8-altivec"],
        ("powerpc" | "powerpc64", "power8-vector") => &["vsx", "power8-altivec"],
        ("powerpc" | "powerpc64", "power9-vector") => &["power8-vector", "power9-altivec"],
        ("s390x", "nnp-assist" | "vector-enhancements-1" | "vector-packed-decimal") => &["vector"],
        ("s390x", "vector-enhancements-2") => &["vector-enhancements-1"],
        ("s390x", "vector-enhancements-3") => &["vector-enhancements-2"],
        ("s390x", "vector-packed-decimal-enhancement") => &["vector-packed-decimal"],
        ("s390x", "vector-packed-decimal-enhancement-2") => &["vector-packed-decimal-enhancement"],
        ("s390x", "vector-packed-decimal-enhancement-3") => {
            &["vector-packed-decimal-enhancement-2"]
        }
        _ => &[],
    }
}

fn aarch64_prerequisites(feature: &str) -> &'static [&'static str] {
    match feature {
        "aes" | "dotprod" | "fcma" | "fp16" | "jsconv" | "rdm" | "sha2" | "sm4" => &["neon"],
        "dpb2" => &["dpb"],
        "fhm" | "sve" => &["fp16"],
        "f32mm" | "f64mm" | "sve2" => &["sve"],
        "paca" => &["pacg"],
        "pacg" => &["paca"],
        "rcpc2" => &["rcpc"],
        "sha3" => &["sha2"],
        "sve2-aes" => &["sve2", "aes"],
        "sve2-bitperm" => &["sve2"],
        "sve2-sha3" => &["sve2", "sha3"],
        "sve2-sm4" => &["sve2", "sm4"],
        _ => &[],
    }
}

pub(super) fn attribute_features(arch: &str, features: &[Feature]) -> String {
    let pair: Option<&str> = if matches!(arch, "aarch64" | "arm64ec") {
        let paca: bool = features
            .iter()
            .any(|feature: &Feature| feature.name() == "paca");
        let pacg: bool = features
            .iter()
            .any(|feature: &Feature| feature.name() == "pacg");

        // rustc requires the pointer authentication features to be set together.
        match (paca, pacg) {
            (true, false) => Some("pacg"),
            (false, true) => Some("paca"),
            _ => None,
        }
    } else {
        None
    };

    let names = features.iter().map(Feature::name).chain(pair);
    let capacity: usize = names
        .clone()
        .map(|name: &str| name.len() + 1)
        .sum::<usize>();
    let mut attribute: String = String::with_capacity(capacity.saturating_sub(1));

    for (index, name) in names.enumerate() {
        if index != 0 {
            attribute.push(',');
        }
        attribute.push_str(name);
    }

    attribute
}

fn has_runtime_detector(arch: &str, feature: &str) -> bool {
    match arch {
        "riscv32" | "riscv64" => dispatch_runtime_detectable(feature),
        _ => runtime_feature(arch, feature),
    }
}

pub(super) fn runtime_requirements(arch: &str, requested: &[Feature]) -> Vec<Feature> {
    let mut required: Vec<Feature> = requested.to_vec();
    extend_runtime_requirements(arch, requested, &mut required);

    required
}

fn extend_runtime_requirements(arch: &str, features: &[Feature], required: &mut Vec<Feature>) {
    for feature in features {
        let feature_name: &str = feature.name();
        let implied: Vec<&str> = prerequisites(arch, feature_name);

        let inherits_sse: bool = inherits_sse(arch, feature_name, &implied);

        for name in implied {
            if covered_sse(inherits_sse, name) {
                continue;
            }

            if has_runtime_detector(arch, name)
                && !required.iter().any(|known: &Feature| known.name() == name)
            {
                required.push(Feature::known(name, feature.span()));
            }
        }
    }
}

pub(super) fn complete_ranked_features(
    arch: &str,
    guaranteed: &mut Vec<Feature>,
    required: &mut Vec<Feature>,
) -> TokenStream {
    let detect: bool = !required.is_empty();
    let mut added: Vec<Feature> = Vec::new();
    let mut needs_build: Vec<&str> = Vec::new();

    for feature in guaranteed.iter() {
        let span: Span = feature.span();
        let feature: &str = feature.name();
        let implied: Vec<&str> = prerequisites(arch, feature);
        let inherits_sse: bool = inherits_sse(arch, feature, &implied);

        for name in implied {
            let runtime: bool = has_runtime_detector(arch, name);

            // NEON detection already establishes its ARMv7-A VFP prerequisites.
            if !runtime && arch != "arm" && !needs_build.contains(&name) {
                needs_build.push(name);
            }

            if detect
                && runtime
                && !covered_sse(inherits_sse, name)
                && !required.iter().any(|known: &Feature| known.name() == name)
            {
                required.push(Feature::known(name, span));
            }

            if !guaranteed
                .iter()
                .chain(&added)
                .any(|known: &Feature| known.name() == name)
            {
                added.push(Feature::known(name, Span::call_site()));
            }
        }
    }

    guaranteed.extend(added);
    quote!(all(#(target_feature = #needs_build),*))
}

fn inherits_sse(arch: &str, feature: &str, implied: &[&str]) -> bool {
    matches!(arch, "x86" | "x86_64") && (feature == "sse4.1" || implied.contains(&"sse4.1"))
}

fn covered_sse(inherits_sse: bool, feature: &str) -> bool {
    // CPUs with SSE4.1 already implement the preceding SSE instruction sets.
    inherits_sse && matches!(feature, "ssse3" | "sse3" | "sse2" | "sse")
}

fn prerequisite_guard(arch: &str, features: &[Feature]) -> TokenStream {
    // ARMv7-A NEON includes the VFPv3 floating-point unit and its 32 D registers.
    // Detection of NEON establishes those capabilities even on a VFP-D16 build.
    if arch == "arm" {
        return quote!(all());
    }

    let mut needs_build: Vec<&str> = Vec::new();

    for feature in features {
        for required in prerequisites(arch, feature.name()) {
            if !has_runtime_detector(arch, required) && !needs_build.contains(&required) {
                needs_build.push(required);
            }
        }
    }

    quote!(all(#(target_feature = #needs_build),*))
}

pub(super) fn runtime_gate(arch: &str, features: &[Feature]) -> Option<TokenStream> {
    if !features
        .iter()
        .all(|feature: &Feature| runtime_feature(arch, feature.name()))
    {
        return None;
    }

    let platform: TokenStream = match arch {
        "x86_64" => quote!(all()),
        "x86" => quote!(all(target_feature = "sse", target_feature = "sse2")),
        "aarch64" | "arm64ec" => quote!(not(target_abi = "softfloat")),
        "s390x" => quote!(all(target_os = "linux", not(target_abi = "softfloat"))),
        "arm" => quote!(all(
            target_feature = "v7",
            any(target_os = "linux", target_os = "android")
        )),
        "riscv32" | "riscv64" | "loongarch64" | "powerpc" | "powerpc64" => {
            quote!(target_os = "linux")
        }
        "mips" | "mips32r6" | "mips64" | "mips64r6" => {
            quote!(all(target_os = "linux", target_feature = "fp64"))
        }
        _ => return None,
    };

    let prerequisites: TokenStream = prerequisite_guard(arch, features);
    Some(quote!(all(target_has_atomic = "ptr", #platform, #prerequisites)))
}

fn runtime_feature(arch: &str, feature: &str) -> bool {
    match arch {
        "x86" | "x86_64" => {
            X86_RUNTIME_FEATURES.contains(&feature)
                && X86_STABLE_FEATURES.contains(&feature)
                && !matches!(feature, "sse4a" | "tbm")
                && (AT_LEAST_1_89 || x86_feature_before_1_89(feature))
        }
        "aarch64" | "arm64ec" => {
            AARCH64_FEATURES.contains(&feature) && AARCH64_STABLE_FEATURES.contains(&feature)
        }
        "arm" => cfg!(nightly_features) && feature == "neon",
        "loongarch64" => {
            AT_LEAST_1_89
                && LOONGARCH_FEATURES.contains(&feature)
                && LOONGARCH_STABLE_FEATURES.contains(&feature)
        }
        "riscv32" | "riscv64" => {
            let limit: usize = if AT_LEAST_1_94 {
                DISPATCH_EXTENSIONS.len()
            } else {
                DISPATCH_EXTENSIONS_BEFORE_1_94
            };

            DISPATCH_EXTENSIONS[..limit].contains(&feature) && dispatch_runtime_detectable(feature)
        }
        "powerpc" | "powerpc64" => {
            cfg!(nightly_features)
                && matches!(
                    feature,
                    "altivec"
                        | "vsx"
                        | "power8-vector"
                        | "power8-altivec"
                        | "power8-crypto"
                        | "power9-vector"
                        | "power9-altivec"
                )
        }
        "mips" | "mips32r6" | "mips64" | "mips64r6" => cfg!(nightly_features) && feature == "msa",
        "s390x" => AT_LEAST_1_93 && S390X_FEATURES.contains(&feature),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;
    use proc_macro2::Span;

    use super::{
        Feature,
        prerequisites,
        runtime_requirements, //
    };

    #[test]
    fn sse41_keeps_lower_instruction_proofs_without_extra_queries() {
        let sse41: Feature = Feature::known("sse4.1", Span::call_site());
        assert!(prerequisites("x86_64", "sse4.1").contains(&"ssse3"));

        let required: Vec<Feature> = runtime_requirements("x86_64", &[sse41]);
        let names: Vec<&str> = required.iter().map(Feature::name).collect();

        assert_eq!(names, ["sse4.1"]);
    }
}
