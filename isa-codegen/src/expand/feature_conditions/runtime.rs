//! Resolve standard runtime feature tests against a known profile.

use super::super::{
    automatic::{
        external_std_shadowed,
        literal_value,
        relative_std_unshadowed, //
    }, //
};
use crate::text::Text;
use alloc::borrow::Cow;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Attribute,
    Block,
    Expr,
    ExprMacro,
    LitStr,
    Macro,
    Result,
    Token,
    parse::ParseStream,
    parse_quote, //
};

use super::{
    Conditions,
    FeatureTarget, //
};

pub(super) enum RuntimeFeature {
    Guaranteed,
    Build(LitStr),
}

impl Conditions<'_> {
    pub(super) fn runtime_feature(&self, query: &ExprMacro) -> Option<RuntimeFeature> {
        let mac: &Macro = &query.mac;
        let target: FeatureTarget = self.target?;

        if !target.matches_detector(&mac.path) || external_std_shadowed() {
            return None;
        }

        if mac.path.leading_colon.is_none()
            && !relative_std_unshadowed(mac.path.segments[0].ident.span())
        {
            return None;
        }

        let parser = |input: ParseStream<'_>| -> Result<LitStr> {
            let feature: LitStr = input.parse()?;

            if input.peek(Token![,]) {
                let _: Token![,] = input.parse()?;
            }

            Ok(feature)
        };

        let argument: LitStr = mac.parse_body_with(parser).ok()?;
        let mut spelling: Text = Text::new("");
        let literal: Cow<'_, str> = literal_value(&argument, &mut spelling);
        let feature: &str = match (target, literal.as_ref()) {
            (FeatureTarget::Aarch64, "asimd") => "neon",
            (FeatureTarget::X86_32 | FeatureTarget::X86_64, "abm") => "lzcnt",
            (_, name) => name,
        };

        let enabled: bool = match (target, feature) {
            (FeatureTarget::Aarch64, "fp") => self.guarantees("neon"),
            (FeatureTarget::Aarch64, "pmull") => self.guarantees("aes"),
            _ => self.guarantees(feature),
        };

        if enabled {
            return Some(RuntimeFeature::Guaranteed);
        }

        // A lower profile can inherit features from the compiler flags.
        // Independent bundle features still need runtime detection.
        target
            .profiled_feature(feature)
            .then(|| RuntimeFeature::Build(LitStr::new(feature, argument.span())))
    }

    pub(super) fn fold_feature_branch(&mut self, expression: &mut Expr) {
        let Expr::If(branch) = expression else { return };
        let Expr::Macro(query) = branch.cond.as_ref() else {
            return;
        };

        if !query.attrs.is_empty() {
            return;
        }

        let Some(feature) = self.runtime_feature(query) else {
            return;
        };

        let attributes: &[Attribute] = &branch.attrs;
        let then_branch: &Block = &branch.then_branch;
        let selected: TokenStream = if branch.else_branch.is_none() {
            // An if without an else expects a unit value from its body.
            quote!({ let (): () = #then_branch; })
        } else {
            quote!(#then_branch)
        };

        *expression = match feature {
            RuntimeFeature::Guaranteed => parse_quote!(#(#attributes)* #selected),
            RuntimeFeature::Build(name) => {
                let otherwise: TokenStream =
                    match branch.else_branch.as_ref().map(|(_, body)| body.as_ref()) {
                        Some(Expr::Block(block)) => quote!(#block),
                        other => quote!({ #other }),
                    };

                parse_quote! {
                    #(#attributes)*
                    {
                        #[cfg(target_feature = #name)]
                        #selected
                        #[cfg(not(target_feature = #name))]
                        #otherwise
                    }
                }
            }
        };

        self.changed = true;
    }
}
