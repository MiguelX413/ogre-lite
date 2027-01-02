//! Finds what the names and positions after `.` and `::` refer to.

use crate::borrows::borrowed_if;
use crate::classes::{Constraint, DeclarationId};
use crate::conversions::Conversion;
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::entailment::Answer;
use crate::evaluate::Stop;
use crate::infer::function;
use crate::ownership::Ownership;
use crate::value::{NewType, Part, Value, ValueRef};
use ast::{ExprId, ExprKind, MemberKind, MemberName};
use std::rc::Rc;
use syntax::Span;

/// A type can wrap others, but one that only wraps itself has nothing in it.
const MAX_WRAPPERS: usize = 100;

/// What comes after `.` or `::`.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum Target {
    /// A part of a product, by position.
    Part(usize),
    /// A case of a sum, by position.
    Case(usize),
    /// The function that makes a `type` from what it contains.
    New,
    /// A conversion to an integer type.
    Convert(Conversion),
}

/// Finds a part by name or position. A named part of a sum has no position.
fn find(parts: &[Part], member: &MemberName<'_>, is_sum: bool) -> Option<usize> {
    match member.kind {
        MemberKind::Name(_) => parts
            .iter()
            .position(|part| part.name.as_deref() == Some(member.text)),
        MemberKind::Position => {
            let index: usize = member.text.parse().ok()?;
            let part = parts.get(index)?;
            (!is_sum || part.name.is_none()).then_some(index)
        }
    }
}

