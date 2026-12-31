use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::value::{Value, ValueRef};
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
fn fits(number: &BigInt, signed: bool, width: &BigInt) -> bool {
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
            let ObligationKind::Holds(_) = obligation.kind;
            if let Value::Meta(meta) = *self.force(&obligation.ty) {
                self.solve(meta, Rc::new(Value::Nat));
            }
        }
        for Obligation { ty, span, kind } in obligations {
            let ObligationKind::Holds(number) = kind;
            self.check_number(&ty, span, &number);
        }
    }
    fn check_number(&mut self, ty: &ValueRef, span: Span, number: &BigInt) {
        let ty = self.look(ty, span);
        let accepted = match &*ty {
            Value::Unknown => true,
            Value::Nat => number.sign() != Sign::Minus,
            Value::Integer { signed, width } => {
                if let Value::Number(width) = &*self.look(width, span) {
                    fits(number, *signed, width)
                } else {
                    self.note_later(span);
                    true
                }
            }
            _ => {
                let expected = self.show(&ty);
                let found = "a number".to_owned();
                self.report(DiagnosticKind::Mismatch { expected, found }, span);
                return;
            }
        };
        if !accepted {
            let ty = self.show(&ty);
            self.report(DiagnosticKind::NumberOutOfRange { ty }, span);
        }
    }
}
