//! Proves that numbers fit in integer types whose width isn't known.

use crate::arithmetic::{Formula, Linear};
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::facts::{Proof, Terms};
use crate::value::{Environment, Value, ValueRef};
use num_bigint::{BigInt, Sign};
use std::rc::Rc;
use syntax::Span;

/// The smallest width with which an integer type has the number, or `None` if there is none.
fn least_width(number: &BigInt, signed: bool) -> Option<BigInt> {
    match (number.sign(), signed) {
        (Sign::NoSign, _) => Some(BigInt::default()),
        (Sign::Minus, false) => None,
        // An `I8` goes from -128 to 127.
        (Sign::Minus, true) => Some(BigInt::from((number + 1_u32).bits()) + 1_u32),
        (Sign::Plus, _) => Some(BigInt::from(number.bits()) + u32::from(signed)),
    }
}

/// Whether an integer type with this many bits has the number. Without any, it only has 0.
pub(crate) fn fits(number: &BigInt, signed: bool, width: &BigInt) -> bool {
    least_width(number, signed).is_some_and(|least| least <= *width)
}

impl Checker<'_> {
    /// Whether an integer type has a number, if that doesn't depend on a width that isn't known.
    pub(crate) fn holds(&self, ty: &ValueRef, number: &BigInt) -> Option<bool> {
        match &*self.force(ty) {
            Value::Int => Some(true),
            Value::Integer { signed, width } => match &*self.force(width) {
                Value::Number(width) => Some(fits(number, *signed, width)),
                _ => match least_width(number, *signed) {
                    None => Some(false),
                    Some(least) => (least.sign() == Sign::NoSign).then_some(true),
                },
            },
            _ => None,
        }
    }
    /// Whether the results of operators can't be computed, since nobody knows where they wrap.
    pub(crate) fn is_width_unknown(&self, ty: Option<&ValueRef>) -> bool {
        let ty = ty.map(|ty| self.force(ty));
        let Some(Value::Integer { width, .. }) = ty.as_deref() else {
            return false;
        };
        !matches!(*self.force(width), Value::Number(_))
    }
    /// An integer type with the largest width that one with an unknown width can have where the
    /// checker is, if that is proven to be at most `limit`.
    pub(crate) fn widest(&mut self, ty: &ValueRef, limit: u32) -> Option<ValueRef> {
        let ty = self.force(ty);
        let Value::Integer { signed, .. } = *ty else {
            return None;
        };
        if !self.is_width_unknown(Some(&ty)) || !self.is_at_most(&ty, limit) {
            return None;
        }
        let (mut low, mut high) = (0, limit);
        while low < high {
            let middle = low.midpoint(high);
            if self.is_at_most(&ty, middle) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        let width = Rc::new(Value::Number(low.into()));
        Some(Rc::new(Value::Integer { signed, width }))
    }
    /// Whether the width of an integer type is proven to be at most the limit.
    fn is_at_most(&mut self, ty: &ValueRef, limit: u32) -> bool {
        let environment = self.context.environment.clone();
        let proof = self.find_proof(&environment, |checker, terms| {
            let mut all = Vec::new();
            if let Some((_, width)) = checker.unknown_width(terms, ty, &mut all) {
                all.push(Formula::less(BigInt::from(limit).into(), &width));
            }
            Formula::All(all)
        });
        proof == Proof::Found
    }
    /// Requires an integer type to have a number.
    pub(crate) fn prove_holds(
        &mut self,
        ty: &ValueRef,
        span: Span,
        number: &BigInt,
        environment: &Environment,
    ) {
        match self.holds(ty, number) {
            Some(true) => {}
            Some(false) => {
                let ty = self.show(ty);
                self.report(DiagnosticKind::NumberOutOfRange { ty }, span);
            }
            None => {
                let proof = self.find_proof(environment, |checker, terms| {
                    let mut all = Vec::new();
                    if let Some((signed, width)) = checker.unknown_width(terms, ty, &mut all)
                        && let Some(least) = least_width(number, signed)
                    {
                        all.push(Formula::less(width, &least.into()));
                    }
                    Formula::All(all)
                });
                let ty = self.show(ty);
                self.require_proof(proof, DiagnosticKind::MaybeOutOfRange { ty }, span);
            }
        }
    }
    /// The statement that a number of one type is negative where another type has no negative
    /// numbers, or that the other type has too few bits for every number that isn't. This is
    /// true if the number doesn't fit, and `None` if the types have no widths to compare.
    pub(crate) fn exceeds(
        &mut self,
        terms: &mut Terms,
        source: &ValueRef,
        target: &ValueRef,
        number: &Linear,
        known: &mut Vec<Formula>,
    ) -> Option<Formula> {
        let (from_signed, from) = self.unknown_width(terms, source, known)?;
        let (to_signed, to) = self.unknown_width(terms, target, known)?;
        let one = Linear::from(BigInt::from(1_u32));
        let (from, to) = match (from_signed, to_signed) {
            // One bit of a signed type is for the sign.
            (true, false) => (from.minus(&one), to),
            (false, true) => (from, to.minus(&one)),
            _ => (from, to),
        };
        let mut problems = vec![Formula::less(to, &from)];
        if from_signed && !to_signed {
            problems.push(Formula::less(number.clone(), &Linear::default()));
        }
        Some(Formula::Any(problems))
    }
    /// Whether an integer type is signed, and its width. What is known about that is added to
    /// `known`.
    fn unknown_width(
        &mut self,
        terms: &mut Terms,
        ty: &ValueRef,
        known: &mut Vec<Formula>,
    ) -> Option<(bool, Linear)> {
        let ty = self.force(ty);
        let Value::Integer { signed, width } = &*ty else {
            return None;
        };
        let width = self.number(terms, Ok(Rc::clone(width)), &Rc::new(Value::Int), known);
        known.push(Formula::at_most(Linear::default(), &width));
        Some((*signed, width))
    }
}
