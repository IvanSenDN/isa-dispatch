//! Read authored feature alternatives without changing unsupported forms.

use crate::text::Text;
use alloc::{
    borrow::Cow,
    vec::Vec, //
};
use proc_macro2::Ident;
use quote::quote;
use syn::{
    Attribute,
    BinOp,
    Block,
    Expr,
    ExprMacro,
    ItemFn,
    Lit,
    LitStr,
    Macro,
    Meta,
    Result,
    Stmt,
    StmtMacro,
    Token,
    parse::{
        ParseStream,
        Parser, //
    },
    punctuated::Punctuated, //
};

use super::{
    feature::{
        Feature,
        literal_value, //
    },
    source::{
        builtin_std,
        cfg_if_absolute, //
    },
    targets::{
        ARCHITECTURES,
        detector_architectures,
        knows_feature, //
    }, //
};

pub(super) struct Chain {
    pub(super) branches: Vec<Branch>,
    pub(super) baseline: Block,
    pub(super) runtime_source: bool,
    pub(super) uses_cfg_if: bool,
}

pub(super) struct Branch {
    pub(super) alternatives: Vec<Condition>,
    pub(super) body: Block,
}

impl Branch {
    pub(super) fn applies(&self, arch: &str) -> bool {
        self.alternatives
            .iter()
            .any(|condition: &Condition| condition.applies(arch))
    }
}

#[derive(Clone, Default)]
pub(super) struct Condition {
    arch: Option<Vec<&'static str>>,
    pub(super) features: Vec<Feature>,
}

impl Condition {
    pub(super) fn applies(&self, arch: &str) -> bool {
        self.arch
            .as_ref()
            .is_none_or(|architectures: &Vec<&str>| architectures.contains(&arch))
            && self
                .features
                .iter()
                .all(|feature: &Feature| knows_feature(arch, feature.name()))
    }

    fn add_feature(&mut self, feature: &Feature) {
        let name: &str = feature.name();
        if !self
            .features
            .iter()
            .any(|known: &Feature| known.name() == name)
        {
            self.features.push(feature.clone());
        }
    }

