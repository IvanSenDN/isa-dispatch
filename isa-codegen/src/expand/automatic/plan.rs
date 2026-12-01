//! Build one ordered list of source branches followed by the profile fallback.

use alloc::{
    string::String,
    vec::Vec, //
};
use core::slice::from_ref;
use proc_macro2::TokenStream as Tokens;
use quote::{
    ToTokens,
    quote, //
};
use syn::{
    Block,
    ItemFn,
    LitStr, //
};

use crate::expand::{
    feature_conditions::{
        contains_cfg,
        legacy_profiled,
        specialize_cfg, //
    },
    policy::DispatchPolicy,
    targets::x86_64_simd_cfg, //
};

use super::{
    chain::{
        Branch,
        Chain,
        Condition,
        read, //
    },
    feature::Feature,
    proof::{
        context,
        inherited, //
    },
    ranked::{
        FixedVariant,
        RankedPlan,
        RankedProfiles, //
    },
    targets::{
        ARCHITECTURES,
        attribute_features,
        prerequisites,
        runtime_gate,
        runtime_requirements, //
    }, //
};

// The fallback occupies the last nonzero resolver index.
const MAX_VARIANTS: usize = u8::MAX as usize - 1;

pub(in crate::expand) struct Plan {
    pub(in crate::expand) arches: Vec<ArchPlan>,
    pub(in crate::expand) baseline: Tokens,
    pub(in crate::expand) dependency: Option<Tokens>,
}

pub(in crate::expand) struct ArchPlan {
    pub(in crate::expand) arch: &'static str,
    pub(in crate::expand) variants: Vec<Variant>,
    pub(in crate::expand) fallback: Tokens,
    pub(in crate::expand) fallback_reachable: Tokens,
    pub(in crate::expand) dynamic: Tokens,
    pub(in crate::expand) can_lower: Tokens,
}

pub(in crate::expand) struct Variant {
    pub(in crate::expand) active: Tokens,
    pub(in crate::expand) feature_attr: Tokens,
    pub(in crate::expand) requirements: Vec<Requirements>,
    pub(in crate::expand) body: Block,
    pub(in crate::expand) direct: Option<Tokens>,
    pub(in crate::expand) inherited: Option<Tokens>,
    pub(super) context: Option<u128>,
}

pub(in crate::expand) struct Requirements {
    pub(in crate::expand) guard: Tokens,
    pub(in crate::expand) features: Tokens,
}

struct Alternative {
    candidate: Candidate,
    requirements: Requirements,
    dynamic: Tokens,
    platform: Tokens,
    inherited: Option<Tokens>,
}

struct Candidate {
    features: Vec<Feature>,
    guaranteed: Tokens,
    runtime: Tokens,
}

struct Baseline<'a> {
    block: &'a Block,
    tokens: Tokens,
    has_cfg: bool,
}

