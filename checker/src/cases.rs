//! Proves facts about comparisons of sums, by looking at each case.

use crate::arithmetic::{Formula, Linear};
use crate::classes::Constraint;
use crate::declarations::{Checker, PRELUDE};
use crate::facts::Terms;
use crate::operators::Operand;
use crate::stuck::Step;
use crate::value::{Value, ValueRef};
use ast::{ComparisonOp, Operator};
use num_bigint::BigInt;
use std::rc::Rc;

/// How many sums inside each other are looked into. Recursive types have no end.
const MAX_DEPTH: usize = 4;
/// How many types inside each other can be looked into to see who compares them.
const MAX_TYPES: usize = 50;

/// The position of the case that a value of a sum has.
pub(crate) fn tag_of(value: &ValueRef) -> ValueRef {
    Rc::new(match &**value {
        Value::Case { index, .. } => Value::Number(BigInt::from(*index)),
        _ if value.is_open() => Step::Tag(Rc::clone(value)).into(),
        _ => Value::Later,
    })
}
/// What a value of a sum contains if it has a certain case.
pub(crate) fn contents_in(value: &ValueRef, case: usize) -> ValueRef {
    match &**value {
        Value::Case { contents, .. } => Rc::clone(contents),
        _ if value.is_open() => Rc::new(Step::Contents(Rc::clone(value), case).into()),
        _ => Rc::new(Value::Later),
    }
}

impl Checker<'_> {
    /// The statement that `==` or `<=` on two values of a sum is true, or that it is false.
    /// Returns `None` if something else than the parts of the sum decides that.
    pub(crate) fn compare_cases(
        &mut self,
        terms: &mut Terms,
        (operand, operator): (&Operand, Operator),
        [left, right]: [&ValueRef; 2],
        holds: bool,
    ) -> Option<Formula> {
        let is_equality = operator == Operator::Comparison(ComparisonOp::Eq);
        let parts = self.compared_cases(operand, operator)?;
        let (left, right) = (self.without_promise(left), self.without_promise(right));
        if !terms.enter_cases(MAX_DEPTH) {
            return None;
        }
        let mut known = Vec::new();
        let [tag, other_tag] = [&left, &right].map(|value| {
            let int = Rc::new(Value::Int);
            let tag = self.number(terms, Ok(tag_of(value)), &int, &mut known);
            known.push(Formula::at_most(Linear::default(), &tag));
            known.push(Formula::less(
                tag.clone(),
                &Linear::from(BigInt::from(parts.len())),
            ));
            tag
        });
        // The case decides if it isn't the same one.
        let mut ways = vec![match (is_equality, holds) {
            (true, true) => Formula::constant(false),
            (true, false) => Formula::differ(&tag, &other_tag),
            (false, true) => Formula::less(tag.clone(), &other_tag),
            (false, false) => Formula::less(other_tag.clone(), &tag),
        }];
        for (case, part) in parts.iter().enumerate() {
            let mut is_possible = [&left, &right]
                .into_iter()
                .map(|value| !matches!(&**value, Value::Case { index, .. } if *index != case));
            if !is_possible.all(|is_possible| is_possible) {
                continue;
            }
            let number = Linear::from(BigInt::from(case));
            let (left, right) = (contents_in(&left, case), contents_in(&right, case));
            let result = self.compare_part(is_equality, part, &left, &right);
            ways.push(Formula::All(vec![
                Formula::equal(&tag, &number),
                Formula::equal(&other_tag, &number),
                self.formula(terms, result, holds),
            ]));
        }
        terms.leave_cases();
        known.push(Formula::Any(ways));
        Some(Formula::All(known))
    }
    /// The types of the cases of a sum, if the compiler compares its values.
    fn compared_cases(&mut self, operand: &Operand, operator: Operator) -> Option<Vec<ValueRef>> {
        let mut constraint = self.supplier(operand, operator)?;
        for _ in 0..MAX_TYPES {
            if self.is_automatic(&constraint) {
                let ty = self.force(constraint.arguments.last()?);
                let Value::Sum(parts) = &*ty else {
                    return None;
                };
                return Some(parts.iter().map(|part| Rc::clone(&part.ty)).collect());
            }
            constraint = self.inherits_from(&constraint)?;
        }
        None
    }
    /// Whether only the compiler decides how values of a type are compared or cloned, so that each
    /// is equal to itself.
    pub(crate) fn is_supplied(&mut self, constraint: &Constraint) -> bool {
        let mut seen: Vec<ValueRef> = Vec::new();
        let mut pending = vec![constraint.clone()];
        while let Some(mut constraint) = pending.pop() {
            let Some(ty) = constraint.arguments.pop() else {
                return false;
            };
            let ty = self.unborrowed(&ty);
            if ty.has_numbers() || matches!(&*ty, Value::Product(parts) if parts.is_empty()) {
                continue;
            }
            // A type that contains itself is fine if the rest of it is, since no value goes on
            // forever.
            if seen
                .iter()
                .any(|other| self.is_same(&[Rc::clone(other)], &[Rc::clone(&ty)]))
            {
                continue;
            }
            if seen.len() >= MAX_TYPES || constraint.class.file != PRELUDE {
                return false;
            }
            seen.push(Rc::clone(&ty));
            let class = constraint.class;
            let of = |ty: &ValueRef| Constraint {
                class,
                arguments: vec![Rc::clone(ty)],
            };
            if let Value::Product(parts) | Value::Sum(parts) = &*ty {
                pending.extend(parts.iter().map(|part| of(&part.ty)));
            } else if let Some(contents) = self.inherits_from(&of(&ty)) {
                pending.push(contents);
            } else {
                return false;
            }
        }
        true
    }
}
