use alloc::vec::Vec;
use isa_core::profiles::{
    aarch64::{
        NEON,
        SVE,
        SVE2, //
    },
    loongarch::{
        LASX,
        LSX, //
    }, //
};
use proc_macro2::TokenStream;
use quote::quote;

use super::{
    Architecture,
    DispatchPolicy,
    Environment,
    FeatureBundle,
    RiscvPolicy,
    VectorPolicies,
    VectorPolicy, //
};

#[test]
fn environment_caps_explicit_profiles_and_disables_runtime_dispatch() {
    let mut default: DispatchPolicy = DispatchPolicy::for_tests(3, false);
    default.environment =
        Environment::parse("x86_64=v2,aarch64=v1,s390x=v1,wasm=v2,riscv_vector=v1").unwrap();
    default.environment.fixed = true;

    let policy: DispatchPolicy = DispatchPolicy::parse(
        quote!(
            x86_64(v3, aes),
            aarch64(v2, f32mm),
            s390x(v5),
            wasm(v3),
            riscv(v(v3))
        ),
        default,
    )
    .unwrap();

    assert_eq!(policy.highest_x86_64_level(), 2);
    assert_eq!(policy.extra_mask(), 0);
    assert_eq!(
        policy.dynamic_guard().to_string(),
        quote!(any()).to_string()
    );
    assert_eq!(policy.aarch64().highest_level(), NEON);
    assert!(!policy.aarch64().has_aarch64_extra());
    assert!(policy.vectors()[2].base_only());
    assert_eq!(policy.wasm_profiles().next_back(), Some("simd128"));
    assert_eq!(policy.riscv()[1].vector_profiles().count(), 1);

    for vector in policy.vectors() {
        assert_eq!(
            vector.dynamic_guard().to_string(),
            quote!(any()).to_string()
        );
    }

    let bitmanip: DispatchPolicy = DispatchPolicy::parse(quote!(riscv(b)), policy).unwrap();
    assert_eq!(
        bitmanip.riscv()[1].dynamic_guard().to_string(),
        quote!(any()).to_string()
    );
    assert_ne!(
        bitmanip.riscv()[1].fixed_guard().to_string(),
        quote!(any()).to_string()
    );
}

#[test]
fn environment_validates_global_and_architecture_specific_ceilings() {
    let maximum: Environment = Environment::parse(" v2 ").unwrap();
    assert_eq!(maximum.maximum(Architecture::Loongarch64), 2);

    let named: Environment = Environment::parse("s390x=v5, wasm=v2").unwrap();
    assert_eq!(named.maximum(Architecture::S390x), 5);
    assert_eq!(named.maximum(Architecture::X86_64), u8::MAX);

    for invalid in [
        "",
        "v0",
        "x86_64=v5",
        "arm64ec=v2",
        "riscv_b=v1",
        "wasm=v2,wasm=v1",
    ] {
        assert!(Environment::parse(invalid).is_err());
    }
}

#[test]
fn one_bundle_keeps_the_base_level() {
    let policy: DispatchPolicy = DispatchPolicy::parse(
        quote!(x86(v3, aes, aes, avx2,)),
        DispatchPolicy::for_tests(2, false),
    )
    .unwrap();

    assert_eq!(policy.highest_x86_64_level(), 3);
    assert_eq!(policy.extra_context(), policy.extra_mask() | 3);
    assert_eq!(policy.extra_features().collect::<Vec<_>>(), ["aes"]);
}

#[test]
fn bundle_checks_compiler_prerequisites() {
    let policy: DispatchPolicy = DispatchPolicy::parse(
        quote!(x86(v1, "sse4.2")),
        DispatchPolicy::for_tests(3, false),
    )
    .unwrap();

    assert!(policy.has_dynamic_versions());
    assert_eq!(
        policy.extra_features().collect::<Vec<_>>(),
        ["sse3", "sse4.1", "sse4.2", "ssse3"]
    );
}

