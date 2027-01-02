//! Checks the class `Drop`, whose code runs right before a value is freed.
//!
//! Values are freed at the end of their block, newest first, or by whoever they were given to. What
//! `drop` looks at must still be there then. That includes whatever the value borrows.

use crate::classes::{Constraint, DeclarationId, Instance};
use crate::declarations::Checker;
use crate::lifetimes::Region;
use crate::ownership::Ownership;
use crate::value::{Location, NewType, Value, ValueRef};
use ast::ExprId;
use std::collections::HashSet;
use std::rc::Rc;
use syntax::Span;

impl Checker<'_> {
    pub(crate) fn is_drop(&self, class: DeclarationId) -> bool {
        class == self.standard_class_id("Drop")
    }
    /// Whether some instance of a standard class is for this `type`, whatever its arguments are.
    fn has_any_instance(&mut self, class: &str, definition: &NewType) -> bool {
        let class = self.standard_class_id(class);
        self.instances_of(class).into_iter().any(|id| {
            let instance = self.instances.get(&id).cloned();
            let opened = instance.and_then(|instance| self.open_instance(&instance));
            let Some(ty) = opened.and_then(|(_, mut arguments)| arguments.pop()) else {
                return false;
            };
            matches!(&*self.normal(&ty), Value::New { definition: found, .. }
                if found.name == definition.name)
        })
    }
    fn has_drop(&mut self, definition: &NewType) -> bool {
        self.has_any_instance("Drop", definition)
    }
    /// Requires an instance of `Drop` to be for every value of a `type`. Otherwise, generic code
    /// couldn't know whether it can take a value apart.
    pub(crate) fn check_drop(&mut self, instance: &Instance, constraint: &Constraint, span: Span) {
        let Some(ty) = constraint.arguments.last() else {
            return;
        };
        let mut names = HashSet::new();
        let ty = self.unconstrained(ty);
        let Value::New {
            definition,
            arguments,
        } = &*ty
        else {
            return self.report(Ownership::PartialDrop, span);
        };
        let covers_all = arguments.iter().all(|argument| {
            matches!(*self.force(argument), Value::Variable(variable) if names.insert(variable.name))
        });
        if !covers_all || !instance.conditions.is_empty() {
            self.report(Ownership::PartialDrop, span);
        } else if self.has_any_instance("Copy", definition) {
            self.report(Ownership::CopiedDrop, span);
        }
    }

    /// The type with `Drop` that has to be taken apart to get to a part of a value or the contents
    /// of a case.
    pub(crate) fn drop_around(&mut self, ty: &ValueRef) -> Option<ValueRef> {
        let mut opened = HashSet::new();
        let mut ty = self.unconstrained(ty);
        while let Value::New {
            definition,
            arguments,
        } = &*ty
        {
            if self.has_drop(definition) {
                return Some(ty);
            }
            if !opened.insert(definition.name) {
                break;
            }
            let contents = self.contents(definition, arguments).ok()?;
            ty = self.unconstrained(&contents);
        }
        None
    }
    /// Remembers a pattern that takes a value apart, to look at its type once that is known.
    pub(crate) fn note_taken_apart(&mut self, pattern: ExprId, ty: &ValueRef, is_new: bool) {
        let taken = (Rc::clone(ty), is_new, self.span(pattern));
        self.context.taken_apart.push(taken);
    }
    pub(crate) fn check_taken_apart(&mut self) {
        for (ty, is_new, span) in std::mem::take(&mut self.context.taken_apart) {
            let found = if is_new {
                // Only this `type` is unwrapped, and not the ones inside it.
                let ty = self.unconstrained(&ty);
                matches!(&*ty, Value::New { definition, .. } if self.has_drop(definition))
                    .then_some(ty)
            } else {
                self.drop_around(&ty)
            };
            if let Some(found) = found {
                self.report_taken_apart(&found, span);
            }
        }
    }
    pub(crate) fn report_taken_apart(&mut self, ty: &ValueRef, span: Span) {
        let ty = self.show(ty);
        self.report(Ownership::TakenApart { ty }, span);
    }

    /// The lifetimes that matter when a value is freed, since some `drop` can look at what it borrows.
    /// Functions and actions don't say so in their types.
    pub(crate) fn freed_regions(&mut self, ty: &ValueRef) -> Vec<Region> {
        let class = self.standard_class_id("Drop");
        let mut found = Vec::new();
        if !self.instances_of(class).is_empty() {
            self.add_freed(ty, &mut HashSet::new(), &mut found);
        }
        found
    }
    fn add_freed(
        &mut self,
        ty: &ValueRef,
        opened: &mut HashSet<Location>,
        found: &mut Vec<Region>,
    ) {
        let ty = self.unconstrained(ty);
        if !self.step() {
            return;
        }
        match &*ty {
            Value::New {
                definition,
                arguments,
            } => {
                if self.has_drop(definition) {
                    found.extend(self.regions(&ty));
                } else if opened.insert(definition.name)
                    && let Ok(contents) = self.contents(definition, arguments)
                {
                    crate::grow(|| self.add_freed(&contents, opened, found));
                    opened.remove(&definition.name);
                }
            }
            Value::Product(parts) | Value::Sum(parts) => {
                for part in parts {
                    crate::grow(|| self.add_freed(&part.ty, opened, found));
                }
            }
            _ => {}
        }
    }
}
