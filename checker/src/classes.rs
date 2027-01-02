//! Checks classes, instances and `T is Class`.

use crate::declarations::{Checker, PRELUDE};
use crate::dependent::Dependent;
use crate::diagnostics::DiagnosticKind;
use crate::evaluate::{Stop, variable};
use crate::infer::function;
use crate::numbers::ObligationKind;
use crate::operators::boolean_type;
use crate::ownership::Ownership;
use crate::value::{Environment, Lazy, Location, Part, Value, ValueRef};
use ast::{Binding, Calls, ExprId, ExprKind};
use std::collections::HashSet;
use std::rc::Rc;
use syntax::Span;

/// A class or an instance, by its file and its index there.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct DeclarationId {
    pub(crate) file: usize,
    pub(crate) index: usize,
}

/// `T is Class`. The last argument of the class is `T`.
#[derive(Clone, Debug)]
pub(crate) struct Constraint {
    pub(crate) class: DeclarationId,
    pub(crate) arguments: Vec<ValueRef>,
}

#[derive(Debug)]
struct Parameter {
    /// The name in `(T: $) -> $`.
    name: Option<Location>,
    kind: ValueRef,
    /// What the class requires, as in `(T: $) where T is Eq -> $`.
    conditions: Vec<Location>,
}

#[derive(Debug)]
pub(crate) struct Class {
    parameters: Vec<Parameter>,
    pub(crate) initializer: Location,
}

impl Class {
    pub(crate) fn arity(&self) -> usize {
        self.parameters.len()
    }
    /// The kind of the types that can have the class.
    pub(crate) fn subject_kind(&self) -> Option<&ValueRef> {
        self.parameters.last().map(|parameter| &parameter.kind)
    }
}

/// The head of an instance, `∀A where A is Num. Class(Type)`.
#[derive(Debug)]
pub(crate) struct Instance {
    /// The names after each `∀`, with their types.
    pub(crate) names: Vec<(Location, ValueRef)>,
    pub(crate) conditions: Vec<Location>,
    pub(crate) class: DeclarationId,
    /// The class without its last argument.
    pub(crate) callee: Location,
    pub(crate) subject: Location,
}

/// The names of the operations that a tuple defines, or `None` if some part has no name.
pub(crate) type Operations = Option<Vec<(Rc<str>, Location)>>;

