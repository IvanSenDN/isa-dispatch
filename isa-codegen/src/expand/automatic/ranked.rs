//! Fallback candidates in the established order of the numbered profiles.

use alloc::{
    string::String,
    vec::Vec, //
};
use isa_core::profiles::x86::FEATURES as X86_FEATURES;
use proc_macro2::{
    Span,
    TokenStream, //
};
use quote::quote;
use syn::LitStr;

use super::{
    feature::Feature,
    targets::complete_ranked_features, //
};
use crate::expand::policy::{
    DispatchPolicy,
    RiscvPolicy,
    VectorPolicy, //
};

pub(super) struct RankedPlan {
    pub(super) runtime: Vec<RankedVariant>,
    pub(super) fixed: Vec<FixedVariant>,
}

pub(super) struct RankedVariant {
    pub(super) guard: TokenStream,
    pub(super) enabled: LitStr,
    pub(super) guaranteed: Vec<Feature>,
    pub(super) required: Vec<Feature>,
}

pub(super) struct FixedVariant {
    pub(super) guard: TokenStream,
    pub(super) guaranteed: Vec<Feature>,
}

pub(super) enum RankedProfiles {
    X86_64,
    Riscv(RiscvPolicy),
    Wasm,
    Vector(VectorPolicy),
}

impl RankedProfiles {
    pub(super) fn for_arch(arch: &str, policy: &DispatchPolicy) -> Option<Self> {
        match arch {
            "x86_64" => Some(Self::X86_64),
            "riscv32" | "riscv64" => policy
                .riscv()
                .into_iter()
                .find(|riscv: &RiscvPolicy| riscv.name() == arch)
                .map(Self::Riscv),
            "wasm32" | "wasm64" => Some(Self::Wasm),
            _ => {
                let vector: VectorPolicy = policy
                    .vectors()
                    .into_iter()
                    .find(|vector: &VectorPolicy| vector.target().applies_to(arch))?;
                let target: Option<&str> = policy
                    .emission_target()
                    .filter(|target: &&str| *target == arch);

                Some(Self::Vector(vector.for_emission_target(target)))
            }
        }
    }

    pub(super) fn runtime_count(&self, arch: &str, policy: &DispatchPolicy) -> usize {
        match self {
            Self::X86_64 => {
                usize::from(policy.dynamic_x86_limit())
                    + usize::from(policy.extra_features().next().is_some())
            }
            Self::Riscv(riscv) => usize::from(riscv.mask() != 0),
            Self::Wasm => 0,
            Self::Vector(vector) => {
                vector.profiles().count() + usize::from(aarch64_extra_applies(*vector, arch))
            }
        }
    }

