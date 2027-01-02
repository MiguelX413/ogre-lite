//! Checks that proofs end.
//!
//! A proof is a function that returns something like `Unit where a == b`. It never runs, so one
//! that calls itself forever could promise anything. That is why everything that a proof uses must
//! be sure to end.

use crate::classes::{Constraint, DeclarationId};
use crate::declarations::{Checker, ENCLOSING, MAIN, PRELUDE, Progress};
use crate::dependent::Dependent;
use crate::diagnostics::DiagnosticKind;
use crate::supplied::{operation, operator_name};
use crate::value::{ForAll, Location, Value, ValueRef};
use ast::{Declaration, ExprId, ExprKind, Operator};
use resolver::Definition;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Instances can need others, but not more than this.
const MAX_INSTANCES: usize = 100;

/// A constant, or an operation of an instance by its position.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Routine {
    declaration: DeclarationId,
    operation: Option<usize>,
}

/// A routine that an expression uses.
#[derive(Copy, Clone, Debug)]
struct Use {
    routine: Routine,
    /// Whether the expression stands for the routine itself. Otherwise something else gets it
    /// as part of an instance.
    is_direct: bool,
}

impl<'a> Checker<'a> {
    /// Remembers an expression whose type makes it a proof.
    pub(crate) fn note_proof(&mut self, id: ExprId, ty: &ValueRef) {
        if self.context.file == MAIN && self.is_proof(ty) {
            self.proofs.push((self.context.declaration, id));
        }
    }
    /// Whether this is something like `Unit where a == b`, after any arguments.
    pub(crate) fn is_proof(&mut self, ty: &ValueRef) -> bool {
        let result = self.final_result(ty);
        matches!(*result, Value::Where(_))
            && matches!(&*self.unconstrained(&result), Value::Product(parts) if parts.is_empty())
    }
    fn final_result(&self, ty: &ValueRef) -> ValueRef {
        let mut ty = self.force(ty);
        while let Value::Function { result, .. }
        | Value::Dependent(Dependent { shown: result, .. })
        | Value::ForAll(ForAll { shown: result, .. }) = &*ty
        {
            ty = self.force(result);
        }
        ty
    }