impl<'a> Checker<'a> {
    /// Checks the kind of a class, which is `$` if it isn't stated.
    pub(crate) fn class_kind(&mut self, id: DeclarationId, binding: &Binding) -> ValueRef {
        let mut parameters = Vec::new();
        let outer = self.context.environment.clone();
        let mut at = binding.annotation.as_ref().map(|annotation| annotation.ty);
        while let Some(ty) = at
            && let ExprKind::Arrow {
                calls: Calls::Many,
                parameter,
                result,
                ..
            } = self.kind(self.at(ty))
        {
            let parameter = self.class_parameter(*parameter);
            parameters.push(parameter);
            at = Some(*result);
        }
        let result = at.map(|ty| (ty, self.type_value(ty).1));
        self.context.environment = outer;
        let mut kind = crate::infer::universe(1);
        if let Some((at, result)) = result {
            self.require_kind(&result, at);
            kind = result;
        }
        if parameters.is_empty() && !self.has_failed() {
            self.report(DiagnosticKind::ClassKind, self.span(binding.pattern));
        }
        for parameter in parameters.iter().rev() {
            kind = function(Rc::clone(&parameter.kind), kind);
        }
        if parameters.is_empty() {
            return Rc::new(Value::Unknown);
        }
        let class = Class {
            parameters,
            initializer: self.at(binding.initializer),
        };
        self.classes.insert(id, Rc::new(class));
        kind
    }
    fn class_parameter(&mut self, id: ExprId) -> Parameter {
        let at = self.at(id);
        if let Some(quantified) = self.quantified(at)
            && let Some(kind) = quantified.kind
        {
            let (_, kind) = self.type_value(kind.id);
            let kind = self.introduce_limited(&quantified, &kind);
            return Parameter {
                name: Some(quantified.name),
                kind,
                conditions: quantified.conditions,
            };
        }
        let (_, kind) = self.type_value(id);
        Parameter {
            name: None,
            kind,
            conditions: Vec::new(),
        }
    }
    /// Checks the conditions after `where` that mention classes, and assumes them. They can only
    /// ask for classes, so that a new instance never makes a use wrong.
    pub(crate) fn check_conditions(&mut self, conditions: &[Location]) {
        for condition in conditions {
            self.check(condition.id, &boolean_type());
            let environment = self.context.environment.clone();
            if let Ok(Some(constraints)) = self.constraints(*condition, &environment) {
                self.assume(constraints);
            } else if !self.has_failed() {
                let span = self.span(condition.id);
                if matches!(self.kind(*condition), ExprKind::Is { .. }) {
                    self.note_later(span);
                } else {
                    self.report(DiagnosticKind::ClassCondition, span);
                }
            }
        }
    }
    /// The classes that a condition asks for, or `None` if it isn't only about classes.
    pub(crate) fn constraints(
        &mut self,
        at: Location,
        environment: &Environment,
    ) -> Result<Option<Vec<Constraint>>, Stop> {
        let mut found = Vec::new();
        let mut pending = vec![at];
        while let Some(at) = pending.pop() {
            match self.kind(at) {
                ExprKind::Group { expression, .. } => pending.push(at.sibling(*expression)),
                ExprKind::Binary {
                    op: ast::BinaryOp::AndAnd,
                    left,
                    right,
                    ..
                } => pending.extend([at.sibling(*right), at.sibling(*left)]),
                ExprKind::Is { ty, class, .. } => {
                    let callee = at.sibling(*class);
                    match self.constraint(callee, at.sibling(*ty), environment)? {
                        Some(constraint) => found.push(constraint),
                        None => return Ok(None),
                    }
                }
                _ => return Ok(None),
            }
        }
        Ok(Some(found))
    }
    /// Evaluates the class and the type in `Type is Class` or `Class(Type)`.
    pub(crate) fn constraint(
        &mut self,
        class: Location,
        subject: Location,
        environment: &Environment,
    ) -> Result<Option<Constraint>, Stop> {
        let class = self.evaluate(class, environment)?;
        let Value::Class { class, arguments } = &*self.normal(&class) else {
            return Ok(None);
        };
        let mut arguments = arguments.clone();
        let subject = self.evaluate(subject, environment)?;
        // A constrained type has the instances of the type under it.
        arguments.push(if matches!(*self.normal(&subject), Value::Where(_)) {
            self.unconstrained(&subject)
        } else {
            subject
        });
        Ok(Some(Constraint {
            class: *class,
            arguments,
        }))
    }
    /// Checks a class and the type it is applied to. Returns false if it isn't a class.
    pub(crate) fn check_application(&mut self, class: ExprId, subject: ExprId) -> bool {
        let span = self.span(class);
        let kind = self.infer(class);
        let kind = self.look(&kind, span);
        if let Value::Function { parameter, .. } | Value::Dependent(Dependent { parameter, .. }) =
            &*kind
        {
            self.check(subject, parameter);
        } else {
            self.infer(subject);
        }
        if self.has_failed() {
            return false;
        }
        let value = self.value(class);
        match &*self.look(&value, span) {
            // One that takes more arguments has no instances.
            Value::Class { class, arguments }
                if self.classes.get(class).map(|class| class.arity())
                    == Some(arguments.len() + 1) =>
            {
                true
            }
            Value::Unknown => false,
            _ => {
                self.report(DiagnosticKind::NotAClass, span);
                false
            }
        }
    }

