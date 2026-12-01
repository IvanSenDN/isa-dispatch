//! Walk authored bodies and track scopes while specializing calls.

use super::{
    Specialize,
    scope::{
        Checkpoint,
        InferredBindings, //
    }, //
};
use crate::{
    expand::policy::{
        DispatchPolicy, //
        FeatureBundle,  //
    },
    text::Text, //
};
use alloc::{
    boxed::Box,
    rc::Rc, //
};
use core::mem::replace;
use proc_macro2::TokenStream as Tokens;
use syn::{
    Arm,
    Attribute,
    BinOp,
    Block,
    Expr,
    ExprClosure,
    ExprForLoop,
    ExprIf,
    ExprWhile,
    Item,
    ItemFn,
    Local,
    Pat,
    Safety,
    Stmt,
    visit_mut::{
        VisitMut,
        visit_block_mut,
        visit_expr_closure_mut,
        visit_expr_mut,
        visit_local_mut, //
    }, //
};

mod calls;
#[cfg(test)]
mod tests;

use calls::{
    scope_function_call,
    scope_method_call, //
};

impl Specialize<'_> {
    // Index items and imports for the whole block before visiting expressions.
    // Local variable bindings enter scope in statement order during the walk.
    pub(super) fn visit_body(&mut self, block: &mut Block) {
        for statement in &block.stmts {
            if let Stmt::Item(Item::Use(item)) = statement {
                self.imports.push(item);
            }
        }

        for statement in &block.stmts {
            match statement {
                Stmt::Item(Item::Struct(item)) => {
                    self.type_shadows
                        .insert(Box::from(Text::new(&item.ident).as_str()));
                }
                Stmt::Item(Item::Enum(item)) => {
                    self.type_shadows
                        .insert(Box::from(Text::new(&item.ident).as_str()));
                }
                Stmt::Item(Item::Type(item)) => {
                    self.type_shadows
                        .insert(Box::from(Text::new(&item.ident).as_str()));
                }
                Stmt::Item(Item::Const(item)) => {
                    self.shadows
                        .insert(Box::<str>::from(Text::new(&item.ident).as_str()));
                }
                Stmt::Item(Item::Static(item)) => {
                    self.shadows
                        .insert(Box::<str>::from(Text::new(&item.ident).as_str()));
                }
                Stmt::Item(Item::Fn(item)) => {
                    let name = Box::<str>::from(Text::new(&item.sig.ident).as_str());

                    if !matches!(item.sig.safety, Safety::Unsafe(_))
                        && !item.attrs.iter().any(|attribute: &Attribute| {
                            attribute.path().is_ident("target_feature")
                        })
                        && self.registry.has_isa_attribute(&item.attrs, &self.imports)
                    {
                        let bundle: Option<FeatureBundle> = self
                            .registry
                            .isa_options_in_scope(&item.attrs, &self.imports)
                            .and_then(DispatchPolicy::declared_bundle);

                        self.local_helpers.insert(Rc::from(name), bundle);
                    } else {
                        self.shadows.insert(name);
                    }
                }
                _ => {}
            }
        }

        visit_block_mut(self, block);
    }

    fn with_pattern_scope(&mut self, visit: impl FnOnce(&mut Self)) {
        let shadows: Checkpoint = self.shadows.begin();
        let types: Checkpoint = self.types.begin();

        visit(self);

        self.shadows.restore(shadows);
        self.types.restore(types);
    }

    // Visit the right side of a let-chain with the bindings introduced on its left.
    // The enclosing visitor restores those bindings after the guarded branch.
    fn visit_condition(&mut self, expression: &mut Expr) {
        match expression {
            Expr::Let(condition) => {
                self.visit_expr_mut(&mut condition.expr);
                self.shadow_pattern(&condition.pat);
                self.bind_annotations(&condition.pat);
            }
            Expr::Binary(condition) if matches!(condition.op, BinOp::And(_)) => {
                self.visit_condition(&mut condition.left);
                self.visit_condition(&mut condition.right);
            }
            Expr::Paren(condition) => self.visit_condition(&mut condition.expr),
            Expr::Group(condition) => self.visit_condition(&mut condition.expr),
            _ => self.visit_expr_mut(expression),
        }
    }
}

