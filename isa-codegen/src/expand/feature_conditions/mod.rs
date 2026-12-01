//! Specialize feature conditions while walking authored Rust bodies.

use super::{
    automatic::Feature,
    policy::X86_32_VARIANT_FEATURES, //
};
use alloc::vec::Vec;
use isa_core::profiles::{
    aarch64::PROFILES as AARCH64_PROFILES,
    loongarch::PROFILES as LOONGARCH_PROFILES,
    s390x::PROFILES as S390X_PROFILES,
    x86::FEATURES as X86_64_FEATURES, //
};
use proc_macro2::{
    TokenStream,
    TokenTree, //
};
use quote::quote;
use syn::parse::Parser;
use syn::{
    Attribute,
    Block,
    Expr,
    ExprClosure,
    ItemFn,
    ItemImpl,
    ItemMod,
    ItemStatic,
    ItemTrait,
    Macro,
    Meta,
    Path,
    parse::ParseStream,
    parse_quote,
    visit::Visit,
    visit_mut::{
        VisitMut,
        visit_expr_mut, //
    }, //
};

mod cfg;
mod runtime;

use runtime::RuntimeFeature;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(super) enum FeatureTarget {
    X86_32,
    X86_64,
    Arm,
    Aarch64,
    Loongarch64,
    Loongarch32,
    Powerpc,
    Mips,
    Riscv,
    S390x,
    Wasm,
}

impl FeatureTarget {
    const RUNTIME_TARGETS: [Self; 6] = [
        Self::X86_32,
        Self::Arm,
        Self::Aarch64,
        Self::Loongarch64,
        Self::Riscv,
        Self::S390x,
    ];

    fn detector(self) -> Option<&'static str> {
        match self {
            Self::X86_32 | Self::X86_64 => Some("is_x86_feature_detected"),
            Self::Arm => Some("is_arm_feature_detected"),
            Self::Aarch64 => Some("is_aarch64_feature_detected"),
            Self::Loongarch64 => Some("is_loongarch_feature_detected"),
            Self::Riscv => Some("is_riscv_feature_detected"),
            Self::S390x => Some("is_s390x_feature_detected"),
            Self::Powerpc | Self::Mips | Self::Loongarch32 | Self::Wasm => None,
        }
    }

    fn matches_detector(self, path: &Path) -> bool {
        let Some(detector) = self.detector() else {
            return false;
        };
        (matches!(self, Self::X86_32 | Self::X86_64) && qualified(path, "std", detector))
            || (path.segments.len() == 3
                && path.segments[0].ident == "std"
                && path.segments[1].ident == "arch"
                && path.segments[2].ident == detector)
    }

    fn profiled_feature(self, feature: &str) -> bool {
        match self {
            Self::X86_32 | Self::X86_64 => {
                let profiles: &[&str] = if matches!(self, Self::X86_32) {
                    &X86_32_VARIANT_FEATURES
                } else {
                    X86_64_FEATURES
                };
                profiles
                    .iter()
                    .any(|features: &&str| features.split(',').any(|name: &str| name == feature))
            }
            Self::Arm => feature == "neon",
            Self::Aarch64 => AARCH64_PROFILES
                .iter()
                .any(|&(_, name)| name == Some(feature)),
            Self::Loongarch64 => LOONGARCH_PROFILES.contains(&feature),
            Self::S390x => S390X_PROFILES.contains(&feature),
            Self::Powerpc | Self::Mips | Self::Loongarch32 | Self::Riscv | Self::Wasm => false,
        }
    }
}

pub(super) fn may_change(tokens: &TokenStream) -> bool {
    tokens
        .clone()
        .into_iter()
        .any(|token: TokenTree| match token {
            TokenTree::Ident(name) => {
                name == "target_feature"
                    || FeatureTarget::RUNTIME_TARGETS
                        .iter()
                        .any(|target: &FeatureTarget| {
                            target
                                .detector()
                                .is_some_and(|detector: &str| name == detector)
                        })
            }
            TokenTree::Group(group) => may_change(&group.stream()),
            _ => false,
        })
}

pub(super) fn specialize(body: &Block, target: FeatureTarget, features: &str) -> Option<Block> {
    let mut body: Block = body.clone();
    let mut conditions: Conditions<'_> = Conditions {
        target: Some(target),
        features: FeatureNames::CommaSeparated(features),
        changed: false,
        local_static: false,
    };

    conditions.visit_block_mut(&mut body);

    // Free functions normally share their local statics across ISA variants.
    (conditions.changed && !conditions.local_static).then_some(body)
}

pub(super) fn legacy_profiled(arch: &str, feature: &str) -> bool {
    let target: FeatureTarget = match arch {
        "x86_64" => FeatureTarget::X86_64,
        "x86" => FeatureTarget::X86_32,
        "arm" => FeatureTarget::Arm,
        "aarch64" | "arm64ec" => FeatureTarget::Aarch64,
        "loongarch64" => FeatureTarget::Loongarch64,
        "s390x" => FeatureTarget::S390x,
        _ => return false,
    };

    target.profiled_feature(feature)
}

pub(super) fn contains_cfg(body: &Block) -> bool {
    let mut scan: CfgScan = CfgScan { found: false };
    scan.visit_block(body);
    scan.found
}

struct CfgScan {
    found: bool,
}

