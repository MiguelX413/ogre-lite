//! Decides whether a type has an instance of a class.

use crate::classes::{Constraint, DeclarationId, Instance};
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::value::{Environment, Lazy, Value, ValueRef};
use std::rc::Rc;
use syntax::Span;

/// Instances can need others, but not more deeply than this.
const MAX_DEPTH: usize = 100;

/// Whether a type has an instance, from the clearest answer to the least clear one.
#[derive(Copy, Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Answer {
    Yes,
    No,
    /// Something isn't decided, or an error leaves it unclear.
    Open,
    /// This depends on something that isn't supported yet.
    Later,
    TooDeep,
}

impl Checker<'_> {
    /// Whether two lists of values are equal, without deciding anything that is still open.
    pub(crate) fn is_same(&mut self, left: &[ValueRef], right: &[ValueRef]) -> bool {
        self.compare(left, right, self.metas.len()) == Answer::Yes
    }
    /// Compares values, and decides only the open types made since `first`.
    fn compare(&mut self, left: &[ValueRef], right: &[ValueRef], first: usize) -> Answer {
        if left.len() != right.len() {
            return Answer::No;
        }
        let frozen = self.frozen.replace(first);
        let (saw_open, saw_later) = (self.saw_open, self.saw_later);
        self.saw_open = false;
        self.saw_later = false;
        let same = left
            .iter()
            .zip(right)
            .all(|(left, right)| self.unify(left, right));
        let answer = match (same, self.saw_later, self.saw_open) {
            (false, _, false) => Answer::No,
            (false, _, true) => Answer::Open,
            (true, true, _) => Answer::Later,
            (true, false, _) => Answer::Yes,
        };
        self.frozen = frozen;
        self.saw_open = saw_open;
        self.saw_later = saw_later;
        answer
    }
    /// The arguments that an instance gives its class, with an open type for each name.
    pub(crate) fn open_instance(
        &mut self,
        instance: &Instance,
    ) -> Option<(Environment, Vec<ValueRef>)> {
        let mut environment = Environment::default();
        for (name, _) in &instance.names {
            let choice = Lazy::Ready(self.unlisted_type());
            environment = environment.with(*name, choice);
        }
        let constraint = self
            .constraint(instance.callee, instance.subject, &environment)
            .ok()??;
        Some((environment, constraint.arguments))
    }
    /// Whether an instance and an earlier one could both be for the same type.
    pub(crate) fn overlaps(&mut self, id: DeclarationId, instance: &Instance) -> bool {
        if let Some((_, arguments)) = self.open_instance(instance)
            && self.is_automatic(&Constraint {
                class: instance.class,
                arguments,
            })
        {
            return true;
        }
        for other in self.instances_of(instance.class) {
            if other == id {
                return false;
            }
            let Some(other) = self.instances.get(&other).cloned() else {
                continue;
            };
            let first = self.metas.len();
            if let Some((_, left)) = self.open_instance(&other)
                && let Some((_, right)) = self.open_instance(instance)
                && self.compare(&left, &right, first) == Answer::Yes
            {
                return true;
            }
        }
        false
    }
    pub(crate) fn has_instance(&mut self, constraint: &Constraint) -> Answer {
        self.find_instance(constraint, 0)
    }
    fn find_instance(&mut self, constraint: &Constraint, depth: usize) -> Answer {
        if depth > MAX_DEPTH {
            return Answer::TooDeep;
        }
        if !self.step() {
            return Answer::Open;
        }
        crate::grow(|| self.find_instance_inner(constraint, depth))
    }
    fn find_instance_inner(&mut self, constraint: &Constraint, depth: usize) -> Answer {
        let mut answer = Answer::No;
        let assumptions = Rc::clone(&self.context.assumptions);
        for known in assumptions.iter() {
            if known.class == constraint.class {
                let first = self.metas.len();
                match self.compare(&known.arguments, &constraint.arguments, first) {
                    Answer::Yes => return Answer::Yes,
                    unclear => answer = answer.max(unclear),
                }
            }
        }
        for id in self.instances_of(constraint.class) {
            let Some(instance) = self.instances.get(&id).cloned() else {
                continue;
            };
            let first = self.metas.len();
            let Some((environment, arguments)) = self.open_instance(&instance) else {
                answer = answer.max(Answer::Open);
                continue;
            };
            match self.compare(&arguments, &constraint.arguments, first) {
                Answer::Yes => {
                    return self.conditions_hold(&instance, &environment, depth);
                }
                unclear => answer = answer.max(unclear),
            }
        }
        if self.is_automatic(constraint) {
            return match self.all_parts_have(constraint, depth) {
                Answer::Yes => Answer::Yes,
                unclear => answer.max(unclear),
            };
        }
        if answer == Answer::No && self.has_unclear_instances {
            answer = Answer::Later;
        }
        answer
    }
    /// The instance of a type that someone wrote, and what its names stand for.
    pub(crate) fn instance_for(
        &mut self,
        constraint: &Constraint,
    ) -> Option<(DeclarationId, Environment)> {
        for id in self.instances_of(constraint.class) {
            let first = self.metas.len();
            if let Some(instance) = self.instances.get(&id).cloned()
                && let Some((environment, arguments)) = self.open_instance(&instance)
                && self.compare(&arguments, &constraint.arguments, first) == Answer::Yes
            {
                return Some((id, environment));
            }
        }
        None
    }
    /// Whether every part of a product or sum has a class, whatever the earlier parts are.
    fn all_parts_have(&mut self, constraint: &Constraint, depth: usize) -> Answer {
        let ty = constraint.arguments.last().map(|ty| self.force(ty));
        let Some(Value::Product(parts) | Value::Sum(parts)) = ty.as_deref() else {
            return Answer::No;
        };
        let mut answer = Answer::Yes;
        for part in parts {
            // A constrained type has the instances of the type under it.
            let needed = Constraint {
                class: constraint.class,
                arguments: vec![self.unconstrained(&part.ty)],
            };
            match self.find_instance(&needed, depth + 1) {
                Answer::Yes => {}
                // One missing instance is enough.
                Answer::No => return Answer::No,
                unclear => answer = answer.max(unclear),
            }
        }
        answer
    }
    /// Whether the types that an instance was chosen for meet its conditions.
    fn conditions_hold(
        &mut self,
        instance: &Instance,
        environment: &Environment,
        depth: usize,
    ) -> Answer {
        let mut answer = Answer::Yes;
        for (name, kind) in &instance.names {
            let choice = environment
                .find(*name)
                .map(|choice| choice.borrow().clone());
            if let Some(Lazy::Ready(choice)) = choice {
                // It can depend on the names before it.
                let Ok(kind) = self.replace(kind, environment) else {
                    return Answer::TooDeep;
                };
                match self.can_choose(&kind, &choice) {
                    Answer::No => return Answer::No,
                    unclear => answer = answer.max(unclear),
                }
            }
        }
        for condition in &instance.conditions {
            let Ok(Some(constraints)) = self.constraints(*condition, environment) else {
                return Answer::Later;
            };
            for constraint in constraints {
                match self.find_instance(&constraint, depth + 1) {
                    Answer::Yes => {}
                    // One missing instance is enough.
                    Answer::No => return Answer::No,
                    unclear => answer = answer.max(unclear),
                }
            }
        }
        answer
    }
    /// Reports a type that doesn't have the class that it needs.
    pub(crate) fn check_has_instance(&mut self, constraint: &Constraint, span: Span) {
        match self.has_instance(constraint) {
            // An open type is reported where it should have been stated.
            Answer::Yes | Answer::Open => {}
            Answer::Later => self.note_later(span),
            Answer::TooDeep => self.report(DiagnosticKind::TooManySteps, span),
            Answer::No => {
                let mut arguments = constraint.arguments.clone();
                let ty = arguments.pop().map(|ty| self.show(&ty));
                let class = Rc::new(Value::Class {
                    class: constraint.class,
                    arguments,
                });
                let kind = DiagnosticKind::NoInstance {
                    ty: ty.unwrap_or_default(),
                    class: self.show(&class),
                };
                self.report(kind, span);
            }
        }
    }
}
