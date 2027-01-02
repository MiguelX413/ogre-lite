//! Checks and computes operators.

use crate::borrows::borrowed_if;
use crate::classes::{Constraint, DeclarationId};
use crate::declarations::Checker;
use crate::evaluate::Stop;
use crate::infer::function;
use crate::numbers::{NumberOperator, ObligationKind};
use crate::proofs::Claim;
use crate::stuck::Step;
use crate::value::{Environment, Lazy, Location, Value, ValueRef};
use crate::widths::fits;
use ast::{BinaryOp, ComparisonOp, ExprId, ExprKind, Operator, UnaryOp};
use num_bigint::{BigInt, Sign};
use std::rc::Rc;

/// Numbers with more bits aren't computed.
const MAX_BITS: u64 = 100_000;

pub(crate) fn boolean_type() -> ValueRef {
    Rc::new(Value::Integer {
        signed: false,
        width: Rc::new(Value::Number(BigInt::from(1_u32))),
    })
}
pub(crate) fn boolean(value: bool) -> Value {
    Value::Number(BigInt::from(u32::from(value)))
}
/// Reads a `Bool`, if its value is known.
pub(crate) fn truth(value: &Value) -> Option<bool> {
    if let Value::Number(number) = value {
        Some(number.sign() != Sign::NoSign)
    } else {
        None
    }
}

/// What an operator works on.
#[derive(Clone, Debug)]
pub(crate) struct Operand {
    /// The type of both sides, unless an error leaves it unclear.
    pub(crate) ty: Option<ValueRef>,
    /// The class that supplies the operator, if the type isn't one of numbers.
    pub(crate) constraint: Option<Rc<Constraint>>,
}

impl Operand {
    pub(crate) fn of(ty: ValueRef) -> Self {
        Self {
            ty: Some(ty),
            constraint: None,
        }
    }
    pub(crate) fn class(&self) -> Option<DeclarationId> {
        self.constraint.as_ref().map(|constraint| constraint.class)
    }
}

