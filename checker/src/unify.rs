//! Compares types and works out the missing ones.

use crate::declarations::Checker;
use crate::value::{Location, Part, Value, ValueRef};
use std::rc::Rc;
use syntax::Span;

impl Checker<'_> {
    /// A type to be worked out. If nothing decides it, the span is where to state it.
    pub(crate) fn open_type(&mut self, span: Span) -> ValueRef {
        let index = self.metas.len();
        self.metas.push(None);
        self.context.open.push((index, span));
        Rc::new(Value::Meta(index))
    }
    /// The type of a number, to be worked out.
    pub(crate) fn number_type(&mut self, span: Span) -> ValueRef {
        self.numeric.insert(self.metas.len());
        self.open_type(span)
    }
    /// Follows a type that was worked out to what it stands for.
    pub(crate) fn force(&self, value: &ValueRef) -> ValueRef {
        let mut value = value;
        while let Value::Meta(index) = **value
            && let Some(solution) = &self.metas[index]
        {
            value = solution;
        }
        Rc::clone(value)
    }
    pub(crate) fn solve(&mut self, meta: usize, solution: ValueRef) {
        self.metas[meta] = Some(solution);
    }
    /// Makes two types equal by working out what is missing. Returns false if they can't be.
    pub(crate) fn unify(&mut self, left: &ValueRef, right: &ValueRef) -> bool {
        crate::grow(|| self.unify_inner(left, right))
    }
    fn unify_inner(&mut self, left: &ValueRef, right: &ValueRef) -> bool {
        let (left, right) = (self.force(left), self.force(right));
        if Rc::ptr_eq(&left, &right) || !self.step() {
            return true;
        }
        match (&*left, &*right) {
            (Value::Later, _) | (_, Value::Later) => {
                self.saw_later = true;
                true
            }
            (Value::Unknown, _) | (_, Value::Unknown) | (Value::Nat, Value::Nat) => true,
            (Value::Meta(left), Value::Meta(right)) if left == right => true,
            (Value::Meta(meta), _) => self.solve_checked(*meta, &right),
            (_, Value::Meta(meta)) => self.solve_checked(*meta, &left),
            (Value::Universe(left), Value::Universe(right)) => left == right,
            (
                Value::Integer { signed, width },
                Value::Integer {
                    signed: other_signed,
                    width: other_width,
                },
            ) => signed == other_signed && self.unify(width, other_width),
            (Value::Io(left), Value::Io(right)) => self.unify(left, right),
            (
                Value::Function { parameter, result },
                Value::Function {
                    parameter: other_parameter,
                    result: other_result,
                },
            ) => self.unify(parameter, other_parameter) && self.unify(result, other_result),
            (Value::Product(left), Value::Product(right))
            | (Value::Sum(left), Value::Sum(right)) => self.unify_parts(left, right),
            (
                Value::New {
                    definition,
                    arguments,
                },
                Value::New {
                    definition: other,
                    arguments: other_arguments,
                },
            ) => {
                if definition.name != other.name {
                    return false;
                }
                // A local type can depend on the values around it, which aren't compared.
                self.saw_later |= !definition.environment.is(&other.environment);
                arguments.len() == other_arguments.len()
                    && arguments
                        .iter()
                        .zip(other_arguments)
                        .all(|(left, right)| self.unify(left, right))
            }
            (Value::Builtin(left), Value::Builtin(right)) => left == right,
            (Value::Variable(left), Value::Variable(right)) => left == right,
            (
                Value::Apply { function, argument },
                Value::Apply {
                    function: other,
                    argument: other_argument,
                },
            ) => self.unify(function, other) && self.unify(argument, other_argument),
            (Value::Number(left), Value::Number(right)) => left == right,
            (Value::Tuple(left), Value::Tuple(right)) => {
                left.len() == right.len()
                    && left
                        .iter()
                        .zip(right)
                        .all(|(left, right)| self.unify(left, right))
            }
            (
                Value::Case { index, contents },
                Value::Case {
                    index: other_index,
                    contents: other,
                },
            ) => index == other_index && self.unify(contents, other),
            // Whether two functions always give the same result can't be decided here.
            (
                Value::Closure { .. }
                | Value::Match { .. }
                | Value::Constructor(_)
                | Value::Conversion(_)
                | Value::Operator { .. },
                _,
            )
            | (
                _,
                Value::Closure { .. }
                | Value::Match { .. }
                | Value::Constructor(_)
                | Value::Conversion(_)
                | Value::Operator { .. },
            ) => {
                self.saw_later = true;
                true
            }
            _ => false,
        }
    }
    fn unify_parts(&mut self, left: &[Part], right: &[Part]) -> bool {
        left.len() == right.len()
            && left
                .iter()
                .zip(right)
                .all(|(left, right)| left.name == right.name && self.unify(&left.ty, &right.ty))
    }
    /// Uses a value for an open type, unless it would contain itself.
    fn solve_checked(&mut self, meta: usize, solution: &ValueRef) -> bool {
        let contains_itself = self.any(
            solution,
            &|value| matches!(value, Value::Meta(index) if *index == meta),
        );
        if contains_itself {
            return false;
        }
        if self.numeric.contains(&meta) {
            match **solution {
                Value::Nat | Value::Integer { .. } => {}
                Value::Meta(other) => {
                    self.numeric.insert(other);
                }
                _ => return false,
            }
        }
        self.solve(meta, Rc::clone(solution));
        true
    }
    /// Whether a type depends on the value of any of these names.
    pub(crate) fn mentions(&mut self, value: &ValueRef, names: &[Location]) -> bool {
        !names.is_empty()
            && self.any(
                value,
                &|value| matches!(value, Value::Variable(name) if names.contains(name)),
            )
    }
    /// Whether any part of a type passes the test.
    pub(crate) fn any(&mut self, value: &ValueRef, test: &dyn Fn(&Value) -> bool) -> bool {
        let mut pending = vec![self.force(value)];
        while let Some(value) = pending.pop() {
            if test(&value) {
                return true;
            }
            if !self.step() {
                return false;
            }
            match &*value {
                Value::Integer { width: inner, .. }
                | Value::Io(inner)
                | Value::Case {
                    contents: inner, ..
                } => {
                    pending.push(self.force(inner));
                }
                Value::Function {
                    parameter: first,
                    result: second,
                }
                | Value::Apply {
                    function: first,
                    argument: second,
                } => {
                    pending.push(self.force(first));
                    pending.push(self.force(second));
                }
                Value::Product(parts) | Value::Sum(parts) => {
                    pending.extend(parts.iter().map(|part| self.force(&part.ty)));
                }
                Value::New { arguments, .. } | Value::Tuple(arguments) => {
                    pending.extend(arguments.iter().map(|argument| self.force(argument)));
                }
                _ => {}
            }
        }
        false
    }
}
