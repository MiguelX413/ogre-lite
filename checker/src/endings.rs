//! Checks that proofs end.
//!
//! A proof is a function that returns something like `Unit where a == b`. It never runs, so one
//! that calls itself forever could promise anything. That is why everything that a proof uses must
//! be sure to end.

use crate::classes::{Constraint, DeclarationId};
use crate::declarations::{Checker, ENCLOSING, MAIN, PRELUDE, Progress};
use crate::defaults::PartDefault;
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

/// A constant, or an operation of an instance.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Routine {
    declaration: DeclarationId,
    /// The expression that defines it. Instances that use the same default share this.
    at: Location,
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
        let mut reported = HashSet::new();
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
                reported.insert(root);
            }
        }
        self.check_default_proofs(&reported);
    }
    /// Reports instances in the main file where the proof in a default might not end. Problems
    /// that were already reported in the class are left out.
    fn check_default_proofs(&mut self, reported: &HashSet<Location>) {
        for (id, declaration) in self.main_declarations() {
            let Declaration::Instance(binding) = declaration else {
                continue;
            };
            if self.failed.contains(&Some(id)) {
                continue;
            }
            for default in self.defaults_in(id) {
                let promises = self.promises_of_defaults.get(&default.value);
                if reported.contains(&default.value)
                    || !promises.is_some_and(|promises| promises.is_proof)
                {
                    continue;
                }
                let routine = Routine {
                    declaration: id,
                    at: default.value,
                };
                let problem = self
                    .with_own_steps(|checker| checker.find_endless(default.value, Some(routine)));
                if let Some((_, problem)) = problem {
                    self.report_default(&default, &problem, self.span(binding.pattern));
                }
            }
        }
    }
    fn main_declarations(
        &self,
    ) -> impl Iterator<Item = (DeclarationId, &'a Declaration)> + use<'a> {
        let declarations = self.sources[MAIN].declarations.iter().enumerate();
        declarations.map(|(index, declaration)| {
            let id = DeclarationId { file: MAIN, index };
            (id, declaration)
        })
    }
    /// The routines of the main file by their expressions.
    fn main_routines(&self) -> HashMap<ExprId, Routine> {
        let mut found = HashMap::new();
        for (declaration, _) in self.main_declarations() {
            let mut routines = self.routines(declaration);
            // A default is one that every instance can have.
            let defaults = self.defaults(declaration).into_iter();
            routines.extend(defaults.map(|default| Routine {
                declaration,
                at: default.value,
            }));
            let routines = routines.into_iter();
            found.extend(
                routines
                    .filter(|routine| routine.at.file == MAIN && self.is_home(*routine))
                    .map(|routine| (routine.at.id, routine)),
            );
        }
        found
    }
    /// Whether the expression of a routine is in its own declaration, and not in a class.
    fn is_home(&self, routine: Routine) -> bool {
        let declared = self.declared(routine.declaration);
        !matches!(declared, Declaration::Instance(_))
            || !self
                .defaults_in(routine.declaration)
                .iter()
                .any(|default| default.value == routine.at)
    }
    /// The defaults that an instance uses.
    fn defaults_in(&self, id: DeclarationId) -> Vec<PartDefault> {
        match (self.instances.get(&id), self.declared(id)) {
            (Some(instance), Declaration::Instance(binding)) => {
                let initializer = Location {
                    file: id.file,
                    id: binding.initializer,
                };
                self.used_defaults(instance.class, initializer)
            }
            _ => Vec::new(),
        }
    }
    fn routines(&self, declaration: DeclarationId) -> Vec<Routine> {
        let routines = self.named_routines(declaration).into_iter();
        routines.map(|(_, routine)| routine).collect()
    }
    /// The routines of a declaration, with the names of the operations of an instance. One without
    /// a name can be any of them.
    fn named_routines(&self, declaration: DeclarationId) -> Vec<(Option<Rc<str>>, Routine)> {
        let (Declaration::Const(binding) | Declaration::Instance(binding)) =
            self.declared(declaration)
        else {
            return Vec::new();
        };
        let at = Location {
            file: declaration.file,
            id: binding.initializer,
        };
        let routine = |at| Routine { declaration, at };
        let is_instance = matches!(self.declared(declaration), Declaration::Instance(_));
        let written = is_instance.then(|| self.defined_operations(at)).flatten();
        let (Some(written), Some(elements)) = (written, self.operation_elements(at)) else {
            return vec![(None, routine(at))];
        };
        let values = elements
            .iter()
            .map(|element| self.element_value(at.sibling(*element)));
        let written = written.into_iter().map(|(name, _)| name).zip(values);
        let defaults = self.defaults_in(declaration).into_iter();
        written
            .chain(defaults.map(|default| (default.name, default.value)))
            .map(|(name, at)| (Some(name), routine(at)))
            .collect()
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
        let instance = routine.and_then(|routine| self.instance_of_default(routine));
        for at in inside {
            if let Some(ty) = self.endless_type_at(at) {
                return Some((at, ty));
            }
            let is_endless = match self.uses(at, instance.as_ref()) {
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
            let is_operation = instance
                .as_ref()
                .is_some_and(|instance| self.class_part_named(instance.class, at).is_some());
            let is_loose = !is_operation && self.is_loose_name(root, at)
                || routine.is_none() && self.is_loose_operation(at);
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
            || crate::grow(|| self.find_endless(routine.at, Some(routine))).is_none();
        self.endings.insert(routine, Progress::Done(ends));
        ends
    }
    /// The types that a default is about, if the routine is one.
    fn instance_of_default(&mut self, routine: Routine) -> Option<Constraint> {
        let constraint = self.own_constraint(routine.declaration)?;
        let mut defaults = self.defaults(constraint.class).into_iter();
        defaults
            .any(|default| default.value == routine.at)
            .then_some(constraint)
    }
    /// The part of a class that a name stands for, which a later default can use.
    fn class_part_named(&self, class: DeclarationId, at: Location) -> Option<Rc<str>> {
        let Some(Definition::Local(name)) = self.definition(at) else {
            return None;
        };
        let name = at.sibling(name);
        let class = self.classes.get(&class)?;
        let mut parts = self.class_parts(class.initializer).into_iter();
        parts
            .any(|part| self.named_type(part).is_some_and(|(part, _)| part == name))
            .then(|| self.part_name(name))
    }
    /// The routines that an expression uses, apart from those in the expressions inside it. This
    /// is `None` if there are too many. In a default, the instance says what the names of the
    /// class stand for.
    fn uses(&mut self, at: Location, instance: Option<&Constraint>) -> Option<Vec<Use>> {
        let mut found = Vec::new();
        if let Some(instance) = instance
            && let Some(name) = self.class_part_named(instance.class, at)
        {
            self.add_suppliers(instance, Some(&name), &mut found)?;
        }
        if let Some(declaration) = self.named_declaration(at) {
            let routines = self.routines(declaration).into_iter();
            found.extend(routines.map(|routine| Use {
                routine,
                is_direct: true,
            }));
        }
        let environment = instance.map(|instance| self.class_environment(instance));
        let here = |checker: &mut Self, constraint: Constraint| match &environment {
            Some(environment) => checker.replace_constraint(&constraint, environment).ok(),
            None => Some(constraint),
        };
        if let Some(constraint) = self.suppliers.get(&at).cloned() {
            let name = self.used_name(at);
            let constraint = here(self, Constraint::clone(&constraint))?;
            self.add_suppliers(&constraint, Some(&name), &mut found)?;
        }
        for constraint in self.needed.get(&at).cloned().unwrap_or_default() {
            let constraint = here(self, constraint)?;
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
            for (operation, routine) in self.named_routines(id) {
                let is_direct = name.is_some() && operation.as_deref() == name;
                if is_direct || name.is_none() || operation.is_none() {
                    found.push(Use { routine, is_direct });
                }
            }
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
