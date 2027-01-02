//! Turns values and conditions that aren't fully known into statements about numbers, and
//! proves them from the conditions that hold where they are.

use crate::arithmetic::{Formula, Linear, is_impossible};
use crate::conversions::Conversion;
use crate::declarations::Checker;
use crate::evaluate::Stop;
use crate::operators::{Operand, boolean_type, truth};
use crate::stuck::Step;
use crate::value::{EntryKind, Environment, Lazy, Value, ValueRef};
use ast::{BinaryOp, ComparisonOp, ExprId, Operator};
use num_bigint::{BigInt, Sign};
use std::rc::Rc;

/// How many values one proof looks at.
const MAX_VALUES: usize = 2_000;
/// How many branches inside each other one proof looks into. This limits how far a function
/// that calls itself is followed.
const MAX_BRANCHES: usize = 12;
/// How many terms of sums one proof can look at.
const MAX_WORK: usize = 200_000;
/// Wider integer types aren't looked at.
const MAX_WIDTH: u64 = 4_096;

/// The result of trying to prove something.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum Proof {
    Found,
    NotFound,
    /// It couldn't be found, but it involves something that isn't supported yet.
    Later,
}

/// What a proof knows about the values in it.
#[derive(Default)]
pub(crate) struct Terms {
    /// The values that are only equal to themselves. Those without one are never looked up.
    unknowns: Vec<Option<ValueRef>>,
    values: usize,
    branches: usize,
    /// How many sums are being looked into.
    cases: usize,
    saw_later: bool,
    /// The values whose type is being looked at.
    promises: Vec<ValueRef>,
}

impl Terms {
    /// Starts to look at what the type of a value says about it, unless that is already going
    /// on. Conditions use the value that they are about.
    pub(crate) fn begin_promise(&mut self, checker: &mut Checker<'_>, value: &ValueRef) -> bool {
        let mut promises = self.promises.iter();
        let is_new = !promises.any(|other| checker.is_same_value(value, other));
        if is_new {
            self.promises.push(Rc::clone(value));
        }
        is_new
    }
    /// Starts to look at the cases of a sum, unless there are too many around it.
    pub(crate) fn enter_cases(&mut self, limit: usize) -> bool {
        let is_possible = self.cases < limit && self.values < MAX_VALUES;
        self.cases += usize::from(is_possible);
        is_possible
    }
    pub(crate) fn leave_cases(&mut self) {
        self.cases -= 1;
    }
    pub(crate) fn end_promise(&mut self) {
        self.promises.pop();
    }
    fn unknown(&mut self, value: Option<ValueRef>) -> Linear {
        self.unknowns.push(value);
        Linear::unknown(self.unknowns.len() - 1)
    }
}

enum Width {
    /// `Int` has none.
    Unlimited,
    Bits(u64),
}

/// The smallest and largest number in a type, where there is one.
struct Range {
    least: Option<BigInt>,
    most: Option<BigInt>,
}

fn one() -> BigInt {
    BigInt::from(1_u32)
}

/// Compares two numbers, or says the opposite of the comparison.
fn comparison(op: ComparisonOp, left: Linear, right: &Linear, holds: bool) -> Formula {
    match (op, holds) {
        (ComparisonOp::Lt, true) | (ComparisonOp::Ge, false) => Formula::less(left, right),
        (ComparisonOp::Le, true) | (ComparisonOp::Gt, false) => Formula::at_most(left, right),
        (ComparisonOp::Gt, true) | (ComparisonOp::Le, false) => Formula::less(right.clone(), &left),
        (ComparisonOp::Ge, true) | (ComparisonOp::Lt, false) => {
            Formula::at_most(right.clone(), &left)
        }
        (ComparisonOp::Eq, true) | (ComparisonOp::Ne, false) => Formula::equal(&left, right),
        (ComparisonOp::Ne, true) | (ComparisonOp::Eq, false) => Formula::differ(&left, right),
    }
}

