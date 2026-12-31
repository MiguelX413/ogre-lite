use crate::classes::Constraint;
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::proofs::Claim;
use crate::value::{Environment, Value, ValueRef};
use ast::{Declaration, ExprId};
use num_bigint::{BigInt, Sign};
use std::rc::Rc;
use syntax::{Base, Span};

/// Something to check about a type once it is known.
#[derive(Debug)]
pub(crate) struct Obligation {
    pub(crate) ty: ValueRef,
    pub(crate) span: Span,
    pub(crate) kind: ObligationKind,
}

#[derive(Debug)]
pub(crate) enum ObligationKind {
    /// The type must have this number, and is `Nat` if nothing else decides it.
    Holds(BigInt),
    /// The type must have an arithmetic or bit operator.
    Computed(NumberOperator),
    /// The type must have `==` and `<`.
    Compared,
    /// The patterns must cover every value of the type.
    Covered(Vec<ExprId>),
    /// The type must be one that integers can be converted from.
    Converted,
    /// The type must have an instance, given what is known where it is needed.
    HasInstance(Constraint, Rc<Vec<Constraint>>),
    /// This must be true wherever the names in scope have these values.
    Proven(Claim, Environment),
}

/// Operators that not every integer type has, and the rest.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum NumberOperator {
    /// `-n`
    Negate,
    /// `~n`, which needs a width.
    Invert,
    Other,
}

/// Reads an integer literal. Invalid digits have already been reported.
pub(crate) fn parse(text: &str, base: Base) -> BigInt {
    let digits = if base == Base::Decimal {
        text
    } else {
        text.get(2..).unwrap_or_default()
    };
    BigInt::parse_bytes(digits.replace('_', "").as_bytes(), base.radix()).unwrap_or_default()
}

/// Whether an integer type with this many bits has the number.
pub(crate) fn fits(number: &BigInt, signed: bool, width: &BigInt) -> bool {
    match (number.sign(), signed) {
        (Sign::Minus, false) => false,
        // An `I8` goes from -128 to 127.
        (Sign::Minus, true) => BigInt::from((number + 1_u32).bits()) < *width,
        (_, false) => BigInt::from(number.bits()) <= *width,
        (_, true) => BigInt::from(number.bits()) < *width,
    }
}

impl Checker<'_> {
    pub(crate) fn require(&mut self, ty: &ValueRef, span: Span, kind: ObligationKind) {
        self.context.obligations.push(Obligation {
            ty: Rc::clone(ty),
            span,
            kind,
        });
    }
    /// Checks what was left until the types in a declaration were known.
    pub(crate) fn settle(&mut self) {
        let obligations = std::mem::take(&mut self.context.obligations);
        for obligation in &obligations {
            if matches!(obligation.kind, ObligationKind::Holds(_))
                && let Value::Meta(meta) = *self.force(&obligation.ty)
            {
                self.solve(meta, Rc::new(Value::Nat));
            }
        }
        let mut patterns = Vec::new();
        let mut claims = Vec::new();
        for Obligation { ty, span, kind } in obligations {
            match kind {
                ObligationKind::Holds(number) => self.check_number(&ty, span, &number),
                ObligationKind::Computed(operator) => self.check_operator(&ty, span, operator),
                ObligationKind::Compared => self.check_comparison(&ty, span),
                ObligationKind::Covered(ids) => patterns.push((ty, span, ids)),
                ObligationKind::HasInstance(constraint, assumptions) => {
                    let outer = std::mem::replace(&mut self.context.assumptions, assumptions);
                    self.check_has_instance(&constraint, span);
                    self.context.assumptions = outer;
                }
                ObligationKind::Converted => self.check_converted(&ty, span),
                ObligationKind::Proven(claim, environment) => {
                    claims.push((ty, span, claim, environment));
                }
            }
        }
        // These only make sense once the numbers in them are known to be right.
        for (ty, span, ids) in patterns {
            self.check_coverage(&ty, &ids, span);
        }
        for (ty, span, claim, environment) in claims {
            // Nothing in a declaration with an error can be relied on.
            if self.has_failed() {
                break;
            }
            self.prove(&ty, span, claim, &environment);
        }
    }
    fn check_operator(&mut self, ty: &ValueRef, span: Span, operator: NumberOperator) {
        let ty = self.look(ty, span);
        match (&*ty, operator) {
            (Value::Unknown | Value::Meta(_), _)
            | (Value::Integer { signed: true, .. }, NumberOperator::Negate) => {}
            (Value::Nat | Value::Integer { .. }, NumberOperator::Negate) => {
                let ty = self.show(&ty);
                self.report(DiagnosticKind::NoNegatives { ty }, span);
            }
            (Value::Integer { .. }, _) | (Value::Nat, NumberOperator::Other) => {}
            // An instance could supply the operator.
            _ if self.has_instances() => self.note_later(span),
            _ => {
                let ty = self.show(&ty);
                self.report(DiagnosticKind::UnsupportedOperand { ty }, span);
            }
        }
    }
    fn check_comparison(&mut self, ty: &ValueRef, span: Span) {
        let ty = self.look(ty, span);
        match &*ty {
            Value::Unknown | Value::Meta(_) | Value::Nat | Value::Integer { .. } => {}
            Value::Product(_)
            | Value::Sum(_)
            | Value::New { .. }
            | Value::Variable(_)
            | Value::Apply { .. } => self.note_later(span),
            _ => {
                let ty = self.show(&ty);
                self.report(DiagnosticKind::UnsupportedOperand { ty }, span);
            }
        }
    }
    pub(crate) fn has_instances(&self) -> bool {
        self.sources[self.context.file]
            .file
            .declarations()
            .iter()
            .any(|declaration| {
                matches!(
                    declaration,
                    Declaration::Class(_) | Declaration::Instance(_)
                )
            })
    }
    fn check_number(&mut self, ty: &ValueRef, span: Span, number: &BigInt) {
        let ty = self.look(ty, span);
        if !matches!(*ty, Value::Unknown | Value::Nat | Value::Integer { .. }) {
            let expected = self.show(&ty);
            let found = "a number".to_owned();
            self.report(DiagnosticKind::Mismatch { expected, found }, span);
            return;
        }
        let holds = self.holds(&ty, number);
        if holds.is_none() && matches!(*ty, Value::Integer { .. }) {
            self.note_later(span);
        }
        if holds == Some(false) {
            let ty = self.show(&ty);
            self.report(DiagnosticKind::NumberOutOfRange { ty }, span);
        }
    }
}
