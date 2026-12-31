//! Finds what the names and positions after `.` and `::` refer to.

use crate::conversions::Conversion;
use crate::declarations::{Checker, PRELUDE};
use crate::diagnostics::DiagnosticKind;
use crate::evaluate::Stop;
use crate::infer::function;
use crate::value::{NewType, Part, Value, ValueRef};
use ast::{ExprId, MemberKind, MemberName};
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
        let product = self.unwrap(&ty, self.span(base));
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
                    return Rc::clone(&parts[index].ty);
                }
            }
            _ => {}
        }
        self.no_such_member(&ty, member)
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
        let mut ty = self.value(base);
        while let Value::Function { result, .. } = &*kind {
            let argument = self.open_type(span);
            let applied = self.apply(&ty, &argument);
            ty = self.or_report(applied, span);
            kind = self.look(result, span);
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
        let ty = self.look(&ty, span);
        if let Value::New {
            definition,
            arguments,
        } = &*ty
            && member.text == "new"
        {
            let contents = self.contents(definition, arguments);
            let contents = self.or_report(contents, span);
            let contents = self.look(&contents, span);
            self.members.insert(self.at(id), Target::New);
            return function(contents, ty);
        }
        if let Some(conversion) = self.conversion(id, &ty, member.text) {
            return conversion;
        }
        match &*self.unwrap(&ty, span) {
            Value::Unknown => return unknown,
            Value::Sum(parts) => {
                if let Some(index) = find(parts, member, true) {
                    self.members.insert(self.at(id), Target::Case(index));
                    return function(Rc::clone(&parts[index].ty), ty);
                }
            }
            _ => {}
        }
        // An instance could supply it.
        let from_prelude = matches!(
            &*ty,
            Value::New { definition, .. } if definition.name.file == PRELUDE
        );
        let is_open = matches!(*ty, Value::Variable(_) | Value::Apply { .. });
        if self.has_instances() || from_prelude || is_open {
            self.note_later(self.span(id));
            return unknown;
        }
        self.no_such_member(&ty, member)
    }
}
