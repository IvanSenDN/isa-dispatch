//! Supported item templates used to discover annotated definitions.

use super::syntax::syntax_tokens;

use crate::text::Text;

use alloc::{
    collections::{
        BTreeMap,
        BTreeSet, //
    },
    vec::Vec, //
};
use proc_macro2::{
    Delimiter,
    Group,
    Span,
    TokenStream,
    TokenTree, //
};
use quote::quote;
use syn::{
    Error,
    Ident,
    Result, //
};

pub(super) fn expand_macro(
    definition: TokenStream,
    invocation: TokenStream,
) -> Result<TokenStream> {
    let tokens: Vec<TokenTree> = definition.into_iter().collect();
    let mut position: usize = 0;

    while position < tokens.len() {
        if matches!(&tokens[position], TokenTree::Punct(p) if p.as_char() == ';') {
            position += 1;
            continue;
        }

        let Some(TokenTree::Group(pattern)) = tokens.get(position) else {
            return Err(Error::new(
                Span::call_site(),
                "Unsupported dispatch macro template",
            ));
        };
        let Some(TokenTree::Group(body)) = tokens.get(position + 3) else {
            return Err(Error::new(
                Span::call_site(),
                "Unsupported dispatch macro body",
            ));
        };

        if let Some(expanded) =
            expand_comma_list(pattern.stream(), body.stream(), invocation.clone())?
        {
            return Ok(expanded);
        }

        if let Ok(variants) = optional_patterns(pattern.stream()) {
            for variant in variants {
                if let Some(bindings) = macro_bindings(variant, invocation.clone()) {
                    return substitute(body.stream(), &bindings);
                }
            }
        }

        position += 4;
    }

    Err(Error::new(
        Span::call_site(),
        "Unsupported dispatch macro arguments",
    ))
}

fn macro_bindings(
    pattern: TokenStream,
    invocation: TokenStream,
) -> Option<BTreeMap<Box<str>, TokenStream>> {
    let parameters: Vec<TokenStream> = comma_parts(pattern);
    let values: Vec<TokenStream> = comma_parts(invocation);

    if parameters.len() != values.len() {
        return None;
    }

    let mut bindings: BTreeMap<Box<str>, TokenStream> = BTreeMap::new();

    for (parameter, value) in parameters.into_iter().zip(values) {
        let parameter: Vec<TokenTree> = parameter.into_iter().collect();
        let value: Vec<TokenTree> = value.into_iter().collect();

        let prefix: usize = parameter
            .iter()
            .position(
                |token: &TokenTree| matches!(token, TokenTree::Punct(p) if p.as_char() == '$'),
            )
            .unwrap_or(parameter.len());

        if value.len() < prefix {
            return None;
        }

        let expected_prefix: TokenStream = parameter[..prefix].iter().cloned().collect();
        let actual_prefix: TokenStream = value[..prefix].iter().cloned().collect();

        if syntax_tokens(expected_prefix) != syntax_tokens(actual_prefix) {
            return None;
        }

        if prefix == parameter.len() {
            if prefix != value.len() {
                return None;
            }
            continue;
        }

        let [
            TokenTree::Punct(dollar),
            TokenTree::Ident(name),
            TokenTree::Punct(colon),
            TokenTree::Ident(fragment),
        ] = &parameter[prefix..]
        else {
            return None;
        };

        if dollar.as_char() != '$' || colon.as_char() != ':' {
            return None;
        }

        let captured: &[TokenTree] = &value[prefix..];

        if captured.is_empty() {
            return None;
        }
        if fragment == "ident" && !matches!(captured, [TokenTree::Ident(_)]) {
            return None;
        }
        if fragment == "literal" && !matches!(captured, [TokenTree::Literal(_)]) {
            return None;
        }

        bindings.insert(
            Box::from(Text::new(name).as_str()),
            captured.iter().cloned().collect(),
        );
    }

    Some(bindings)
}

fn expand_comma_list(
    pattern: TokenStream,
    body: TokenStream,
    invocation: TokenStream,
) -> Result<Option<TokenStream>> {
    let pattern: Vec<TokenTree> = pattern.into_iter().collect();

    let [
        TokenTree::Punct(dollar),
        TokenTree::Group(repeated),
        TokenTree::Punct(separator),
        TokenTree::Punct(repetition),
        rest @ ..,
    ] = pattern.as_slice()
    else {
        return Ok(None);
    };

    if dollar.as_char() != '$'
        || separator.as_char() != ','
        || !matches!(repetition.as_char(), '*' | '+')
    {
        return Ok(None);
    }

    // The only suffix supported here is the optional trailing comma.
    if !rest.is_empty() {
        let [
            TokenTree::Punct(dollar),
            TokenTree::Group(comma),
            TokenTree::Punct(optional),
        ] = rest
        else {
            return Ok(None);
        };

        if dollar.as_char() != '$'
            || optional.as_char() != '?'
            || syntax_tokens(comma.stream()) != syntax_tokens(quote!(,))
        {
            return Ok(None);
        }
    }

    let body: Vec<TokenTree> = body.into_iter().collect();

    let [
        TokenTree::Punct(dollar),
        TokenTree::Group(output),
        TokenTree::Punct(repetition),
    ] = body.as_slice()
    else {
        return Ok(None);
    };

    if dollar.as_char() != '$' || !matches!(repetition.as_char(), '*' | '+') {
        return Ok(None);
    }

    let values: Vec<TokenStream> = comma_parts(invocation);

    if values.is_empty() && repetition.as_char() == '+' {
        return Ok(None);
    }

    let mut expanded: TokenStream = TokenStream::new();

    for value in values {
        let Some(bindings) = macro_bindings(repeated.stream(), value) else {
            return Ok(None);
        };

        expanded.extend(substitute(output.stream(), &bindings)?);
    }

    Ok(Some(expanded))
}

