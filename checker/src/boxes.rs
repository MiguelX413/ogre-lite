//! Finds types that contain themselves without a `Box`, such as `type List := Unit ⨿ U8 × List;`.
//! Each value would have another one inside it, so no fixed size would be enough.

use crate::classes::DeclarationId;
use crate::conversions::type_binding;
use crate::declarations::{Checker, PRELUDE};
use crate::diagnostics::DiagnosticKind;
use crate::value::Location;
use ast::{Declaration, ExprId, ExprKind, UnaryOp};
use resolver::{Builtin, Definition};
use std::collections::HashSet;

/// What to look for in a type.
#[derive(Copy, Clone, Debug)]
enum Target {
    Type(DeclarationId),
    /// The argument of a function that makes types.
    Argument(Location),
}

/// A declaration, or one of its arguments by position.
type Place = (DeclarationId, Option<usize>);

#[derive(Default)]
struct Search {
    seen: HashSet<Place>,
    /// The declarations that contain the type, and the arguments that end up in a type.
    found: HashSet<Place>,
}

impl Checker<'_> {
    /// Reports a type whose values would contain values of the same type.
    pub(crate) fn check_size(&mut self, id: DeclarationId, name: ExprId) {
        let Declaration::Type(binding) = self.declaration(id.file, id.index) else {
            return;
        };
        let at = self.at(binding.initializer);
        let mut search = Search::default();
        // A type that leads back to itself can cut off the search before everything is found, so this
        // repeats until nothing new turns up.
        let contains_itself = loop {
            let found = search.found.len();
            search.seen.clear();
            if self.stores(at, Target::Type(id), &mut search) {
                break true;
            }
            if search.found.len() == found {
                break false;
            }
        };
        if contains_itself && let ExprKind::Name(found) = self.kind(self.at(name)) {
            let ty = found.text.to_owned();
            self.report(DiagnosticKind::ContainsItself { ty }, self.span(name));
        }
    }
    /// Whether values of a type have the target inside them, other than in a `Box`.
    fn stores(&self, at: Location, target: Target, search: &mut Search) -> bool {
        let inner: Vec<ExprId> = match self.kind(at) {
            // Functions, actions and borrowed values are stored like a `Box`.
            ExprKind::Unary {
                op: UnaryOp::Borrow,
                ..
            }
            | ExprKind::Arrow { .. }
            | ExprKind::ForAll { .. }
            | ExprKind::Is { .. }
            | ExprKind::Associated { .. } => Vec::new(),
            ExprKind::Where { base: inner, .. }
            | ExprKind::Typed { ty: inner, .. }
            | ExprKind::Group {
                expression: inner, ..
            }
            | ExprKind::Closure { body: inner, .. } => vec![*inner],
            ExprKind::If {
                then_branch,
                else_branch,
                ..
            } => {
                let other = else_branch.as_ref().map(|branch| branch.expression);
                std::iter::once(*then_branch).chain(other).collect()
            }
            ExprKind::Compound { parts, .. } => parts.clone(),
            ExprKind::Call { callee, argument } => {
                let (callee, argument) = (at.sibling(*callee), at.sibling(*argument));
                return crate::grow(|| {
                    self.stores(callee, target, search)
                        || self.stores(argument, target, search)
                            && self.stores_argument(callee, 0, search)
                });
            }
            ExprKind::Name(_) => return self.name_stores(at, target, search),
            _ => {
                let names = self.sources[at.file].ast.within(at.id);
                names
                    .filter(|(_, expression)| matches!(expression.kind, ExprKind::Name(_)))
                    .map(|(id, _)| id)
                    .collect()
            }
        };
        crate::grow(|| {
            inner
                .into_iter()
                .any(|id| self.stores(at.sibling(id), target, search))
        })
    }
    fn name_stores(&self, name: Location, target: Target, search: &mut Search) -> bool {
        let id = match target {
            Target::Type(id) => id,
            Target::Argument(argument) => {
                return matches!(self.definition(name), Some(Definition::Local(id))
                    if name.sibling(id) == argument);
            }
        };
        let Some((named, at)) = self.type_initializer(name) else {
            return false;
        };
        let place = (named, None);
        if named == id || search.found.contains(&place) {
            return true;
        }
        let stores = search.seen.insert(place) && self.stores(at, target, search);
        if stores {
            search.found.insert(place);
        }
        stores
    }
    /// Whether the types that a function makes have an argument inside them, other than in a `Box`.
    /// It is the next argument after the ones that are already there and the skipped ones. Anything
    /// that isn't known could have it.
    fn stores_argument(&self, callee: Location, skipped: usize, search: &mut Search) -> bool {
        let (callee, position) = self.applied(callee);
        let position = position + skipped;
        if self.is_indirect(callee) {
            return false;
        }
        let Some((id, initializer)) = self.type_initializer(callee) else {
            return true;
        };
        let place = (id, Some(position));
        if search.found.contains(&place) {
            return true;
        }
        if !search.seen.insert(place) {
            return false;
        }
        let stores = crate::grow(|| match self.kind(self.applied(initializer).0) {
            // Another name for a function, possibly with some of its arguments.
            ExprKind::Name(_) => self.stores_argument(initializer, position, search),
            _ => self
                .parameter(callee, position)
                .is_none_or(|(name, body)| self.stores(body, Target::Argument(name), search)),
        });
        if stores {
            search.found.insert(place);
        }
        stores
    }
    /// Whether this is `Box`, `IO` or `Ref`, whose values are somewhere else in memory.
    fn is_indirect(&self, name: Location) -> bool {
        match self.named_declaration(name) {
            Some(id) => id.file == PRELUDE && id.index == self.standard("Box", type_binding),
            None => {
                matches!(self.kind(name), ExprKind::Name(_))
                    && matches!(
                        self.definition(name),
                        Some(Definition::Builtin(Builtin::Io | Builtin::Ref))
                    )
            }
        }
    }
}
