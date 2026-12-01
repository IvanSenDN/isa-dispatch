//! Check that an owner and its bounds can support inherent helpers.

use crate::text::Text;
use alloc::{
    borrow::Cow,
    collections::BTreeSet,
    string::String,
    vec::Vec, //
};
use syn::{
    ExprPath,
    GenericArgument,
    GenericParam,
    Ident,
    ItemImpl,
    Lifetime,
    PathArguments,
    Token,
    Type,
    TypeParamBound,
    WherePredicate,
    parse_quote,
    punctuated::Punctuated,
    visit::{
        Visit,
        visit_expr_path,
        visit_type, //
    }, //
};

struct OwnerParameters(BTreeSet<String>);

impl<'ast> Visit<'ast> for OwnerParameters {
    fn visit_type(&mut self, ty: &'ast Type) {
        if let Type::Path(path) = ty {
            if path.qself.is_some() {
                return;
            }

            if path.path.segments.len() == 1 {
                self.0.insert(path.path.segments[0].ident.to_string());
            }
        }

        visit_type(self, ty);
    }

    fn visit_expr_path(&mut self, expression: &'ast ExprPath) {
        if expression.qself.is_none() && expression.path.segments.len() == 1 {
            self.0.insert(expression.path.segments[0].ident.to_string());
        }

        visit_expr_path(self, expression);
    }

    fn visit_lifetime(&mut self, lifetime: &'ast Lifetime) {
        self.0.insert(lifetime.ident.to_string());
    }
}

// An unmarked trait has no public trait bridge to expose. Preserve its original
// inherent helpers only for nominal owners whose parameters are in Self.
pub(super) fn supports_inherent_helpers(implementation: &ItemImpl) -> bool {
    let Type::Path(owner) = &*implementation.self_ty else {
        return false;
    };

    if owner.qself.is_some() {
        return false;
    }

    let Some(last) = owner.path.segments.last() else {
        return false;
    };

    if matches!(
        Text::new(&last.ident).as_str(),
        "bool"
            | "char"
            | "str"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "f32"
            | "f64"
    ) {
        return false;
    }

    let mut parameters: OwnerParameters = OwnerParameters(BTreeSet::new());
    parameters.visit_type(&implementation.self_ty);

    let mut bounds: Vec<(Cow<'_, Type>, &Punctuated<TypeParamBound, Token![+]>)> = implementation
        .generics
        .params
        .iter()
        .filter_map(|parameter: &GenericParam| {
            let GenericParam::Type(parameter) = parameter else {
                return None;
            };

            let name: &Ident = &parameter.ident;
            Some((Cow::Owned(parse_quote!(#name)), &parameter.bounds))
        })
        .collect();

    if let Some(where_clause) = &implementation.generics.where_clause {
        for predicate in &where_clause.predicates {
            if let WherePredicate::Type(predicate) = predicate {
                bounds.push((Cow::Borrowed(&predicate.bounded_ty), &predicate.bounds));
            }
        }
    }

    let declared: BTreeSet<String> = implementation
        .generics
        .params
        .iter()
        .filter_map(|parameter: &GenericParam| match parameter {
            GenericParam::Type(parameter) => Some(parameter.ident.to_string()),
            GenericParam::Const(parameter) => Some(parameter.ident.to_string()),
            GenericParam::Lifetime(_) => None,
        })
        .collect();

    loop {
        let previous: usize = parameters.0.len();

        for (bounded, bound_list) in &bounds {
            let mut input: OwnerParameters = OwnerParameters(BTreeSet::new());
            input.visit_type(bounded);

            for bound in *bound_list {
                let TypeParamBound::Trait(bound) = bound else {
                    continue;
                };

                let mut required: OwnerParameters = OwnerParameters(BTreeSet::new());
                let mut outputs: Vec<&Type> = Vec::new();

                for segment in &bound.path.segments {
                    if let PathArguments::AngleBracketed(arguments) = &segment.arguments {
                        for argument in &arguments.args {
                            if let GenericArgument::AssocType(binding) = argument {
                                outputs.push(&binding.ty);
                            } else {
                                required.visit_generic_argument(argument);
                            }
                        }
                    } else {
                        required.visit_path_arguments(&segment.arguments);
                    }
                }

                if input
                    .0
                    .intersection(&declared)
                    .chain(required.0.intersection(&declared))
                    .all(|name: &String| parameters.0.contains(name))
                {
                    for output in outputs {
                        parameters.visit_type(output);
                    }
                }
            }
        }

        if parameters.0.len() == previous {
            break;
        }
    }

    declared.is_subset(&parameters.0)
}