impl Baseline<'_> {
    fn specialize(&self, features: &[Feature]) -> Block {
        if self.has_cfg {
            specialize_cfg(self.block, features)
        } else {
            self.block.clone()
        }
    }

    fn fixed_fallback(&self, variants: &[FixedVariant]) -> Tokens {
        let mut preceding: Vec<&Tokens> = Vec::with_capacity(variants.len());
        let mut choices: Tokens = Tokens::new();
        let fallback: &Tokens = &self.tokens;

        for FixedVariant { guard, guaranteed } in variants {
            // Share the original tokens across profiles unless cfg needs rewriting.
            let body: Tokens = if self.has_cfg {
                specialize_cfg(self.block, guaranteed).into_token_stream()
            } else {
                fallback.clone()
            };

            choices.extend(quote!(#[cfg(all(#guard, not(any(#(#preceding),*))))] #body));
            preceding.push(guard);
        }

        quote!({
            #choices
            #[cfg(not(any(#(#preceding),*)))]
            #fallback
        })
    }
}

pub(in crate::expand) fn plan(
    function: &ItemFn,
    policy: &DispatchPolicy,
    ranked: bool,
) -> Option<Plan> {
    plan_chain(read(function)?, policy, ranked)
}

pub(super) fn plan_chain(chain: Chain, policy: &DispatchPolicy, ranked: bool) -> Option<Plan> {
    // An explicit profile continues to own a chain made entirely of its
    // existing level tests. Independent features get their own candidates.
    if ranked
        && chain.runtime_source
        && chain.branches.iter().all(|branch: &Branch| {
            ARCHITECTURES
                .iter()
                .copied()
                .filter(|arch: &&str| branch.applies(arch))
                .all(|arch: &str| {
                    branch
                        .alternatives
                        .iter()
                        .filter(|condition: &&Condition| condition.applies(arch))
                        .all(|condition: &Condition| {
                            condition
                                .features
                                .iter()
                                .all(|feature: &Feature| legacy_profiled(arch, feature.name()))
                        })
                })
        })
    {
        return None;
    }

    let baseline: Baseline<'_> = Baseline {
        block: &chain.baseline,
        tokens: chain.baseline.to_token_stream(),
        has_cfg: ranked && contains_cfg(&chain.baseline),
    };
    let mut arches: Vec<ArchPlan> = Vec::new();

    for &arch in ARCHITECTURES {
        let emitted: bool = policy.emits_arch(arch);
        let alternatives: usize = chain
            .branches
            .iter()
            .flat_map(|branch: &Branch| &branch.alternatives)
            .filter(|condition: &&Condition| condition.applies(arch))
            .count();

        // Numbered profiles alone fit within the resolver's index range.
        if !emitted && alternatives == 0 {
            continue;
        }

        let profiles: Option<RankedProfiles> = ranked
            .then(|| RankedProfiles::for_arch(arch, policy))
            .flatten();
        let runtime_count: usize = profiles.as_ref().map_or(0, |profiles: &RankedProfiles| {
            profiles.runtime_count(arch, policy)
        });

        if alternatives + runtime_count > MAX_VARIANTS {
            return None;
        }

        if !emitted {
            continue;
        }

        let ranked: Option<RankedPlan> =
            profiles.map(|profiles: RankedProfiles| profiles.plan(arch, policy));
        if alternatives == 0
            && ranked
                .as_ref()
                .is_none_or(|plan: &RankedPlan| plan.runtime.is_empty() && plan.fixed.is_empty())
        {
            continue;
        }

        let branches: Vec<&Branch> = chain
            .branches
            .iter()
            .filter(|branch: &&Branch| branch.applies(arch))
            .collect();

        arches.push(plan_arch(
            arch,
            &branches,
            &baseline,
            chain.runtime_source,
            ranked,
            policy.automatic_fixed(arch),
        ));
    }

    // Expansion consumes the macro call, so keep a use of the authored dependency.
    let dependency: Option<Tokens> = chain.uses_cfg_if.then(|| {
        quote!(
            use ::cfg_if as _;
        )
    });

    Some(Plan {
        arches,
        baseline: baseline.tokens,
        dependency,
    })
}

