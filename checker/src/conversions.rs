//! Checks and computes `U8::from`, `U8::wrapping_from` and `U8::checked_from`.

use crate::declarations::{Checker, PRELUDE};
use crate::diagnostics::DiagnosticKind;
use crate::evaluate::Stop;
use crate::infer::function;
use crate::members::Target;
use crate::numbers::{ObligationKind, fits};
use crate::proofs::Claim;
use crate::stuck::Step;
use crate::value::{Environment, Location, Value, ValueRef};
use ast::{Binding, Declaration, ExprId, ExprKind};
use num_bigint::{BigInt, Sign};
use std::rc::Rc;
use syntax::Span;

/// The cases of `Option` in the standard file.
const NONE: usize = 0;
const SOME: usize = 1;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum Conversion {
    /// The number must be proven to fit.
    Exact,
    /// Bits that don't fit are lost.
    Wrapping,
    /// Gives an `Option`, which is `none` if the number doesn't fit.
    Checked,
}

/// The types of the number that is converted and of the result.
#[derive(Debug)]
pub(crate) struct Converted {
    from: ValueRef,
    /// This can have conditions.
    pub(crate) to: ValueRef,
}

impl Conversion {
    fn named(name: &str) -> Option<Self> {
        match name {
            "from" => Some(Self::Exact),
            "wrapping_from" => Some(Self::Wrapping),
            "checked_from" => Some(Self::Checked),
            _ => None,
        }
    }
}

