//! Uses the defaults of a class for the parts that an instance leaves out.
//!
//! The types in a default are checked once, in the class. What has to be proven about it depends
//! on the other operations, so that is done again for every instance that uses it.

use crate::classes::{Constraint, DeclarationId};
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::evaluate::{Stop, variable};
use crate::infer::unit;
use crate::numbers::{Obligation, ObligationKind};
use crate::proofs::Claim;
use crate::value::{Environment, Lazy, Location, Part, Value, ValueRef};
use ast::{Declaration, ExprId, ExprKind};
use std::rc::Rc;
use syntax::Span;

/// The name of an operation, and where its class gives it.
type PartName = (Option<Rc<str>>, Option<Location>);

/// `(name: Type := value)` in a class.
#[derive(Clone, Debug)]
pub(crate) struct PartDefault {
    pub(crate) name: Rc<str>,
    /// Where the class gives the name.
    pub(crate) origin: Location,
    pub(crate) value: Location,
}

/// Something that a default needs a proof for.
#[derive(Clone, Debug)]
struct DefaultClaim {
    ty: ValueRef,
    span: Span,
    claim: Claim,
    environment: Environment,
}

/// What an instance has to check about a default.
#[derive(Clone, Debug)]
pub(crate) struct Promises {
    claims: Vec<DefaultClaim>,
}