    pub(super) fn plan(self, arch: &str, policy: &DispatchPolicy) -> RankedPlan {
        let mut plan: RankedPlan = RankedPlan {
            runtime: Vec::new(),
            fixed: Vec::new(),
        };

        match self {
            Self::X86_64 => plan.x86_64(policy),
            Self::Riscv(riscv) => plan.riscv(riscv),
            Self::Wasm => plan.build_only(policy.wasm_profiles()),
            Self::Vector(vector) => plan.vector(vector, arch),
        }

        for variant in &mut plan.runtime {
            let prerequisite_cfg: TokenStream =
                complete_ranked_features(arch, &mut variant.guaranteed, &mut variant.required);

            let guard: &TokenStream = &variant.guard;
            variant.guard = quote!(all(#guard, #prerequisite_cfg));
        }

        plan
    }
}

impl RankedPlan {
    fn x86_64(&mut self, policy: &DispatchPolicy) {
        let highest: u8 = policy.highest_x86_64_level();
        let dynamic: TokenStream = policy.dynamic_guard();
        let extras: Vec<&str> = policy.extra_features().collect();
        let feature_set = |level: u8| X86_FEATURES[usize::from(level - 1)];

        if !extras.is_empty() {
            let enabled: String = joined(feature_set(highest), &extras);
            let dynamic_extra: TokenStream = policy.extra_guard();
            let guaranteed: Vec<Feature> = feature_set(highest)
                .split(',')
                .chain(extras.iter().copied())
                .map(profile_feature)
                .collect();

            self.runtime.push(RankedVariant {
                guard: dynamic_extra,
                required: guaranteed.clone(),
                guaranteed,
                enabled: lit(&enabled),
            });
        }

        for level in (1..=policy.dynamic_x86_limit()).rev() {
            let enabled: &str = feature_set(level);
            let guaranteed: Vec<Feature> = features(enabled);
            let required: Vec<Feature> = if level == 1 {
                Vec::new()
            } else {
                guaranteed.clone()
            };

            self.runtime.push(RankedVariant {
                guard: dynamic.clone(),
                required,
                guaranteed,
                enabled: lit(enabled),
            });
        }

        for level in (1..=highest).rev() {
            let guard: TokenStream = policy.fixed_guard(level);
            self.fixed.push(FixedVariant {
                guard,
                guaranteed: features(feature_set(level)),
            });
        }
    }

    fn vector(&mut self, vector: VectorPolicy, arch: &str) {
        if aarch64_extra_applies(vector, arch) {
            let enabled: String = vector.aarch64_extra_features();
            let guaranteed: Vec<Feature> = vector
                .condition_features(vector.highest_level())
                .split(',')
                .chain(vector.aarch64_extras())
                .map(profile_feature)
                .collect();

            self.runtime.push(RankedVariant {
                guard: vector.aarch64_extra_dynamic_guard(),
                required: vector
                    .features(vector.highest_level())
                    .split(',')
                    .chain(vector.aarch64_extras())
                    .map(profile_feature)
                    .collect(),
                guaranteed: guaranteed.clone(),
                enabled: lit(&enabled),
            });
            self.fixed.push(FixedVariant {
                guard: vector.aarch64_extra_fixed_guard(),
                guaranteed,
            });
        }

        let dynamic: TokenStream = vector.dynamic_guard();

        for (level, _) in vector.profiles().rev() {
            let guaranteed: Vec<Feature> = features(vector.condition_features(level));
            let fixed: TokenStream = vector.fixed_guard(level);
            let guard: TokenStream = vector.variant_guard(level);
            let enabled: &str = vector.features(level);

            self.runtime.push(RankedVariant {
                guard: quote!(all(#dynamic, #guard)),
                required: features(enabled),
                guaranteed: guaranteed.clone(),
                enabled: lit(enabled),
            });
            self.fixed.push(FixedVariant {
                guard: fixed,
                guaranteed,
            });
        }
    }

    fn riscv(&mut self, policy: RiscvPolicy) {
        if policy.mask() == 0 {
            self.build_only(policy.vector_profiles());
            return;
        }

        let guaranteed: Vec<Feature> = policy.condition_names().map(profile_feature).collect();

        self.runtime.push(RankedVariant {
            guard: policy.dynamic_guard(),
            enabled: lit(&policy.attribute_features()),
            required: policy.features().map(profile_feature).collect(),
            guaranteed: guaranteed.clone(),
        });
        self.fixed.push(FixedVariant {
            guard: policy.fixed_guard(),
            guaranteed,
        });
    }

    fn build_only(&mut self, profiles: impl DoubleEndedIterator<Item = &'static str>) {
        let mut higher: Vec<TokenStream> = Vec::new();

        for profile in profiles.rev() {
            let guaranteed: Vec<Feature> = features(profile);
            let available: TokenStream = quote!(all(#(target_feature = #guaranteed),*));

            self.fixed.push(FixedVariant {
                guard: quote!(all(#available, not(any(#(#higher),*)))),
                guaranteed,
            });
            higher.push(available);
        }
    }
}

fn aarch64_extra_applies(vector: VectorPolicy, arch: &str) -> bool {
    vector.has_aarch64_extra() && arch == "aarch64"
}

fn joined(base: &str, extra: &[&str]) -> String {
    let mut enabled: String = String::from(base);

    for feature in extra {
        enabled.push(',');
        enabled.push_str(feature);
    }

    enabled
}

fn features(enabled: &'static str) -> Vec<Feature> {
    enabled.split(',').map(profile_feature).collect()
}

fn profile_feature(feature: &'static str) -> Feature {
    Feature::known(feature, Span::call_site())
}

fn lit(feature: &str) -> LitStr {
    LitStr::new(feature, Span::call_site())
}
