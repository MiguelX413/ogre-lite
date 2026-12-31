//! Checks closures and `match`.

use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::infer::function;
use crate::numbers::ObligationKind;
use crate::value::{Value, ValueRef};
use ast::{ExprId, ExprKind};
use std::rc::Rc;
use syntax::Span;

impl Checker<'_> {
    pub(crate) fn check_closure(
        &mut self,
        id: ExprId,
        parameter: ExprId,
        body: ExprId,
        expected: &ValueRef,
    ) {
        let (parameter_type, result) = self.function_parts(id, parameter, expected);
        self.check_case(parameter, body, &parameter_type, &result);
        self.require_coverage(&parameter_type, vec![parameter], self.span(parameter));
    }
    /// Requires patterns to cover every value of a type, unless they are a single name.
    pub(crate) fn require_coverage(&mut self, ty: &ValueRef, patterns: Vec<ExprId>, span: Span) {
        if let [pattern] = patterns[..]
            && matches!(
                self.kind(self.at(pattern)),
                ExprKind::Name(_) | ExprKind::Discard | ExprKind::Unit { .. }
            )
        {
            return;
        }
        self.require(ty, span, ObligationKind::Covered(patterns));
    }
    /// Checks the closures of a `match`, which share one type.
    pub(crate) fn check_match(&mut self, id: ExprId, closures: &[ExprId], expected: &ValueRef) {
        let (parameter_type, result) = self.function_parts(id, id, expected);
        let mut patterns = Vec::with_capacity(closures.len());
        for closure in closures {
            if let ExprKind::Closure {
                parameter, body, ..
            } = self.kind(self.at(*closure))
            {
                self.check_case(*parameter, *body, &parameter_type, &result);
                patterns.push(*parameter);
            } else {
                self.note_unknown();
            }
        }
        if let ExprKind::Match { keyword, .. } = self.kind(self.at(id)) {
            self.require_coverage(&parameter_type, patterns, *keyword);
        }
    }
    fn check_case(
        &mut self,
        parameter: ExprId,
        body: ExprId,
        parameter_type: &ValueRef,
        result: &ValueRef,
    ) {
        let outer = self.context.environment.clone();
        self.pattern(parameter, parameter_type);
        let open = self.left_open(parameter_type);
        self.check(body, result);
        self.note_decided(&open, self.span(parameter));
        self.context.environment = outer;
    }
    /// The parameter and result of the function type that a function must have.
    fn function_parts(
        &mut self,
        id: ExprId,
        parameter: ExprId,
        expected: &ValueRef,
    ) -> (ValueRef, ValueRef) {
        let expected = self.look(expected, self.span(id));
        let unknown = || Rc::new(Value::Unknown);
        match &*expected {
            Value::Function { parameter, result } => (Rc::clone(parameter), Rc::clone(result)),
            Value::Meta(meta) if !self.numeric.contains(meta) => {
                let parameter = self.open_type(self.span(parameter));
                let result = self.open_type(self.span(id));
                self.decide(*meta, &function(Rc::clone(&parameter), Rc::clone(&result)));
                (parameter, result)
            }
            Value::Unknown => (unknown(), unknown()),
            _ => {
                let kind = DiagnosticKind::Mismatch {
                    expected: self.show(&expected),
                    found: "a function".to_owned(),
                };
                self.report(kind, self.span(id));
                (unknown(), unknown())
            }
        }
    }
}
