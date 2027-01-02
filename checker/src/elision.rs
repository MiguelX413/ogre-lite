//! Works out the lifetimes that function types leave out, from how they are written.
//!
//! Each `&` in an argument lasts for a time of its own. One in a result lasts as long as the
//! arguments before it, if only one of their lifetimes fits. Anything else has to name it.

use crate::declarations::Source;
use crate::value::Location;
use ast::{Ast, Declaration, ExprId, ExprKind, StmtKind, UnaryOp};
use resolver::{Builtin, Definition, Resolution};
use std::collections::{HashMap, HashSet};

/// How long an `&` in a function type lasts.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum Elided {
    /// This is in an argument, so the caller decides.
    Argument,
    /// As long as this `&`, or as this named lifetime.
    LikeThis(ExprId),
    /// Nothing before it has a lifetime.
    Missing,
    /// Several lifetimes could fit.
    Several,
}

struct Search<'a> {
    ast: &'a Ast<'a>,
    resolution: &'a Resolution,
    /// The names of lifetimes, as in `∀(a: Lifetime)`.
    lifetimes: HashSet<ExprId>,
    found: HashMap<ExprId, Elided>,
    /// The function types that are the result of another one.
    results: HashSet<ExprId>,
}

/// The lifetimes that are left out in a file.
pub(crate) fn elided(source: &Source<'_>) -> HashMap<ExprId, Elided> {
    let mut search = Search {
        ast: source.ast,
        resolution: source.resolution,
        lifetimes: HashSet::new(),
        found: HashMap::new(),
        results: HashSet::new(),
    };
    for (_, expression) in source.ast.iter() {
        if let ExprKind::Typed { expression, ty, .. } = &expression.kind
            && search.resolution.definition(*ty) == Some(Definition::Builtin(Builtin::Lifetime))
        {
            search.lifetimes.insert(*expression);
        }
    }
    for (_, expression) in source.ast.iter() {
        if let ExprKind::Block { statements, .. } = &expression.kind {
            for statement in statements {
                let statement = source.ast.statement(*statement).expect("in this file");
                if let StmtKind::Type(binding) = &statement.kind {
                    search.results_of(binding.initializer, &[]);
                }
            }
        }
    }
    for declaration in source.declarations {
        match declaration {
            Declaration::Type(binding) | Declaration::Class(binding) => {
                search.results_of(binding.initializer, &[]);
            }
            // An instance for `&T` works for any lifetime.
            Declaration::Instance(binding) => search.argument(binding.pattern, &mut Vec::new()),
            Declaration::Inherited(inherited) => search.argument(inherited.head, &mut Vec::new()),
            Declaration::Const(_) => {}
        }
    }
    // A function type comes after those inside it.
    let expressions: Vec<_> = source.ast.iter().collect();
    for (id, expression) in expressions.into_iter().rev() {
        if matches!(expression.kind, ExprKind::Arrow { .. }) && !search.results.contains(&id) {
            search.results_of(id, &[]);
        }
    }
    search.found
}

impl<'a> Search<'a> {
    fn kind(&self, id: ExprId) -> &'a ExprKind<'a> {
        &self.ast.get(id).expect("expression in this file").kind
    }
    /// The parts of a type whose values are in the values of the type.
    fn parts(&self, id: ExprId) -> Vec<ExprId> {
        match self.kind(id) {
            ExprKind::Group { expression, .. } => vec![*expression],
            ExprKind::Typed { ty, .. } => vec![*ty],
            ExprKind::Compound { parts, .. } => parts.clone(),
            ExprKind::Call { callee, argument } => vec![*callee, *argument],
            ExprKind::Where { base, .. } => vec![*base],
            ExprKind::Unary {
                op: UnaryOp::Borrow,
                operand,
                ..
            } => vec![*operand],
            ExprKind::ForAll { body, .. } | ExprKind::Closure { body, .. } => vec![*body],
            _ => Vec::new(),
        }
    }
    /// Adds the lifetimes in the type of an argument.
    fn argument(&mut self, id: ExprId, found: &mut Vec<ExprId>) {
        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            let lifetime = match self.kind(id) {
                ExprKind::Unary {
                    op: UnaryOp::Borrow,
                    ..
                } => Some(id),
                ExprKind::Name(_) => match self.resolution.definition(id) {
                    Some(Definition::Local(name)) if self.lifetimes.contains(&name) => Some(name),
                    _ => None,
                },
                _ => None,
            };
            if lifetime == Some(id) {
                self.found.insert(id, Elided::Argument);
            }
            if let Some(lifetime) = lifetime
                && !found.contains(&lifetime)
            {
                found.push(lifetime);
            }
            pending.extend(self.parts(id));
        }
    }
    /// Gives each `&` in a result the lifetime that is before it.
    fn results_of(&mut self, id: ExprId, before: &[ExprId]) {
        let mut pending = vec![(id, before.to_vec())];
        while let Some((id, mut before)) = pending.pop() {
            match self.kind(id) {
                ExprKind::Arrow {
                    parameter, result, ..
                } => {
                    self.results.insert(id);
                    self.argument(*parameter, &mut before);
                    pending.push((*result, before));
                    continue;
                }
                ExprKind::Unary {
                    op: UnaryOp::Borrow,
                    ..
                } => {
                    let elided = match before[..] {
                        [] => Elided::Missing,
                        [only] => Elided::LikeThis(only),
                        _ => Elided::Several,
                    };
                    self.found.insert(id, elided);
                }
                _ => {}
            }
            let parts = self.parts(id).into_iter();
            pending.extend(parts.map(|part| (part, before.clone())));
        }
    }
}

impl crate::declarations::Checker<'_> {
    /// What a type leaves out about how long an `&` in it lasts.
    pub(crate) fn elided(&self, at: Location) -> Option<Elided> {
        self.elided[at.file].get(&at.id).copied()
    }
}
