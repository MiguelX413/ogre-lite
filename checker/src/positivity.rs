//! Finds types with functions that take the type itself, such as `type Loop := (f: Loop -> U8);`.
//! With those, something can call itself forever without using its own name.

use crate::classes::DeclarationId;
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::endings::Routine;
use crate::value::Location;
use ast::{Declaration, ExprKind};
use resolver::{Builtin, Definition};
use std::collections::HashSet;

/// What to look for in a type.
#[derive(Copy, Clone, Debug)]
enum Target {
    Type(DeclarationId),
    /// The argument of a function that makes types.
    Argument(Location),
}

/// What has been looked at already.
#[derive(Default)]
struct Seen {
    declarations: HashSet<DeclarationId>,
    /// Functions that make types, with the position of an argument.
    arguments: HashSet<(DeclarationId, usize)>,
}

impl Checker<'_> {
    /// A problem with a type that a routine is stated to use.
    pub(crate) fn find_endless_type(
        &mut self,
        routine: Routine,
    ) -> Option<(Location, DiagnosticKind)> {
        let at = self.stated_type(routine)?;
        let ast = self.sources[at.file].ast;
        let mut names = ast.within(at.id).map(|(id, _)| at.sibling(id));
        names.find_map(|name| Some((name, self.endless_type_at(name)?)))
    }
    /// The problem with a type at its name.
    pub(crate) fn endless_type_at(&mut self, at: Location) -> Option<DiagnosticKind> {
        let declaration = self.named_declaration(at)?;
        let ExprKind::Name(name) = self.kind(at) else {
            return None;
        };
        (!self.is_positive(declaration)).then(|| DiagnosticKind::TakesItself {
            ty: name.text.to_owned(),
        })
    }
    /// Whether no function in a type takes that type. This is true for anything else.
    pub(crate) fn is_positive(&mut self, id: DeclarationId) -> bool {
        if let Some(known) = self.positive.get(&id) {
            return *known;
        }
        let is_positive = match &self.sources[id.file].declarations[id.index] {
            Declaration::Type(binding) => {
                let at = Location {
                    file: id.file,
                    id: binding.initializer,
                };
                !self.takes(at, Target::Type(id), &mut Seen::default())
            }
            _ => true,
        };
        self.positive.insert(id, is_positive);
        is_positive
    }
    /// Whether some function in a type takes the target.
    fn takes(&self, at: Location, target: Target, seen: &mut Seen) -> bool {
        let ast = self.sources[at.file].ast;
        crate::grow(|| {
            ast.within(at.id).any(|(id, expression)| {
                let at = at.sibling(id);
                match &expression.kind {
                    ExprKind::Arrow { parameter, .. } => {
                        self.mentions_target(at.sibling(*parameter), target, &mut HashSet::new())
                    }
                    ExprKind::Call { callee, argument } => {
                        self.mentions_target(at.sibling(*argument), target, &mut HashSet::new())
                            && self.takes_argument(at.sibling(*callee), seen)
                    }
                    ExprKind::Name(_) => self.type_initializer(at).is_some_and(|(id, at)| {
                        seen.declarations.insert(id) && self.takes(at, target, seen)
                    }),
                    _ => false,
                }
            })
        })
    }
    fn mentions_target(
        &self,
        at: Location,
        target: Target,
        seen: &mut HashSet<DeclarationId>,
    ) -> bool {
        let ast = self.sources[at.file].ast;
        crate::grow(|| {
            ast.within(at.id).any(|(id, _)| {
                let at = at.sibling(id);
                let is_target = match target {
                    Target::Type(id) => self.named_declaration(at) == Some(id),
                    Target::Argument(name) => {
                        matches!(self.definition(at), Some(Definition::Local(id))
                            if at.sibling(id) == name)
                    }
                };
                is_target
                    || self.type_initializer(at).is_some_and(|(id, at)| {
                        seen.insert(id) && self.mentions_target(at, target, seen)
                    })
            })
        })
    }
    /// The declaration of a type or constant that a name refers to, and its value.
    pub(crate) fn type_initializer(&self, name: Location) -> Option<(DeclarationId, Location)> {
        let id = self.named_declaration(name)?;
        match &self.sources[id.file].declarations[id.index] {
            Declaration::Type(binding) | Declaration::Const(binding) => {
                let at = Location {
                    file: id.file,
                    id: binding.initializer,
                };
                Some((id, at))
            }
            _ => None,
        }
    }
    /// Whether a function that makes types has functions that take its next argument. Anything
    /// that isn't known could.
    fn takes_argument(&self, callee: Location, seen: &mut Seen) -> bool {
        let (callee, position) = self.applied(callee);
        if matches!(
            self.definition_of_name(callee),
            Some(Definition::Builtin(Builtin::Io | Builtin::Ref))
        ) {
            return false;
        }
        let Some((id, _)) = self.type_initializer(callee) else {
            return true;
        };
        if !seen.arguments.insert((id, position)) {
            return false;
        }
        self.parameter(callee, position)
            .is_none_or(|(name, body)| self.takes(body, Target::Argument(name), seen))
    }
    /// The function at the start of `F(A)(B)`, and how many arguments it has there.
    pub(crate) fn applied(&self, mut callee: Location) -> (Location, usize) {
        let mut position = 0;
        loop {
            match self.kind(callee) {
                ExprKind::Group { expression, .. } => callee = callee.sibling(*expression),
                ExprKind::Call { callee: inner, .. } => {
                    callee = callee.sibling(*inner);
                    position += 1;
                }
                _ => return (callee, position),
            }
        }
    }
    /// The name of an argument of a function that makes types, and the body that can use it.
    pub(crate) fn parameter(
        &self,
        function: Location,
        mut position: usize,
    ) -> Option<(Location, Location)> {
        let (_, mut at) = self.type_initializer(function)?;
        loop {
            match self.kind(at) {
                ExprKind::Group { expression, .. } => at = at.sibling(*expression),
                ExprKind::Closure { body, .. } if position > 0 => {
                    at = at.sibling(*body);
                    position -= 1;
                }
                ExprKind::Closure {
                    parameter, body, ..
                } => {
                    let mut name = at.sibling(*parameter);
                    while let ExprKind::Group { expression, .. }
                    | ExprKind::Typed { expression, .. } = self.kind(name)
                    {
                        name = name.sibling(*expression);
                    }
                    return Some((name, at.sibling(*body)));
                }
                _ => return None,
            }
        }
    }
    fn definition_of_name(&self, at: Location) -> Option<Definition> {
        matches!(self.kind(at), ExprKind::Name(_))
            .then(|| self.definition(at))
            .flatten()
    }
}
