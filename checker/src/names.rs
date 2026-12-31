//! What an editor can show about the names in a file.

use crate::Checked;
use crate::declarations::{Checker, MAIN};
use crate::members::Target;
use crate::value::{ForAll, Location, Value, ValueRef};
use ast::ExprId;
use std::collections::HashMap;

/// What a name after `.` or `::` stands for.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum Member {
    /// A part of a product.
    Part,
    /// A case of a sum.
    Case,
    /// `new`, which makes a `type` from what it contains.
    New,
    /// An operation of a class, or a conversion such as `U8::from`.
    Operation,
}

/// What is known about a name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NameInfo {
    /// This is `None` if an error or something that isn't supported yet hides it.
    pub ty: Option<String>,
    pub is_function: bool,
    /// This is `None` unless the name comes after `.` or `::`.
    pub member: Option<Member>,
    /// The Name node of the part, case, operation or `type` that this refers to. It is `None`
    /// for anything the resolver finds, and for what isn't in this file.
    pub definition: Option<ExprId>,
    /// The corresponding Name node in the surrounding file of a documentation example.
    pub enclosing_definition: Option<ExprId>,
}

impl Checked {
    /// What is known about a Name node that introduces a name or names a part, or about what
    /// follows the `.` or `::` of a Member or Associated node.
    #[must_use]
    pub fn name(&self, id: ExprId) -> Option<&NameInfo> {
        self.names.get(&id)
    }
}

impl Checker<'_> {
    /// Remembers which name another one refers to.
    pub(crate) fn refer(&mut self, name: Location, definition: Option<Location>) {
        if let Some(definition) = definition {
            self.referents.insert(name, definition);
        }
    }
    /// Remembers the type of a name.
    pub(crate) fn note_type(&mut self, name: Location, ty: &ValueRef) {
        if name.file == MAIN {
            self.name_types.insert(name.id, ty.clone());
        }
    }
    pub(crate) fn describe_names(&self) -> HashMap<ExprId, NameInfo> {
        self.name_types
            .iter()
            .map(|(id, ty)| (*id, self.describe(*id, ty)))
            .collect()
    }
    fn describe(&self, id: ExprId, ty: &ValueRef) -> NameInfo {
        let at = Location { file: MAIN, id };
        let ty = self.force(ty);
        let is_known = !matches!(*ty, Value::Unknown | Value::Meta(_)) && !ty.is_later();
        let mut result = ty.clone();
        while let Value::ForAll(ForAll { shown, .. }) = &*result {
            result = self.force(shown);
        }
        let member = match self.members.get(&at) {
            Some(Target::Part(_)) => Some(Member::Part),
            Some(Target::Case(_)) => Some(Member::Case),
            Some(Target::New) => Some(Member::New),
            Some(Target::Convert(_)) => Some(Member::Operation),
            None => self.is_member(at).then_some(Member::Operation),
        };
        let definition = self.referents.get(&at);
        NameInfo {
            ty: is_known.then(|| self.show(&ty)),
            is_function: matches!(*result, Value::Function { .. } | Value::Dependent(_)),
            member,
            enclosing_definition: definition
                .filter(|definition| definition.file == crate::declarations::ENCLOSING)
                .map(|definition| definition.id),
            definition: definition
                .filter(|definition| definition.file == MAIN)
                .map(|definition| definition.id),
        }
    }
    fn is_member(&self, at: Location) -> bool {
        matches!(
            self.kind(at),
            ast::ExprKind::Member { .. } | ast::ExprKind::Associated { .. }
        )
    }
    /// Remembers the type of what follows `.` or `::`, if that is what this is.
    pub(crate) fn note_member(&mut self, at: Location, ty: &ValueRef) {
        if self.is_member(at) {
            self.note_type(at, ty);
        }
    }
}
