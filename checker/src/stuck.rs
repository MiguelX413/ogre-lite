//! Values that depend on something that isn't known, such as `n + 1` for an argument `n`.

use crate::classes::Constraint;
use crate::conversions::Conversion;
use crate::declarations::Checker;
use crate::operators::Operand;
use crate::value::{Entry, EntryKind, Environment, Lazy, Value, ValueRef};
use ast::Operator;
use std::rc::Rc;

/// More steps than this aren't kept.
const MAX_DEPTH: usize = 500;

/// A value with the steps that can't be taken yet.
#[derive(Debug)]
pub(crate) struct Stuck {
    pub(crate) step: Step,
    /// How many of them are inside each other.
    depth: usize,
}

#[derive(Debug)]
pub(crate) enum Step {
    /// An operator other than `&&` and `||`, on two values of a type.
    Binary {
        operator: Operator,
        operand: Operand,
        left: ValueRef,
        right: ValueRef,
    },
    /// `-n`, or `~n` if it inverts.
    Negate {
        inverts: bool,
        ty: ValueRef,
        operand: ValueRef,
    },
    Not(ValueRef),
    /// `&&`, whose right side only matters if the left one is true, or `||`, where it must
    /// be false.
    Short {
        continues_if: bool,
        left: ValueRef,
        right: Lazy,
    },
    If {
        condition: ValueRef,
        then_branch: Lazy,
        else_branch: Lazy,
    },
    /// The result of a call whose type says more about it.
    Promised(ValueRef, ValueRef),
    /// A part of a product, by position.
    Part(ValueRef, usize),
    /// The position of the case of a sum. Only proofs use this and `Contents`.
    Tag(ValueRef),
    /// What a value of a sum contains if it has a certain case.
    Contents(ValueRef, usize),
    Convert {
        conversion: Conversion,
        from: ValueRef,
        to: ValueRef,
        argument: ValueRef,
    },
    /// `T::name`, where nothing says which instance `T` has.
    Operation(Constraint, Rc<str>),
    /// A function that needs to know more about its argument.
    Call {
        function: ValueRef,
        argument: ValueRef,
    },
}

impl Step {
    /// The values in it that are already computed.
    pub(crate) fn values(&self) -> Vec<&ValueRef> {
        match self {
            Self::Binary { left, right, .. } => vec![left, right],
            Self::Negate { operand: value, .. }
            | Self::Not(value)
            | Self::Short { left: value, .. }
            | Self::If {
                condition: value, ..
            }
            | Self::Part(value, _)
            | Self::Tag(value)
            | Self::Contents(value, _)
            | Self::Promised(value, _)
            | Self::Convert {
                argument: value, ..
            } => vec![value],
            Self::Call { function, argument } => vec![function, argument],
            Self::Operation(..) => Vec::new(),
        }
    }
    pub(crate) fn lazy_values(&self) -> Vec<&Lazy> {
        match self {
            Self::Short { right, .. } => vec![right],
            Self::If {
                then_branch,
                else_branch,
                ..
            } => vec![then_branch, else_branch],
            _ => Vec::new(),
        }
    }
    fn types(&self) -> Vec<ValueRef> {
        match self {
            Self::Binary { operand, .. } => operand.ty.iter().cloned().collect(),
            Self::Negate { ty, .. } => vec![Rc::clone(ty)],
            Self::Convert { from, to, .. } => vec![Rc::clone(from), Rc::clone(to)],
            Self::Operation(constraint, _) => constraint.arguments.clone(),
            _ => Vec::new(),
        }
    }
    /// Whether both do the same, apart from the values and types in them.
    fn is_like(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Binary {
                    operator, operand, ..
                },
                Self::Binary {
                    operator: other,
                    operand: other_operand,
                    ..
                },
            ) => operator == other && operand.class() == other_operand.class(),
            (Self::Negate { inverts, .. }, Self::Negate { inverts: other, .. }) => inverts == other,
            (
                Self::Short { continues_if, .. },
                Self::Short {
                    continues_if: other,
                    ..
                },
            ) => continues_if == other,
            (Self::Operation(constraint, name), Self::Operation(other, other_name)) => {
                constraint.class == other.class && name == other_name
            }
            (Self::Part(_, index), Self::Part(_, other))
            | (Self::Contents(_, index), Self::Contents(_, other)) => index == other,
            (
                Self::Convert { conversion, .. },
                Self::Convert {
                    conversion: other, ..
                },
            ) => conversion == other,
            (Self::Not(_), Self::Not(_))
            | (Self::Tag(_), Self::Tag(_))
            | (Self::If { .. }, Self::If { .. })
            | (Self::Call { .. }, Self::Call { .. }) => true,
            _ => false,
        }
    }
}

impl From<Step> for Value {
    fn from(step: Step) -> Self {
        let mut depth = 0;
        for value in step.values() {
            depth = depth.max(value.depth());
        }
        for value in step.lazy_values() {
            if let Lazy::Ready(value) = value {
                depth = depth.max(value.depth());
            }
        }
        if depth < MAX_DEPTH {
            Self::Stuck(Stuck {
                step,
                depth: depth + 1,
            })
        } else {
            Self::Later
        }
    }
}

impl Value {
    fn depth(&self) -> usize {
        match self {
            Self::Stuck(stuck) => stuck.depth,
            _ => 0,
        }
    }
    /// Whether nothing is known about this except how it was made.
    pub(crate) fn is_open(&self) -> bool {
        matches!(
            self,
            Self::Variable(_) | Self::Apply { .. } | Self::Stuck(_)
        )
    }
}