fn plan_arch(
    arch: &'static str,
    branches: &[&Branch],
    baseline: &Baseline<'_>,
    runtime_source: bool,
    ranked: Option<RankedPlan>,
    fixed: bool,
) -> ArchPlan {
    let mut previous: Vec<Candidate> = Vec::new();
    let mut variants: Vec<Variant> = Vec::new();
    let mut platforms: Vec<Tokens> = Vec::new();
    let mut checks: Vec<Tokens> = Vec::new();

    if arch == "x86_64" {
        platforms.push(x86_64_simd_cfg());
    }

    for branch in branches {
        let (variant, candidates): (Variant, Vec<Alternative>) =
            source_variant(arch, branch, &previous, fixed);
        let guaranteed = candidates
            .iter()
            .map(|alternative: &Alternative| &alternative.candidate.guaranteed);
        let dynamic = candidates
            .iter()
            .map(|alternative: &Alternative| &alternative.dynamic);
        checks.push(quote!(all(any(#(#dynamic),*), not(any(#(#guaranteed),*)))));

        if runtime_source && !fixed {
            let guaranteed = candidates
                .iter()
                .map(|alternative: &Alternative| &alternative.candidate.guaranteed);
            let platform = candidates
                .iter()
                .map(|alternative: &Alternative| &alternative.platform);
            platforms.push(quote!(any(any(#(#guaranteed),*), all(#(#platform),*))));
        }

        previous.extend(
            candidates
                .into_iter()
                .map(|alternative: Alternative| alternative.candidate),
        );
        variants.push(variant);
    }

    let source_fallback: Tokens = static_reachable(&previous);
    let mut fallback: Tokens = baseline.tokens.clone();
    let mut unconditional: Vec<Tokens> = Vec::new();

    if let Some(ranked) = ranked {
        fallback = baseline.fixed_fallback(&ranked.fixed);

        for variant in ranked.runtime {
            let guard: &Tokens = &variant.guard;
            let enabled: &LitStr = &variant.enabled;
            let required: &[Feature] = &variant.required;

            let eligible: Tokens = reachable(&previous, &variant.guaranteed);
            let available: Tokens =
                quote!(all(#eligible, #source_fallback, #guard, target_has_atomic = "ptr"));
            let active: Tokens = quote!(all(#available, not(any(#(#unconditional),*))));

            unconditional.push(quote!(all(#available, #(target_feature = #required),*)));
            checks.push(active.clone());
            variants.push(Variant {
                active: active.clone(),
                feature_attr: quote!(#[target_feature(enable = #enabled)]),
                requirements: vec![Requirements {
                    guard: active,
                    features: quote!(&[#(#[cfg(not(target_feature = #required))] #required,)*]),
                }],
                body: baseline.specialize(&variant.guaranteed),
                direct: None,
                inherited: None,
                context: context(arch, &variant.guaranteed),
            });
        }
    }

    ArchPlan {
        arch,
        variants,
        fallback,
        fallback_reachable: quote!(all(#source_fallback, not(any(#(#unconditional),*)))),
        dynamic: quote!(any(#(#checks),*)),
        can_lower: quote!(all(#(#platforms),*)),
    }
}

fn source_variant(
    arch: &str,
    branch: &Branch,
    previous: &[Candidate],
    fixed: bool,
) -> (Variant, Vec<Alternative>) {
    let conditions: Vec<&Condition> = branch
        .alternatives
        .iter()
        .filter(|condition: &&Condition| condition.applies(arch))
        .collect();
    let alternatives: Vec<Alternative> = conditions
        .iter()
        .map(|condition: &&Condition| plan_alternative(arch, &condition.features, previous, fixed))
        .collect();

    let enabled: Vec<Feature> = match conditions.as_slice() {
        [condition] => condition.features.clone(),
        _ => shared_features(arch, &alternatives),
    };
    let features: Vec<Feature> = expand_features(arch, &enabled);

    let guaranteed = alternatives
        .iter()
        .map(|alternative: &Alternative| &alternative.candidate.guaranteed);
    let active = alternatives
        .iter()
        .map(|alternative: &Alternative| &alternative.requirements.guard);
    let runtime = alternatives
        .iter()
        .map(|alternative: &Alternative| &alternative.candidate.runtime);
    let inherited: Vec<&Tokens> = alternatives
        .iter()
        .filter_map(|alternative: &Alternative| alternative.inherited.as_ref())
        .collect();
    let requirements: Vec<Requirements> = alternatives
        .iter()
        .map(|alternative: &Alternative| Requirements {
            guard: alternative.requirements.guard.clone(),
            features: alternative.requirements.features.clone(),
        })
        .collect();

    let static_eligible: Tokens = static_reachable(previous);
    let feature_attr: Tokens = if !fixed && !enabled.is_empty() {
        let attributes: String = attribute_features(arch, &enabled);
        quote!(#[cfg_attr(all(any(#(#runtime),*), not(all(#(target_feature = #enabled),*))), target_feature(enable = #attributes))])
    } else {
        Tokens::new()
    };

    let variant: Variant = Variant {
        active: quote!(any(#(#active),*)),
        feature_attr,
        requirements,
        body: specialize_cfg(&branch.body, &features),
        direct: Some(quote!(all(#static_eligible, any(#(#guaranteed),*)))),
        inherited: (!inherited.is_empty()).then(|| quote!(false #(|| #inherited)*)),
        context: context(arch, &features),
    };

    (variant, alternatives)
}

fn shared_features(arch: &str, alternatives: &[Alternative]) -> Vec<Feature> {
    let Some((first, rest)) = alternatives.split_first() else {
        return Vec::new();
    };

    // A shared body may run after any alternative succeeds. Only emit
    // target_feature names that each alternative guarantees and rustc accepts.
    first
        .candidate
        .features
        .iter()
        .filter(|feature: &&Feature| {
            let name: &str = feature.name();
            rest.iter()
                .all(|alternative: &Alternative| contains(&alternative.candidate.features, name))
                && runtime_gate(arch, from_ref(*feature)).is_some()
        })
        .cloned()
        .collect()
}

fn plan_alternative(
    arch: &str,
    requested: &[Feature],
    previous: &[Candidate],
    fixed: bool,
) -> Alternative {
    let gate: Option<Tokens> = if fixed {
        None
    } else {
        runtime_gate(arch, requested)
    };
    let guaranteed: Tokens = quote!(all(#(target_feature = #requested),*));
    let runtime: Tokens = gate.clone().unwrap_or_else(|| quote!(any()));
    let platform: Tokens = quote!(any(#guaranteed, #runtime));

    let features: Vec<Feature> = expand_features(arch, requested);
    let eligible: Tokens = reachable(previous, &features);
    let required: Vec<Feature> = if gate.is_some() {
        runtime_requirements(arch, requested)
    } else {
        Vec::new()
    };
    let inherited: Option<Tokens> = gate.and_then(|_: Tokens| inherited(arch, &required));

    let requirements: Requirements = Requirements {
        guard: quote!(all(#eligible, #platform)),
        features: quote!(&[#(#[cfg(all(not(#guaranteed), not(target_feature = #required)))] #required,)*]),
    };

    Alternative {
        dynamic: quote!(all(#eligible, #runtime)),
        candidate: Candidate {
            features,
            guaranteed,
            runtime,
        },
        requirements,
        platform,
        inherited,
    }
}

fn expand_features(arch: &str, requested: &[Feature]) -> Vec<Feature> {
    let mut features: Vec<Feature> = requested.to_vec();

    for feature in requested {
        for implied in prerequisites(arch, feature.name()) {
            if !contains(&features, implied) {
                features.push(Feature::known(implied, feature.span()));
            }
        }
    }

    features
}

fn contains(features: &[Feature], name: &str) -> bool {
    features
        .iter()
        .any(|feature: &Feature| feature.name() == name)
}

fn static_reachable(previous: &[Candidate]) -> Tokens {
    let known = previous
        .iter()
        .map(|candidate: &Candidate| &candidate.guaranteed);
    quote!(not(any(#(#known),*)))
}

fn reachable(previous: &[Candidate], features: &[Feature]) -> Tokens {
    if previous.is_empty() {
        return static_reachable(previous);
    }

    let covered = previous.iter().map(|earlier: &Candidate| {
        let known: &Tokens = &earlier.guaranteed;
        let gate: &Tokens = &earlier.runtime;

        let missing = earlier
            .features
            .iter()
            .filter(|feature: &&Feature| !contains(features, feature.name()));

        quote!(any(#known, all(#gate, #(target_feature = #missing),*)))
    });

    quote!(not(any(#(#covered),*)))
}
