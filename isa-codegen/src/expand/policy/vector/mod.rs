//! Vector profiles, feature sets and per-target selection policy.

use super::{
    aarch64::Aarch64Bundle,
    cargo_ceiling,
    environment::{
        Architecture,
        Environment, //
    },
    profile_number,
    with_feature_name, //
};
use crate::expand::{
    feature_conditions::FeatureTarget,
    targets::{
        loongarch_codegen,
        mips_codegen,
        powerpc_codegen,
        s390x_codegen, //
    }, //
};
use isa_core::profiles::{
    aarch64::{
        NEON,
        PROFILES as ARM_PROFILES,
        SVE,
        SVE2, //
    },
    loongarch::{
        LASX,
        LSX,
        PROFILES as LOONG_PROFILES, //
    },
    s390x::PROFILES as S390X_PROFILES, //
};
use proc_macro2::Span;
use syn::{
    Error,
    Result,
    Token,
    parse::ParseStream, //
};

mod aarch64;
mod guards;

const X86_SSE2: u8 = 1;
const X86_SSE42: u8 = 2;
const X86_AVX2: u8 = 3;
const X86_PROFILES: [&str; 3] = ["sse2", "sse4.2", "avx2"];
pub(in crate::expand) const X86_32_VARIANT_FEATURES: [&str; 3] = [
    "sse,sse2",
    "sse,sse2,sse3,ssse3,sse4.1,sse4.2",
    "sse,sse2,sse3,ssse3,sse4.1,sse4.2,avx,avx2",
];
const S390X_VECTOR: u8 = 1;
const S390X_VECTOR_ENHANCEMENTS_1: u8 = 2;
const S390X_MAX: u8 = S390X_PROFILES.len() as u8;
const S390X_NAMES: [&str; S390X_PROFILES.len()] = [
    "vector",
    "vector_enhancements_1",
    "vector_enhancements_2",
    "vector_enhancements_3",
];
const S390X_FEATURES: [&str; S390X_PROFILES.len()] = [
    "vector",
    "vector,vector-enhancements-1",
    "vector,vector-enhancements-1,vector-enhancements-2",
    "vector,vector-enhancements-1,vector-enhancements-2,vector-enhancements-3",
];
const POWERPC_ALTIVEC: u8 = 1;
const POWERPC_PROFILES: [&str; 4] = ["altivec", "vsx", "power8-vector", "power9-vector"];
const POWERPC_MAX: u8 = POWERPC_PROFILES.len() as u8;
const POWERPC_SUFFIXES: [&str; POWERPC_PROFILES.len()] =
    ["altivec", "vsx", "power8_vector", "power9_vector"];
const POWERPC_VARIANT_FEATURES: [&str; POWERPC_PROFILES.len()] = [
    "altivec",
    "altivec,vsx",
    "altivec,vsx,power8-altivec,power8-vector",
    "altivec,vsx,power8-altivec,power8-vector,power9-altivec,power9-vector",
];
const MIPS_MSA: u8 = 1;
const BUILD_BASE: u8 = u8::MAX;

#[derive(Clone, Copy)]
pub(in crate::expand) enum VectorTarget {
    Aarch64,
    Armv7,
    Loongarch64,
    Loongarch32,
    S390x,
    X86_32,
    Powerpc,
    Mips,
}

impl VectorTarget {
    pub(in crate::expand) fn applies_to(self, arch: &str) -> bool {
        matches!(
            (self, arch),
            (Self::Aarch64, "aarch64" | "arm64ec")
                | (Self::Armv7, "arm")
                | (Self::Loongarch32, "loongarch32")
                | (Self::Loongarch64, "loongarch64")
                | (Self::S390x, "s390x")
                | (Self::X86_32, "x86")
                | (Self::Powerpc, "powerpc" | "powerpc64")
                | (Self::Mips, "mips" | "mips32r6" | "mips64" | "mips64r6")
        )
    }
}

#[derive(Clone, Copy)]
pub(in crate::expand) struct VectorPolicy {
    target: VectorTarget,
    emission_target: Option<&'static str>,
    highest: u8,
    aarch64_bundle: Aarch64Bundle,
    fixed: bool,
}

impl VectorPolicy {
    pub(super) const AARCH64: Self = Self {
        target: VectorTarget::Aarch64,
        emission_target: None,
        highest: NEON,
        aarch64_bundle: Aarch64Bundle::EMPTY,
        fixed: false,
    };
    pub(super) const ARMV7: Self = Self {
        target: VectorTarget::Armv7,
        ..Self::AARCH64
    };
    pub(super) const LOONGARCH64: Self = Self {
        target: VectorTarget::Loongarch64,
        highest: LSX,
        ..Self::AARCH64
    };
    pub(super) const LOONGARCH32: Self = Self {
        target: VectorTarget::Loongarch32,
        ..Self::LOONGARCH64
    };
    pub(super) const S390X: Self = Self {
        target: VectorTarget::S390x,
        highest: S390X_VECTOR_ENHANCEMENTS_1,
        ..Self::AARCH64
    };
    pub(super) const X86_32: Self = Self {
        target: VectorTarget::X86_32,
        highest: X86_SSE2,
        ..Self::AARCH64
    };
    pub(super) const POWERPC: Self = Self {
        target: VectorTarget::Powerpc,
        highest: POWERPC_ALTIVEC,
        ..Self::AARCH64
    };
    pub(super) const MIPS: Self = Self {
        target: VectorTarget::Mips,
        highest: MIPS_MSA,
        ..Self::AARCH64
    };