    fn constrain_arch(&mut self, choices: &[&'static str]) {
        match &mut self.arch {
            Some(known) => known.retain(|arch: &&str| choices.contains(arch)),
            None => self.arch = Some(choices.to_vec()),
        }
    }

    fn intersect(&self, right: &Self) -> Option<Self> {
        let mut result: Self = self.clone();

        if let Some(arches) = &right.arch {
            result.constrain_arch(arches);
            if result.arch.as_ref().is_some_and(Vec::is_empty) {
                return None;
            }
        }

        for feature in &right.features {
            result.add_feature(feature);
        }

        Some(result)
    }
}

// Distributing AND across OR can otherwise make expansion exponential in the
// size of the predicate. Leave larger predicates to the original Rust body.
const MAX_ALTERNATIVES: usize = 64;

fn union(mut left: Vec<Condition>, mut right: Vec<Condition>) -> Option<Vec<Condition>> {
    if left.len() + right.len() > MAX_ALTERNATIVES {
        return None;
    }

    left.append(&mut right);
    Some(left)
}

fn intersection(left: &[Condition], right: &[Condition]) -> Option<Vec<Condition>> {
    let count: usize = left.len() * right.len();
    if count > MAX_ALTERNATIVES {
        return None;
    }

    let mut combinations: Vec<Condition> = Vec::with_capacity(count);
    for left in left {
        combinations.extend(
            right
                .iter()
                .filter_map(|right: &Condition| left.intersect(right)),
        );
    }

    Some(combinations)
}

pub(super) fn read(function: &ItemFn) -> Option<Chain> {
    match function.block.stmts.as_slice() {
        [Stmt::Expr(root @ Expr::If(_), None)] => {
            let mut relative: bool = false;
            let chain: Chain = read_runtime_chain(root, &mut relative)?;
            builtin_std(function, relative).then_some(chain)
        }
        [Stmt::Expr(Expr::Macro(ExprMacro { mac, attrs }), None)]
        | [
            Stmt::Macro(StmtMacro {
                mac,
                attrs,
                semi_token: None,
            }),
        ] if attrs.is_empty() => {
            let chain: Chain = read_cfg_chain(mac)?;
            cfg_if_absolute().then_some(chain)
        }
        [
            Stmt::Expr(Expr::Block(enabled), None),
            Stmt::Expr(Expr::Block(fallback), None),
        ] if enabled.label.is_none() && fallback.label.is_none() => read_cfg_pair(
            &enabled.attrs,
            &enabled.block,
            &fallback.attrs,
            &fallback.block,
        ),
        _ => None,
    }
}

fn read_runtime_chain(root: &Expr, relative: &mut bool) -> Option<Chain> {
    let mut branches: Vec<Branch> = Vec::new();
    let mut current: &Expr = root;

    while let Expr::If(next) = current {
        if !next.attrs.is_empty() {
            return None;
        }

        let alternatives: Vec<Condition> = read_condition(&next.cond, relative)?;
        if alternatives.is_empty() {
            return None;
        }

        branches.push(Branch {
            alternatives,
            body: next.then_branch.clone(),
        });
        current = &next.else_branch.as_ref()?.1;
    }

    let Expr::Block(baseline) = current else {
        return None;
    };
    if branches.is_empty() || baseline.label.is_some() || !baseline.attrs.is_empty() {
        return None;
    }

    Some(Chain {
        branches,
        baseline: baseline.block.clone(),
        runtime_source: true,
        uses_cfg_if: false,
    })
}

fn read_condition(expression: &Expr, relative: &mut bool) -> Option<Vec<Condition>> {
    match expression {
        Expr::Binary(binary) if binary.attrs.is_empty() => {
            let left: Vec<Condition> = read_condition(&binary.left, relative)?;
            let right: Vec<Condition> = read_condition(&binary.right, relative)?;

            match binary.op {
                BinOp::And(_) => intersection(&left, &right),
                BinOp::Or(_) => union(left, right),
                _ => None,
            }
        }
        Expr::Paren(paren) if paren.attrs.is_empty() => read_condition(&paren.expr, relative),
        Expr::Group(group) if group.attrs.is_empty() => read_condition(&group.expr, relative),
        Expr::Macro(query) if query.attrs.is_empty() => {
            Some(vec![read_detector(&query.mac, relative)?])
        }
        _ => None,
    }
}

fn read_detector(mac: &Macro, relative: &mut bool) -> Option<Condition> {
    *relative |= mac.path.leading_colon.is_none();

    let path = &mac.path.segments;
    let detector: &Ident = match path.len() {
        2 if path[0].ident == "std" && path[1].ident == "is_x86_feature_detected" => &path[1].ident,
        3 if path[0].ident == "std" && path[1].ident == "arch" => &path[2].ident,
        _ => return None,
    };

    let spelling: Text = Text::new(detector);
    let architectures: &[&str] = detector_architectures(spelling.as_str())?;
    let feature: LitStr = mac
        .parse_body_with(|input: ParseStream<'_>| {
            let feature: LitStr = input.parse()?;
            if input.peek(Token![,]) {
                let _: Token![,] = input.parse()?;
            }

            Ok(feature)
        })
        .ok()?;

    let feature: Feature = Feature::parsed(feature);
    let matching: Vec<&str> = architectures
        .iter()
        .copied()
        .filter(|arch: &&str| knows_feature(arch, feature.name()))
        .collect();

    if matching.is_empty() {
        return None;
    }

    Some(Condition {
        arch: Some(matching),
        features: vec![feature],
    })
}

fn read_cfg_chain(mac: &Macro) -> Option<Chain> {
    let path = &mac.path;
    if path.leading_colon.is_none()
        || path.segments.len() != 2
        || path.segments[0].ident != "cfg_if"
        || path.segments[1].ident != "cfg_if"
    {
        return None;
    }

    let parser = |input: ParseStream<'_>| -> Result<Option<Chain>> {
        let mut branches: Vec<Branch> = Vec::new();

        loop {
            let _: Token![if] = input.parse()?;
            let attributes: Vec<Attribute> = input.call(Attribute::parse_outer)?;
            let [attribute] = attributes.as_slice() else {
                return Ok(None);
            };
            if !attribute.path().is_ident("cfg") {
                return Ok(None);
            }

            let body: Block = input.parse()?;
            let Some(branch) = cfg_branch(&attribute.parse_args()?, body) else {
                return Ok(None);
            };
            branches.push(branch);

            let _: Token![else] = input.parse()?;
            if !input.peek(Token![if]) {
                return Ok(Some(Chain {
                    branches,
                    baseline: input.parse()?,
                    runtime_source: false,
                    uses_cfg_if: true,
                }));
            }
        }
    };

    parser.parse2(mac.tokens.clone()).ok().flatten()
}