    /// Everything that conditions give, including what their classes require.
    pub(crate) fn assume(&mut self, constraints: Vec<Constraint>) {
        let mut known = Vec::clone(&self.context.assumptions);
        let mut pending = constraints;
        while let Some(constraint) = pending.pop() {
            let is_known = known.iter().any(|other: &Constraint| {
                other.class == constraint.class
                    && self.is_same(&other.arguments, &constraint.arguments)
            });
            // Classes can require each other in a circle that keeps growing.
            if is_known || !self.step() {
                continue;
            }
            pending.extend(self.requirements(&constraint));
            known.push(constraint);
        }
        self.context.assumptions = Rc::new(known);
    }
    /// What a class requires of the types that have it.
    fn requirements(&mut self, constraint: &Constraint) -> Vec<Constraint> {
        let Some(class) = self.classes.get(&constraint.class).cloned() else {
            return Vec::new();
        };
        let mut environment = Environment::default();
        let mut found = Vec::new();
        for (parameter, argument) in class.parameters.iter().zip(&constraint.arguments) {
            if let Some(name) = parameter.name {
                let argument = Lazy::Ready(Rc::clone(argument));
                environment = environment.with(name, argument);
            }
            for condition in &parameter.conditions {
                // Anything else was reported at the class.
                if let Ok(Some(constraints)) = self.constraints(*condition, &environment) {
                    found.extend(constraints);
                }
            }
        }
        found
    }
    /// The product of operations that a class has for its arguments.
    pub(crate) fn operations(&mut self, constraint: &Constraint) -> Result<ValueRef, Stop> {
        let id = constraint.class;
        // This is where the types of operators in it are found.
        self.check_body(id.file, id.index);
        let Some(class) = self.classes.get(&id).cloned() else {
            return Ok(Rc::new(Value::Unknown));
        };
        // A class can be written as itself by mistake.
        self.nested(|checker| {
            let mut contents = checker.evaluate(class.initializer, &Environment::default())?;
            for argument in &constraint.arguments {
                contents = checker.apply(&contents, argument)?;
            }
            Ok(checker.normal(&contents))
        })
    }
    /// Checks that a class makes a product whose parts all have names.
    pub(crate) fn check_class(&mut self, id: DeclarationId, initializer: ExprId, kind: &ValueRef) {
        let arity = self.classes.get(&id).map_or(0, |class| class.arity());
        // The type of a part can use the operations of the class, as in `x == x`.
        if let Some(constraint) = self.own_constraint(id)
            && constraint.arguments.len() == arity
        {
            self.assume(vec![constraint]);
        }
        self.check(initializer, kind);
        if self.has_failed() {
            return;
        }
        let mut contents = self.value(initializer);
        let arguments = self.sample_arguments(self.at(initializer), arity);
        for argument in &arguments {
            let applied = self.apply(&contents, argument);
            contents = self.or_report(applied, self.span(initializer));
        }
        let is_named = match &*self.normal(&contents) {
            Value::Product(parts) => {
                if let Some(subject) = arguments.last() {
                    self.check_class_operators(initializer, parts, subject);
                }
                parts.iter().all(|part| part.name.is_some())
            }
            Value::Unknown | Value::Later | Value::Stuck(_) => true,
            _ => false,
        };
        if !is_named {
            self.report(DiagnosticKind::ClassContents, self.span(initializer));
        }
    }