    pub(in crate::expand) const fn all() -> [Self; 8] {
        [
            Self {
                highest: SVE2,
                ..Self::AARCH64
            },
            Self {
                highest: LASX,
                ..Self::LOONGARCH64
            },
            Self {
                highest: S390X_MAX,
                ..Self::S390X
            },
            Self {
                highest: X86_AVX2,
                ..Self::X86_32
            },
            Self::ARMV7,
            Self {
                highest: POWERPC_MAX,
                ..Self::POWERPC
            },
            Self::MIPS,
            Self {
                highest: LASX,
                ..Self::LOONGARCH32
            },
        ]
    }

    pub(super) const fn with_cargo_ceiling(self, enabled: &[bool]) -> Self {
        let default: u8 = self.highest - self.baseline_level() + self.first_profile();
        self.with_number(cargo_ceiling(enabled, default))
    }

    const fn first_profile(self) -> u8 {
        match self.target {
            VectorTarget::Aarch64 | VectorTarget::X86_32 => 1,
            _ => 2,
        }
    }

    const fn with_number(self, number: u8) -> Self {
        let first: u8 = self.first_profile();
        let highest: u8 = if number < first {
            BUILD_BASE
        } else {
            self.baseline_level() + (number - first)
        };
        Self { highest, ..self }
    }

    pub(in crate::expand) fn base_only(self) -> bool {
        self.highest == BUILD_BASE
    }

    pub(super) fn with_environment(mut self, environment: Environment) -> Self {
        let architecture: Architecture = match self.target {
            VectorTarget::Aarch64 => Architecture::Aarch64,
            VectorTarget::Armv7 => Architecture::Armv7,
            VectorTarget::Loongarch32 => Architecture::Loongarch32,
            VectorTarget::Loongarch64 => Architecture::Loongarch64,
            VectorTarget::S390x => Architecture::S390x,
            VectorTarget::X86_32 => Architecture::X86_32,
            VectorTarget::Powerpc => Architecture::Powerpc,
            VectorTarget::Mips => Architecture::Mips,
        };

        if !self.base_only() {
            let level: u8 = self.highest - self.baseline_level() + self.first_profile();
            let max: u8 = environment.maximum(architecture);

            if max < level {
                self = self.with_number(max);
                self.aarch64_bundle = self.aarch64_bundle.without_features();
            }
        }

        Self {
            fixed: environment.fixed,
            ..self
        }
    }

    pub(in crate::expand) fn rewrites_scalar(self) -> bool {
        !self.fixed && !self.base_only()
    }

    pub(super) fn parse(self, input: ParseStream<'_>) -> Result<Self> {
        if matches!(self.target, VectorTarget::Aarch64) {
            let (highest, aarch64_bundle): (u8, Aarch64Bundle) = Aarch64Bundle::parse(input)?;
            return Ok(Self {
                highest,
                aarch64_bundle,
                ..self
            });
        }

        let highest: u8 = with_feature_name(input, |name: &str, span: Span| {
            if let Some(number) = profile_number(name) {
                let selected: Self = self.with_number(number);

                if selected.base_only() || selected.highest <= self.maximum_level() {
                    return Ok(selected.highest);
                }
            } else if let Some(level) = (self.baseline_level()..=self.maximum_level())
                .find(|&level: &u8| self.feature(level) == Some(name))
            {
                return Ok(level);
            }

            Err(Error::new(
                span,
                "unknown ISA profile for this architecture",
            ))
        })?;

        if !input.is_empty() {
            let _: Token![,] = input.parse()?;
        }

        if !input.is_empty() {
            return Err(input.error("expected one vector profile"));
        }

        Ok(Self { highest, ..self })
    }

    pub(in crate::expand) fn target(self) -> VectorTarget {
        self.target
    }

    pub(in crate::expand) fn for_emission_target(mut self, target: Option<&'static str>) -> Self {
        self.emission_target = target;

        if target == Some("arm64ec") {
            if !self.base_only() {
                self.highest = NEON;
            }

            self.aarch64_bundle = Aarch64Bundle::EMPTY;
        }

        self
    }

    pub(in crate::expand) fn highest_level(self) -> u8 {
        self.highest
    }

    pub(in crate::expand) const fn baseline_level(self) -> u8 {
        match self.target {
            VectorTarget::Aarch64 | VectorTarget::Armv7 => NEON,
            VectorTarget::Loongarch32 | VectorTarget::Loongarch64 => LSX,
            VectorTarget::S390x => S390X_VECTOR,
            VectorTarget::X86_32 => X86_SSE2,
            VectorTarget::Powerpc => POWERPC_ALTIVEC,
            VectorTarget::Mips => MIPS_MSA,
        }
    }

