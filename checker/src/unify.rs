//! Compares types and works out the missing ones.

use crate::constraints::Constrained;
use crate::declarations::Checker;
use crate::lifetimes::Region;
use crate::value::{Location, Part, Value, ValueRef};
use ast::Calls;
use resolver::{Builtin, Definition};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use syntax::Span;

impl Checker<'_> {
    /// A type to be worked out. If nothing decides it, the span is where to state it.
    pub(crate) fn open_type(&mut self, span: Span) -> ValueRef {
        self.context.open.push((self.metas.len(), span));
        self.unlisted_type()
    }
    /// An open type that isn't reported if nothing decides it.
    pub(crate) fn unlisted_type(&mut self) -> ValueRef {
        let index = self.metas.len();
        self.metas.push(None);
        self.ranks.push(index);
        Rc::new(Value::Meta(index))
    }
    /// The type of a function, where how often it can be called is to be worked out.
    pub(crate) fn open_function(&mut self, parameter: ValueRef, result: ValueRef) -> ValueRef {
        self.context.open_calls.push(self.metas.len());
        Rc::new(Value::Function {
            is_unsafe: false,
            calls: self.unlisted_type(),
            parameter,
            result,
        })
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
    /// Follows a type to what it stands for, and calls type functions that weren't known
    /// when they were first called.
    pub(crate) fn normal(&mut self, value: &ValueRef) -> ValueRef {
        let value = self.force(value);
        let Value::Apply { function, argument } = &*value else {
            return value;
        };
        let known = self.normal(function);
        if matches!(
            *known,
            Value::Variable(_) | Value::Apply { .. } | Value::Meta(_)
        ) {
            return value;
        }
        // Too many steps are reported at the end.
        self.apply(&known, argument)
            .unwrap_or_else(|_| Rc::new(Value::Unknown))
    }
    /// Uses a value for an open type that nothing has decided. Returns false if it can't be.
    pub(crate) fn decide(&mut self, meta: usize, solution: &ValueRef) -> bool {
        self.solve_checked(meta, solution)
    }
    pub(crate) fn solve(&mut self, meta: usize, solution: ValueRef) {
        self.metas[meta] = Some(solution);
    }
    /// Makes two types equal by working out what is missing. Returns false if they can't be.
    pub(crate) fn unify(&mut self, left: &ValueRef, right: &ValueRef) -> bool {
        crate::grow(|| self.unify_inner(left, right))
    }
    /// Like `unify`, but a function that can be called many times also fits where one that
    /// can be called once is expected, and any function fits where an unsafe one is.
    pub(crate) fn fits(&mut self, expected: &ValueRef, found: &ValueRef) -> bool {
        crate::grow(|| self.fits_inner(expected, found))
    }
    fn fits_inner(&mut self, expected: &ValueRef, found: &ValueRef) -> bool {
        let (expected, found) = (self.normal(expected), self.normal(found));
        if Rc::ptr_eq(&expected, &found) || !self.step() {
            return true;
        }
        let found = if expected.parameter().is_some() {
            self.for_call(&found)
        } else {
            found
        };
        let (Some((calls, parameter)), Some((found_calls, found_parameter))) =
            (expected.parameter(), found.parameter())
        else {
            return self.unify(&expected, &found);
        };
        (expected.is_unsafe() || !found.is_unsafe())
            && (matches!(*self.force(calls), Value::Calls(Calls::Once))
                || self.unify(calls, found_calls))
            && self.fits(found_parameter, parameter)
            && self
                .results_of(&expected, &found)
                .is_some_and(|(expected, found)| self.fits(&expected, &found))
    }
    fn unify_inner(&mut self, left: &ValueRef, right: &ValueRef) -> bool {
        let (left, right) = (self.normal(left), self.normal(right));
        if Rc::ptr_eq(&left, &right) || !self.step() {
            return true;
        }
        if left.parameter().is_some() && right.parameter().is_some() {
            return self.unify_functions(&left, &right);
        }
        if let (Some(left), Some(right)) = (self.region(&left), self.region(&right)) {
            self.meet(left, right);
            return true;
        }
        match (&*left, &*right) {
            (Value::Later, _) | (_, Value::Later) => {
                self.saw_later = true;
                true
            }
            (Value::Unknown, _) | (_, Value::Unknown) | (Value::Int, Value::Int) => true,
            (Value::Meta(left), Value::Meta(right)) if left == right => true,
            (Value::Meta(meta), _) => self.solve_checked(*meta, &right),
            (_, Value::Meta(meta)) => self.solve_checked(*meta, &left),
            (Value::Stuck(_), _) | (_, Value::Stuck(_)) => self.unify_stuck(&left, &right),
            (Value::Universe(left), Value::Universe(right)) => left == right,
            (
                Value::Integer { signed, width },
                Value::Integer {
                    signed: other_signed,
                    width: other_width,
                },
            ) => signed == other_signed && self.unify(width, other_width),
            (Value::Io(left), Value::Io(right)) | (Value::Ref(left), Value::Ref(right)) => {
                self.unify(left, right)
            }
            (
                Value::Borrow { lifetime, inner },
                Value::Borrow {
                    lifetime: other,
                    inner: other_inner,
                },
            ) => self.unify(lifetime, other) && self.unify(inner, other_inner),
            (Value::Product(left), Value::Product(right)) => self.unify_products(left, right),
            (Value::Sum(left), Value::Sum(right)) => self.unify_parts(left, right),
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
                self.unify_all(arguments, other_arguments)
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
            (Value::Apply { function, argument }, _) => self.unify_call(function, argument, &right),
            (_, Value::Apply { function, argument }) => self.unify_call(function, argument, &left),
            (Value::ForAll(left), Value::ForAll(right)) => self.unify_for_all(left, right),
            (Value::Where(first), Value::Where(second)) => {
                self.unify(&first.base, &second.base) && self.have_same_conditions(&left, &right)
            }
            (Value::Calls(left), Value::Calls(right)) => left == right,
            (Value::Number(left), Value::Number(right)) => left == right,
            (Value::Tuple(left), Value::Tuple(right)) => self.unify_all(left, right),
            (
                Value::Case { index, contents },
                Value::Case {
                    index: other_index,
                    contents: other,
                },
            ) => index == other_index && self.unify(contents, other),
            (
                Value::Class { class, arguments },
                Value::Class {
                    class: other,
                    arguments: other_arguments,
                },
            ) => class == other && self.unify_all(arguments, other_arguments),
            // Whether two functions always give the same result can't be decided here.
            _ if left.is_function() || right.is_function() => {
                self.saw_later = true;
                true
            }
            _ => false,
        }
    }
    fn unify_functions(&mut self, left: &ValueRef, right: &ValueRef) -> bool {
        // Each of them works for any lifetime of its argument, so one gets those of the other.
        let right = self.for_call(right);
        let (Some((calls, parameter)), Some((other_calls, other))) =
            (left.parameter(), right.parameter())
        else {
            return true;
        };
        left.is_unsafe() == right.is_unsafe()
            && self.unify(calls, other_calls)
            && self.unify(parameter, other)
            && self
                .results_of(left, &right)
                .is_some_and(|(left, right)| self.unify(&left, &right))
    }
    /// Makes `M(A)` equal to a type such as `Option(U8)`, where `M` can only be `Option`.
    fn unify_call(&mut self, function: &ValueRef, argument: &ValueRef, other: &Value) -> bool {
        let (maker, last) = match other {
            Value::New {
                definition,
                arguments,
            } => {
                let Some((last, rest)) = arguments.split_last() else {
                    return false;
                };
                let maker = Value::New {
                    definition: Rc::clone(definition),
                    arguments: rest.to_vec(),
                };
                (maker, last)
            }
            Value::Io(result) => (Value::Builtin(Builtin::Io), result),
            Value::Borrow { lifetime, inner } => (Value::Ref(Rc::clone(lifetime)), inner),
            Value::Integer { signed, width } => {
                let builtin = if *signed {
                    Builtin::Signed
                } else {
                    Builtin::Unsigned
                };
                (Value::Builtin(builtin), width)
            }
            _ => return false,
        };
        self.unify(function, &Rc::new(maker)) && self.unify(argument, last)
    }
    fn unify_all(&mut self, left: &[ValueRef], right: &[ValueRef]) -> bool {
        left.len() == right.len()
            && left
                .iter()
                .zip(right)
                .all(|(left, right)| self.unify(left, right))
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
        if self.frozen.is_some_and(|first| meta < first) {
            self.saw_open = true;
            return false;
        }
        let rank = self.ranks[meta];
        let inner = RefCell::new(Vec::new());
        let is_wrong = self.any(solution, &|value| match value {
            Value::Meta(index) => {
                inner.borrow_mut().push(*index);
                *index == meta
            }
            // The name isn't in scope everywhere that the type is used.
            Value::Variable(variable) => variable.birth > rank,
            _ => false,
        });
        if is_wrong {
            return false;
        }
        if self.numeric.contains(&meta) {
            match **solution {
                Value::Meta(other) => {
                    self.numeric.insert(other);
                }
                _ if solution.has_numbers() => {}
                _ => return false,
            }
        }
        for index in inner.into_inner() {
            self.ranks[index] = self.ranks[index].min(rank);
        }
        let solution = self.without_fixed(solution);
        self.solve(meta, solution);
        true
    }
    /// Whether a type depends on the value of any of these names.
    pub(crate) fn mentions(&mut self, value: &ValueRef, names: &[Location]) -> bool {
        !names.is_empty()
            && self.any(
                value,
                &|value| matches!(value, Value::Variable(variable) if names.contains(&variable.name)),
            )
    }
    /// Whether a type depends on any of these names, given where it was written.
    pub(crate) fn depends_on(&mut self, at: Location, ty: &ValueRef, names: &[Location]) -> bool {
        self.mentions(ty, names)
            || self.any(ty, &|value| {
                value.is_later() || matches!(value, Value::Where(_))
            }) && self.refers_to(at, names)
    }
    /// Whether an expression uses any of these names.
    fn refers_to(&self, at: Location, names: &[Location]) -> bool {
        let ast = self.sources[at.file].ast;
        ast.within(at.id).any(|(id, _)| {
            matches!(self.definition(at.sibling(id)), Some(Definition::Local(name))
                if names.contains(&at.sibling(name)))
        })
    }
    /// Whether a type depends on an argument whose value isn't known.
    pub(crate) fn depends_on_argument(&mut self, ty: &ValueRef) -> bool {
        let bound = RefCell::new(HashSet::new());
        self.any(ty, &|value| match value {
            // A type comes before its parts, so its names are known by the time they are used.
            Value::ForAll(for_all) => {
                bound.borrow_mut().insert(for_all.name);
                false
            }
            Value::Dependent(dependent) => {
                bound.borrow_mut().extend(dependent.names.iter().copied());
                false
            }
            Value::Product(parts) => {
                let names = parts.iter().filter_map(|part| part.origin);
                bound.borrow_mut().extend(names);
                false
            }
            Value::Variable(variable) => !bound.borrow().contains(&variable.name),
            _ => false,
        })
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
                Value::Borrow { lifetime, inner } => {
                    // Nothing has to decide how long something lasts.
                    if !matches!(self.region(lifetime), Some(Region::Open(_))) {
                        pending.push(self.force(lifetime));
                    }
                    pending.push(self.force(inner));
                }
                Value::Integer { width: inner, .. }
                | Value::Io(inner)
                | Value::Ref(inner)
                | Value::Where(Constrained { base: inner, .. })
                | Value::Case {
                    contents: inner, ..
                } => {
                    pending.push(self.force(inner));
                }
                Value::Function {
                    parameter: first,
                    result: second,
                    ..
                }
                | Value::Apply {
                    function: first,
                    argument: second,
                } => {
                    pending.push(self.force(first));
                    pending.push(self.force(second));
                }
                Value::Dependent(dependent) => {
                    pending.push(self.force(&dependent.parameter));
                    pending.push(self.force(&dependent.shown));
                }
                Value::Stuck(stuck) => {
                    let values = stuck.step.values().into_iter();
                    pending.extend(values.map(|value| self.force(value)));
                }
                Value::ForAll(for_all) => {
                    for constraint in &for_all.constraints {
                        let arguments = constraint.arguments.iter();
                        pending.extend(arguments.map(|argument| self.force(argument)));
                    }
                    pending.push(self.force(&for_all.kind));
                    pending.push(self.force(&for_all.shown));
                }
                Value::Product(parts) | Value::Sum(parts) => {
                    pending.extend(parts.iter().map(|part| self.force(&part.ty)));
                }
                Value::New { arguments, .. }
                | Value::Class { arguments, .. }
                | Value::Tuple(arguments) => {
                    pending.extend(arguments.iter().map(|argument| self.force(argument)));
                }
                _ => {}
            }
        }
        false
    }
}