impl Checker<'_> {
    /// Requires a type to have an operator once it is known.
    pub(crate) fn operand(&mut self, id: ExprId, ty: &ValueRef, kind: ObligationKind) {
        self.operands.insert(self.at(id), Rc::clone(ty));
        self.require(ty, self.span(id), kind);
    }
    pub(crate) fn unary(&mut self, id: ExprId, op: UnaryOp, operand: ExprId) -> ValueRef {
        if op == UnaryOp::Not {
            self.check(operand, &boolean_type());
            return boolean_type();
        }
        if op == UnaryOp::Borrow {
            return self.borrow(id, operand);
        }
        if op == UnaryOp::Copy {
            return self.copied(operand);
        }
        let ty = self.infer(operand);
        let operator = match op {
            UnaryOp::Minus => NumberOperator::Negate,
            UnaryOp::Tilde => NumberOperator::Invert,
            _ => NumberOperator::Keep,
        };
        self.operand(id, &ty, ObligationKind::Computed(operator));
        ty
    }
    pub(crate) fn binary(
        &mut self,
        id: ExprId,
        op: BinaryOp,
        left: ExprId,
        right: ExprId,
    ) -> ValueRef {
        if matches!(op, BinaryOp::AndAnd | BinaryOp::OrOr) {
            self.check(left, &boolean_type());
            self.where_given(left, op == BinaryOp::AndAnd, |checker| {
                checker.check(right, &boolean_type());
            });
            return boolean_type();
        }
        let found = self.infer(left);
        let ty = if let Value::Borrow { .. } = *self.normal(&found) {
            let ty = self.unborrowed(&found);
            self.expect(&ty, &found, self.span(left));
            ty
        } else {
            found
        };
        self.check(right, &ty);
        self.operand(id, &ty, self.supplied(id, Operator::Binary(op)));
        self.claim_safe(id, op, &ty, Some(right));
        ty
    }
    /// Requires a proof for the operators that don't always have an answer.
    fn claim_safe(&mut self, id: ExprId, op: BinaryOp, ty: &ValueRef, right: Option<ExprId>) {
        if let BinaryOp::Slash | BinaryOp::Percent = op {
            self.claim(ty, self.span(id), Claim::Nonzero(id, right));
        }
    }
    /// The type of `(+)`.
    pub(crate) fn operator_function(&mut self, id: ExprId, op: Operator) -> ValueRef {
        let span = self.span(id);
        let (ty, result) = match op {
            Operator::Binary(BinaryOp::Bind) => return self.join_function(id),
            Operator::Binary(BinaryOp::AndAnd | BinaryOp::OrOr) => (boolean_type(), boolean_type()),
            Operator::Binary(op) => {
                let ty = self.open_type(span);
                self.operand(id, &ty, self.supplied(id, Operator::Binary(op)));
                self.claim_safe(id, op, &ty, None);
                return self.operator_type(Rc::clone(&ty), ty, span);
            }
            Operator::Comparison(_) => {
                let kind = self.supplied(id, op);
                let ty = self.open_type(span);
                self.operand(id, &ty, kind);
                let sides = [(); 2].map(|()| {
                    let lifetime = self.open_lifetime();
                    borrowed_if(Some(&lifetime), Rc::clone(&ty))
                });
                let [left, right] = sides;
                return function(left, function(right, boolean_type()));
            }
        };
        function(Rc::clone(&ty), function(ty, result))
    }

    /// Runs an expression with an operator. The right side of `&&` and `||` only runs if it
    /// is needed.
    pub(crate) fn evaluate_operator(
        &mut self,
        at: Location,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let inner = |id: ExprId| at.sibling(id);
        Ok(Rc::new(match self.kind(at) {
            ExprKind::Unary { op, operand, .. } => {
                let operand = self.evaluate(inner(*operand), environment)?;
                if let UnaryOp::Plus | UnaryOp::Copy = op {
                    return Ok(operand);
                }
                let ty = self.operand_at(at, environment)?.ty;
                if *op == UnaryOp::Borrow {
                    return self.borrowed_value(at, ty.as_ref(), operand, environment);
                }
                self.compute_unary(ty.as_ref(), *op, &operand)?
            }
            ExprKind::Binary {
                op, left, right, ..
            } => {
                let left = self.evaluate(inner(*left), environment)?;
                if let BinaryOp::AndAnd | BinaryOp::OrOr = op {
                    let right = Lazy::Waiting(inner(*right), environment.clone());
                    return self.short(*op == BinaryOp::AndAnd, left, right);
                }
                let right = self.evaluate(inner(*right), environment)?;
                let operand = self.operand_at(at, environment)?;
                return self.compute(&operand, Operator::Binary(*op), &left, &right);
            }
            ExprKind::CompareChain { first, links } => {
                let mut left = self.evaluate(inner(*first), environment)?;
                let operand = self.operand_at(at, environment)?;
                let mut all = Rc::new(boolean(true));
                for link in links {
                    let right = self.evaluate(inner(link.next), environment)?;
                    let op = Operator::Comparison(link.op);
                    let result = self.compute(&operand, op, &left, &right)?;
                    if truth(&self.force(&result)) == Some(false) {
                        return Ok(result);
                    }
                    all = self.both(all, result)?;
                    left = right;
                }
                return Ok(all);
            }
            _ => Value::Later,
        }))
    }

    /// Computes an operator other than one that skips its right side.
    pub(crate) fn compute(
        &mut self,
        operand: &Operand,
        operator: Operator,
        left: &ValueRef,
        right: &ValueRef,
    ) -> Result<ValueRef, Stop> {
        let ty = operand.ty.as_ref().map(|ty| self.normal(ty));
        if ty.is_none_or(|ty| ty.has_numbers() || matches!(*ty, Value::Meta(_))) {
            let result = self.compute_numbers(operand, operator, left, right)?;
            return Ok(Rc::new(result));
        }
        crate::grow(|| self.compute_supplied(operand, operator, left, right))
    }
    fn compute_numbers(
        &mut self,
        operand: &Operand,
        operator: Operator,
        left: &ValueRef,
        right: &ValueRef,
    ) -> Result<Value, Stop> {
        let (left, right) = (self.force(left), self.force(right));
        let ty = operand.ty.as_ref();
        let numbers = match (&*left, &*right) {
            (Value::Number(left), Value::Number(right)) => Some((left, right)),
            _ => None,
        };
        let wraps = matches!(operator, Operator::Binary(_));
        let numbers = numbers.filter(|_| !(wraps && self.is_width_unknown(ty)));
        let Some((left, right)) = numbers else {
            return Ok(stuck_operator(operand, operator, left, right));
        };
        let op = match operator {
            Operator::Binary(op) => op,
            Operator::Comparison(op) => return Ok(boolean(compare(op, left, right))),
        };
        let result = match op {
            BinaryOp::Plus => left + right,
            BinaryOp::Minus => left - right,
            BinaryOp::Star if left.bits() + right.bits() > MAX_BITS => {
                return Err(Stop::TooManySteps);
            }
            BinaryOp::Star => left * right,
            BinaryOp::Power => return self.power(ty, left, right),
            BinaryOp::And | BinaryOp::AndAnd => left & right,
            BinaryOp::Or | BinaryOp::OrOr => left | right,
            BinaryOp::Caret => left ^ right,
            BinaryOp::Shl | BinaryOp::Shr => return self.shift(ty, op, left, right),
            BinaryOp::Slash | BinaryOp::Percent if right.sign() == Sign::NoSign => {
                return Ok(Value::Later);
            }
            // These round toward zero, so that a remainder has the sign of the left side.
            BinaryOp::Slash => left / right,
            BinaryOp::Percent => left % right,
            BinaryOp::Bind => return Ok(Value::Later),
        };
        self.wrap(ty, result)
    }
    pub(crate) fn compute_unary(
        &mut self,
        ty: Option<&ValueRef>,
        op: UnaryOp,
        operand: &ValueRef,
    ) -> Result<Value, Stop> {
        let operand = self.force(operand);
        let wraps = matches!(op, UnaryOp::Minus | UnaryOp::Tilde);
        let number = match &*operand {
            Value::Number(number) => Some(number),
            _ => None,
        };
        let number = number.filter(|_| !(wraps && self.is_width_unknown(ty)));
        let Some(number) = number else {
            return Ok(match (op, ty) {
                (UnaryOp::Not, _) => Step::Not(operand).into(),
                (UnaryOp::Minus | UnaryOp::Tilde, Some(ty)) => {
                    let inverts = op == UnaryOp::Tilde;
                    Step::Negate {
                        inverts,
                        ty: Rc::clone(ty),
                        operand,
                    }
                    .into()
                }
                _ => Value::Later,
            });
        };
        match op {
            UnaryOp::Plus | UnaryOp::Borrow | UnaryOp::Copy => Ok(Value::Number(number.clone())),
            UnaryOp::Not => Ok(boolean(number.sign() == Sign::NoSign)),
            UnaryOp::Minus => self.wrap(ty, -number),
            // Every bit of `-n - 1` is the opposite of the one in `n`.
            UnaryOp::Tilde => self.wrap(ty, -number - 1_u32),
        }
    }
    /// Raises to a power by repeated squaring, so that a wrapping result stays small.
    fn power(
        &mut self,
        ty: Option<&ValueRef>,
        base: &BigInt,
        exponent: &BigInt,
    ) -> Result<Value, Stop> {
        // A negative power isn't an integer.
        if exponent.sign() == Sign::Minus {
            return Ok(Value::Later);
        }
        let mut result = BigInt::from(1_u32);
        for bit in (0..exponent.bits()).rev() {
            if !self.step() || result.bits() > MAX_BITS / 2 {
                return Err(Stop::TooManySteps);
            }
            result = &result * &result;
            if exponent.bit(bit) {
                result *= base;
            }
            match self.wrap(ty, result)? {
                Value::Number(wrapped) => result = wrapped,
                other => return Ok(other),
            }
        }
        self.wrap(ty, result)
    }
    /// Shifts bits. Those that leave the type are lost, however far the shift goes.
    fn shift(
        &mut self,
        ty: Option<&ValueRef>,
        op: BinaryOp,
        number: &BigInt,
        distance: &BigInt,
    ) -> Result<Value, Stop> {
        if distance.sign() == Sign::Minus {
            return Ok(Value::Later);
        }
        let near = u64::try_from(distance)
            .ok()
            .filter(|bits| *bits <= MAX_BITS);
        let result = match (op, near) {
            (BinaryOp::Shl, Some(bits)) => number << bits,
            (BinaryOp::Shl, None) => match self.width(ty) {
                Some(width) if width <= *distance => BigInt::from(0_u32),
                _ if number.sign() == Sign::NoSign => BigInt::from(0_u32),
                _ => return Err(Stop::TooManySteps),
            },
            (_, Some(bits)) => number >> bits,
            // Only the sign is left.
            (_, None) if number.bits() < MAX_BITS => {
                -BigInt::from(u32::from(number.sign() == Sign::Minus))
            }
            (_, None) => return Err(Stop::TooManySteps),
        };
        self.wrap(ty, result)
    }
    /// The number of bits in the type that an operator works on, unless it has no limit.
    fn width(&self, ty: Option<&ValueRef>) -> Option<BigInt> {
        let Value::Integer { width, .. } = &*self.force(ty?) else {
            return None;
        };
        match &*self.force(width) {
            Value::Number(width) => Some(width.clone()),
            _ => None,
        }
    }
    /// Reduces a result to the bits that the type of an operator has.
    pub(crate) fn wrap(&mut self, ty: Option<&ValueRef>, number: BigInt) -> Result<Value, Stop> {
        let ty = ty.map(|ty| self.force(ty));
        match ty.as_deref() {
            Some(Value::Integer { signed, width }) => {
                let width = self.force(width);
                let Value::Number(width) = &*width else {
                    return Ok(Value::Later);
                };
                wrapped(number, *signed, width).ok_or(Stop::TooManySteps)
            }
            // Nothing has decided the type of a number yet if it is `Meta`.
            Some(Value::Int | Value::Meta(_)) => {
                if number.bits() > MAX_BITS {
                    return Err(Stop::TooManySteps);
                }
                Ok(Value::Number(number))
            }
            _ => Ok(Value::Later),
        }
    }
}