    /// Checks the head of an instance and remembers it, unless there is an error in it.
    pub(crate) fn instance_head(&mut self, id: DeclarationId, head: ExprId) {
        let mut names = Vec::new();
        let mut conditions = Vec::new();
        let mut at = head;
        while let ExprKind::ForAll { binder, body, .. } = self.kind(self.at(at)) {
            let Some((quantified, kind)) = self.introduce_quantified(*binder) else {
                return;
            };
            names.push((quantified.name, kind));
            conditions.extend(quantified.conditions);
            at = *body;
        }
        let ExprKind::Call { callee, argument } = self.kind(self.at(at)) else {
            return self.note_unknown();
        };
        if !self.check_application(*callee, *argument) {
            return;
        }
        for (_, kind) in &names {
            self.settle_kind(kind);
        }
        let environment = self.context.environment.clone();
        let (callee, subject) = (self.at(*callee), self.at(*argument));
        let constraint = self.constraint(callee, subject, &environment);
        let Ok(Some(constraint)) = constraint else {
            return;
        };
        for argument in &constraint.arguments {
            if self.is_unsupported(argument) {
                self.note_later(self.span(head));
            }
        }
        for (name, _) in &names {
            let mut arguments = constraint.arguments.iter();
            if !arguments.any(|argument| self.mentions(argument, &[*name])) {
                self.report(DiagnosticKind::UnusedQuantifier, self.span(name.id));
            }
        }
        if !self.has_failed() {
            let instance = Instance {
                names,
                conditions,
                class: constraint.class,
                callee,
                subject,
            };
            self.instances.insert(id, Rc::new(instance));
        }
    }
    /// Checks an instance against its class.
    /// Without a value, it takes over the instance of what the type contains.
    pub(crate) fn check_instance(
        &mut self,
        id: DeclarationId,
        head: ExprId,
        initializer: Option<ExprId>,
    ) {
        let Some(instance) = self.instances.get(&id).cloned() else {
            return self.note_unknown();
        };
        let span = self.span(head);
        if self.overlaps(id, &instance) {
            self.report(DiagnosticKind::OverlappingInstance, span);
            if initializer.is_none() {
                return;
            }
        }
        let mut environment = Environment::default();
        for name in &instance.names {
            environment = environment.with(name.0, variable(name.0));
        }
        self.context.environment = environment.clone();
        let mut given = Vec::new();
        for condition in &instance.conditions {
            if let Ok(Some(constraints)) = self.constraints(*condition, &environment) {
                given.extend(constraints);
            }
        }
        self.assume(given);
        let constraint = self.constraint(instance.callee, instance.subject, &environment);
        let Ok(Some(constraint)) = constraint else {
            return;
        };
        for required in self.requirements(&constraint) {
            self.require_instance(required, span);
        }
        if self.is_drop(constraint.class) {
            self.check_drop(&instance, &constraint, span);
        }
        let Some(initializer) = initializer else {
            return self.check_inherited(constraint, span);
        };
        // Otherwise, someone could say it about a type that contains something else.
        let class = constraint.class;
        if id.file != PRELUDE
            && ["Copy", "Foreign"]
                .map(|name| self.standard_class_id(name))
                .contains(&class)
        {
            let class = self.class_name(class).to_owned();
            return self.report(Ownership::WrittenInstance { class }, span);
        }
        let operations = self.operations(&constraint);
        let operations = self.or_report(operations, span);
        let operations = self.look(&operations, span);
        if let Value::Product(parts) = &*operations {
            if self.misses_operations(constraint.class, parts, initializer, span) {
                return;
            }
            if let Some(elements) = self.operation_elements(self.at(initializer)) {
                return self.check_operations(&constraint, parts, elements, initializer, span);
            }
        }
        self.check(initializer, &operations);
    }
    /// Requires the contents of a type to have the class that the type takes over.
    fn check_inherited(&mut self, mut constraint: Constraint, span: Span) {
        let Some(ty) = constraint.arguments.pop() else {
            return;
        };
        let ty = self.look(&ty, span);
        // The compiler joins the actions of `IO`, copies an `Int` and passes integers to C.
        if self.context.file == PRELUDE && !matches!(*ty, Value::New { .. }) {
            return;
        }
        let Value::New {
            definition,
            arguments,
        } = &*ty
        else {
            if !matches!(*ty, Value::Unknown) {
                let ty = self.show(&ty);
                self.report(DiagnosticKind::NothingToInherit { ty }, span);
            }
            return;
        };
        // The contents are freed too, so this would do it twice.
        if self.is_drop(constraint.class) {
            return self.report(Ownership::InheritedDrop, span);
        }
        let contents = self.contents(definition, arguments);
        let contents = self.or_report(contents, span);
        // A type function, such as `Box` for a class like `Monad`.
        if matches!(*contents, Value::Closure { .. } | Value::Match { .. }) {
            return self.note_later(span);
        }
        let mut whole = constraint.clone();
        whole.arguments.push(Rc::clone(&ty));
        self.check_inherited_laws(&whole, span);
        constraint.arguments.push(contents);
        self.require_instance(constraint, span);
    }
    /// The laws of a class can be about the classes that it requires. They only still hold if the
    /// type takes over those as well.
    fn check_inherited_laws(&mut self, constraint: &Constraint, span: Span) {
        let operations = self.operations(constraint);
        let operations = self.or_report(operations, span);
        let Value::Product(parts) = &*operations else {
            return;
        };
        if !parts.iter().any(|part| self.is_proof(&part.ty)) {
            return;
        }
        let mut seen = HashSet::from([constraint.class]);
        let mut pending = self.requirements(constraint);
        while let Some(required) = pending.pop() {
            if !seen.insert(required.class) {
                continue;
            }
            if self.instance_for(&required).is_some() && self.inherits_from(&required).is_none() {
                let class = self.class_name(constraint.class).to_owned();
                let required = self.class_name(required.class).to_owned();
                self.report(DiagnosticKind::MustInherit { class, required }, span);
                return;
            }
            pending.extend(self.requirements(&required));
        }
    }
    /// Reports the operations without a default that an instance leaves out, and those that its
    /// class doesn't have.
    fn misses_operations(
        &mut self,
        class: DeclarationId,
        parts: &[Part],
        initializer: ExprId,
        head: Span,
    ) -> bool {
        let Some(defined) = self.defined_operations(self.at(initializer)) else {
            return false;
        };
        let defaults = self.defaults(class);
        let mut found = false;
        for part in parts {
            if let Some(name) = &part.name
                && !defined.iter().any(|(defined, _)| defined == name)
                && !defaults.iter().any(|default| default.name == *name)
            {
                let name = name.to_string();
                self.report(DiagnosticKind::MissingOperation { name }, head);
                found = true;
            }
        }
        for (name, at) in defined {
            if !parts.iter().any(|part| part.name.as_ref() == Some(&name)) {
                let name = name.to_string();
                self.report(DiagnosticKind::UnknownOperation { name }, self.span(at.id));
                found = true;
            }
        }
        found
    }
    pub(crate) fn operation_elements(&self, initializer: Location) -> Option<&'a [ExprId]> {
        match self.kind(initializer) {
            ExprKind::Unit { .. } => Some(&[]),
            ExprKind::Group { expression, .. } => Some(std::slice::from_ref(expression)),
            ExprKind::Tuple { elements, .. } => Some(elements),
            _ => None,
        }
    }
    /// The operations that an instance writes one by one, with where their names are.
    pub(crate) fn defined_operations(&self, initializer: Location) -> Operations {
        let elements = self.operation_elements(initializer)?;
        let names = elements.iter().map(|element| {
            let element = initializer.sibling(*element);
            match self.kind(element) {
                ExprKind::Named { name, .. } => {
                    let name = element.sibling(*name);
                    Some((self.part_name(name), name))
                }
                _ => None,
            }
        });
        names.collect()
    }

    /// Requires a type to have a class once it is known.
    pub(crate) fn require_instance(&mut self, constraint: Constraint, span: Span) {
        let assumptions = Rc::clone(&self.context.assumptions);
        if let Some(subject) = constraint.arguments.last().cloned() {
            let kind = ObligationKind::HasInstance(constraint, assumptions);
            self.require(&subject, span, kind);
        }
    }
    /// Every class in this file and the standard one.
    pub(crate) fn all_classes(&mut self) -> Vec<DeclarationId> {
        self.declarations_where(|declaration| matches!(declaration, ast::Declaration::Class(_)))
    }
    fn declarations_where(
        &mut self,
        test: impl Fn(&ast::Declaration) -> bool,
    ) -> Vec<DeclarationId> {
        let mut found = Vec::new();
        for (file, source) in self.sources.iter().enumerate().rev() {
            let declarations = source.declarations.iter().enumerate();
            let matching = declarations.filter(|(_, declaration)| test(declaration));
            found.extend(matching.map(|(index, _)| DeclarationId { file, index }));
        }
        for id in &found {
            self.signature(id.file, id.index);
        }
        found
    }
    /// Every instance of a class, those in the standard file first.
    pub(crate) fn instances_of(&mut self, class: DeclarationId) -> Vec<DeclarationId> {
        if self.instances_by_class.is_none() {
            // Whatever needs this while it is made finds none.
            self.instances_by_class = Some(std::collections::HashMap::new());
            let found = self.declarations_where(|declaration| {
                matches!(
                    declaration,
                    ast::Declaration::Instance(_) | ast::Declaration::Inherited(_)
                )
            });
            let mut by_class = std::collections::HashMap::<_, Vec<_>>::new();
            for id in found {
                if let Some(instance) = self.instances.get(&id) {
                    by_class.entry(instance.class).or_default().push(id);
                } else {
                    self.has_unclear_instances = true;
                }
            }
            self.instances_by_class = Some(by_class);
        }
        let by_class = self.instances_by_class.as_ref();
        by_class
            .and_then(|by_class| by_class.get(&class))
            .cloned()
            .unwrap_or_default()
    }
    /// The names of classes, for a message.
    pub(crate) fn class_names(&self, classes: &[DeclarationId]) -> String {
        let mut seen = HashSet::new();
        let names = classes.iter().filter(|class| seen.insert(**class));
        let names: Vec<_> = names
            .map(|class| format!("`{}`", self.class_name(*class)))
            .collect();
        names.join(" and ")
    }
}
