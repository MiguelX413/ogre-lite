//! Products whose later parts depend on earlier ones, such as `(n: Nat) × U(n)`.
//!
//! The compiler has to know how a value is laid out, so the `n` of each such value must be known
//! when compiling. Parts that only use earlier ones in a condition have no such limit.

use crate::constraints::part_of;
use crate::declarations::Checker;
use crate::numbers::ObligationKind;
use crate::value::{Environment, Lazy, Location, Part, Value, ValueRef};
use ast::ExprId;
use std::collections::HashSet;
use std::rc::Rc;
use syntax::Span;

/// The type of a part before it is computed, to compute it for certain earlier parts.
#[derive(Debug)]
pub(crate) struct PartBody {
    pub(crate) at: Location,
    /// The names of earlier parts, with their positions.
    pub(crate) names: Vec<(usize, Location)>,
    pub(crate) environment: Environment,
}

impl Checker<'_> {
    /// The type of a part in a certain value, of which only the earlier parts matter.
    pub(crate) fn part_type(&mut self, parts: &[Part], index: usize, value: &ValueRef) -> ValueRef {
        let part = &parts[index];
        let Some(body) = &part.body else {
            return Rc::clone(&part.ty);
        };
        let value = self.force(value);
        let mut environment = body.environment.clone();
        for (index, name) in &body.names {
            environment = environment.with(*name, Lazy::Ready(part_of(&value, *index)));
        }
        // Too many steps are reported at the end.
        self.evaluate(body.at, &environment)
            .unwrap_or_else(|_| Rc::new(Value::Unknown))
    }
    pub(crate) fn unify_products(&mut self, left: &[Part], right: &[Part]) -> bool {
        if left.len() != right.len() {
            return false;
        }
        // Both have the same parts, whatever those are.
        let mut values = Vec::new();
        for (index, (part, other)) in left.iter().zip(right).enumerate() {
            if part.name != other.name {
                return false;
            }
            let earlier = Rc::new(Value::Tuple(values.clone()));
            let ty = self.part_type(left, index, &earlier);
            let other_type = self.part_type(right, index, &earlier);
            if !self.unify(&ty, &other_type) {
                return false;
            }
            values.push(match part.origin.or(other.origin) {
                Some(name) => self.fixed(name),
                None => Rc::new(Value::Later),
            });
        }
        true
    }

    /// Requires the layout of an expression's value to be known when compiling.
    pub(crate) fn require_layout(&mut self, ty: &ValueRef, id: ExprId) {
        let value = Lazy::Waiting(self.at(id), self.context.environment.clone());
        self.require_layout_of(ty, self.span(self.without_parentheses(id)), value);
    }
    pub(crate) fn require_layout_of(&mut self, ty: &ValueRef, span: Span, value: Lazy) {
        // Most values are numbers, which can't depend on themselves.
        if !self.force(ty).has_numbers() {
            self.require(ty, span, ObligationKind::Layout(value));
        }
    }
    /// Requires the layout of something that only exists at run time not to depend on it.
    pub(crate) fn require_fixed_layout(&mut self, ty: &ValueRef, at: Location, span: Span) {
        self.note_run_time(at);
        self.require_layout_of(ty, span, crate::evaluate::variable(at));
    }
    pub(crate) fn check_layout(&mut self, ty: &ValueRef, span: Span, value: &Lazy) {
        if self.has_failed() || !self.has_open_layout(ty) {
            return;
        }
        let value = self.attempt(|checker| checker.compute_lazy(value));
        let value = value.unwrap_or_else(|| Rc::new(Value::Later));
        for needed in self.needed_for_layout(ty, &value) {
            if self.any(&needed, &|value| matches!(value, Value::Later)) {
                self.note_later(span);
            }
            if !self.has_failed() {
                self.check_known(&needed, span);
            }
        }
    }
    /// The layout of an argument is known wherever a function is called, so what decides it can
    /// be used in types.
    pub(crate) fn allow_layout(&mut self, pattern: ExprId, ty: &ValueRef) {
        if !self.has_open_layout(ty) {
            return;
        }
        let pattern = self.at(pattern);
        let value = self.pattern_value(pattern);
        let ast = self.sources[pattern.file].ast;
        for needed in self.needed_for_layout(ty, &value) {
            let names = self.names_in(&needed);
            for (id, _) in ast.within(pattern.id) {
                if names.contains(&pattern.sibling(id)) {
                    self.run_time.remove(&pattern.sibling(id));
                }
            }
        }
    }
    /// Whether values of a type can have different layouts.
    pub(crate) fn has_open_layout(&mut self, ty: &ValueRef) -> bool {
        let mut opened = HashSet::new();
        let mut pending = vec![Rc::clone(ty)];
        while let Some(ty) = pending.pop() {
            if !self.step() {
                return false;
            }
            match &*self.normal(&ty) {
                Value::Product(parts) => {
                    for part in parts {
                        if let Some(body) = &part.body {
                            let used = self.names_in(&part.ty);
                            if body.names.iter().any(|(_, name)| used.contains(name)) {
                                return true;
                            }
                        }
                        pending.push(Rc::clone(&part.ty));
                    }
                }
                Value::Sum(parts) => pending.extend(parts.iter().map(|part| Rc::clone(&part.ty))),
                Value::Where(constrained) => pending.push(Rc::clone(&constrained.base)),
                Value::New {
                    definition,
                    arguments,
                } => {
                    pending.extend(arguments.iter().cloned());
                    if opened.insert(definition.name) {
                        pending.extend(self.contents(definition, arguments));
                    }
                }
                _ => {}
            }
        }
        false
    }
    /// The types and values that must be known for the layout of a value to be.
    fn needed_for_layout(&mut self, ty: &ValueRef, value: &ValueRef) -> Vec<ValueRef> {
        let mut found = Vec::new();
        let mut pending = vec![(Rc::clone(ty), Rc::clone(value))];
        while let Some((ty, value)) = pending.pop() {
            if !self.step() {
                break;
            }
            let value = self.without_promise(&value);
            match &*self.normal(&ty) {
                Value::Product(parts) => {
                    for (index, part) in parts.iter().enumerate() {
                        let ty = self.part_type(parts, index, &value);
                        if part.body.is_some() {
                            found.push(Rc::clone(&ty));
                        }
                        if self.has_open_layout(&ty) {
                            pending.push((ty, part_of(&value, index)));
                        }
                    }
                }
                Value::Sum(parts) => match &*value {
                    Value::Case { index, contents } => {
                        if let Some(part) = parts.get(*index) {
                            pending.push((Rc::clone(&part.ty), Rc::clone(contents)));
                        }
                    }
                    _ if self.has_open_layout(&ty) => found.push(value),
                    _ => {}
                },
                Value::Where(constrained) => pending.push((Rc::clone(&constrained.base), value)),
                Value::New {
                    definition,
                    arguments,
                } => {
                    if let Ok(contents) = self.contents(definition, arguments) {
                        pending.push((contents, value));
                    }
                }
                _ => {}
            }
        }
        found
    }
}
