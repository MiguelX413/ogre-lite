use crate::classes::Constraint;
use crate::declarations::Checker;
use crate::defaults::PartDefault;
use crate::diagnostics::DiagnosticKind;
use crate::proofs::Claim;
use crate::value::{Environment, Lazy, Value, ValueRef};
use ast::{ExprId, Operator};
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
    /// The type must have this number, and is `Int` if nothing else decides it.
    Holds(BigInt),
    /// The type must have an operator that only integers have.
    Computed(NumberOperator),
    /// The type must have an operator, given the classes that are known where it is used.
    Supplied(Operator, ExprId, Rc<Vec<Constraint>>),
    /// The patterns must cover every value of the type.
    Covered(Vec<ExprId>),
    /// The type of a result that nothing uses.
    Dropped,
    /// The type must be one that integers can be converted from.
    Converted,
    /// The type must have an instance, given what is known where it is needed.
    HasInstance(Constraint, Rc<Vec<Constraint>>),
    /// What a name in `∀` stands for must meet the conditions of the type.
    Chosen(ValueRef, Environment),
    /// The type of the result of a function with this pattern, and whether it is stated to
    /// depend on the argument.
    Returned(ExprId, bool),
    /// The type of the argument of a function with this pattern.
    Taken(ExprId),
    /// The layout of this value must be known when compiling.
    Layout(Lazy),
    /// The type can't depend on anything that is only known at run time.
    Known,
    /// An instance uses this default of its class.
    Defaulted(Constraint, PartDefault),
    /// This must be true wherever the names in scope have these values.
    Proven(Claim, Environment),
}

/// Operators before a number. Not every type of number has the first two.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum NumberOperator {
    /// `-n`
    Negate,
    /// `~n`
    Invert,
    /// `+n`
    Keep,
}

/// Reads an integer literal. Invalid digits have already been reported.
pub(crate) fn parse(text: &str, base: Base) -> BigInt {
    let (is_negative, text) = match text.strip_prefix('-') {
        Some(text) => (true, text),
        None => (false, text),
    };
    let digits = if base == Base::Decimal {
        text
    } else {
        text.get(2..).unwrap_or_default()
    };
    let digits = digits.replace('_', "");
    let number = BigInt::parse_bytes(digits.as_bytes(), base.radix()).unwrap_or_default();
    if is_negative { -number } else { number }
}

/// Whether an integer type with this many bits has the number. Without any, it only has 0.
pub(crate) fn fits(number: &BigInt, signed: bool, width: &BigInt) -> bool {
    match (number.sign(), signed) {
        (Sign::NoSign, _) => true,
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
                self.solve(meta, Rc::new(Value::Int));
            }
        }
        for Obligation { ty, kind, .. } in &obligations {
            if let ObligationKind::Returned(pattern, is_stated) = kind {
                self.allow_in_types(*pattern, ty, *is_stated);
            }
            if let ObligationKind::Taken(pattern) = kind {
                self.allow_layout(*pattern, ty);
            }
        }
        let mut patterns = Vec::new();
        let mut claims = Vec::new();
        let mut defaults = Vec::new();
        let mut layouts = Vec::new();
        for Obligation { ty, span, kind } in obligations {
            match kind {
                ObligationKind::Holds(number) => self.check_number(&ty, span, &number),
                ObligationKind::Computed(operator) => self.check_operator(&ty, span, operator),
                ObligationKind::Supplied(operator, id, assumptions) => {
                    let outer = std::mem::replace(&mut self.context.assumptions, assumptions);
                    self.check_supplied(id, &ty, span, operator);
                    self.context.assumptions = outer;
                }
                ObligationKind::Covered(ids) => patterns.push((ty, span, ids)),
                ObligationKind::HasInstance(constraint, assumptions) => {
                    let outer = std::mem::replace(&mut self.context.assumptions, assumptions);
                    self.check_has_instance(&constraint, span);
                    self.context.assumptions = outer;
                }
                ObligationKind::Dropped => self.check_dropped(&ty, span),
                ObligationKind::Converted => self.check_converted(&ty, span),
                ObligationKind::Returned(..) | ObligationKind::Taken(_) => {}
                ObligationKind::Layout(value) => layouts.push((ty, span, value)),
                ObligationKind::Known => self.check_known(&ty, span),
                ObligationKind::Chosen(choice, environment) => {
                    self.check_choice(&ty, span, &choice, &environment);
                }
                ObligationKind::Defaulted(constraint, default) => {
                    defaults.push((span, constraint, default));
                }
                ObligationKind::Proven(claim, environment) => {
                    claims.push((ty, span, claim, environment));
                }
            }
        }
        for (ty, span, value) in layouts {
            self.check_layout(&ty, span, &value);
        }
        // What an instance promises is about its own operations.
        self.finish_operations();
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
        if !self.has_failed() {
            for (span, constraint, default) in defaults {
                self.prove_default(&constraint, &default, span);
            }
        }
    }
    fn check_operator(&mut self, ty: &ValueRef, span: Span, operator: NumberOperator) {
        let ty = self.look(ty, span);
        match (&*ty, operator) {
            (Value::Unknown | Value::Meta(_) | Value::Int, _)
            | (Value::Integer { signed: true, .. }, NumberOperator::Negate) => {}
            (Value::Integer { .. }, NumberOperator::Negate) => {
                let ty = self.show(&ty);
                self.report(DiagnosticKind::NoNegatives { ty }, span);
            }
            (Value::Integer { .. }, _) => {}
            _ => {
                let ty = self.show(&ty);
                self.report(DiagnosticKind::UnsupportedOperand { ty }, span);
            }
        }
    }
    fn check_number(&mut self, ty: &ValueRef, span: Span, number: &BigInt) {
        let ty = self.look(ty, span);
        if !matches!(*ty, Value::Unknown) && !ty.has_numbers() {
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