impl Checker<'_> {
    /// Whether two values were made in the same way, so that they must be equal.
    pub(crate) fn is_same_value(&mut self, left: &ValueRef, right: &ValueRef) -> bool {
        let (left, right) = (self.without_promise(left), self.without_promise(right));
        if Rc::ptr_eq(&left, &right) {
            return true;
        }
        self.step() && crate::grow(|| self.is_same_inner(&left, &right))
    }
    pub(crate) fn without_promise(&self, value: &ValueRef) -> ValueRef {
        let mut value = self.force(value);
        while let Value::Stuck(Stuck {
            step: Step::Promised(inner, _),
            ..
        }) = &*value
        {
            value = self.force(inner);
        }
        value
    }
    fn is_same_inner(&mut self, left: &ValueRef, right: &ValueRef) -> bool {
        match (&**left, &**right) {
            (Value::Number(left), Value::Number(right)) => left == right,
            (Value::Variable(left), Value::Variable(right)) => left == right,
            (Value::Constructor(left), Value::Constructor(right)) => left == right,
            (Value::Generic(left), Value::Generic(right)) => {
                left.at == right.at
                    && left.names == right.names
                    && self.is_same_environment(&left.environment, &right.environment)
            }
            (Value::Stuck(left), Value::Stuck(right)) => self.is_same_step(&left.step, &right.step),
            (Value::Tuple(left), Value::Tuple(right)) => {
                let mut pairs = left.iter().zip(right);
                left.len() == right.len()
                    && pairs.all(|(left, right)| self.is_same_value(left, right))
            }
            (
                Value::Case { index, contents },
                Value::Case {
                    index: other_index,
                    contents: other,
                },
            ) => index == other_index && self.is_same_value(contents, other),
            (
                Value::Apply { function, argument },
                Value::Apply {
                    function: other,
                    argument: other_argument,
                },
            ) => {
                self.is_same_value(function, other) && self.is_same_value(argument, other_argument)
            }
            (
                Value::Closure {
                    closure: at,
                    environment,
                },
                Value::Closure {
                    closure: other_at,
                    environment: other,
                },
            )
            | (
                Value::Match {
                    closures: at,
                    environment,
                },
                Value::Match {
                    closures: other_at,
                    environment: other,
                },
            )
            | (
                Value::Conversion { at, environment },
                Value::Conversion {
                    at: other_at,
                    environment: other,
                },
            ) => at == other_at && self.is_same_environment(environment, other),
            // What a name after `∀` stands for.
            _ if left.is_type() && right.is_type() => {
                self.is_same(&[Rc::clone(left)], &[Rc::clone(right)])
            }
            _ => false,
        }
    }
    fn is_same_step(&mut self, left: &Step, right: &Step) -> bool {
        let (values, others) = (left.values(), right.values());
        let (lazy_values, lazy_others) = (left.lazy_values(), right.lazy_values());
        let mut values = values.into_iter().zip(others);
        let mut lazy_values = lazy_values.into_iter().zip(lazy_others);
        left.is_like(right)
            && values.all(|(left, right)| self.is_same_value(left, right))
            && lazy_values.all(|(left, right)| self.is_same_lazy(left, right))
            && self.is_same(&left.types(), &right.types())
    }
    fn is_same_lazy(&mut self, left: &Lazy, right: &Lazy) -> bool {
        match (left, right) {
            (Lazy::Ready(left), Lazy::Ready(right)) => self.is_same_value(left, right),
            (Lazy::Waiting(left, environment), Lazy::Waiting(right, other)) => {
                left == right && self.is_same_environment(environment, other)
            }
            (
                Lazy::Part {
                    name,
                    value,
                    environment,
                    ..
                },
                Lazy::Part {
                    name: other_name,
                    value: other_value,
                    environment: other,
                    ..
                },
            ) => {
                name == other_name
                    && value == other_value
                    && self.is_same_environment(environment, other)
            }
            (Lazy::Named(left, _), Lazy::Named(right, _)) => left == right,
            (Lazy::Replaced(left, environment), Lazy::Replaced(right, other)) => {
                self.is_same_lazy(left, right) && self.is_same_environment(environment, other)
            }
            _ => false,
        }
    }
    /// Whether two environments give the same names the same values.
    pub(crate) fn is_same_environment(&mut self, left: &Environment, right: &Environment) -> bool {
        fn names(environment: &Environment) -> impl Iterator<Item = &Rc<Entry>> {
            environment
                .entries()
                .filter(|entry| matches!(entry.kind, EntryKind::Name(..)))
        }
        let (mut left, mut right) = (names(left), names(right));
        loop {
            let (left, right) = match (left.next(), right.next()) {
                (None, None) => return true,
                (Some(left), Some(right)) => (left, right),
                _ => return false,
            };
            if Rc::ptr_eq(left, right) {
                return true;
            }
            let (EntryKind::Name(name, value), EntryKind::Name(other, other_value)) =
                (&left.kind, &right.kind)
            else {
                return false;
            };
            let (value, other_value) = (value.borrow().clone(), other_value.borrow().clone());
            if name != other || !self.step() || !self.is_same_lazy(&value, &other_value) {
                return false;
            }
        }
    }
}
