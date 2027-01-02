//! Checks closures and `match`.

use crate::declarations::Checker;
use crate::dependent::Dependent;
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
        let (parameter_type, expected) = self.function_type(id, parameter, expected);
        self.check_case(parameter, body, &parameter_type, &expected);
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
        let environment = self.context.environment.clone();
        self.require(ty, span, ObligationKind::Covered(patterns, environment));
    }
    /// Checks the closures of a `match`, which share one type.
    pub(crate) fn check_match(&mut self, id: ExprId, closures: &[ExprId], expected: &ValueRef) {
        let (parameter_type, expected) = self.function_type(id, id, expected);
        let mut patterns = Vec::with_capacity(closures.len());
        for closure in closures {
            if let ExprKind::Closure {
                parameter, body, ..
            } = self.kind(self.at(*closure))
            {
                self.check_case(*parameter, *body, &parameter_type, &expected);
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
        expected: &Value,
    ) {
        let outer = self.context.environment.clone();
        self.pattern(parameter, parameter_type, None);
        let span = self.span(parameter);
        self.require(parameter_type, span, ObligationKind::Taken(parameter));
        // The type of the result can depend on what fits the pattern.
        let value = self.pattern_value(self.at(parameter));
        let result = self.result_of(expected, &value);
        let result = &result.unwrap_or_else(|| Rc::new(Value::Unknown));
        self.require(
            result,
            self.span(parameter),
            ObligationKind::Returned(parameter, matches!(expected, Value::Dependent(_))),
        );
        let open = self.left_open(parameter_type);
        self.check(body, result);
        self.note_decided(&open, self.span(parameter));
        self.context.environment = outer;
    }
    /// The function type that a function must have, and its parameter. This remembers its arrow.
    fn function_type(
        &mut self,
        id: ExprId,
        parameter: ExprId,
        expected: &ValueRef,
    ) -> (ValueRef, ValueRef) {
        let (parameter, expected) = self.function_parts(id, parameter, expected);
        if let Some((calls, _)) = expected.parameter() {
            self.closure_calls.insert(self.at(id), Rc::clone(calls));
        }
        (parameter, expected)
    }
    fn function_parts(
        &mut self,
        id: ExprId,
        parameter: ExprId,
        expected: &ValueRef,
    ) -> (ValueRef, ValueRef) {
        let expected = self.look(expected, self.span(id));
        let unknown = || Rc::new(Value::Unknown);
        match &*expected {
            Value::Function { parameter, .. } | Value::Dependent(Dependent { parameter, .. }) => {
                (Rc::clone(parameter), Rc::clone(&expected))
            }
            Value::Meta(meta) if !self.numeric.contains(meta) => {
                let parameter = self.open_type(self.span(parameter));
                let result = self.open_type(self.span(id));
                let found = self.open_function(Rc::clone(&parameter), result);
                self.decide(*meta, &found);
                (parameter, found)
            }
            Value::Unknown => (unknown(), function(unknown(), unknown())),
            _ => {
                let kind = DiagnosticKind::Mismatch {
                    expected: self.show(&expected),
                    found: "a function".to_owned(),
                };
                self.report(kind, self.span(id));
                (unknown(), function(unknown(), unknown()))
            }
        }
    }
}
