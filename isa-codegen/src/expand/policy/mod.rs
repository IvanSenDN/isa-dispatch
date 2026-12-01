//! Per-architecture profile selection in the consuming crate.

use environment::{
    Architecture,
    Environment, //
};
use options::{
    Options,
    parse_numbered_profile,
    parse_options,
    profile_number,
    with_feature_name, //
};
use proc_macro2::TokenStream;
use syn::{
    Result,
    parse::Parser, //
};
use x86::{
    X86Request,
    level_features,
    x86_ceiling, //
};

mod aarch64;
mod environment;
mod options;
mod riscv;
mod vector;
mod x86;
mod x86_build;

#[cfg(test)]
mod tests;

mod build;
mod tracking;

use build::cargo_ceiling;
pub(in crate::expand) use tracking::track_settings;

pub(super) use riscv::RiscvPolicy;
pub(super) use vector::{
    VectorPolicy,
    VectorTarget,
    X86_32_VARIANT_FEATURES, //
};
pub(super) use x86::{
    implied_features as x86_implied_features,
    x86_feature_before_1_89, //
};
pub(super) type VectorPolicies = [VectorPolicy; 8];

const X86_MAX: &str = "ISA_DISPATCH_X86_MAX";
const X86_FIXED: &str = "ISA_DISPATCH_X86_FIXED";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FeatureBundle {
    x86_64: X86Request,
    pub(crate) aarch64: u64,
    pub(crate) riscv32: u64,
    pub(crate) riscv64: u64,
}

impl FeatureBundle {
    pub(crate) fn x86_64(self) -> (u8, u128) {
        self.x86_64.parts()
    }

