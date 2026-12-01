//! Render one method leaf as tokens or as an AST for further rewriting.

use super::super::VersionOutput;
use crate::expand::{
    feature_conditions::{
        FeatureTarget,
        specialize, //
    },
    helper_attribute, //
};
use alloc::{
    borrow::Cow,
    boxed::Box,
    vec::Vec, //
};
use core::option::Option;
use proc_macro2::{
    Ident,
    TokenStream, //
};
use quote::ToTokens;
use quote::quote;
use syn::parse::Parser;
use syn::{
    AttrStyle,
    Attribute,
    Block,
    FnModifiers,
    GenericParam,
    Generics,
    ItemFn,
    ReturnType,
    Safety,
    Signature,
    Stmt,
    Token,
    Visibility,
    WhereClause,
    parse_quote, //
};

pub(super) enum FeatureProof<'a> {
    None,
    Fixed(u128, Option<(FeatureTarget, &'a str)>),
    Inherited(Option<(FeatureTarget, &'a str)>),
}

impl FeatureProof<'_> {
    fn context(&self) -> Option<u128> {
        match *self {
            Self::Fixed(context, _) => Some(context),
            Self::None | Self::Inherited(_) => None,
        }
    }
}

// Keep an AST when trait expansion still needs to rewrite helper calls.
// Otherwise emit tokens directly and reuse the serialized statements across versions.
pub(super) fn emit_version(
    output: &mut VersionOutput<'_>,
    source: &ItemFn,
    body: &Block,
    name: &Ident,
    generated_attributes: TokenStream,
    proof: FeatureProof<'_>,
    shared_body: Option<&TokenStream>,
) {
    let attributes = source
        .attrs
        .iter()
        .filter(|attribute: &&Attribute| !attribute.path().is_ident("doc"))
        .filter_map(helper_attribute);

    // Feature checks establish the helper's ISA precondition. They cannot
    // authorize raw pointer accesses or other unsafe operations in a safe API.
    let safety_lint: Option<TokenStream> = (!matches!(source.sig.safety, Safety::Unsafe(_)))
        .then(|| quote!(#[forbid(unsafe_op_in_unsafe_fn)]));

    let specialized: Option<Block> = match proof {
        FeatureProof::Fixed(_, Some((target, features)))
        | FeatureProof::Inherited(Some((target, features))) => specialize(body, target, features),
        _ => None,
    };
    let shared_body: Option<&TokenStream> = if specialized.is_some() {
        None
    } else {
        shared_body
    };
    let body: &Block = specialized.as_ref().unwrap_or(body);

    match output {
        VersionOutput::Ast(items) => {
            let mut signature: Signature = source.sig.clone();
            signature.ident = name.clone();
            signature.safety = parse_quote!(unsafe);
            signature.constness = None;

            if matches!(proof, FeatureProof::Inherited(_)) {
                insert_inherited_context(&mut signature.generics);
            }

            let mut attrs: Vec<Attribute> = Vec::with_capacity(source.attrs.len() + 4);
            attrs.extend(attributes.map(Cow::into_owned));
            attrs.extend(
                Attribute::parse_outer
                    .parse2(generated_attributes)
                    .expect("generated ISA attributes must be valid"),
            );

            if safety_lint.is_some() {
                attrs.push(parse_quote!(#[forbid(unsafe_op_in_unsafe_fn)]));
            }

            let mut body: Box<Block> = Box::new(body.clone());
            if let Some(context) = proof.context() {
                body.stmts.insert(
                    0,
                    parse_quote!(const __ISA_DISPATCH_PROOF: u128 = #context;),
                );
            }

            items.push(ItemFn {
                attrs,
                vis: source.vis.clone(),
                modifiers: FnModifiers::default(),
                sig: signature,
                block: body,
            });
        }
        VersionOutput::Tokens(tokens) => {
            let body: Cow<'_, TokenStream> = match shared_body {
                Some(shared) => Cow::Borrowed(shared),
                None => Cow::Owned(body_statements(body)),
            };
            let statements: &TokenStream = body.as_ref();
            let context: Option<TokenStream> = proof
                .context()
                .map(|context: u128| quote!(const __ISA_DISPATCH_PROOF: u128 = #context;));

            // Match syn's printing of ItemFn, including inner attributes.
            let outer_attributes = attributes.clone().filter(|attribute: &Cow<'_, Attribute>| {
                matches!(attribute.style, AttrStyle::Outer)
            });
            let inner_attributes = attributes.filter(|attribute: &Cow<'_, Attribute>| {
                matches!(attribute.style, AttrStyle::Inner(_))
            });
            let visibility: &Visibility = &source.vis;
            let signature: &Signature = &source.sig;
            let function_keyword: &Token![fn] = &signature.fn_token;

            let generics: Cow<'_, Generics> = if matches!(proof, FeatureProof::Inherited(_)) {
                let mut generics: Generics = signature.generics.clone();
                insert_inherited_context(&mut generics);
                Cow::Owned(generics)
            } else {
                Cow::Borrowed(&signature.generics)
            };
            let where_clause: &Option<WhereClause> = &generics.where_clause;
            let return_type: &ReturnType = &signature.output;

            let mut parameters: TokenStream = TokenStream::new();
            signature
                .paren_token
                .surround(&mut parameters, |tokens: &mut TokenStream| {
                    signature.inputs.to_tokens(tokens);
                });

            tokens.extend(quote! {
                #(#outer_attributes)*
                #generated_attributes
                #safety_lint
                #visibility unsafe #function_keyword #name #generics #parameters #return_type #where_clause {
                    #(#inner_attributes)*
                    #context
                    #statements
                }
            });
        }
    }
}

fn insert_inherited_context(generics: &mut Generics) {
    let lifetime_count: usize = generics
        .params
        .iter()
        .take_while(|parameter: &&GenericParam| matches!(parameter, GenericParam::Lifetime(_)))
        .count();

    generics.params.insert(
        lifetime_count,
        parse_quote!(const __ISA_DISPATCH_PROOF: u128),
    );
    generics.lt_token = Some(Default::default());
    generics.gt_token = Some(Default::default());
}

pub(super) fn body_statements(body: &Block) -> TokenStream {
    let statements: &[Stmt] = &body.stmts;
    quote!(#(#statements)*)
}