impl Checker<'_> {
    /// The type of a conversion to an integer type, or `None` if it has no such member.
    pub(crate) fn conversion(
        &mut self,
        id: ExprId,
        whole: &ValueRef,
        name: &str,
    ) -> Option<ValueRef> {
        let conversion = Conversion::named(name)?;
        let ty = self.unconstrained(whole);
        let is_possible = match &*ty {
            Value::Integer { .. } => true,
            // There is nothing to wrap around at.
            Value::Int => conversion != Conversion::Wrapping,
            _ => false,
        };
        if !is_possible {
            return None;
        }
        let span = self.span(id);
        self.members
            .insert(self.at(id), Target::Convert(conversion));
        self.operands.insert(self.at(id), ty);
        let source = self.open_type(span);
        let converted = Converted {
            from: Rc::clone(&source),
            to: Rc::clone(whole),
        };
        self.converted.insert(self.at(id), converted);
        self.require(&source, span, ObligationKind::Converted);
        // `checked_from` looks at the conditions of the type itself.
        if conversion != Conversion::Checked {
            self.claim(&source, span, Claim::Fits(id));
        }
        let result = if conversion == Conversion::Checked {
            let option = self.option(whole);
            self.or_report(option, span)
        } else {
            Rc::clone(whole)
        };
        Some(function(source, result))
    }
    /// `Option(ty)`, using the one in the standard file.
    fn option(&mut self, ty: &ValueRef) -> Result<ValueRef, Stop> {
        let index = self.standard("Option", |declaration| match declaration {
            Declaration::Type(binding) => Some(binding),
            _ => None,
        });
        let option = self.declaration_value(PRELUDE, index)?;
        self.apply(&option, ty)
    }
    /// The value of a constant in the standard file.
    pub(crate) fn standard_constant(&mut self, name: &str) -> Result<ValueRef, Stop> {
        let index = self.standard(name, |declaration| match declaration {
            Declaration::Const(binding) => Some(binding),
            _ => None,
        });
        self.declaration_value(PRELUDE, index)
    }
    /// The index of a declaration in the standard file.
    pub(crate) fn standard(
        &self,
        name: &str,
        binding: impl Fn(&Declaration) -> Option<&Binding>,
    ) -> usize {
        let source = self.sources[PRELUDE];
        let index = source.declarations.iter().position(|declaration| {
            let node = binding(declaration).and_then(|binding| source.ast.get(binding.pattern));
            matches!(node.map(|node| &node.kind), Some(ExprKind::Name(found)) if found.text == name)
        });
        index.unwrap_or_else(|| panic!("no `{name}` in the standard file"))
    }
    /// Checks that the argument of a conversion is an integer.
    pub(crate) fn check_converted(&mut self, ty: &ValueRef, span: Span) {
        let ty = self.look(ty, span);
        match &*ty {
            Value::Unknown | Value::Meta(_) => {}
            _ if ty.has_numbers() => {}
            Value::Variable(_) | Value::Apply { .. } => self.note_later(span),
            _ => {
                let ty = self.show(&ty);
                self.report(DiagnosticKind::NotConvertible { ty }, span);
            }
        }
    }
    /// Whether an integer type has a number, if its width is known.
    pub(crate) fn holds(&self, ty: &ValueRef, number: &BigInt) -> Option<bool> {
        match &*self.force(ty) {
            Value::Int => Some(true),
            Value::Integer { signed, width } => match &*self.force(width) {
                Value::Number(width) => Some(fits(number, *signed, width)),
                // Every type has 0, but the width could be 0 as well.
                _ => (number.sign() == Sign::NoSign).then_some(true),
            },
            _ => None,
        }
    }
    /// Whether an integer type has every number of another one.
    pub(crate) fn holds_all(&self, ty: &ValueRef, source: &ValueRef) -> bool {
        let (signed, width) = match (&*self.force(source), &*self.force(ty)) {
            (_, Value::Int) => return true,
            (Value::Integer { signed, width }, Value::Integer { .. }) => {
                (*signed, self.force(width))
            }
            _ => return false,
        };
        // Only 0 needs no bits, and every type has it.
        if matches!(&*width, Value::Number(width) if width.sign() == Sign::NoSign) {
            return true;
        }
        let (
            Value::Number(width),
            Value::Integer {
                signed: target_signed,
                width: target,
            },
        ) = (&*width, &*self.force(ty))
        else {
            return false;
        };
        let Value::Number(target) = &*self.force(target) else {
            return false;
        };
        match (signed, target_signed) {
            (false, true) => width < target,
            (true, false) => false,
            _ => width <= target,
        }
    }
    /// Calls a function such as `U8::from`.
    pub(crate) fn convert_at(
        &mut self,
        at: Location,
        environment: &Environment,
        argument: &ValueRef,
    ) -> Result<Value, Stop> {
        let (Some(Target::Convert(conversion)), Some(Converted { from, to })) =
            (self.members.get(&at).copied(), self.converted.get(&at))
        else {
            return Ok(Value::Later);
        };
        let (from, to) = (Rc::clone(from), Rc::clone(to));
        let from = self.replace(&from, environment)?;
        let to = self.replace(&to, environment)?;
        self.convert(conversion, &from, &to, argument)
    }
    pub(crate) fn convert(
        &mut self,
        conversion: Conversion,
        from: &ValueRef,
        to: &ValueRef,
        argument: &ValueRef,
    ) -> Result<Value, Stop> {
        let argument = self.force(argument);
        let Value::Number(number) = &*argument else {
            return Ok(Step::Convert {
                conversion,
                from: Rc::clone(from),
                to: Rc::clone(to),
                argument,
            }
            .into());
        };
        let ty = self.unconstrained(to);
        let mut holds = self.holds(&ty, number);
        if conversion == Conversion::Checked && holds == Some(true) {
            holds = self.meets_directly(to, &argument);
        }
        Ok(match (conversion, holds) {
            (Conversion::Wrapping, _) => return self.wrap(Some(&ty), number.clone()),
            (Conversion::Exact, Some(true)) => Value::Number(number.clone()),
            (Conversion::Checked, Some(true)) => Value::Case {
                index: SOME,
                contents: argument,
            },
            (Conversion::Checked, Some(false)) => Value::Case {
                index: NONE,
                contents: Rc::new(Value::Tuple(Vec::new())),
            },
            (_, None) | (Conversion::Exact, Some(false)) => Value::Later,
        })
    }
}
