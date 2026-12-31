//! Checks what must be proven, such as that a divisor isn't zero.

use crate::arithmetic::{Formula, Linear};
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::facts::Proof;
use crate::numbers::ObligationKind;
use crate::operators::truth;
use crate::value::{Environment, Value, ValueRef};
use ast::{ExprId, ExprKind};
use num_bigint::{BigInt, Sign};
use std::rc::Rc;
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
    /// The condition of a `claim` is true.
    Stated(ExprId),
    /// A value meets the conditions of the type it is used as.
    Meets(ExprId),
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
        if let Claim::Meets(id) = claim {
            return self.prove_conditions(ty, span, id, environment);
        }
        let ty = self.force(ty);
        // Other types can't be used here, which is checked separately.
        if !ty.has_numbers() {
            return;
        }
        match claim {
            Claim::Nonzero(divisor) => self.prove_nonzero(&ty, span, divisor, environment),
            Claim::NotBelowZero(_) if !matches!(*ty, Value::Nat) => {}
            Claim::NotBelowZero(sides) => self.prove_not_below_zero(&ty, span, sides, environment),
            Claim::Fits(conversion) => self.prove_fits(&ty, span, conversion, environment),
            Claim::Stated(condition) => self.prove_stated(span, condition, environment),
            Claim::Meets(_) => {}
        }
    }
    fn prove_nonzero(
        &mut self,
        ty: &ValueRef,
        span: Span,
        divisor: Option<ExprId>,
        environment: &Environment,
    ) {
        let Some(divisor) = divisor else {
            return self.note_later(span);
        };
        if let Some(number) = self.known_number(divisor, environment) {
            if number.sign() == Sign::NoSign {
                self.report(DiagnosticKind::DivisionByZero, span);
            }
            return;
        }
        let proof = self.find_proof(environment, |checker, terms| {
            let mut all = Vec::new();
            let divisor = checker.number_of(terms, divisor, ty, environment, &mut all);
            all.push(Formula::equal(&divisor, &Linear::default()));
            Formula::All(all)
        });
        self.require_proof(proof, DiagnosticKind::MaybeDivisionByZero, span);
    }
    fn prove_not_below_zero(
        &mut self,
        ty: &ValueRef,
        span: Span,
        sides: Option<(ExprId, ExprId)>,
        environment: &Environment,
    ) {
        let Some((left, right)) = sides else {
            return self.note_later(span);
        };
        if let Some(left) = self.known_number(left, environment)
            && let Some(right) = self.known_number(right, environment)
        {
            if left < right {
                self.report(DiagnosticKind::BelowZero, span);
            }
            return;
        }
        let proof = self.find_proof(environment, |checker, terms| {
            let mut all = Vec::new();
            let left = checker.number_of(terms, left, ty, environment, &mut all);
            let right = checker.number_of(terms, right, ty, environment, &mut all);
            all.push(Formula::less(left, &right));
            Formula::All(all)
        });
        self.require_proof(proof, DiagnosticKind::MaybeBelowZero, span);
    }
    fn prove_fits(
        &mut self,
        source: &ValueRef,
        span: Span,
        conversion: ExprId,
        environment: &Environment,
    ) {
        let at = self.at(conversion);
        let Some(target) = self.operands.get(&at).cloned() else {
            return;
        };
        if self.holds_all(&target, source)
            || self.is_same(&[Rc::clone(&target)], &[Rc::clone(source)])
        {
            return;
        }
        let Some(argument) = self.arguments.get(&at).copied() else {
            return self.note_later(span);
        };
        let span = self.span(argument);
        let ty = self.show(&target);
        if let Some(number) = self.known_number(argument, environment)
            && let Some(holds) = self.holds(&target, &number)
        {
            if !holds {
                self.report(DiagnosticKind::NumberOutOfRange { ty }, span);
            }
            return;
        }
        if !self.has_known_range(&target) {
            return self.note_later(span);
        }
        let proof = self.find_proof(environment, |checker, terms| {
            let mut all = Vec::new();
            let number = checker.number_of(terms, argument, source, environment, &mut all);
            all.push(checker.outside(&number, &target, true));
            Formula::All(all)
        });
        self.require_proof(proof, DiagnosticKind::MaybeOutOfRange { ty }, span);
    }
    fn prove_stated(&mut self, span: Span, condition: ExprId, environment: &Environment) {
        let at = self.at(condition);
        let value = self.attempt(|checker| checker.evaluate(at, environment));
        if value.is_some_and(|value| truth(&self.force(&value)) == Some(false)) {
            return self.report(DiagnosticKind::FalseClaim, span);
        }
        let proof = self.find_proof(environment, |checker, terms| {
            let value = checker.evaluate(at, environment);
            checker.formula(terms, value, false)
        });
        self.require_proof(proof, DiagnosticKind::UnprovenClaim, span);
    }
    pub(crate) fn require_proof(&mut self, proof: Proof, problem: DiagnosticKind, span: Span) {
        match proof {
            Proof::Found => {}
            Proof::NotFound => self.report(problem, span),
            Proof::Later => self.note_later(span),
        }
    }
    /// The number that an expression always gives, if the compiler can compute it.
    fn known_number(&mut self, id: ExprId, environment: &Environment) -> Option<BigInt> {
        let value = self.attempt(|checker| checker.evaluate(checker.at(id), environment))?;
        match &*self.force(&value) {
            Value::Number(number) => Some(number.clone()),
            _ => None,
        }
    }
}