fn stuck_operator(operand: &Operand, operator: Operator, left: ValueRef, right: ValueRef) -> Value {
    if let Operator::Binary(op @ (BinaryOp::AndAnd | BinaryOp::OrOr)) = operator {
        return Step::Short {
            continues_if: op == BinaryOp::AndAnd,
            left,
            right: Lazy::Ready(right),
        }
        .into();
    }
    if operand.ty.is_none() {
        return Value::Later;
    }
    Step::Binary {
        operator,
        operand: operand.clone(),
        left,
        right,
    }
    .into()
}

/// Keeps the lowest bits of a number, or returns `None` if there are too many to compute.
pub(crate) fn wrapped(number: BigInt, signed: bool, width: &BigInt) -> Option<Value> {
    if fits(&number, signed, width) {
        return Some(Value::Number(number));
    }
    let width = u64::try_from(width)
        .ok()
        .filter(|width| *width <= MAX_BITS)?;
    let count = BigInt::from(1_u32) << width;
    // Bits of negative numbers are taken as if they went on forever.
    let mut low: BigInt = number & (&count - 1_u32);
    if signed && width > 0 && low.bits() == width {
        low -= count;
    }
    Some(Value::Number(low))
}

fn compare(op: ComparisonOp, left: &BigInt, right: &BigInt) -> bool {
    match op {
        ComparisonOp::Lt => left < right,
        ComparisonOp::Le => left <= right,
        ComparisonOp::Gt => left > right,
        ComparisonOp::Ge => left >= right,
        ComparisonOp::Eq => left == right,
        ComparisonOp::Ne => left != right,
    }
}