impl VisitMut for Specialize<'_> {
    fn visit_block_mut(&mut self, block: &mut Block) {
        let types: Checkpoint = self.types.begin();
        let type_shadows: Checkpoint = self.type_shadows.begin();
        let imports: usize = self.imports.len();
        let shadows: Checkpoint = self.shadows.begin();
        let helpers: Checkpoint = self.local_helpers.begin();

        self.visit_body(block);

        self.types.restore(types);
        self.type_shadows.restore(type_shadows);
        self.imports.truncate(imports);
        self.shadows.restore(shadows);
        self.local_helpers.restore(helpers);
    }

    fn visit_local_mut(&mut self, local: &mut Local) {
        let bindings: Option<InferredBindings> = local
            .init
            .as_ref()
            .map(|init| self.infer_bindings(&local.pat, &init.expr));

        visit_local_mut(self, local);

        self.shadow_pattern(&local.pat);

        if let Some(bindings) = bindings {
            bindings.apply(self);
        }

        self.bind_annotations(&local.pat);
    }

    fn visit_expr_closure_mut(&mut self, closure: &mut ExprClosure) {
        self.with_pattern_scope(|specialize: &mut Self| {
            for pattern in &closure.inputs {
                specialize.shadow_pattern(pattern);
                specialize.bind_annotations(pattern);
            }

            visit_expr_closure_mut(specialize, closure);
        });
    }

    // Nested functions have their own dispatch expansion and cannot capture this
    // function's __ISA_DISPATCH_PROOF const parameter.
    fn visit_item_fn_mut(&mut self, _function: &mut ItemFn) {}

    fn visit_expr_for_loop_mut(&mut self, expression: &mut ExprForLoop) {
        self.visit_expr_mut(&mut expression.expr);

        self.with_pattern_scope(|specialize: &mut Self| {
            specialize.shadow_pattern(&expression.pat);
            specialize.visit_block_mut(&mut expression.body);
        });
    }

    fn visit_arm_mut(&mut self, arm: &mut Arm) {
        self.with_pattern_scope(|specialize: &mut Self| {
            specialize.shadow_pattern(&arm.pat);
            if let Pat::Guard(pattern) = &mut arm.pat {
                specialize.visit_condition(&mut pattern.guard);
            }

            specialize.visit_expr_mut(&mut arm.body);
        });
    }

    fn visit_expr_if_mut(&mut self, expression: &mut ExprIf) {
        self.with_pattern_scope(|specialize: &mut Self| {
            specialize.visit_condition(&mut expression.cond);
            specialize.visit_block_mut(&mut expression.then_branch);
        });

        if let Some((_, branch)) = &mut expression.else_branch {
            self.visit_expr_mut(branch);
        }
    }

    fn visit_expr_while_mut(&mut self, expression: &mut ExprWhile) {
        self.with_pattern_scope(|specialize: &mut Self| {
            specialize.visit_condition(&mut expression.cond);
            specialize.visit_block_mut(&mut expression.body);
        });
    }

    fn visit_expr_mut(&mut self, expression: &mut Expr) {
        if let Expr::MethodCall(call) = expression {
            if let Some(receiver) = self.rewrite_method_call(call) {
                let Expr::MethodCall(call) = replace(expression, Expr::Verbatim(Tokens::new()))
                else {
                    unreachable!();
                };
                *expression = scope_method_call(call, receiver);
            }
        } else if let Expr::Call(call) = expression {
            if self.rewrite_function_call(call) {
                let Expr::Call(call) = replace(expression, Expr::Verbatim(Tokens::new())) else {
                    unreachable!();
                };
                *expression = scope_function_call(call);
            }
        } else {
            visit_expr_mut(self, expression);
        }
    }
}