#[test]
fn older_compiler_keeps_v3_and_disables_unavailable_bundles_whole() {
    let mut legacy: DispatchPolicy = DispatchPolicy::for_tests(3, false);
    legacy.wide_x86_features = false;

    let v4: DispatchPolicy = DispatchPolicy::parse(quote!(x86(v4, aes)), legacy).unwrap();
    assert_eq!(v4.highest_x86_64_level(), 3);
    assert_eq!(v4.extra_mask(), 0);

    let mixed: TokenStream = quote!(x86(v3, aes, gfni));
    let explicit: DispatchPolicy = DispatchPolicy::parse(mixed.clone(), legacy).unwrap();
    assert_eq!(explicit.extra_mask(), 0);
    assert_eq!(
        legacy
            .lift(DispatchPolicy::declared_bundle(mixed))
            .extra_mask(),
        0
    );

    let aes: DispatchPolicy = DispatchPolicy::parse(quote!(x86(v3, aes)), legacy).unwrap();
    assert_eq!(aes.extra_features().collect::<Vec<_>>(), ["aes"]);
}

#[test]
fn older_compiler_uses_v4_only_when_guaranteed_by_the_build() {
    let mut legacy: DispatchPolicy = DispatchPolicy::for_tests(3, false);
    legacy.wide_x86_features = false;
    legacy.legacy_v4 = true;

    let v4: DispatchPolicy = DispatchPolicy::parse(quote!(x86(v4, aes)), legacy).unwrap();
    assert_eq!(v4.highest_x86_64_level(), 4);
    assert_eq!(v4.dynamic_x86_limit(), 3);
    assert_eq!(
        v4.variant_guard(4).to_string(),
        v4.fixed_guard(4).to_string()
    );
    assert_eq!(v4.extra_guard().to_string(), quote!(any()).to_string());

    let capped: DispatchPolicy = DispatchPolicy::parse(quote!(x86(v2)), v4).unwrap();
    assert_eq!(capped.highest_x86_64_level(), 2);
}

#[test]
fn bundle_requires_stable_compiler_and_detector_support() {
    let inherited: DispatchPolicy = DispatchPolicy::for_tests(3, false);

    for unsupported in [
        quote!(x86(v3, tsc)),
        quote!(x86(v3, sse4a)),
        quote!(x86(v3, unknown)),
    ] {
        assert!(DispatchPolicy::parse(unsupported, inherited).is_err());
    }
}

#[test]
fn combined_profiles_keep_architecture_specific_inheritance() {
    let ordinary: DispatchPolicy = DispatchPolicy::for_tests(3, false);
    let options: TokenStream = quote!(
        aarch64(sve2),
        loongarch64(lasx),
        s390x("vector-enhancements-3"),
        x86(avx2),
        x86_64(v4, aes),
        powerpc("power9-vector"),
        mips(msa),
        loongarch32(lasx)
    );
    let parent: DispatchPolicy = DispatchPolicy::parse(options.clone(), ordinary).unwrap();
    let child: DispatchPolicy = DispatchPolicy::parse(quote!(aarch64(sve)), parent).unwrap();
    let loongarch: DispatchPolicy =
        DispatchPolicy::parse(quote!(loongarch64(lsx)), parent).unwrap();
    let capped: DispatchPolicy = DispatchPolicy::parse(quote!(x86(v2)), parent).unwrap();
    let bundle: FeatureBundle = DispatchPolicy::declared_bundle(options).unwrap();

    assert_eq!(
        ordinary.vectors().map(VectorPolicy::highest_level),
        [NEON, LSX, 2, 1, NEON, 1, 1, LSX]
    );
    assert_eq!(
        child.vectors().map(VectorPolicy::highest_level),
        [SVE, LASX, 4, 3, NEON, 4, 1, LASX]
    );
    assert_eq!(child.highest_x86_64_level(), 4);
    assert_eq!(child.extra_mask(), bundle.x86_64().1);
    assert_eq!(
        loongarch.vectors().map(VectorPolicy::highest_level),
        [SVE2, LSX, 4, 3, NEON, 4, 1, LASX]
    );
    assert_eq!(loongarch.extra_mask(), bundle.x86_64().1);
    assert_eq!(
        capped.vectors().map(VectorPolicy::highest_level),
        [SVE2, LASX, 4, 3, NEON, 4, 1, LASX]
    );
    assert_eq!(capped.highest_x86_64_level(), 2);
    assert_eq!(capped.extra_mask(), 0);

    let x86: DispatchPolicy = DispatchPolicy::parse(quote!(x86("sse4.2")), parent).unwrap();
    assert_eq!(
        x86.vectors().map(VectorPolicy::highest_level),
        [SVE2, LASX, 4, 2, NEON, 4, 1, LASX]
    );
    assert_eq!(x86.extra_mask(), bundle.x86_64().1);

    let s390x: DispatchPolicy =
        DispatchPolicy::parse(quote!(s390x("vector-enhancements-1")), parent).unwrap();
    assert_eq!(
        s390x.vectors().map(VectorPolicy::highest_level),
        [SVE2, LASX, 2, 3, NEON, 4, 1, LASX]
    );
    assert_eq!(s390x.extra_mask(), bundle.x86_64().1);
}

