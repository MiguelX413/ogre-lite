//! Checks what must be proven, such as that a divisor isn't zero. For now this only works
//! where the compiler can compute the numbers.

use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::numbers::ObligationKind;
use crate::value::{Environment, Value, ValueRef};
use ast::{ExprId, ExprKind};
use num_bigint::{BigInt, Sign};
use syntax::Span;

/// Something that must be proven about an operation.
#[derive(Copy, Clone, Debug)]
pub(crate) enum Claim {
    /// The divisor isn't zero. There is none in `(/)`.
    Nonzero(Option<ExprId>),
    /// The left side of a `Nat` subtraction is at least the right side.
    NotBelowZero(Option<(ExprId, ExprId)>),
    /// The argument of this conversion fits in its type.
    Fits(ExprId),
}

impl Checker<'_> {
    /// Requires a proof about numbers of a type.
    pub(crate) fn claim(&mut self, ty: &ValueRef, span: Span, claim: Claim) {
        let environment = self.context.environment.clone();
        self.require(ty, span, ObligationKind::Proven(claim, environment));
    }
    /// Remembers what a conversion is called with, to check that it fits.
    pub(crate) fn note_argument(&mut self, callee: ExprId, argument: ExprId) {
        let callee = self.without_parentheses(callee);
        if let ExprKind::Associated { .. } = self.kind(self.at(callee)) {
            let argument = self.without_parentheses(argument);
            self.arguments.insert(self.at(callee), argument);
        }
    }
    pub(crate) fn without_parentheses(&self, mut id: ExprId) -> ExprId {
        while let ExprKind::Group { expression, .. } = self.kind(self.at(id)) {
            id = *expression;
        }
        id
    }
    pub(crate) fn prove(
        &mut self,
        ty: &ValueRef,
        span: Span,
        claim: Claim,
        environment: &Environment,
    ) {
        let ty = self.force(ty);
        // Other types can't be used here, which is checked separately.
        if !matches!(*ty, Value::Integer { .. } | Value::Nat) {
            return;
        }
        let (holds, span, problem) = match claim {
            Claim::Nonzero(divisor) => {
                let divisor = divisor.and_then(|id| self.number(id, environment));
                let holds = divisor.map(|divisor| divisor.sign() != Sign::NoSign);
                (holds, span, DiagnosticKind::DivisionByZero)
            }
            Claim::NotBelowZero(_) if !matches!(*ty, Value::Nat) => return,
            Claim::NotBelowZero(sides) => {
                let holds = sides.and_then(|(left, right)| {
                    let left = self.number(left, environment)?;
                    Some(left >= self.number(right, environment)?)
                });
                (holds, span, DiagnosticKind::BelowZero)
            }
            Claim::Fits(conversion) => {
                let at = self.at(conversion);
                let Some(target) = self.operands.get(&at).cloned() else {
                    return;
                };
                if self.holds_all(&target, &ty) {
                    return;
                }
                let argument = self.arguments.get(&at).copied();
                let number = argument.and_then(|id| self.number(id, environment));
                let holds = number.and_then(|number| self.holds(&target, &number));
                let ty = self.show(&target);
                let span = argument.map_or(span, |id| self.span(id));
                (holds, span, DiagnosticKind::NumberOutOfRange { ty })
            }
        };
        match holds {
            Some(true) => {}
            Some(false) => self.report(problem, span),
            None => self.note_later(span),
        }
    }
    /// The number that an expression always gives, if the compiler can compute it.
    fn number(&mut self, id: ExprId, environment: &Environment) -> Option<BigInt> {
        let value = self.attempt(|checker| checker.evaluate(checker.at(id), environment))?;
        match &*self.force(&value) {
            Value::Number(number) => Some(number.clone()),
            _ => None,
        }
    }
}