impl Checker<'_> {
    /// The defaults that a class has.
    pub(crate) fn defaults(&self, class: DeclarationId) -> Vec<PartDefault> {
        let Declaration::Class(binding) = &self.sources[class.file].declarations[class.index]
        else {
            return Vec::new();
        };
        let class = Location {
            file: class.file,
            id: binding.initializer,
        };
        let parts = self.class_parts(class).into_iter();
        parts.filter_map(|part| self.default_of(part)).collect()
    }
    /// The defaults that an instance uses.
    pub(crate) fn used_defaults(
        &self,
        class: DeclarationId,
        initializer: Location,
    ) -> Vec<PartDefault> {
        let Some(written) = self.defined_operations(initializer) else {
            return Vec::new();
        };
        let mut defaults = self.defaults(class);
        defaults.retain(|default| !written.iter().any(|(name, _)| *name == default.name));
        defaults
    }
    fn default_of(&self, part: Location) -> Option<PartDefault> {
        let (origin, _) = self.named_type(part)?;
        let ExprKind::Group { expression, .. } = self.kind(part) else {
            return None;
        };
        match self.kind(part.sibling(*expression)) {
            ExprKind::Typed {
                default: Some(default),
                ..
            } => Some(PartDefault {
                name: self.part_name(origin),
                origin,
                value: part.sibling(default.value),
            }),
            _ => None,
        }
    }
    /// Checks the default of a part, if it has one.
    pub(crate) fn check_default(&mut self, part: Location, ty: &ValueRef) {
        let Some(default) = self.default_of(part) else {
            return;
        };
        let first = self.context.obligations.len();
        self.context.roots.push(default.value.id);
        self.check(default.value.id, ty);
        let mut claims = Vec::new();
        for obligation in self.context.obligations.split_off(first) {
            let Obligation { ty, span, kind } = obligation;
            if let ObligationKind::Proven(claim, environment) = kind {
                claims.push(DefaultClaim {
                    ty,
                    span,
                    claim,
                    environment,
                });
            } else {
                self.require(&ty, span, kind);
            }
        }
        let promises = Promises { claims };
        self.promises_of_defaults.insert(default.value, promises);
    }

    /// What the names of a class for its arguments stand for.
    pub(crate) fn class_environment(&self, constraint: &Constraint) -> Environment {
        let mut environment = Environment::default();
        if let Some(class) = self.classes.get(&constraint.class) {
            let names = self.argument_names(class.initializer, class.arity());
            for (name, argument) in names.into_iter().zip(&constraint.arguments) {
                environment = environment.with(name, Lazy::Ready(Rc::clone(argument)));
            }
        }
        environment
    }
    /// Checks the operations of an instance, where the class has a default for the others.
    pub(crate) fn check_operations(
        &mut self,
        constraint: &Constraint,
        parts: &[Part],
        elements: &[ExprId],
        initializer: ExprId,
        head: Span,
    ) {
        let defaults = self.used_defaults(constraint.class, self.at(initializer));
        let default_for = |part: &Part| {
            let mut defaults = defaults.iter();
            defaults.find(|default| part.name.as_ref() == Some(&default.name))
        };
        let written = parts.iter().filter(|part| default_for(part).is_none());
        let written = Rc::new(Value::Product(written.cloned().collect()));
        if defaults.is_empty() || self.matching_parts(elements, &written).is_none() {
            return self.check(initializer, &written);
        }
        let mut environment = self.class_environment(constraint);
        let mut values = Vec::with_capacity(parts.len());
        let mut elements = elements.iter();
        for (index, part) in parts.iter().enumerate() {
            let value = if let Some(default) = default_for(part) {
                let value = self.attempt(|checker| checker.evaluate(default.value, &environment));
                value.unwrap_or_else(|| Rc::new(Value::Later))
            } else if let Some(element) = elements.next() {
                let ty = self.part_type(parts, index, &Rc::new(Value::Tuple(values.clone())));
                let value = self.check_element(*element, part, &ty);
                self.value_or_later(value)
            } else {
                return;
            };
            if let Some(origin) = part.origin {
                environment = environment.with(origin, Lazy::Ready(Rc::clone(&value)));
            }
            values.push(value);
        }
        for default in defaults {
            let kind = ObligationKind::Defaulted(constraint.clone(), default);
            self.require(&unit(), head, kind);
        }
    }
    /// The names of the operations of a class, and where it gives them. Their types can depend on
    /// the operations of an instance, so those are left alone if the class writes its parts one by
    /// one.
    fn names_of_operations(&mut self, constraint: &Constraint) -> Result<Vec<PartName>, Stop> {
        let DeclarationId { file, index } = constraint.class;
        // This is where the types of operators in defaults are found.
        self.check_body(file, index);
        if let Some(class) = self.classes.get(&constraint.class) {
            let parts = self.class_parts(class.initializer).into_iter();
            let names = parts.map(|part| {
                let (origin, _) = self.named_type(part)?;
                Some((Some(self.part_name(origin)), Some(origin)))
            });
            if let Some(names) = names.collect() {
                return Ok(names);
            }
        }
        let operations = self.operations(constraint)?;
        let Value::Product(parts) = &*operations else {
            return Ok(Vec::new());
        };
        let names = parts.iter().map(|part| (part.name.clone(), part.origin));
        Ok(names.collect())
    }
    /// Finds an operation among those that an instance defines, whose values these are, and the
    /// defaults of its class.
    pub(crate) fn find_operation(
        &mut self,
        constraint: &Constraint,
        initializer: Location,
        values: &[ValueRef],
        name: &str,
    ) -> Result<Option<ValueRef>, Stop> {
        let parts = self.names_of_operations(constraint)?;
        let mut names = parts.iter();
        let Some(position) = names.position(|(part, _)| part.as_deref() == Some(name)) else {
            return Ok(None);
        };
        if values.len() == parts.len() {
            return Ok(values.get(position).cloned());
        }
        let defaults = self.used_defaults(constraint.class, initializer);
        let mut environment = self.class_environment(constraint);
        let mut values = values.iter();
        let mut found = None;
        for (name, origin) in &parts[..=position] {
            let mut defaults = defaults.iter();
            let default = defaults.find(|default| name.as_ref() == Some(&default.name));
            // A default can use a later part as well, so the others have to wait.
            found = match default {
                Some(default) => Some(Lazy::Waiting(default.value, environment.clone())),
                None => values.next().cloned().map(Lazy::Ready),
            };
            if let (Some(origin), Some(value)) = (*origin, &found) {
                environment = environment.with(origin, value.clone());
            }
        }
        let found = found.map(|value| self.nested(|checker| checker.compute_lazy(&value)));
        found.transpose()
    }

    /// Proves everything about a default that it needs for a certain instance.
    pub(crate) fn prove_default(
        &mut self,
        constraint: &Constraint,
        default: &PartDefault,
        head: Span,
    ) {
        let DeclarationId { file, index } = constraint.class;
        let is_checked = self.check_body(file, index);
        if self.failed.contains(&Some(constraint.class)) {
            return self.note_unknown();
        }
        let Some(promises) = self.promises_of_defaults.get(&default.value).cloned() else {
            return self.note_later(head);
        };
        if !is_checked {
            return self.note_later(head);
        }
        let environment = self.environment_before(constraint, default);
        let outer_types = self.replace_local_types(default.value, &environment);
        let outer_file = std::mem::replace(&mut self.context.file, file);
        let outer_later = self.context.later.take();
        let outer_captured = self.context.captured.replace(Vec::new());
        for claim in &promises.claims {
            self.prove_default_claim(claim, &environment);
        }
        let problems = std::mem::replace(&mut self.context.captured, outer_captured);
        let later = std::mem::replace(&mut self.context.later, outer_later);
        self.context.file = outer_file;
        self.locals.extend(outer_types);
        if later.is_some() {
            self.note_later(head);
        }
        if let Some(problem) = problems.unwrap_or_default().first() {
            self.report_default(default, problem, head);
        }
    }
    pub(crate) fn report_default(
        &mut self,
        default: &PartDefault,
        problem: &DiagnosticKind,
        head: Span,
    ) {
        let kind = DiagnosticKind::DefaultProblem {
            name: default.name.to_string(),
            problem: problem.to_string(),
        };
        self.report(kind, head);
    }
    fn prove_default_claim(&mut self, claim: &DefaultClaim, environment: &Environment) {
        // A value that already has the type in the class needs no proof.
        if let Claim::Meets(id) = claim.claim
            && let Some(found) = self.promised.get(&self.at(id)).cloned()
            && self.is_same(&[Rc::clone(&claim.ty)], &[found])
        {
            return;
        }
        let ty = self.replace(&claim.ty, environment);
        let ty = self.or_report(ty, claim.span);
        let known = claim.environment.replaced(environment);
        self.prove(&ty, claim.span, claim.claim, &known);
    }
    /// The arguments of a class, and the operations that come before a default.
    fn environment_before(
        &mut self,
        constraint: &Constraint,
        default: &PartDefault,
    ) -> Environment {
        let mut environment = self.class_environment(constraint);
        let operations = self.operations(constraint);
        if let Ok(Value::Product(parts)) = operations.as_deref() {
            for part in parts {
                let (Some(name), Some(origin)) = (&part.name, part.origin) else {
                    continue;
                };
                if origin == default.origin {
                    break;
                }
                let value =
                    self.attempt(|checker| checker.operation_value(constraint.clone(), name));
                let value = value.unwrap_or_else(|| Rc::new(Value::Later));
                environment = environment.with(origin, Lazy::Ready(value));
            }
        }
        environment
    }
    /// Gives the names in a default the types that they have for an instance. Returns their
    /// types in the class.
    fn replace_local_types(
        &mut self,
        root: Location,
        environment: &Environment,
    ) -> Vec<(Location, ValueRef)> {
        let ast = self.sources[root.file].ast;
        let mut outer = Vec::new();
        for (id, _) in ast.within(root.id) {
            let name = root.sibling(id);
            if let Some(ty) = self.locals.get(&name).cloned()
                && let Ok(replaced) = self.replace(&ty, environment)
            {
                self.locals.insert(name, replaced);
                outer.push((name, ty));
            }
        }
        outer
    }
    /// The types that an instance, or a class without one, has operations for. The names after
    /// `∀` only stand for themselves.
    pub(crate) fn own_constraint(&mut self, id: DeclarationId) -> Option<Constraint> {
        if let Some(class) = self.classes.get(&id) {
            let names = self.argument_names(class.initializer, class.arity());
            let arguments = names.into_iter().map(|name| match variable(name) {
                Lazy::Ready(argument) => argument,
                _ => Rc::new(Value::Later),
            });
            return Some(Constraint {
                class: id,
                arguments: arguments.collect(),
            });
        }
        let instance = self.instances.get(&id).cloned()?;
        let mut environment = Environment::default();
        for (name, _) in &instance.names {
            environment = environment.with(*name, variable(*name));
        }
        self.constraint(instance.callee, instance.subject, &environment)
            .ok()?
    }
}