impl Checker<'_> {
    /// What a `type` contains, before other types that it contains are opened.
    pub(crate) fn contents(
        &mut self,
        definition: &NewType,
        arguments: &[ValueRef],
    ) -> Result<ValueRef, Stop> {
        if let Some(index) = definition.declaration {
            // This is where the types of its operators are found.
            self.check_body(definition.name.file, index);
        }
        let mut contents = self.evaluate(definition.initializer, &definition.environment)?;
        for argument in arguments {
            contents = self.apply(&contents, argument)?;
        }
        Ok(self.force(&contents))
    }
    /// The product or sum in a type, through any number of `type`s.
    pub(crate) fn unwrap(&mut self, ty: &ValueRef, span: Span) -> ValueRef {
        let mut ty = self.look(ty, span);
        for _ in 0..MAX_WRAPPERS {
            let Value::New {
                definition,
                arguments,
            } = &*ty
            else {
                return ty;
            };
            let contents = self.contents(definition, arguments);
            let contents = self.or_report(contents, span);
            ty = self.look(&contents, span);
        }
        ty
    }
    /// Checks `base.member`.
    pub(crate) fn member(
        &mut self,
        id: ExprId,
        base: ExprId,
        member: Option<&MemberName<'_>>,
    ) -> ValueRef {
        let unknown = Rc::new(Value::Unknown);
        let ty = self.infer(base);
        let mut product = self.unwrap(&ty, self.span(base));
        let mut borrowed = None;
        while let Value::Borrow { lifetime, inner } = &*product {
            borrowed.get_or_insert_with(|| Rc::clone(lifetime));
            product = self.unwrap(inner, self.span(base));
        }
        let Some(member) = member else {
            self.note_unknown();
            return unknown;
        };
        match &*product {
            Value::Unknown => return unknown,
            Value::Meta(meta) if !self.numeric.contains(meta) => {
                self.report(DiagnosticKind::TypeNeeded, self.span(base));
                return unknown;
            }
            Value::Product(parts) => {
                if let Some(index) = find(parts, member, false) {
                    self.members.insert(self.at(id), Target::Part(index));
                    self.refer(self.at(id), parts[index].origin);
                    self.require_layout(&ty, base);
                    let part = self.type_of_member(id, base, parts, index);
                    return borrowed_if(borrowed.as_ref(), part);
                }
            }
            _ => {}
        }
        self.no_such_member(&ty, member)
    }
    /// The type of a part of an expression, which can depend on earlier parts.
    fn type_of_member(
        &mut self,
        id: ExprId,
        base: ExprId,
        parts: &[Part],
        index: usize,
    ) -> ValueRef {
        if parts[index].body.is_none() {
            return Rc::clone(&parts[index].ty);
        }
        let value = self.value_or_later(base);
        let ty = self.part_type(parts, index, &value);
        if self.is_unsupported(&ty) {
            self.note_later(self.span(id));
        }
        self.require_known(&ty, self.span(id));
        ty
    }
    fn no_such_member(&mut self, ty: &ValueRef, member: &MemberName<'_>) -> ValueRef {
        let kind = DiagnosticKind::NoSuchMember {
            ty: self.show(ty),
            member: member.text.to_owned(),
        };
        self.report(kind, member.span);
        Rc::new(Value::Unknown)
    }
    /// Checks `Type::member`. The type can leave out its arguments, as in `Option::some`.
    pub(crate) fn associated(
        &mut self,
        id: ExprId,
        base: ExprId,
        member: Option<&MemberName<'_>>,
    ) -> ValueRef {
        let unknown = Rc::new(Value::Unknown);
        let span = self.span(base);
        let kind = self.infer(base);
        let mut kind = self.look(&kind, span);
        if matches!(*kind, Value::Unknown) {
            return unknown;
        }
        if let Some(member) = member
            && let Some(found) = self.member_of_class(id, base, member)
        {
            return found;
        }
        let mut ty = self.value(base);
        let (unapplied, unapplied_kind) = (Rc::clone(&ty), Rc::clone(&kind));
        let mut left_out = Vec::new();
        while let Value::Function { .. } | Value::Dependent(_) = &*kind {
            let argument = self.open_argument(&kind, span);
            let Some(result) = self.result_of(&kind, &argument) else {
                break;
            };
            left_out.push(Rc::clone(&argument));
            let applied = self.apply(&ty, &argument);
            ty = self.or_report(applied, span);
            kind = self.look(&result, span);
        }
        if !matches!(*kind, Value::Universe(_)) {
            let found = self.show(&kind);
            self.report(DiagnosticKind::ExpectedType { found }, span);
            return unknown;
        }
        let Some(member) = member else {
            self.note_unknown();
            return unknown;
        };
        self.require_known(&ty, span);
        let whole = self.look_whole(&ty, span);
        let ty = self.unconstrained(&whole);
        if let Value::New {
            definition,
            arguments,
        } = &*ty
            && member.text == "new"
        {
            let contents = self.contents(definition, arguments);
            let contents = self.or_report(contents, span);
            let contents = self.look_whole(&contents, span);
            self.members.insert(self.at(id), Target::New);
            self.refer(self.at(id), Some(definition.name));
            return function(contents, ty);
        }
        if let Some(conversion) = self.conversion(id, &whole, member.text) {
            return conversion;
        }
        match &*self.unwrap(&ty, span) {
            Value::Unknown => return unknown,
            Value::Sum(parts) => {
                if let Some(index) = find(parts, member, true) {
                    self.members.insert(self.at(id), Target::Case(index));
                    self.refer(self.at(id), parts[index].origin);
                    return function(Rc::clone(&parts[index].ty), ty);
                }
            }
            _ => {}
        }
        if !left_out.is_empty()
            && let Some(found) = self.class_member(id, &unapplied, &unapplied_kind, member)
        {
            // `Option::pure` belongs to `Option` itself, for any argument.
            for argument in left_out {
                if let Value::Meta(meta) = *self.force(&argument) {
                    self.solve(meta, Rc::new(Value::Unknown));
                }
            }
            return found;
        }
        if let Some(found) = self.class_member(id, &ty, &kind, member) {
            return found;
        }
        self.no_such_member(&ty, member)
    }
    /// Finds `Class(Type)::member`, where the class is named.
    fn member_of_class(
        &mut self,
        id: ExprId,
        base: ExprId,
        member: &MemberName<'_>,
    ) -> Option<ValueRef> {
        let base = self.without_parentheses(base);
        let ExprKind::Call { callee, argument } = self.kind(self.at(base)) else {
            return None;
        };
        let environment = self.context.environment.clone();
        let (callee, argument) = (self.at(*callee), self.at(*argument));
        let constraint = self.constraint(callee, argument, &environment).ok()??;
        let arity = self.classes.get(&constraint.class)?.arity();
        if constraint.arguments.len() != arity {
            return None;
        }
        let span = self.span(id);
        let Some(operation) = self.operation(&constraint, member.text, span) else {
            let class = constraint.class;
            return Some(self.no_such_member(
                &Rc::new(Value::Class {
                    class,
                    arguments: constraint.arguments,
                }),
                member,
            ));
        };
        self.refer(self.at(id), operation.origin);
        self.note_supplier(id, &constraint);
        self.check_operation(constraint.class, span);
        self.require_instance(constraint, span);
        Some(operation.ty)
    }
    /// Only the compiler calls `drop`, since it would run twice otherwise.
    fn check_operation(&mut self, class: DeclarationId, span: Span) {
        if self.is_drop(class) {
            self.report(Ownership::CalledDrop, span);
        }
    }
    /// An operation of a class.
    pub(crate) fn operation(
        &mut self,
        constraint: &Constraint,
        name: &str,
        span: Span,
    ) -> Option<Part> {
        let operations = self.operations(constraint);
        let operations = self.or_report(operations, span);
        let Value::Product(parts) = &*operations else {
            return None;
        };
        let index = crate::operations::position(&operations, name)?;
        let mut operation = parts[index].clone();
        if operation.body.is_some() {
            // Its type is about the earlier operations of the same instance.
            let earlier = parts[..index].iter().map(|part| {
                let name = part.name.clone().unwrap_or_default();
                let value =
                    self.attempt(|checker| checker.operation_value(constraint.clone(), &name));
                value.unwrap_or_else(|| Rc::new(Value::Later))
            });
            let earlier = Rc::new(Value::Tuple(earlier.collect()));
            operation.ty = self.part_type(parts, index, &earlier);
            operation.body = None;
        }
        Some(operation)
    }
    /// Finds a member that one of the classes of a type has.
    fn class_member(
        &mut self,
        id: ExprId,
        ty: &ValueRef,
        kind: &ValueRef,
        member: &MemberName<'_>,
    ) -> Option<ValueRef> {
        let span = self.span(id);
        let mut found = self.classes_with(ty, kind, member.text, span);
        if found.len() > 1 {
            let classes: Vec<_> = found.iter().map(|(found, ..)| found.class).collect();
            let classes = self.class_names(&classes);
            self.report(DiagnosticKind::AmbiguousMember { classes }, member.span);
            return Some(Rc::new(Value::Unknown));
        }
        let (constraint, answer, operation) = found.pop()?;
        self.refer(self.at(id), operation.origin);
        self.note_supplier(id, &constraint);
        self.check_operation(constraint.class, span);
        if answer == Answer::Later {
            self.note_later(span);
        } else {
            for argument in &constraint.arguments {
                if let Value::Meta(meta) = **argument {
                    self.context.open.push((meta, span));
                }
            }
            self.require_instance(constraint, span);
        }
        Some(operation.ty)
    }
    /// The classes with an operation that a type of some kind has an instance of, with the
    /// operation.
    pub(crate) fn classes_with(
        &mut self,
        ty: &ValueRef,
        kind: &ValueRef,
        name: &str,
        span: Span,
    ) -> Vec<(Constraint, Answer, Part)> {
        let mut found = Vec::new();
        for id in self.all_classes() {
            let Some(class) = self.classes.get(&id).cloned() else {
                continue;
            };
            let Some(expected) = class.subject_kind() else {
                continue;
            };
            if !self.is_same(&[Rc::clone(expected)], &[Rc::clone(kind)]) {
                continue;
            }
            // Only the use can decide the other arguments of a class.
            let mut arguments: Vec<_> = (1..class.arity()).map(|_| self.unlisted_type()).collect();
            arguments.push(Rc::clone(ty));
            let constraint = Constraint {
                class: id,
                arguments,
            };
            if let Some(operation) = self.operation(&constraint, name, span) {
                match self.has_instance(&constraint) {
                    Answer::No => {}
                    answer => found.push((constraint, answer, operation)),
                }
            }
        }
        found
    }
}