#[test]
fn arm_extras_preserve_base_rank_and_implied_features() {
    let default: DispatchPolicy = DispatchPolicy::for_tests(3, false);
    let options: TokenStream = quote!(aarch64(sve2, "sve2-aes", fhm));
    let policy: DispatchPolicy = DispatchPolicy::parse(options, default).unwrap();

    assert_eq!(policy.aarch64().highest_level(), SVE2);
    assert_eq!(
        policy.aarch64().aarch64_extra_features(),
        "sve2,aes,fhm,fp16,sve2-aes"
    );
    assert!(DispatchPolicy::parse(quote!(aarch64(neon, "sve2-aes")), default).is_err());

    let request: Option<FeatureBundle> = DispatchPolicy::declared_bundle(quote!(aarch64(aes)));
    let inherited: DispatchPolicy = default.lift(request);
    assert_eq!(inherited.aarch64().aarch64_extra_features(), "neon,aes");
    assert!(!inherited.aarch64().aarch64_extra_declared());

    let capped: DispatchPolicy = DispatchPolicy::parse(quote!(aarch64(neon)), default).unwrap();
    assert!(!capped.lift(request).aarch64().has_aarch64_extra());
}

#[test]
fn numbered_profiles_match_the_cumulative_feature_sets() {
    let default: DispatchPolicy = DispatchPolicy::for_tests(3, false);
    let policy: DispatchPolicy = DispatchPolicy::parse(
        quote!(
            x86_64(v4),
            x86_32(v3),
            aarch64(v3),
            arm64ec(v1),
            armv7(v2),
            loongarch32(v3),
            loongarch64(v3),
            powerpc(v5),
            mips(v2),
            s390x(v5),
            wasm(v3)
        ),
        default,
    )
    .unwrap();
    let [arm, loong64, s390x, x86, armv7, powerpc, mips, loong32]: VectorPolicies =
        policy.vectors();

    for (vector, highest) in [
        (arm, "sve2"),
        (loong64, "lasx"),
        (s390x, "vector-enhancements-3"),
        (x86, "avx2"),
        (armv7, "neon"),
        (powerpc, "power9-vector"),
        (mips, "msa"),
        (loong32, "lasx"),
    ] {
        assert!(
            vector
                .condition_features(vector.highest_level())
                .split(',')
                .any(|feature: &str| feature == highest)
        );
    }

    assert_eq!(policy.highest_x86_64_level(), 4);
    assert_eq!(
        policy.wasm_profiles().next_back(),
        Some("simd128,relaxed-simd")
    );

    let base: DispatchPolicy = DispatchPolicy::parse(
        quote!(
            armv7(v1),
            loongarch32(v1),
            loongarch64(v1),
            powerpc(v1),
            mips(v1),
            s390x(v1),
            wasm(v1)
        ),
        policy,
    )
    .unwrap();
    assert_eq!(
        base.vectors().map(VectorPolicy::base_only),
        [false, true, true, false, true, true, true, true]
    );
    assert_eq!(base.wasm_profiles().count(), 0);
}

#[test]
fn riscv_branches_keep_bitmanip_and_vectors_independent() {
    let default: DispatchPolicy = DispatchPolicy::for_tests(3, false);
    let bitmanip: DispatchPolicy = DispatchPolicy::parse(quote!(riscv(b)), default).unwrap();
    let vector: DispatchPolicy = DispatchPolicy::parse(quote!(riscv(v(v2))), bitmanip).unwrap();

    for profile in bitmanip.riscv() {
        assert_eq!(profile.attribute_features(), "zba,zbb,zbs");
        assert_eq!(profile.condition_features(), "zba,zbb,zbs,b");
        assert_eq!(profile.vector_profiles().count(), 0);
    }

    for profile in vector.riscv() {
        assert_eq!(profile.mask(), 0);
        assert_eq!(
            profile.vector_profiles().collect::<Vec<&str>>(),
            ["zve32x,zvl32b", "zve32x,zvl32b,zve64x,zvl64b",]
        );
    }
}

