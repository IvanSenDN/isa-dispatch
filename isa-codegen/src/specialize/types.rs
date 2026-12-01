//! Receiver and generic-bound resolution.

use alloc::boxed::Box;
use syn::{
    Expr,
    GenericParam,
    Generics,
    Path,
    Stmt,
    Type,
    TypeParamBound,
    WherePredicate, //
};

use crate::{
    registry::MethodResolution,
    text::Text, //
};

use super::Specialize;

pub(super) struct CallMethod<'graph> {
    pub(super) declaration: Option<MethodResolution<'graph>>,
    pub(super) parameter_count: Option<usize>,
}

impl Specialize<'_> {
    pub(super) fn call_method(&self, owner: &str, method: &str) -> Option<CallMethod<'_>> {
        let generic: bool = self.type_parameters.contains(owner);
        let direct: Option<MethodResolution<'_>> =
            (!generic).then(|| self.registry.resolve_method(owner, method));

        let direct_count: Option<usize> = direct
            .as_ref()
            .and_then(|method: &MethodResolution<'_>| method.parameter_count);

        if direct_count.is_some() && direct.as_ref().is_some_and(|method| method.has_helper) {
            return Some(CallMethod {
                declaration: direct,
                parameter_count: direct_count,
            });
        }

        let mut bound_declaration: Option<MethodResolution<'_>> = None;
        let mut bound_has_helper: bool = false;
        let mut bound_count: Option<usize> = None;
        let mut count_agrees: bool = true;

        for bound in self.bounds.get(owner).into_iter().flatten() {
            let candidate: MethodResolution<'_> = self.registry.resolve_method(bound, method);

            if let Some(count) = candidate.parameter_count {
                count_agrees &= *bound_count.get_or_insert(count) == count;
            }

            if candidate.has_helper {
                bound_declaration = if bound_has_helper {
                    None
                } else {
                    Some(candidate)
                };
                bound_has_helper = true;
            }
        }

        let inferred: Option<usize> = bound_count.filter(|_| count_agrees);

        if let Some(direct) = direct {
            let parameter_count: Option<usize> = direct_count.or(inferred);
            return (direct.has_helper || bound_has_helper).then_some(CallMethod {
                declaration: Some(direct),
                parameter_count,
            });
        }

        // Several generic bounds can expose the same name. Keep the ordinary
        // call in that case, but distinguish it from a path with no ISA helper.
        bound_has_helper.then_some(CallMethod {
            declaration: bound_declaration,
            parameter_count: inferred,
        })
    }

    fn method_returns_self(&self, owner: &str, method: &str) -> bool {
        if self.type_parameters.contains(owner) {
            return self
                .call_method(owner, method)
                .and_then(|call: CallMethod<'_>| call.declaration)
                .is_some_and(|method: MethodResolution<'_>| method.returns_self);
        }

        self.registry.resolve_method(owner, method).returns_self
    }

    fn add_bounds<'bound>(
        &mut self,
        owner: Box<str>,
        bounds: impl IntoIterator<Item = &'bound TypeParamBound>,
    ) {
        let mut names = bounds
            .into_iter()
            .filter_map(|bound: &TypeParamBound| {
                let TypeParamBound::Trait(bound) = bound else {
                    return None;
                };

                if bound.maybe.is_some() {
                    return None;
                }

                self.registry.trait_name(&bound.path, Some(&self.imports))
            })
            .peekable();

        if names.peek().is_some() {
            self.bounds.entry(owner).or_default().extend(names);
        }
    }

    pub(super) fn add_generics(&mut self, generics: &Generics) {
        for parameter in &generics.params {
            if let GenericParam::Type(parameter) = parameter {
                let owner: Box<str> = Box::from(Text::new(&parameter.ident).as_str());
                self.type_parameters.insert(owner.clone());
                self.add_bounds(owner, &parameter.bounds);
            }
        }

        if let Some(clause) = &generics.where_clause {
            for predicate in &clause.predicates {
                let WherePredicate::Type(predicate) = predicate else {
                    continue;
                };
                let Type::Path(bounded) = &predicate.bounded_ty else {
                    continue;
                };

                if bounded.qself.is_none() && bounded.path.get_ident().is_some() {
                    if let Some(owner) = self.owner_type(&bounded.path) {
                        self.add_bounds(owner, &predicate.bounds);
                    }
                }
            }
        }
    }

    pub(super) fn owner_type(&self, path: &Path) -> Option<Box<str>> {
        if self.imports.may_shadow(path) {
            return None;
        }

        if path.is_ident("Self") {
            return self.self_owner.map(Box::from);
        }

        if let Some(name) = path.get_ident() {
            let name: Text = Text::new(name);

            if self.type_parameters.contains(name.as_str()) {
                return Some(Box::from(name.as_str()));
            }
        }

        if path.leading_colon.is_none()
            && path.segments.first().is_some_and(|segment| {
                self.type_shadows
                    .contains(Text::new(&segment.ident).as_str())
            })
        {
            return None;
        }

        self.registry
            .trait_name(path, Some(&self.imports))
            .or_else(|| self.registry.type_name(path, Some(&self.imports)))
    }

    // Infer only the receiver types visible from syntax and the registry. For
    // chained method calls, follow the known receiver type through Self returns.
    pub(super) fn receiver_type(&self, expression: &Expr) -> Option<Box<str>> {
        match expression {
            Expr::Path(path) => path
                .path
                .get_ident()
                .and_then(|name| self.types.get(Text::new(name).as_str()).cloned()),
            Expr::Paren(value) => self.receiver_type(&value.expr),
            Expr::Group(value) => self.receiver_type(&value.expr),
            Expr::Reference(value) => self.receiver_type(&value.expr),
            Expr::Block(value) => match value.block.stmts.as_slice() {
                [Stmt::Expr(value, None)] => self.receiver_type(value),
                _ => None,
            },
            Expr::Unsafe(value) => match value.block.stmts.as_slice() {
                [Stmt::Expr(value, None)] => self.receiver_type(value),
                _ => None,
            },
            Expr::Call(call) => match &*call.func {
                Expr::Path(path) => {
                    if path.qself.is_some() {
                        return None;
                    }

                    if let Some(constructor) = self.owner_type(&path.path) {
                        return Some(constructor);
                    }

                    let mut owner = path.path.clone();
                    if owner.segments.len() > 1 {
                        let method: Text = Text::new(&owner.segments.last()?.ident);
                        owner.segments.pop();
                        owner.segments.pop_punct();
                        let owner: Box<str> = self.owner_type(&owner)?;
                        return self
                            .method_returns_self(&owner, method.as_str())
                            .then_some(owner);
                    }

                    // A source-known unqualified type in call position is a
                    // tuple constructor, not an arbitrary factory function.
                    self.owner_type(&owner)
                }
                _ => None,
            },
            Expr::MethodCall(call) => {
                self.method_result_owner(&call.receiver, &Text::new(&call.method))
            }
            _ => None,
        }
    }

    fn method_result_owner(&self, receiver: &Expr, spelling: &Text) -> Option<Box<str>> {
        let owner: Box<str> = self.receiver_type(receiver)?;
        let method: &str = spelling.as_str();

        self.method_returns_self(&owner, method).then_some(owner)
    }
}
