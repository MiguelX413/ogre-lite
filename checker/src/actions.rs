//! Checks `@{ }` and `>>=`, which join actions with the standard `Monad`.

use crate::classes::{Constraint, DeclarationId};
use crate::declarations::{Checker, PRELUDE};
use crate::diagnostics::DiagnosticKind;
use crate::infer::{function, function_called, unit};
use crate::numbers::ObligationKind;
use crate::value::{Lazy, Value, ValueRef};
use ast::{Calls, Declaration, ExprId, ExprKind, StmtId, StmtKind};
use std::rc::Rc;
use syntax::Span;

/// The type of an action, such as `IO(U24)` for a maker `IO` and a result `U24`.
fn action_type(maker: &ValueRef, result: &ValueRef) -> ValueRef {
    Rc::new(Value::Apply {
        function: Rc::clone(maker),
        argument: Rc::clone(result),
    })
}

impl Checker<'_> {
    /// Checks `@{ }`, whose steps all share one maker.
    pub(crate) fn check_action_block(
        &mut self,
        id: ExprId,
        at_sign: Span,
        statements: &[StmtId],
        tail: Option<ExprId>,
        expected: &ValueRef,
    ) {
        let maker = self.maker(at_sign);
        let mut result = self.unlisted_type();
        if !self.is_action(expected, &maker, &result) {
            let kind = DiagnosticKind::Mismatch {
                expected: self.show(expected),
                found: "an action".to_owned(),
            };
            self.report(kind, self.span(id));
        }
        let outer = self.context.environment.clone();
        let mut has_returned = false;
        for statement in statements {
            match self.statement(self.context.file, *statement) {
                StmtKind::Bind(binding) => {
                    let ty = match &binding.annotation {
                        Some(annotation) => self.type_value(annotation.ty).1,
                        None => self.unlisted_type(),
                    };
                    self.check_action(binding.initializer, &maker, &ty);
                    self.pattern(binding.pattern, &ty, None);
                    let span = self.span(binding.pattern);
                    let value = self.pattern_value(self.at(binding.pattern));
                    self.require_layout_of(&ty, span, Lazy::Ready(value));
                    self.require_coverage(&ty, vec![binding.pattern], span);
                }
                StmtKind::Expression { expression, .. } => {
                    let dropped = self.unlisted_type();
                    self.check_step(*expression, &maker, &dropped);
                    self.require(&dropped, self.span(*expression), ObligationKind::Dropped);
                }
                StmtKind::Return { keyword, value, .. } => {
                    if let Some(value) = value {
                        self.check(*value, &result);
                    } else {
                        self.expect(&result, &unit(), *keyword);
                    }
                    // What comes after this never runs, so it can have any result.
                    has_returned = true;
                    result = self.unlisted_type();
                }
                _ => self.check_statement(*statement),
            }
        }
        if let Some(tail) = tail {
            self.check_step(tail, &maker, &result);
        } else if !has_returned {
            self.expect(&result, &unit(), self.span(id));
        }
        self.context.environment = outer;
    }
    /// Checks a step or the final action of a block. An `if` there can leave out its `else`,
    /// and so can one in its branches.
    fn check_step(&mut self, id: ExprId, maker: &ValueRef, result: &ValueRef) {
        let inner = self.without_parentheses(id);
        let ExprKind::If {
            condition,
            then_branch,
            else_branch,
            ..
        } = self.kind(self.at(inner))
        else {
            return self.check_action(id, maker, result);
        };
        self.condition(*condition);
        if else_branch.is_none() {
            self.expect(result, &unit(), self.span(id));
        }
        crate::grow(|| {
            self.where_given(*condition, true, |checker| {
                checker.check_step(*then_branch, maker, result);
            });
            if let Some(branch) = else_branch {
                self.where_given(*condition, false, |checker| {
                    checker.check_step(branch.expression, maker, result);
                });
            }
        });
    }
    /// Checks an action with this maker, which may not be known yet.
    fn check_action(&mut self, id: ExprId, maker: &ValueRef, result: &ValueRef) {
        let inner = self.without_parentheses(id);
        let passes_type_on = matches!(
            self.kind(self.at(inner)),
            ExprKind::Block { .. } | ExprKind::If { .. }
        );
        if passes_type_on || !matches!(*self.normal(maker), Value::Meta(_)) {
            return self.check(id, &action_type(maker, result));
        }
        let found = self.infer(id);
        let any = self.unlisted_type();
        if self.is_action(&found, maker, &any) {
            self.expect(&action_type(maker, result), &found, self.span(id));
        } else {
            let found = self.show(&found);
            self.report(DiagnosticKind::ExpectedAction { found }, self.span(id));
        }
    }
    /// Makes a type equal to that of an action. Returns false if it can't be one.
    fn is_action(&mut self, ty: &ValueRef, maker: &ValueRef, result: &ValueRef) -> bool {
        let ty = self.normal(ty);
        // `U8` is `U(8)`, but `U` doesn't take a type.
        let is_action =
            !matches!(*ty, Value::Integer { .. }) && self.unify(&action_type(maker, result), &ty);
        if !is_action && let Value::Meta(maker) = *self.force(maker) {
            self.solve(maker, Rc::new(Value::Unknown));
        }
        is_action
    }
    /// A type such as `IO`, to be worked out from the actions that are joined at this span.
    fn maker(&mut self, span: Span) -> ValueRef {
        let maker = self.open_type(span);
        let constraint = Constraint {
            class: self.monad(),
            arguments: vec![Rc::clone(&maker)],
        };
        self.require_instance(constraint, span);
        maker
    }
    fn monad(&mut self) -> DeclarationId {
        let index = self.standard("Monad", |declaration| match declaration {
            Declaration::Class(binding) => Some(binding),
            _ => None,
        });
        self.signature(PRELUDE, index);
        DeclarationId {
            file: PRELUDE,
            index,
        }
    }
    /// Checks `left >>= right`.
    pub(crate) fn join(&mut self, op_span: Span, left: ExprId, right: ExprId) -> ValueRef {
        let maker = self.maker(op_span);
        let (first, second) = (self.unlisted_type(), self.unlisted_type());
        self.check_action(left, &maker, &first);
        self.require_fixed_layout(&first, self.at(left), self.span(left));
        let joined = action_type(&maker, &second);
        let next = function_called(Calls::Once, first, Rc::clone(&joined));
        self.check(right, &next);
        joined
    }
    /// The type of `(>>=)`.
    pub(crate) fn join_function(&mut self, id: ExprId) -> ValueRef {
        let span = self.span(id);
        let maker = self.maker(span);
        let (first, second) = (self.open_type(span), self.open_type(span));
        self.require_fixed_layout(&first, self.at(id), span);
        let joined = action_type(&maker, &second);
        let next = function_called(Calls::Once, Rc::clone(&first), Rc::clone(&joined));
        let result = function_called(Calls::Once, next, joined);
        function(action_type(&maker, &first), result)
    }
    /// Warns about a step whose result nothing uses, unless it is `()`.
    pub(crate) fn check_dropped(&mut self, ty: &ValueRef, span: Span) {
        let ty = self.look(ty, span);
        let is_unit = matches!(&*ty, Value::Product(parts) if parts.is_empty());
        if !is_unit && !matches!(*ty, Value::Unknown | Value::Meta(_)) {
            self.lint(syntax::Lint::DroppedResult, span);
        }
    }
}