    pub(super) fn maximum_level(self) -> u8 {
        match self.target {
            VectorTarget::Aarch64 => SVE2,
            VectorTarget::Armv7 => NEON,
            VectorTarget::Loongarch32 | VectorTarget::Loongarch64 => LASX,
            VectorTarget::S390x => S390X_MAX,
            VectorTarget::X86_32 => X86_AVX2,
            VectorTarget::Powerpc => POWERPC_MAX,
            VectorTarget::Mips => MIPS_MSA,
        }
    }

    pub(in crate::expand) fn profiles(self) -> impl DoubleEndedIterator<Item = (u8, &'static str)> {
        let start: u8 = self.baseline_level();
        let end: u8 = if self.base_only() {
            start
        } else {
            self.highest + 1
        };

        (start..end).filter_map(move |level: u8| {
            if !self.codegen_enabled() {
                return None;
            }

            self.feature(level).map(|feature: &str| (level, feature))
        })
    }

    fn codegen_enabled(self) -> bool {
        match self.target {
            VectorTarget::Armv7 => cfg!(feature = "armv7_neon"),
            VectorTarget::Loongarch32 | VectorTarget::Loongarch64 => loongarch_codegen(),
            VectorTarget::S390x => s390x_codegen(),
            VectorTarget::Powerpc => powerpc_codegen(),
            VectorTarget::Mips => mips_codegen(),
            _ => true,
        }
    }

    pub(super) fn feature(self, level: u8) -> Option<&'static str> {
        match self.target {
            VectorTarget::Aarch64 | VectorTarget::Armv7 => ARM_PROFILES[usize::from(level)].1,
            VectorTarget::Loongarch32 | VectorTarget::Loongarch64 => {
                Some(LOONG_PROFILES[usize::from(level - LSX)])
            }
            VectorTarget::S390x => Some(S390X_PROFILES[usize::from(level - S390X_VECTOR)]),
            VectorTarget::X86_32 => Some(X86_PROFILES[usize::from(level - X86_SSE2)]),
            VectorTarget::Powerpc => Some(POWERPC_PROFILES[usize::from(level - POWERPC_ALTIVEC)]),
            VectorTarget::Mips => Some("msa"),
        }
    }

    pub(in crate::expand) fn suffix(self, level: u8) -> &'static str {
        match (self.target, level) {
            (VectorTarget::Armv7, _) => "armv7_neon",
            (VectorTarget::X86_32, X86_SSE42) => "sse42",
            (VectorTarget::S390x, level) => S390X_NAMES[usize::from(level - S390X_VECTOR)],
            (VectorTarget::Powerpc, level) => {
                POWERPC_SUFFIXES[usize::from(level - POWERPC_ALTIVEC)]
            }
            (VectorTarget::Loongarch32, LSX) => "loongarch32_lsx",
            (VectorTarget::Loongarch32, LASX) => "loongarch32_lasx",
            _ => self.feature(level).expect("valid vector profile"),
        }
    }

    pub(in crate::expand) fn features(self, level: u8) -> &'static str {
        match (self.target, level) {
            (VectorTarget::X86_32, X86_SSE2..=X86_AVX2) => {
                X86_32_VARIANT_FEATURES[usize::from(level - X86_SSE2)]
            }
            (VectorTarget::S390x, level) => S390X_FEATURES[usize::from(level - S390X_VECTOR)],
            (VectorTarget::Powerpc, level) => {
                POWERPC_VARIANT_FEATURES[usize::from(level - POWERPC_ALTIVEC)]
            }
            _ => self.feature(level).expect("valid vector profile"),
        }
    }

    pub(in crate::expand) fn condition_target(self) -> FeatureTarget {
        match self.target {
            VectorTarget::Aarch64 => FeatureTarget::Aarch64,
            VectorTarget::Armv7 => FeatureTarget::Arm,
            VectorTarget::Loongarch64 => FeatureTarget::Loongarch64,
            VectorTarget::Loongarch32 => FeatureTarget::Loongarch32,
            VectorTarget::S390x => FeatureTarget::S390x,
            VectorTarget::X86_32 => FeatureTarget::X86_32,
            VectorTarget::Powerpc => FeatureTarget::Powerpc,
            VectorTarget::Mips => FeatureTarget::Mips,
        }
    }

    pub(in crate::expand) fn condition_features(self, level: u8) -> &'static str {
        match (self.target, level) {
            (VectorTarget::Aarch64, SVE) => "neon,sve",
            (VectorTarget::Aarch64, SVE2) => "neon,sve,sve2",
            (VectorTarget::Loongarch32 | VectorTarget::Loongarch64, LSX) => "f,d,lsx",
            (VectorTarget::Loongarch32 | VectorTarget::Loongarch64, LASX) => "f,d,lsx,lasx",
            (VectorTarget::Mips, MIPS_MSA) => "fp64,msa",
            _ => self.features(level),
        }
    }
}