fn read_cfg_pair(
    enabled_attrs: &[Attribute],
    enabled: &Block,
    fallback_attrs: &[Attribute],
    fallback: &Block,
) -> Option<Chain> {
    let ([positive], [negative]) = (enabled_attrs, fallback_attrs) else {
        return None;
    };
    if !positive.path().is_ident("cfg") || !negative.path().is_ident("cfg") {
        return None;
    }

    let predicate: Meta = positive.parse_args().ok()?;
    let Meta::List(complement) = negative.parse_args().ok()? else {
        return None;
    };

    if !complement.path.is_ident("not")
        || complement.tokens.to_string() != quote!(#predicate).to_string()
    {
        return None;
    }

    let branch: Branch = cfg_branch(&predicate, enabled.clone())?;
    Some(Chain {
        branches: vec![branch],
        baseline: fallback.clone(),
        runtime_source: false,
        uses_cfg_if: false,
    })
}

fn cfg_branch(predicate: &Meta, body: Block) -> Option<Branch> {
    let alternatives: Vec<Condition> = read_cfg(predicate)?;

    if alternatives.is_empty()
        || !alternatives.iter().all(|condition: &Condition| {
            !condition.features.is_empty()
                && ARCHITECTURES
                    .iter()
                    .copied()
                    .any(|arch: &str| condition.applies(arch))
                && condition.arch.as_ref().is_none_or(|arches: &Vec<&str>| {
                    arches.iter().all(|arch: &&str| condition.applies(arch))
                })
        })
    {
        return None;
    }

    Some(Branch { alternatives, body })
}

fn read_cfg(predicate: &Meta) -> Option<Vec<Condition>> {
    match predicate {
        Meta::List(list) if list.path.is_ident("all") => {
            let arguments: Punctuated<Meta, Token![,]> =
                list.parse_args_with(Punctuated::parse_terminated).ok()?;

            arguments.iter().try_fold(
                vec![Condition::default()],
                |left: Vec<Condition>, argument: &Meta| intersection(&left, &read_cfg(argument)?),
            )
        }
        Meta::List(list) if list.path.is_ident("any") => {
            let arguments: Punctuated<Meta, Token![,]> =
                list.parse_args_with(Punctuated::parse_terminated).ok()?;

            if let Some(arches) = arguments
                .iter()
                .map(cfg_arch)
                .collect::<Option<Vec<&str>>>()
            {
                // Keep the common architecture-only alternative as one term.
                if !arches.is_empty() {
                    return Some(vec![Condition {
                        arch: Some(arches),
                        features: Vec::new(),
                    }]);
                }
            }

            arguments
                .iter()
                .try_fold(Vec::new(), |left: Vec<Condition>, argument: &Meta| {
                    union(left, read_cfg(argument)?)
                })
        }
        Meta::NameValue(value) if value.path.is_ident("target_feature") => Some(vec![Condition {
            arch: None,
            features: vec![Feature::parsed(cfg_literal(&value.value)?.clone())],
        }]),
        _ => Some(vec![Condition {
            arch: Some(vec![cfg_arch(predicate)?]),
            features: Vec::new(),
        }]),
    }
}

fn cfg_literal(expression: &Expr) -> Option<&LitStr> {
    match expression {
        Expr::Lit(literal) => match &literal.lit {
            Lit::Str(value) => Some(value),
            _ => None,
        },
        _ => None,
    }
}

fn cfg_arch(predicate: &Meta) -> Option<&'static str> {
    let Meta::NameValue(value) = predicate else {
        return None;
    };

    if !value.path.is_ident("target_arch") {
        return None;
    }

    let mut spelling: Text = Text::new("");
    let name: Cow<'_, str> = literal_value(cfg_literal(&value.value)?, &mut spelling);

    ARCHITECTURES
        .iter()
        .copied()
        .find(|arch: &&str| *arch == name.as_ref())
}

#[cfg(test)]
mod tests;
