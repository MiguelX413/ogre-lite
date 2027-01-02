//! Checks what only the compiler runs: proofs, claims, conditions and types.
//!
//! Code that runs forever never gets to what comes after it, so nobody can rely on a wrong result.
//! What only the compiler runs isn't there to stop anything, so all of it must be sure to end.

use crate::classes::{Constraint, DeclarationId};
use crate::declarations::{Checker, MAIN};
use crate::defaults::PartDefault;
use crate::diagnostics::DiagnosticKind;
use crate::endings::Routine;
use crate::value::{Location, Value, ValueRef};
use ast::{Declaration, ExprId, ExprKind};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

/// Why only the compiler runs something.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum Role {
    /// A proof, or the condition of a `claim` or `trust`.
    Proof,
    /// A value that conditions can use, which matters if it has functions in it.
    Mentioned,
    /// What comes after `where`. Whoever uses the type checks what it is used with.
    Condition,
    Type,
    /// The instances that something generic gets, which matter if its type has conditions.
    Instances,
}

/// An expression that only the compiler runs.
#[derive(Clone, Debug)]
pub(crate) struct Erased {
    declaration: Option<DeclarationId>,
    at: Location,
    role: Role,
    ty: ValueRef,
}

impl Checker<'_> {
    pub(crate) fn note_erased(&mut self, id: ExprId, role: Role, ty: &ValueRef) {
        if let Role::Proof | Role::Condition | Role::Type = role {
            self.erased_places.insert(self.at(id));
        }
        self.erased.push(Erased {
            declaration: self.context.declaration,
            at: self.at(id),
            role,
            ty: Rc::clone(ty),
        });
    }
    /// Remembers an expression whose type makes it a proof or a type.
    pub(crate) fn note_by_type(&mut self, id: ExprId, ty: &ValueRef) {
        if self.is_proof(ty) {
            self.note_erased(id, Role::Proof, ty);
        } else if self.is_type_level(ty) {
            self.note_erased(id, Role::Type, ty);
        }
    }

    /// Reports what might not end in the main file, where only the compiler runs it.
    pub(crate) fn check_erased(&mut self) {
        // The conditions of a class matter to each of its instances.
        let mut classes: Vec<_> = self.instances.values().map(|known| known.class).collect();
        classes.sort_by_key(|class| (class.file, class.index));
        classes.dedup();
        for class in classes {
            self.check_body(class.file, class.index);
        }
        let erased = std::mem::take(&mut self.erased);
        let routines = self.main_routines();
        let mut reported = HashSet::new();
        let mut roots = HashSet::new();
        for found in self.outermost(&erased, |at| at.file == MAIN) {
            let mut declaration = found.declaration.iter();
            let is_circular = declaration.any(|id| self.circular.contains(id));
            if is_circular || self.failed.contains(&found.declaration) {
                continue;
            }
            let routine = routines.get(&found.at.id).copied();
            if let Some((at, problem)) = self.find_problem(&found, routine, None) {
                roots.insert(found.at);
                if reported.insert(at) {
                    self.report(problem, self.span(at.id));
                }
            }
        }
        for (id, declaration) in self.main_declarations() {
            if let Declaration::Instance(binding) = declaration
                && !self.failed.contains(&Some(id))
            {
                self.check_instance_endings(id, binding.pattern, &erased, &roots);
            }
        }
    }
    /// Reports what might not end in a class for the operations of an instance. Problems that
    /// were already reported in the class are left out.
    fn check_instance_endings(
        &mut self,
        id: DeclarationId,
        head: ExprId,
        erased: &[Erased],
        reported: &HashSet<Location>,
    ) {
        let (Some(instance), Some(constraint)) =
            (self.instances.get(&id).cloned(), self.own_constraint(id))
        else {
            return;
        };
        let Some(class) = self.classes.get(&instance.class).cloned() else {
            return;
        };
        let used = self.defaults_in(id);
        let all = self.defaults(instance.class);
        let found = self.outermost(erased, |at| self.is_in(class.initializer, at));
        let mut problems: Vec<Option<PartDefault>> = Vec::new();
        for found in found {
            let is_here = |default: &&PartDefault| self.is_in(default.value, found.at);
            let default = used.iter().find(is_here).cloned();
            // The instance doesn't have to use every default.
            let is_replaced = default.is_none() && all.iter().any(|default| is_here(&default));
            let is_known = problems.iter().any(|other| {
                other.as_ref().map(|other| other.value)
                    == default.as_ref().map(|default| default.value)
            });
            if is_replaced || is_known || reported.contains(&found.at) {
                continue;
            }
            let routine = default.as_ref().filter(|default| default.value == found.at);
            let routine = routine.map(|default| Routine {
                declaration: id,
                at: default.value,
            });
            if let Some((_, problem)) = self.find_problem(&found, routine, Some(&constraint)) {
                match &default {
                    Some(default) => self.report_default(default, &problem, self.span(head)),
                    None => self.report(problem, self.span(head)),
                }
                problems.push(default);
            }
        }
    }
    /// The expressions in some place that aren't inside another one with the same role.
    fn outermost(&self, erased: &[Erased], is_wanted: impl Fn(Location) -> bool) -> Vec<Erased> {
        let roles = [
            Role::Proof,
            Role::Mentioned,
            Role::Condition,
            Role::Type,
            Role::Instances,
        ];
        let mut all = Vec::new();
        for role in roles {
            // The types in a class with defaults are looked at one by one.
            let found = erased.iter().filter(|found| {
                found.role == role && (role != Role::Type || !self.has_default(found.at))
            });
            let mut found: Vec<_> = found.filter(|found| is_wanted(found.at)).collect();
            found.sort_by_key(|found| {
                let (start, end) = self.place(found.at);
                (start, std::cmp::Reverse(end))
            });
            let mut last = 0;
            for found in found {
                let (_, end) = self.place(found.at);
                // Whether one of the others matters depends on its type.
                let is_separate = matches!(role, Role::Mentioned | Role::Instances);
                if end > last || is_separate {
                    last = last.max(end);
                    all.push(found.clone());
                }
            }
        }
        all
    }
    fn has_default(&self, at: Location) -> bool {
        let ast = self.sources[at.file].ast;
        ast.within(at.id).any(|(_, expression)| {
            matches!(
                expression.kind,
                ExprKind::Typed {
                    default: Some(_),
                    ..
                }
            )
        })
    }
    /// Whether an expression is the same as another one or inside it.
    fn is_in(&self, outer: Location, at: Location) -> bool {
        let ((start, end), (inner_start, inner_end)) = (self.place(outer), self.place(at));
        outer.file == at.file && start <= inner_start && inner_end <= end
    }
    fn find_problem(
        &mut self,
        erased: &Erased,
        routine: Option<Routine>,
        instance: Option<&Constraint>,
    ) -> Option<(Location, DiagnosticKind)> {
        self.endless_values.clear();
        let Erased { at, role, ty, .. } = erased;
        self.with_own_steps(|checker| match role {
            Role::Instances => {
                let matters = checker.contains(ty, &|value| matches!(value, Value::Where(_)));
                let name = matters.then(|| checker.endless_instance(*at, instance))??;
                Some((*at, DiagnosticKind::MightNotEnd { name }))
            }
            Role::Mentioned if !checker.has_functions(ty) => None,
            _ => checker.find_endless(*at, routine, instance, *role),
        })
    }
    /// Whether values of a type can have functions in them.
    pub(crate) fn has_functions(&mut self, ty: &ValueRef) -> bool {
        self.contains(ty, &|value| {
            matches!(value, Value::Function { .. } | Value::Dependent(_))
        })
    }
    /// Whether values of a type can borrow something that the type doesn't say.
    pub(crate) fn can_hide_borrows(&mut self, ty: &ValueRef) -> bool {
        let ty = self.normal(ty);
        self.contains(&ty, &|value| {
            matches!(
                value,
                Value::Function { .. } | Value::Dependent(_) | Value::Io(_) | Value::Apply { .. }
            )
        })
    }
    /// Whether a type has something in it, also inside each `type`.
    fn contains(&mut self, ty: &ValueRef, test: &dyn Fn(&Value) -> bool) -> bool {
        let mut opened = HashSet::new();
        let mut pending = vec![Rc::clone(ty)];
        while let Some(ty) = pending.pop() {
            let types = RefCell::new(Vec::new());
            let is_found = self.any(&ty, &|value| {
                if let Value::New {
                    definition,
                    arguments,
                } = value
                {
                    let arguments = arguments.clone();
                    types.borrow_mut().push((Rc::clone(definition), arguments));
                }
                test(value)
            });
            if is_found {
                return true;
            }
            for (definition, arguments) in types.into_inner() {
                if opened.insert(definition.name) {
                    pending.extend(self.contents(&definition, &arguments));
                }
            }
        }
        false
    }
}