#[test]
fn duplicate_or_invalid_architecture_profiles_are_rejected() {
    let ordinary: DispatchPolicy = DispatchPolicy::for_tests(3, false);

    for invalid in [
        quote!(x86(v2), x86(v3)),
        quote!(x86(v2), x86_64(v3)),
        quote!(x86(sse2), x86(avx2)),
        quote!(x86("sse4.1")),
        quote!(aarch64(sve), aarch64(sve2)),
        quote!(aarch64(sve, sve2)),
        quote!(aarch64(amx)),
        quote!(loongarch64(lsx), loongarch64(lasx)),
        quote!(loongarch64(lsx, lasx)),
        quote!(loongarch64(neon)),
        quote!(s390x(vector), s390x("vector-enhancements-1")),
        quote!(s390x("vector-enhancements-4")),
        quote!(riscv32(zbb), riscv32(zbs)),
        quote!(riscv64(zbb, zbb)),
        quote!(riscv64(v)),
        quote!(riscv64(rva23u64)),
        quote!(riscv(b, v(v1))),
        quote!(riscv(b), riscv32(zba)),
        quote!(riscv(v(v4))),
        quote!(x86_32(v4)),
        quote!(arm64ec(v2)),
        quote!(armv7(v3)),
        quote!(wasm(v4)),
    ] {
        assert!(DispatchPolicy::parse(invalid, ordinary).is_err());
    }
}

#[test]
fn riscv_bundles_inherit_and_lift_per_width() {
    let ordinary: DispatchPolicy = DispatchPolicy::for_tests(3, false);
    let options: TokenStream = quote!(x86_64(v3, aes), riscv32(zbb, zba,), riscv64(zbs));
    let parent: DispatchPolicy = DispatchPolicy::parse(options.clone(), ordinary).unwrap();
    let child: TokenStream = quote!(riscv32());
    let bundle: FeatureBundle =
        DispatchPolicy::declared_bundle_inheriting(Some(&child), Some(&options)).unwrap();
    let complete: Option<FeatureBundle> = DispatchPolicy::declared_bundle(options);

    assert_eq!(parent.riscv()[0].attribute_features(), "zba,zbb");
    assert_eq!(parent.riscv()[1].attribute_features(), "zbs");
    assert_eq!(bundle.x86_64().1, parent.extra_mask());
    assert_eq!(bundle.riscv32, 0);
    assert_eq!(bundle.riscv64, parent.riscv()[1].mask());

    let inferred: [RiscvPolicy; 2] = ordinary.lift(complete).riscv();
    assert_eq!(
        inferred.map(RiscvPolicy::mask),
        parent.riscv().map(RiscvPolicy::mask)
    );
    assert!(!inferred[0].declared());
    assert!(!inferred[1].declared());

    let explicit: DispatchPolicy = DispatchPolicy::parse(child, ordinary).unwrap();
    let lifted: [RiscvPolicy; 2] = explicit.lift(complete).riscv();
    assert_eq!(lifted[0].mask(), 0);
    assert!(lifted[0].declared());
    assert_eq!(lifted[1].mask(), bundle.riscv64);
}

#[test]
fn inferred_bundle_respects_the_ceiling_and_explicit_options() {
    let ordinary: DispatchPolicy = DispatchPolicy::for_tests(3, false);
    let aes: Option<FeatureBundle> = DispatchPolicy::declared_bundle(quote!(x86(v3, aes)));
    let vbmi: Option<FeatureBundle> = DispatchPolicy::declared_bundle(quote!(x86(v4, avx512vbmi)));
    let avx2: Option<FeatureBundle> = DispatchPolicy::declared_bundle(quote!(x86(v2, avx2)));
    let explicit: DispatchPolicy = DispatchPolicy::parse(quote!(x86(v3)), ordinary).unwrap();

    assert_eq!(
        ordinary.lift(aes).extra_features().collect::<Vec<_>>(),
        ["aes"]
    );
    assert_eq!(ordinary.lift(vbmi).extra_mask(), 0);
    assert_eq!(ordinary.lift(avx2).extra_mask(), 0);
    assert_eq!(explicit.lift(aes).extra_mask(), 0);
    assert!(!ordinary.lift(aes).has_declared_extra());
}