    pub(crate) fn set_x86_64(&mut self, level: u8, mask: u128) {
        self.x86_64 = X86Request::new(level, mask);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DispatchPolicy {
    emission_target: Option<&'static str>,
    x86_64_ceiling: u8,
    wide_x86_features: bool,
    legacy_v4: bool,
    x86_64_fixed: bool,
    environment: Environment,
    x86_64_explicit: bool,
    x86_64_extra: [u8; 16],
    aarch64: VectorPolicy,
    armv7: VectorPolicy,
    wasm: u8,
    loongarch64: VectorPolicy,
    loongarch32: VectorPolicy,
    s390x: VectorPolicy,
    x86_32: VectorPolicy,
    powerpc: VectorPolicy,
    mips: VectorPolicy,
    riscv32: RiscvPolicy,
    riscv64: RiscvPolicy,
}

impl DispatchPolicy {
    pub(crate) fn declared_bundle(options: TokenStream) -> Option<FeatureBundle> {
        Self::declared_bundle_inheriting(Some(&options), None)
    }

    pub(crate) fn declared_bundle_inheriting(
        options: Option<&TokenStream>,
        inherited: Option<&TokenStream>,
    ) -> Option<FeatureBundle> {
        let selected: Options = match options {
            Some(tokens) => Parser::parse2(parse_options, tokens.clone()).ok()?,
            None => Options::default(),
        };
        let inherited: Options = match inherited {
            Some(tokens) => Parser::parse2(parse_options, tokens.clone()).ok()?,
            None => Options::default(),
        };

        let (level, requested): (u8, u128) = selected
            .x86_64
            .or(inherited.x86_64)
            .unwrap_or_default()
            .parts();

        let build: Self = Self::build().ok()?;
        let max_x86: u8 = build.environment.maximum(Architecture::X86_64);
        let mask: u128 = if level <= max_x86 {
            build.x86_bundle_mask(level, requested)
        } else {
            0
        };

        let aarch64: u64 =
            selected
                .aarch64
                .or(inherited.aarch64)
                .map_or(0, |aarch64: VectorPolicy| {
                    aarch64
                        .with_environment(build.environment)
                        .aarch64_request()
                });
        let riscv32: u64 = selected
            .riscv32
            .or(inherited.riscv32)
            .map_or(0, RiscvPolicy::mask);
        let riscv64: u64 = selected
            .riscv64
            .or(inherited.riscv64)
            .map_or(0, RiscvPolicy::mask);

        (mask != 0 || aarch64 != 0 || riscv32 != 0 || riscv64 != 0).then_some(FeatureBundle {
            x86_64: X86Request::new(level, mask),
            aarch64,
            riscv32,
            riscv64,
        })
    }

    // Carry a compatible feature bundle from callees into the caller's policy.
    // Explicit architecture requests keep precedence over inferred bundles.
    pub(crate) fn lift(mut self, bundle: Option<FeatureBundle>) -> Self {
        if let Some(bundle) = bundle {
            let (level, requested): (u8, u128) = bundle.x86_64();

            if !self.x86_64_explicit && requested != 0 && level <= self.x86_64_ceiling {
                let mask: u128 = self.x86_bundle_mask(level, requested);
                self.x86_64_extra = (mask & !level_features(self.x86_64_ceiling)).to_ne_bytes();
            }

            self.aarch64 = self.aarch64.lift_aarch64(bundle.aarch64);
            self.riscv32 = self.riscv32.lift(bundle.riscv32);
            self.riscv64 = self.riscv64.lift(bundle.riscv64);
        }

        self
    }

    pub(crate) fn parse(options: TokenStream, mut inherited: Self) -> Result<Self> {
        if options.is_empty() {
            return Ok(inherited);
        }

        let parsed: Options = Parser::parse2(parse_options, options)?;

        if let Some(request) = parsed.x86_64 {
            let (x86_64_ceiling, extra): (u8, u128) = request.parts();

            inherited.x86_64_ceiling = x86_64_ceiling.min(x86_ceiling(
                inherited.wide_x86_features || inherited.legacy_v4,
            ));
            inherited.x86_64_explicit = true;
            let maximum: u8 = inherited.environment.maximum(Architecture::X86_64);
            inherited.x86_64_extra = if x86_64_ceiling <= maximum {
                inherited
                    .x86_bundle_mask(x86_64_ceiling, extra)
                    .to_ne_bytes()
            } else {
                [0; 16]
            };
        }

        if let Some(aarch64) = parsed.aarch64 {
            inherited.aarch64 = aarch64;
        }

        if let Some(armv7) = parsed.armv7 {
            inherited.armv7 = armv7;
        }

        if let Some(wasm) = parsed.wasm {
            inherited.wasm = wasm;
        }

        if let Some(loongarch64) = parsed.loongarch64 {
            inherited.loongarch64 = loongarch64;
        }

        if let Some(loongarch32) = parsed.loongarch32 {
            inherited.loongarch32 = loongarch32;
        }

        if let Some(s390x) = parsed.s390x {
            inherited.s390x = s390x;
        }

        if let Some(x86) = parsed.x86_32 {
            inherited.x86_32 = x86;
        }

        if let Some(powerpc) = parsed.powerpc {
            inherited.powerpc = powerpc;
        }

        if let Some(mips) = parsed.mips {
            inherited.mips = mips;
        }

        if let Some(riscv32) = parsed.riscv32 {
            inherited.riscv32 = riscv32;
        }

        if let Some(riscv64) = parsed.riscv64 {
            inherited.riscv64 = riscv64;
        }

        Ok(inherited.with_environment())
    }

    fn with_environment(mut self) -> Self {
        let env: Environment = self.environment;

        self.x86_64_fixed |= env.fixed;
        self.x86_64_ceiling = self.x86_64_ceiling.min(env.maximum(Architecture::X86_64));

        self.aarch64 = self.aarch64.with_environment(env);
        self.armv7 = self.armv7.with_environment(env);
        self.loongarch64 = self.loongarch64.with_environment(env);
        self.loongarch32 = self.loongarch32.with_environment(env);
        self.s390x = self.s390x.with_environment(env);
        self.x86_32 = self.x86_32.with_environment(env);
        self.powerpc = self.powerpc.with_environment(env);
        self.mips = self.mips.with_environment(env);
        self.wasm = self.wasm.min(env.maximum(Architecture::Wasm));
        self.riscv32 = self.riscv32.with_environment(env);
        self.riscv64 = self.riscv64.with_environment(env);

        self
    }

    #[cfg(test)]
    pub(super) const fn for_tests(x86_64_ceiling: u8, x86_64_fixed: bool) -> Self {
        Self {
            emission_target: None,
            x86_64_ceiling,
            wide_x86_features: true,
            legacy_v4: false,
            x86_64_fixed,
            environment: Environment::DEFAULT,
            x86_64_explicit: false,
            x86_64_extra: [0; 16],
            aarch64: VectorPolicy::AARCH64,
            armv7: VectorPolicy::ARMV7,
            wasm: 2,
            loongarch64: VectorPolicy::LOONGARCH64,
            loongarch32: VectorPolicy::LOONGARCH32,
            s390x: VectorPolicy::S390X,
            x86_32: VectorPolicy::X86_32,
            powerpc: VectorPolicy::POWERPC,
            mips: VectorPolicy::MIPS,
            riscv32: RiscvPolicy::RV32,
            riscv64: RiscvPolicy::RV64,
        }
    }

    pub(super) fn with_emission_target(mut self, target: Option<&'static str>) -> Self {
        self.emission_target = target;
        self
    }

    pub(super) fn emission_target(&self) -> Option<&'static str> {
        self.emission_target
    }

    pub(super) fn emits_arch(&self, arch: &str) -> bool {
        self.emission_target
            .is_none_or(|target: &str| target == arch)
    }

    pub(super) fn automatic_fixed(&self, arch: &str) -> bool {
        self.environment.fixed || (arch == "x86_64" && self.x86_64_fixed)
    }

    pub(super) fn vectors(&self) -> VectorPolicies {
        [
            self.aarch64,
            self.loongarch64,
            self.s390x,
            self.x86_32,
            self.armv7,
            self.powerpc,
            self.mips,
            self.loongarch32,
        ]
    }

    pub(super) fn emitted_vectors(
        &self,
    ) -> impl DoubleEndedIterator<Item = VectorPolicy> + Clone + '_ {
        self.vectors()
            .into_iter()
            .filter(|vector: &VectorPolicy| {
                self.emission_target
                    .is_none_or(|arch: &str| vector.target().applies_to(arch))
            })
            .map(|vector: VectorPolicy| vector.for_emission_target(self.emission_target))
    }

    pub(super) fn emits_wasm(&self) -> bool {
        self.emits_arch("wasm32") || self.emits_arch("wasm64")
    }

    pub(super) fn aarch64(&self) -> VectorPolicy {
        self.aarch64.for_emission_target(self.emission_target)
    }

    pub(super) fn wasm_profiles(&self) -> impl DoubleEndedIterator<Item = &'static str> {
        const PROFILES: &[&str] = &["simd128", "simd128,relaxed-simd"];
        PROFILES[..usize::from(self.wasm - 1)].iter().copied()
    }

    pub(super) fn riscv(&self) -> [RiscvPolicy; 2] {
        [self.riscv32, self.riscv64]
    }

    pub(super) fn emitted_riscv(
        &self,
    ) -> impl DoubleEndedIterator<Item = RiscvPolicy> + Clone + '_ {
        self.riscv()
            .into_iter()
            .filter(|riscv: &RiscvPolicy| self.emits_arch(riscv.name()))
    }
}

// Keep Cargo's incremental fingerprints aware of the environment read by the