impl Visit<'_> for CfgScan {
    fn visit_attribute(&mut self, attribute: &Attribute) {
        let path: &Path = attribute.path();
        self.found |= path.is_ident("cfg") || path.is_ident("cfg_attr");
    }

    fn visit_macro(&mut self, mac: &Macro) {
        self.found |= cfg_macro(&mac.path);
    }
}

pub(super) fn specialize_cfg(body: &Block, features: &[Feature]) -> Block {
    let mut body: Block = body.clone();
    let mut conditions: Conditions<'_> = Conditions {
        target: None,
        features: FeatureNames::List(features),
        changed: false,
        local_static: false,
    };

    conditions.visit_block_mut(&mut body);

    body
}

// A build-only profile can enrich the body when the compiler already
// guarantees its features. The ordinary body remains the fallback.
pub(super) fn specialize_fixed_body(
    body: &Block,
    target: FeatureTarget,
    profiles: impl DoubleEndedIterator<Item = &'static str>,
) -> Option<Block> {
    let mut specialized: TokenStream = TokenStream::new();
    let mut higher: Vec<TokenStream> = Vec::new();
    let mut changed: bool = false;

    for features in profiles.rev() {
        let required = features
            .split(',')
            .map(|feature: &str| quote!(target_feature = #feature));
        let condition: TokenStream = quote!(all(#(#required),*));

        let rewritten: Option<Block> = specialize(body, target, features);
        changed |= rewritten.is_some();
        let selected: &Block = rewritten.as_ref().unwrap_or(body);

        specialized.extend(quote! {
            #[cfg(all(#condition, not(any(#(#higher),*))))]
            #selected
        });
        higher.push(condition);
    }

    changed.then(|| {
        parse_quote!({
            #specialized
            #[cfg(not(any(#(#higher),*)))]
            #body
        })
    })
}

struct Conditions<'a> {
    target: Option<FeatureTarget>,
    features: FeatureNames<'a>,
    changed: bool,
    local_static: bool,
}

#[derive(Clone, Copy)]
enum FeatureNames<'a> {
    CommaSeparated(&'a str),
    List(&'a [Feature]),
}

impl Conditions<'_> {
    fn guarantees(&self, feature: &str) -> bool {
        match self.features {
            FeatureNames::CommaSeparated(names) => {
                names.split(',').any(|name: &str| name == feature)
            }
            FeatureNames::List(names) => names.iter().any(|name: &Feature| name.name() == feature),
        }
    }
}

fn qualified(path: &Path, namespace: &str, name: &str) -> bool {
    path.segments.len() == 2
        && path.segments[0].ident == namespace
        && path.segments[1].ident == name
}

fn cfg_macro(path: &Path) -> bool {
    path.is_ident("cfg") || qualified(path, "core", "cfg") || qualified(path, "std", "cfg")
}

impl VisitMut for Conditions<'_> {
    fn visit_attribute_mut(&mut self, attribute: &mut Attribute) {
        self.attribute(&mut attribute.meta);
    }

    fn visit_macro_mut(&mut self, mac: &mut Macro) {
        if cfg_macro(&mac.path) {
            if let Ok(mut predicate) = mac.parse_body::<Meta>() {
                self.predicate(&mut predicate);
                mac.tokens = quote!(#predicate);
            }
        } else if self.target.is_some()
            && (mac.path.is_ident("cfg_if") || qualified(&mac.path, "cfg_if", "cfg_if"))
        {
            let mut candidate: Conditions<'_> = Conditions {
                target: self.target,
                features: self.features,
                changed: false,
                local_static: false,
            };

            let parser = |input: ParseStream<'_>| candidate.cfg_if(input);
            if let Ok(tokens) = parser.parse2(mac.tokens.clone()) {
                mac.tokens = tokens;
                self.changed |= candidate.changed;
                self.local_static |= candidate.local_static;
            }
        }
    }

    fn visit_expr_mut(&mut self, expression: &mut Expr) {
        self.fold_feature_branch(expression);

        if let Expr::Macro(query) = expression {
            if let Some(feature) = self.runtime_feature(query) {
                let attributes: &[Attribute] = &query.attrs;
                *expression = match feature {
                    RuntimeFeature::Guaranteed => parse_quote!(#(#attributes)* true),
                    RuntimeFeature::Build(name) => {
                        parse_quote!(#(#attributes)* ::core::cfg!(target_feature = #name))
                    }
                };
                self.changed = true;
                return;
            }
        }

        visit_expr_mut(self, expression);
    }

    fn visit_item_static_mut(&mut self, _item: &mut ItemStatic) {
        self.local_static = true;
    }

    // These bodies can be invoked outside the selected ISA entry.
    fn visit_item_fn_mut(&mut self, item: &mut ItemFn) {
        for attribute in &mut item.attrs {
            self.visit_attribute_mut(attribute);
        }
    }

    fn visit_item_impl_mut(&mut self, _item: &mut ItemImpl) {}

    fn visit_item_trait_mut(&mut self, _item: &mut ItemTrait) {}

    fn visit_item_mod_mut(&mut self, item: &mut ItemMod) {
        for attribute in &mut item.attrs {
            self.visit_attribute_mut(attribute);
        }
    }

    fn visit_expr_closure_mut(&mut self, closure: &mut ExprClosure) {
        for attribute in &mut closure.attrs {
            self.visit_attribute_mut(attribute);
        }
    }
}