// Split only this token level; commas inside bracket/brace/paren groups stay intact.
fn comma_parts(tokens: TokenStream) -> Vec<TokenStream> {
    let mut result = Vec::new();
    let mut part = TokenStream::new();

    for token in tokens {
        if matches!(&token, TokenTree::Punct(p) if p.as_char() == ',') {
            result.push(part);
            part = TokenStream::new();
        } else {
            part.extend([token]);
        }
    }

    if !part.is_empty() {
        result.push(part);
    }

    result
}

// Replace bound metavariables recursively, preserving nested delimiters and spans.
// An optional output group is present only when all its metavariables were bound.
fn substitute(
    tokens: TokenStream,
    bindings: &BTreeMap<Box<str>, TokenStream>,
) -> Result<TokenStream> {
    let mut result = TokenStream::new();
    let mut tokens = tokens.into_iter();

    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Punct(p) if p.as_char() == '$' => match tokens.next() {
                Some(TokenTree::Ident(name)) if name != "crate" => result.extend(
                    bindings
                        .get(Text::new(&name).as_str())
                        .cloned()
                        .ok_or_else(|| {
                            Error::new(name.span(), "Unknown dispatch macro metavariable")
                        })?,
                ),
                Some(TokenTree::Ident(name)) => {
                    result.extend([TokenTree::Ident(Ident::new("crate", name.span()))])
                }
                Some(TokenTree::Group(group)) => {
                    if !matches!(tokens.next(), Some(TokenTree::Punct(p)) if p.as_char() == '?') {
                        return Err(Error::new(
                            p.span(),
                            "Dispatch macro supports optional groups; repeated groups require scanner support",
                        ));
                    }

                    if metavariables(group.stream())
                        .iter()
                        .all(|name| bindings.contains_key(name))
                    {
                        result.extend(substitute(group.stream(), bindings)?);
                    }
                }
                _ => {
                    return Err(Error::new(
                        p.span(),
                        "Unsupported dispatch macro substitution",
                    ));
                }
            },
            TokenTree::Group(group) => {
                let mut nested =
                    Group::new(group.delimiter(), substitute(group.stream(), bindings)?);
                nested.set_span(group.span());
                result.extend([TokenTree::Group(nested)]);
            }
            token => result.extend([token]),
        }
    }

    Ok(result)
}

// Inspect attribute tokens, not text matches: a string or an unrelated identifier
// containing "dispatch" must not trigger template expansion.
pub(super) fn contains_dispatch_attribute(tokens: TokenStream) -> bool {
    let tokens: Vec<_> = tokens.into_iter().collect();

    for pair in tokens.windows(2) {
        if matches!(&pair[0], TokenTree::Punct(p) if p.as_char() == '#') {
            if let TokenTree::Group(group) = &pair[1] {
                if group.delimiter() == Delimiter::Bracket {
                    let last = group
                        .stream()
                        .into_iter()
                        .take_while(|t| match t {
                            TokenTree::Group(_) => false,
                            TokenTree::Punct(p) if p.as_char() == '=' => false,
                            _ => true,
                        })
                        .filter_map(|t| {
                            if let TokenTree::Ident(i) = t {
                                Some(i)
                            } else {
                                None
                            }
                        })
                        .last();

                    if last.is_some_and(|name| name == "isa") {
                        return true;
                    }
                }
            }
        }
    }

    tokens.into_iter().any(|t| match t {
        TokenTree::Group(g) => contains_dispatch_attribute(g.stream()),
        _ => false,
    })
}

// Turn ($a:ident $(, $b:ident)?) into matcher variants with one or two arguments.
// expand_macro selects a variant by arity; * and + repetitions are rejected.
fn optional_patterns(tokens: TokenStream) -> Result<Vec<TokenStream>> {
    let mut variants = vec![TokenStream::new()];
    let mut tokens = tokens.into_iter().peekable();

    while let Some(token) = tokens.next() {
        if matches!(&token, TokenTree::Punct(p) if p.as_char() == '$')
            && matches!(tokens.peek(), Some(TokenTree::Group(_)))
        {
            let Some(TokenTree::Group(group)) = tokens.next() else {
                unreachable!()
            };

            if !matches!(tokens.next(), Some(TokenTree::Punct(p)) if p.as_char() == '?') {
                return Err(Error::new(
                    group.span(),
                    "Unsupported dispatch macro matcher repetition",
                ));
            }

            let mut included = variants.clone();

            for variant in &mut included {
                variant.extend(group.stream());
            }

            variants.extend(included);
        } else {
            for variant in &mut variants {
                variant.extend([token.clone()]);
            }
        }
    }

    Ok(variants)
}

// Used to decide whether an optional substitution group has its required bindings.
fn metavariables(tokens: TokenStream) -> BTreeSet<Box<str>> {
    let mut result = BTreeSet::new();
    let mut tokens = tokens.into_iter();

    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Punct(p) if p.as_char() == '$' => {
                if let Some(TokenTree::Ident(name)) = tokens.next() {
                    if name != "crate" {
                        result.insert(Box::<str>::from(Text::new(&name).as_str()));
                    }
                }
            }
            TokenTree::Group(group) => result.extend(metavariables(group.stream())),
            _ => {}
        }
    }

    result
}