    /// Reports proofs in the main file that might not end.
    pub(crate) fn check_proofs(&mut self) {
        let routines = self.main_routines();
        let mut proofs = std::mem::take(&mut self.proofs);
        // Outer ones come first, and include those inside them.
        proofs.sort_by_key(|(_, id)| {
            let span = self.span(*id);
            (span.byte_start, std::cmp::Reverse(span.byte_end))
        });
        let mut end = 0;
        for (declaration, id) in proofs {
            let span = self.span(id);
            if span.byte_end <= end || self.failed.contains(&declaration) {
                continue;
            }
            end = span.byte_end;
            let routine = routines.get(&id).copied();
            let root = self.at(id);
            let problem = self.with_own_steps(|checker| checker.find_endless(root, routine));
            if let Some((at, problem)) = problem {
                self.report(problem, self.span(at.id));
            }
        }
    }
    /// The routines of the main file by their expressions.
    fn main_routines(&self) -> HashMap<ExprId, Routine> {
        let mut found = HashMap::new();
        for index in 0..self.sources[MAIN].declarations.len() {
            let declaration = DeclarationId { file: MAIN, index };
            for routine in self.routines(declaration) {
                if let Some(at) = self.routine_at(routine) {
                    found.insert(at.id, routine);
                }
            }
        }
        found
    }
    fn routines(&self, declaration: DeclarationId) -> Vec<Routine> {
        let operations = match self.declared(declaration) {
            Declaration::Const(_) => vec![None],
            Declaration::Instance(binding) => {
                let at = Location {
                    file: declaration.file,
                    id: binding.initializer,
                };
                (0..self.operation_values(at).len()).map(Some).collect()
            }
            _ => Vec::new(),
        };
        let routines = operations.into_iter().map(|operation| Routine {
            declaration,
            operation,
        });
        routines.collect()
    }
    /// The stated type of a constant.
    pub(crate) fn stated_type(&self, routine: Routine) -> Option<Location> {
        let Declaration::Const(binding) = self.declared(routine.declaration) else {
            return None;
        };
        let annotation = binding.annotation.as_ref()?;
        Some(Location {
            file: routine.declaration.file,
            id: annotation.ty,
        })
    }
    fn declared(&self, id: DeclarationId) -> &'a Declaration {
        &self.sources[id.file].declarations[id.index]
    }
    /// The expression that defines a routine.
    fn routine_at(&self, routine: Routine) -> Option<Location> {
        let (Declaration::Const(binding) | Declaration::Instance(binding)) =
            self.declared(routine.declaration)
        else {
            return None;
        };
        let at = Location {
            file: routine.declaration.file,
            id: binding.initializer,
        };
        match routine.operation {
            None => Some(at),
            Some(index) => self.operation_values(at).get(index).copied(),
        }
    }

    /// Finds something in an expression that might not end, and says why. The routine is the one
    /// that the expression defines, if there is one.
    fn find_endless(
        &mut self,
        root: Location,
        routine: Option<Routine>,
    ) -> Option<(Location, DiagnosticKind)> {
        if let Some(problem) = routine.and_then(|routine| self.find_endless_type(routine)) {
            return Some(problem);
        }
        let ast = self.sources[root.file].ast;
        let mut inside: Vec<_> = ast
            .within(root.id)
            .map(|(id, _)| root.sibling(id))
            .collect();
        inside.reverse();
        let mut own_uses = Vec::new();
        for at in inside {
            if let Some(ty) = self.endless_type_at(at) {
                return Some((at, ty));
            }
            let is_endless = match self.uses(at) {
                None => true,
                Some(uses) => uses.into_iter().any(|used| {
                    let is_own = Some(used.routine) == routine;
                    if is_own && used.is_direct {
                        own_uses.push(at);
                        return false;
                    }
                    is_own || !self.ends(used.routine)
                }),
            };
            let is_loose =
                self.is_loose_name(root, at) || routine.is_none() && self.is_loose_operation(at);
            if is_endless || is_loose {
                let name = self.used_name(at);
                return Some((at, DiagnosticKind::MightNotEnd { name }));
            }
        }
        let at = self.endless_call(root, &own_uses)?;
        Some((at, DiagnosticKind::EndlessProof))
    }
    /// Whether a routine is sure to end for every argument, if the functions in those do.
    fn ends(&mut self, routine: Routine) -> bool {
        match self.endings.get(&routine) {
            Some(Progress::Done(ends)) => return *ends,
            // It uses itself through another one, and nothing shows that this ends.
            Some(_) => return false,
            None => {}
        }
        self.endings.insert(routine, Progress::Started);
        let DeclarationId { file, index } = routine.declaration;
        self.check_body(file, index);
        // One with an error has to be changed anyway.
        let ends = self.failed.contains(&Some(routine.declaration))
            || self.routine_at(routine).is_none_or(|root| {
                crate::grow(|| self.find_endless(root, Some(routine))).is_none()
            });
        self.endings.insert(routine, Progress::Done(ends));
        ends
    }
    /// The routines that an expression uses, apart from those in the expressions inside it. This
    /// is `None` if there are too many.
    fn uses(&mut self, at: Location) -> Option<Vec<Use>> {
        let mut found = Vec::new();
        if let Some(declaration) = self.named_declaration(at) {
            let routines = self.routines(declaration).into_iter();
            found.extend(routines.map(|routine| Use {
                routine,
                is_direct: true,
            }));
        }
        if let Some(constraint) = self.suppliers.get(&at).cloned() {
            let name = self.used_name(at);
            self.add_suppliers(&constraint, Some(&name), &mut found)?;
        }
        for constraint in self.needed.get(&at).cloned().unwrap_or_default() {
            self.add_suppliers(&constraint, None, &mut found)?;
        }
        Some(found)
    }
    /// The declaration that a name refers to.
    pub(crate) fn named_declaration(&self, at: Location) -> Option<DeclarationId> {
        if !matches!(self.kind(at), ExprKind::Name(_)) {
            return None;
        }
        let (file, index) = match self.definition(at)? {
            Definition::Declaration(index) => (at.file, index),
            Definition::Prelude(index) => (PRELUDE, index),
            Definition::Enclosing(index) => (ENCLOSING, index),
            Definition::Local(_) | Definition::Builtin(_) => return None,
        };
        Some(DeclarationId { file, index })
    }
    /// The name of the function that an expression stands for or uses.
    fn used_name(&self, at: Location) -> String {
        match self.kind(at) {
            ExprKind::Name(name) => name.text.to_owned(),
            ExprKind::Associated {
                member: Some(member),
                ..
            } => member.text.to_owned(),
            ExprKind::Operator { op, .. } => operation(*op).to_owned(),
            ExprKind::Binary { op, .. } => operator_name(Operator::Binary(*op)).to_owned(),
            ExprKind::CompareChain { links, .. } => {
                let link = links.first();
                link.map_or("_", |link| operation(Operator::Comparison(link.op)))
                    .to_owned()
            }
            _ => "_".to_owned(),
        }
    }
    /// Adds the operations of the instances that a type needs for a class. With a name, only
    /// that operation is used directly.
    fn add_suppliers(
        &mut self,
        constraint: &Constraint,
        name: Option<&str>,
        found: &mut Vec<Use>,
    ) -> Option<()> {
        let mut seen: Vec<Constraint> = Vec::new();
        let mut pending = vec![(constraint.clone(), name)];
        while let Some((constraint, name)) = pending.pop() {
            let is_seen = seen.iter().any(|other| {
                other.class == constraint.class
                    && self.is_same(&other.arguments, &constraint.arguments)
            });
            if is_seen {
                continue;
            }
            if seen.len() >= MAX_INSTANCES || !self.step() {
                return None;
            }
            seen.push(constraint.clone());
            if self.is_automatic(&constraint) {
                let ty = constraint.arguments.last().map(|ty| self.force(ty));
                if let Some(Value::Product(parts) | Value::Sum(parts)) = ty.as_deref() {
                    for part in parts {
                        let arguments = vec![self.unconstrained(&part.ty)];
                        let class = constraint.class;
                        pending.push((Constraint { class, arguments }, None));
                    }
                }
                continue;
            }
            if let Some(contents) = self.inherits_from(&constraint) {
                pending.push((contents, name));
                continue;
            }
            // Without an instance, it comes from an argument, and callers check that.
            let Some((id, environment)) = self.instance_for(&constraint) else {
                continue;
            };
            let operations = self.operations(&constraint).ok();
            let position = operations
                .zip(name)
                .and_then(|(operations, name)| crate::operations::position(&operations, name));
            let routines = self.routines(id).into_iter();
            found.extend(
                routines
                    .filter(|routine| name.is_none() || routine.operation == position)
                    .map(|routine| Use {
                        routine,
                        is_direct: name.is_some(),
                    }),
            );
            let conditions = self.instances.get(&id).cloned();
            for condition in conditions.iter().flat_map(|instance| &instance.conditions) {
                if let Ok(Some(needed)) = self.constraints(*condition, &environment) {
                    pending.extend(needed.into_iter().map(|constraint| (constraint, None)));
                }
            }
        }
        Some(())
    }

    /// Whether a name from around a proof stands for something with a function that might not end.
    fn is_loose_name(&mut self, root: Location, at: Location) -> bool {
        let Some(Definition::Local(name)) = self.definition(at) else {
            return false;
        };
        let ast = self.sources[root.file].ast;
        let is_inside = ast.within(root.id).any(|(id, _)| id == name);
        let ty = self.locals.get(&at.sibling(name)).cloned();
        !is_inside && ty.is_some_and(|ty| self.is_loose(&ty, &mut HashSet::new()))
    }
    /// Whether an operation of a type that is only an argument might not end. Inside a function
    /// that is a proof itself, callers check their instances.
    fn is_loose_operation(&mut self, at: Location) -> bool {
        let Some(constraint) = self.suppliers.get(&at).cloned() else {
            return false;
        };
        if self.is_automatic(&constraint) || self.instance_for(&constraint).is_some() {
            return false;
        }
        let name = self.used_name(at);
        let operation = self.operation(&constraint, &name, self.span(at.id));
        operation.is_some_and(|operation| self.is_loose(&operation.ty, &mut HashSet::new()))
    }
    /// Whether values of a type can have functions that never end and promise something false.
    /// One that returns a plain `U8` can't, since it could just as well return any number there.
    fn is_loose(&mut self, ty: &ValueRef, opened: &mut HashSet<Location>) -> bool {
        let ty = self.normal(ty);
        match &*ty {
            Value::Function { .. } | Value::Dependent(_) => {
                let (mut result, mut given) = (Rc::clone(&ty), Vec::new());
                while let Value::Function {
                    result: inner,
                    parameter,
                }
                | Value::Dependent(Dependent {
                    shown: inner,
                    parameter,
                    ..
                }) = &*Rc::clone(&result)
                {
                    given.push(Rc::clone(parameter));
                    result = self.normal(inner);
                }
                !self.is_proof(&result) && !self.has_values(&result, &given, &mut HashSet::new())
            }
            Value::ForAll(for_all) => self.is_loose(&for_all.shown, opened),
            Value::Where(constrained) => self.is_loose(&constrained.base, opened),
            Value::Product(parts) | Value::Sum(parts) => {
                parts.iter().any(|part| self.is_loose(&part.ty, opened))
            }
            Value::New {
                definition,
                arguments,
            } => {
                let is_negative = definition.declaration.is_some_and(|index| {
                    let file = definition.name.file;
                    !self.is_positive(DeclarationId { file, index })
                });
                is_negative
                    || opened.insert(definition.name)
                        && self
                            .contents(definition, arguments)
                            .is_ok_and(|contents| self.is_loose(&contents, opened))
            }
            _ => false,
        }
    }
    /// Whether a type is sure to have a value, if these types do.
    fn has_values(
        &mut self,
        ty: &ValueRef,
        given: &[ValueRef],
        opened: &mut HashSet<Location>,
    ) -> bool {
        let ty = self.normal(ty);
        for other in given {
            if self.is_same(&[Rc::clone(&ty)], &[Rc::clone(other)]) {
                return true;
            }
        }
        match &*ty {
            Value::Int | Value::Integer { .. } | Value::Io(_) | Value::Universe(_) => true,
            Value::Function { result, .. } => self.has_values(result, given, opened),
            Value::Product(parts) => {
                let mut parts = parts.iter();
                parts.all(|part| self.has_values(&part.ty, given, opened))
            }
            Value::Sum(parts) => {
                let mut parts = parts.iter();
                parts.any(|part| self.has_values(&part.ty, given, opened))
            }
            Value::New {
                definition,
                arguments,
            } => {
                opened.insert(definition.name)
                    && self
                        .contents(definition, arguments)
                        .is_ok_and(|contents| self.has_values(&contents, given, opened))
            }
            _ => false,
        }
    }
}