impl Checker<'_> {
    /// Tries to prove something from what is known in an environment. The function gives a
    /// statement that is true whenever the thing to prove is false.
    pub(crate) fn find_proof(
        &mut self,
        environment: &Environment,
        opposite: impl FnOnce(&mut Self, &mut Terms) -> Formula,
    ) -> Proof {
        self.with_own_steps(|checker| {
            let mut terms = Terms::default();
            let mut all = vec![opposite(checker, &mut terms)];
            let saw_later = terms.saw_later;
            for entry in environment.entries() {
                if let EntryKind::Fact(condition, holds) = &entry.kind {
                    if terms.values >= MAX_VALUES {
                        break;
                    }
                    let condition = checker.compute_lazy(condition);
                    all.push(checker.formula(&mut terms, condition, *holds));
                }
            }
            let mut work = MAX_WORK;
            let is_found = is_impossible(Formula::All(all), &mut work);
            checker.steps((MAX_WORK - work) / 10);
            match (is_found, saw_later) {
                (true, _) => Proof::Found,
                (false, false) => Proof::NotFound,
                (false, true) => Proof::Later,
            }
        })
    }
    /// A number that an expression gives. What is known about it is added to `known`.
    pub(crate) fn number_of(
        &mut self,
        terms: &mut Terms,
        id: ExprId,
        ty: &ValueRef,
        environment: &Environment,
        known: &mut Vec<Formula>,
    ) -> Linear {
        let value = self.evaluate(self.at(id), environment);
        self.number(terms, value, ty, known)
    }

    /// The statement that a `Bool` is true, or that it is false.
    pub(crate) fn formula(
        &mut self,
        terms: &mut Terms,
        value: Result<ValueRef, Stop>,
        holds: bool,
    ) -> Formula {
        crate::grow(|| self.formula_inner(terms, value, holds))
    }
    fn formula_inner(
        &mut self,
        terms: &mut Terms,
        value: Result<ValueRef, Stop>,
        holds: bool,
    ) -> Formula {
        let value = value.map(|value| self.force(&value));
        if let Ok(value) = &value
            && let Some(value) = truth(value)
        {
            return Formula::constant(value == holds);
        }
        if let Ok(value) = &value
            && let Value::Stuck(stuck) = &**value
            && terms.values < MAX_VALUES
        {
            terms.values += 1;
            match &stuck.step {
                Step::Not(value) => {
                    return self.formula(terms, Ok(Rc::clone(value)), !holds);
                }
                Step::Promised(inner, _) => {
                    let mut all = self.promises(terms, value);
                    all.push(self.formula(terms, Ok(Rc::clone(inner)), holds));
                    return Formula::All(all);
                }
                Step::Binary {
                    operator: Operator::Comparison(op),
                    operand: Operand { ty: Some(ty), .. },
                    left,
                    right,
                } if self.force(ty).has_numbers() => {
                    let mut known = Vec::new();
                    let left = self.number(terms, Ok(Rc::clone(left)), ty, &mut known);
                    let right = self.number(terms, Ok(Rc::clone(right)), ty, &mut known);
                    known.push(comparison(*op, left, &right, holds));
                    return Formula::All(known);
                }
                Step::Binary {
                    operator: operator @ Operator::Comparison(_),
                    operand,
                    left,
                    right,
                } => {
                    let compared = (operand, *operator);
                    if let Some(formula) = self.compare_cases(terms, compared, [left, right], holds)
                    {
                        // The same comparison can be known without looking at the cases.
                        let same = self.as_number(terms, Some(value), holds);
                        return Formula::All(vec![same, formula]);
                    }
                }
                Step::Short {
                    continues_if,
                    left,
                    right,
                } if terms.branches < MAX_BRANCHES => {
                    // `a && b` is true if both are, and false if either is.
                    let sides = vec![
                        self.formula(terms, Ok(Rc::clone(left)), holds),
                        self.branch(terms, right, holds),
                    ];
                    return if holds == *continues_if {
                        Formula::All(sides)
                    } else {
                        Formula::Any(sides)
                    };
                }
                Step::If {
                    condition,
                    then_branch,
                    else_branch,
                } if terms.branches < MAX_BRANCHES => {
                    let branches = [(true, then_branch), (false, else_branch)];
                    let branches = branches.map(|(expected, branch)| {
                        let condition = self.formula(terms, Ok(Rc::clone(condition)), expected);
                        let branch = self.branch(terms, branch, holds);
                        Formula::All(vec![condition, branch])
                    });
                    return Formula::Any(branches.into());
                }
                _ => {}
            }
        }
        self.as_number(terms, value.as_ref().ok(), holds)
    }
    /// The statement that a `Bool` is 1 or 0, without looking at how it was made.
    fn as_number(&mut self, terms: &mut Terms, value: Option<&ValueRef>, holds: bool) -> Formula {
        let mut known = Vec::new();
        let number = self.unknown(terms, value, &boolean_type(), &mut known);
        let expected = Linear::from(BigInt::from(u32::from(holds)));
        known.push(Formula::equal(&number, &expected));
        Formula::All(known)
    }
    /// A statement about a value that only matters in some cases.
    fn branch(&mut self, terms: &mut Terms, branch: &Lazy, holds: bool) -> Formula {
        terms.branches += 1;
        let value = self.compute_lazy(branch);
        let formula = self.formula(terms, value, holds);
        terms.branches -= 1;
        formula
    }

    /// A number of a type. What is known about it is added to `known`.
    pub(crate) fn number(
        &mut self,
        terms: &mut Terms,
        value: Result<ValueRef, Stop>,
        ty: &ValueRef,
        known: &mut Vec<Formula>,
    ) -> Linear {
        let Ok(value) = value else {
            return self.unknown(terms, None, ty, known);
        };
        let value = self.force(&value);
        if let Value::Number(number) = &*value {
            return number.clone().into();
        }
        if let Value::Stuck(stuck) = &*value
            && terms.values < MAX_VALUES
        {
            terms.values += 1;
            let number = crate::grow(|| self.stuck_number(terms, &value, &stuck.step, ty, known));
            if let Some(number) = number {
                return number;
            }
        }
        self.unknown(terms, Some(&value), ty, known)
    }
    /// Works out a number from its last step, if there is a rule for that.
    fn stuck_number(
        &mut self,
        terms: &mut Terms,
        value: &ValueRef,
        step: &Step,
        ty: &ValueRef,
        known: &mut Vec<Formula>,
    ) -> Option<Linear> {
        match step {
            Step::Promised(inner, _) => {
                let promises = self.promises(terms, value);
                known.extend(promises);
                let result = self.shared(terms, value);
                let number = self.number(terms, Ok(Rc::clone(inner)), ty, known);
                known.push(Formula::equal(&result, &number));
                Some(result)
            }
            Step::Binary {
                operator: Operator::Binary(op),
                operand: Operand { ty: Some(ty), .. },
                left,
                right,
            } => self.stuck_operator_number(terms, value, *op, ty, [left, right], known),
            Step::Negate {
                inverts,
                ty,
                operand,
            } => {
                self.width_of(ty)?;
                let operand = self.number(terms, Ok(Rc::clone(operand)), ty, known);
                let start = BigInt::from(if *inverts { -1_i32 } else { 0 });
                self.wrapped_number(terms, Linear::from(start).minus(&operand), ty, known)
            }
            Step::Convert {
                conversion: conversion @ (Conversion::Exact | Conversion::Wrapping),
                from,
                to,
                argument,
            } => {
                let argument = Ok(Rc::clone(argument));
                if *conversion == Conversion::Exact {
                    return Some(self.number(terms, argument, from, known));
                }
                let to = &self.unconstrained(to);
                self.width_of(to)?;
                let number = self.number(terms, argument, from, known);
                self.wrapped_number(terms, number, to, known)
            }
            Step::If {
                condition,
                then_branch,
                else_branch,
            } if terms.branches < MAX_BRANCHES => {
                let result = self.shared(terms, value);
                let branches = [(true, then_branch), (false, else_branch)];
                let branches = branches.map(|(expected, branch)| {
                    let condition = self.formula(terms, Ok(Rc::clone(condition)), expected);
                    let mut all = vec![condition];
                    terms.branches += 1;
                    let branch = self.compute_lazy(branch);
                    let number = self.number(terms, branch, ty, &mut all);
                    terms.branches -= 1;
                    all.push(Formula::equal(&result, &number));
                    Formula::All(all)
                });
                known.push(Formula::Any(branches.into()));
                Some(result)
            }
            Step::Not(_)
            | Step::Short { .. }
            | Step::Binary {
                operator: Operator::Comparison(_),
                ..
            } if terms.branches < MAX_BRANCHES => {
                terms.branches += 1;
                let result = self.shared(terms, value);
                let cases = [true, false].map(|holds| {
                    let number = Linear::from(BigInt::from(u32::from(holds)));
                    let formula = self.formula(terms, Ok(Rc::clone(value)), holds);
                    Formula::All(vec![formula, Formula::equal(&result, &number)])
                });
                terms.branches -= 1;
                known.push(Formula::Any(cases.into()));
                Some(result)
            }
            _ => None,
        }
    }
    /// The result of an operator on two numbers, if there is a rule for it.
    fn stuck_operator_number(
        &mut self,
        terms: &mut Terms,
        value: &ValueRef,
        op: BinaryOp,
        ty: &ValueRef,
        [left, right]: [&ValueRef; 2],
        known: &mut Vec<Formula>,
    ) -> Option<Linear> {
        let width = self.width_of(ty)?;
        let left = self.number(terms, Ok(Rc::clone(left)), ty, known);
        let right = self.number(terms, Ok(Rc::clone(right)), ty, known);
        let result = match (op, left.number(), right.number()) {
            (BinaryOp::Plus, ..) => left.plus(&right, &one()),
            (BinaryOp::Minus, ..) => left.minus(&right),
            (BinaryOp::Star, Some(factor), _) => right.times(factor),
            (BinaryOp::Star, _, Some(factor)) => left.times(factor),
            (BinaryOp::Slash | BinaryOp::Percent, _, Some(divisor))
                if divisor.sign() == Sign::Plus =>
            {
                let quotient = terms.unknown(None);
                let rest = left.clone().minus(&quotient.times(divisor));
                // What is left has the sign of the left side.
                let zero = Linear::default();
                let mut cases = vec![Formula::All(vec![
                    Formula::at_most(zero.clone(), &left),
                    Formula::at_most(zero.clone(), &rest),
                    Formula::less(rest.clone(), &right),
                ])];
                if !self.is_unsigned(ty) {
                    cases.push(Formula::All(vec![
                        Formula::less(left, &zero),
                        Formula::at_most(rest.clone(), &zero),
                        Formula::less(Linear::from(-divisor), &rest),
                    ]));
                }
                known.push(Formula::Any(cases));
                return Some(if op == BinaryOp::Slash {
                    quotient
                } else {
                    rest
                });
            }
            _ if matches!(width, Width::Unlimited) => {
                // Without wrapping, a negative result needs a negative side.
                let result = self.shared(terms, value);
                let zero = Linear::default();
                known.push(Formula::Any(vec![
                    Formula::less(left, &zero),
                    Formula::less(right, &zero),
                    Formula::at_most(zero, &result),
                ]));
                return Some(result);
            }
            _ => return None,
        };
        self.wrapped_number(terms, result, ty, known)
    }
    /// A number that is only known by its type.
    fn unknown(
        &mut self,
        terms: &mut Terms,
        value: Option<&ValueRef>,
        ty: &ValueRef,
        known: &mut Vec<Formula>,
    ) -> Linear {
        let number = if let Some(value) = value {
            let promises = self.promises(terms, value);
            known.extend(promises);
            terms.saw_later |= matches!(**value, Value::Later);
            self.shared(terms, value)
        } else {
            terms.unknown(None)
        };
        let Range { least, most } = self.range(ty);
        if let Some(least) = least {
            known.push(Formula::at_most(least.into(), &number));
        }
        if let Some(most) = most {
            known.push(Formula::at_most(number.clone(), &most.into()));
        }
        number
    }
    /// The unknown number for a value, which is the same one wherever that value is.
    fn shared(&mut self, terms: &mut Terms, value: &ValueRef) -> Linear {
        let index = (0..terms.unknowns.len()).find(|index| {
            let other = terms.unknowns[*index].as_ref();
            other.is_some_and(|other| self.is_same_value(value, other))
        });
        match index {
            Some(index) => Linear::unknown(index),
            None => terms.unknown(Some(Rc::clone(value))),
        }
    }
    /// Reduces a number to the bits of a type.
    fn wrapped_number(
        &mut self,
        terms: &mut Terms,
        number: Linear,
        ty: &ValueRef,
        known: &mut Vec<Formula>,
    ) -> Option<Linear> {
        let Width::Bits(width) = self.width_of(ty)? else {
            return Some(number);
        };
        // Wrapping adds or subtracts the number of values of the type some number of times.
        let times = terms.unknown(None);
        let result = number.minus(&times.times(&(one() << width)));
        known.push(self.outside(&result, ty, false));
        Some(result)
    }
    /// The statement that a number is or isn't too large or too small for a type.
    pub(crate) fn outside(&self, number: &Linear, ty: &ValueRef, holds: bool) -> Formula {
        let Range { least, most } = self.range(ty);
        let below = least.map(|least| (number.clone(), Linear::from(least)));
        let above = most.map(|most| (Linear::from(most), number.clone()));
        let sides = [below, above].into_iter().flatten();
        let sides = sides.map(|(left, right)| comparison(ComparisonOp::Lt, left, &right, holds));
        if holds {
            Formula::Any(sides.collect())
        } else {
            Formula::All(sides.collect())
        }
    }
    /// The width of a type of numbers, if it is known.
    fn width_of(&self, ty: &ValueRef) -> Option<Width> {
        match &*self.force(ty) {
            Value::Int => Some(Width::Unlimited),
            Value::Integer { width, .. } => match &*self.force(width) {
                Value::Number(width) => {
                    let width = u64::try_from(width).ok()?;
                    (width <= MAX_WIDTH).then_some(Width::Bits(width))
                }
                _ => None,
            },
            _ => None,
        }
    }
    fn is_unsigned(&self, ty: &ValueRef) -> bool {
        matches!(*self.force(ty), Value::Integer { signed: false, .. })
    }
    fn range(&self, ty: &ValueRef) -> Range {
        let zero = BigInt::default();
        let is_unsigned = self.is_unsigned(ty);
        let (least, most) = match self.width_of(ty) {
            Some(Width::Bits(0)) => (Some(zero.clone()), Some(zero)),
            Some(Width::Bits(width)) if is_unsigned => (Some(zero), Some((one() << width) - 1_u32)),
            Some(Width::Bits(width)) => {
                let limit = one() << (width - 1);
                (Some(-limit.clone()), Some(limit - 1_u32))
            }
            _ => (is_unsigned.then_some(zero), None),
        };
        Range { least, most }
    }
    /// Whether the largest and smallest number of a type are known.
    pub(crate) fn has_known_range(&self, ty: &ValueRef) -> bool {
        self.width_of(ty).is_some()
    }
}
