//! Checks and computes operators.

use crate::declarations::Checker;
use crate::evaluate::Stop;
use crate::infer::function;
use crate::numbers::{NumberOperator, ObligationKind, fits};
use crate::proofs::Claim;
use crate::stuck::Step;
use crate::value::{Environment, Lazy, Location, Value, ValueRef};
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
        let ty = self.infer(operand);
        let operator = match op {
            UnaryOp::Minus => NumberOperator::Negate,
            UnaryOp::Tilde => NumberOperator::Invert,
            UnaryOp::Plus | UnaryOp::Not => NumberOperator::Keep,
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
        let ty = self.infer(left);
        self.check(right, &ty);
        self.operand(id, &ty, self.supplied(Operator::Binary(op)));
        self.claim_safe(id, op, &ty, Some((left, right)));
        ty
    }
    /// Requires a proof for the operators that don't always have an answer.
    fn claim_safe(
        &mut self,
        id: ExprId,
        op: BinaryOp,
        ty: &ValueRef,
        sides: Option<(ExprId, ExprId)>,
    ) {
        let claim = match op {
            BinaryOp::Slash | BinaryOp::Percent => Claim::Nonzero(sides.map(|(_, right)| right)),
            BinaryOp::Minus => Claim::NotBelowZero(sides),
            _ => return,
        };
        self.claim(ty, self.span(id), claim);
    }
    /// The type of `(+)`.
    pub(crate) fn operator_function(&mut self, id: ExprId, op: Operator) -> ValueRef {
        let span = self.span(id);
        let (ty, result) = match op {
            Operator::Binary(BinaryOp::Bind) => return self.join_function(span),
            Operator::Binary(BinaryOp::AndAnd | BinaryOp::OrOr) => (boolean_type(), boolean_type()),
            Operator::Binary(op) => {
                let ty = self.open_type(span);
                self.operand(id, &ty, self.supplied(Operator::Binary(op)));
                self.claim_safe(id, op, &ty, None);
                (Rc::clone(&ty), ty)
            }
            Operator::Comparison(_) => {
                let kind = self.supplied(op);
                let ty = self.open_type(span);
                self.operand(id, &ty, kind);
                (ty, boolean_type())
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
                if *op == UnaryOp::Plus {
                    return Ok(operand);
                }
                self.compute_unary(at, *op, &operand)?
            }
            ExprKind::Binary {
                op, left, right, ..
            } => {
                let left = self.evaluate(inner(*left), environment)?;
                match (op, truth(&self.force(&left))) {
                    (BinaryOp::AndAnd, Some(true)) | (BinaryOp::OrOr, Some(false)) => {
                        return self.evaluate(inner(*right), environment);
                    }
                    (BinaryOp::AndAnd | BinaryOp::OrOr, Some(_)) => return Ok(left),
                    (BinaryOp::AndAnd | BinaryOp::OrOr, None) => Step::Short {
                        continues_if: *op == BinaryOp::AndAnd,
                        left,
                        right: Lazy::Waiting(inner(*right), environment.clone()),
                    }
                    .into(),
                    _ => {
                        let right = self.evaluate(inner(*right), environment)?;
                        self.compute(at, Operator::Binary(*op), &left, &right)?
                    }
                }
            }
            ExprKind::CompareChain { first, links } => {
                let mut left = self.evaluate(inner(*first), environment)?;
                let mut all = Rc::new(boolean(true));
                for link in links {
                    let right = self.evaluate(inner(link.next), environment)?;
                    let result = self.compute(at, Operator::Comparison(link.op), &left, &right)?;
                    let result = Rc::new(result);
                    match (truth(&all), truth(&result)) {
                        (_, Some(false)) => return Ok(result),
                        (_, Some(true)) => {}
                        (Some(_), None) => all = result,
                        (None, None) => {
                            all = Rc::new(
                                Step::Short {
                                    continues_if: true,
                                    left: all,
                                    right: Lazy::Ready(result),
                                }
                                .into(),
                            );
                        }
                    }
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
        at: Location,
        operator: Operator,
        left: &ValueRef,
        right: &ValueRef,
    ) -> Result<Value, Stop> {
        let (left, right) = (self.force(left), self.force(right));
        let (Value::Number(left), Value::Number(right)) = (&*left, &*right) else {
            return Ok(self.stuck_operator(at, operator, left, right));
        };
        let op = match operator {
            Operator::Binary(op) => op,
            Operator::Comparison(op) => {
                // A `type` around a number can have its own `==`.
                let is_number = self.operands.get(&at).is_none_or(|ty| {
                    let ty = self.force(ty);
                    ty.has_numbers() || matches!(*ty, Value::Meta(_))
                });
                return Ok(if is_number {
                    boolean(compare(op, left, right))
                } else {
                    Value::Later
                });
            }
        };
        let result = match op {
            BinaryOp::Plus => left + right,
            BinaryOp::Minus => left - right,
            BinaryOp::Star if left.bits() + right.bits() > MAX_BITS => {
                return Err(Stop::TooManySteps);
            }
            BinaryOp::Star => left * right,
            BinaryOp::Power => return self.power(at, left, right),
            BinaryOp::And | BinaryOp::AndAnd => left & right,
            BinaryOp::Or | BinaryOp::OrOr => left | right,
            BinaryOp::Caret => left ^ right,
            BinaryOp::Shl | BinaryOp::Shr => return self.shift(at, op, left, right),
            BinaryOp::Slash | BinaryOp::Percent if right.sign() == Sign::NoSign => {
                return Ok(Value::Later);
            }
            // These round toward zero, so that a remainder has the sign of the left side.
            BinaryOp::Slash => left / right,
            BinaryOp::Percent => left % right,
            BinaryOp::Bind => return Ok(Value::Later),
        };
        self.wrap(at, result)
    }
    fn stuck_operator(
        &self,
        at: Location,
        operator: Operator,
        left: ValueRef,
        right: ValueRef,
    ) -> Value {
        if let Operator::Binary(op @ (BinaryOp::AndAnd | BinaryOp::OrOr)) = operator {
            let right = Lazy::Ready(right);
            let continues_if = op == BinaryOp::AndAnd;
            return Step::Short {
                continues_if,
                left,
                right,
            }
            .into();
        }
        match self.operands.get(&at) {
            Some(ty) => Step::Binary {
                operator,
                ty: Rc::clone(ty),
                left,
                right,
            }
            .into(),
            None => Value::Later,
        }
    }
    pub(crate) fn compute_unary(
        &mut self,
        at: Location,
        op: UnaryOp,
        operand: &ValueRef,
    ) -> Result<Value, Stop> {
        let operand = self.force(operand);
        let Value::Number(number) = &*operand else {
            let ty = self.operands.get(&at).cloned();
            return Ok(match (op, ty) {
                (UnaryOp::Not, _) => Step::Not(operand).into(),
                (UnaryOp::Minus | UnaryOp::Tilde, Some(ty)) => {
                    let inverts = op == UnaryOp::Tilde;
                    Step::Negate {
                        inverts,
                        ty,
                        operand,
                    }
                    .into()
                }
                _ => Value::Later,
            });
        };
        match op {
            UnaryOp::Plus => Ok(Value::Number(number.clone())),
            UnaryOp::Not => Ok(boolean(number.sign() == Sign::NoSign)),
            UnaryOp::Minus => self.wrap(at, -number),
            // Every bit of `-n - 1` is the opposite of the one in `n`.
            UnaryOp::Tilde => self.wrap(at, -number - 1_u32),
        }
    }
    /// Raises to a power by repeated squaring, so that a wrapping result stays small.
    fn power(&mut self, at: Location, base: &BigInt, exponent: &BigInt) -> Result<Value, Stop> {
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
            match self.wrap(at, result)? {
                Value::Number(wrapped) => result = wrapped,
                other => return Ok(other),
            }
        }
        self.wrap(at, result)
    }
    /// Shifts bits. Those that leave the type are lost, however far the shift goes.
    fn shift(
        &mut self,
        at: Location,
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
            (BinaryOp::Shl, None) => match self.width(at) {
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
        self.wrap(at, result)
    }
    /// The number of bits in the type that an operator works on, unless it has no limit.
    fn width(&self, at: Location) -> Option<BigInt> {
        let Value::Integer { width, .. } = &*self.force(self.operands.get(&at)?) else {
            return None;
        };
        match &*self.force(width) {
            Value::Number(width) => Some(width.clone()),
            _ => None,
        }
    }
    /// Reduces a result to the bits that the type of an operator has.
    pub(crate) fn wrap(&mut self, at: Location, number: BigInt) -> Result<Value, Stop> {
        let ty = self.operands.get(&at).map(|ty| self.force(ty));
        match ty.as_deref() {
            Some(Value::Integer { signed, width }) => {
                let width = self.force(width);
                let Value::Number(width) = &*width else {
                    return Ok(Value::Later);
                };
                wrapped(number, *signed, width).ok_or(Stop::TooManySteps)
            }
            Some(Value::Nat) if number.sign() == Sign::Minus => Ok(Value::Later),
            // Nothing has decided the type of a number yet if it is `Meta`.
            Some(Value::Int | Value::Nat | Value::Meta(_)) => {
                if number.bits() > MAX_BITS {
                    return Err(Stop::TooManySteps);
                }
                Ok(Value::Number(number))
            }
            _ => Ok(Value::Later),
        }
    }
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
