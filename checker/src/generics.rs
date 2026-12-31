//! Checks `∀`, and picks what it stands for at each use.

use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::evaluate::{Stop, variable};
use crate::infer::universe;
use crate::value::{Environment, ForAll, Lazy, Location, Value, ValueRef, Variable};
use ast::{ExprId, ExprKind};
use std::rc::Rc;
use syntax::Span;

/// What comes between `∀` and the dot.
pub(crate) struct Quantified {
    pub(crate) name: Location,
    /// The type after the name, as in `∀(n: Nat).`
    kind: Option<Location>,
    pub(crate) conditions: Vec<Location>,
}

impl Checker<'_> {
    /// Reads the part before the dot, unless it has a syntax error.
    pub(crate) fn quantified(&self, binder: Location) -> Option<Quantified> {
        let mut at = binder;
        let mut conditions = Vec::new();
        while let ExprKind::Where {
            base, condition, ..
        } = self.kind(at)
        {
            conditions.push(at.sibling(*condition));
            at = at.sibling(*base);
        }
        conditions.reverse();
        let (name, kind) = match self.named_type(at) {
            Some((name, kind)) => (name, Some(kind)),
            None => (at, None),
        };
        matches!(self.kind(name), ExprKind::Name(_)).then_some(Quantified {
            name,
            kind,
            conditions,
        })
    }
    /// Checks a `∀` type and returns the level of its universe.
    pub(crate) fn for_all(&mut self, binder: ExprId, body: ExprId) -> ValueRef {
        let Some(Quantified {
            name,
            kind,
            conditions,
        }) = self.quantified(self.at(binder))
        else {
            self.note_unknown();
            return Rc::new(Value::Unknown);
        };
        let outer = self.context.environment.clone();
        let kind = if let Some(kind) = kind {
            self.type_value(kind.id).1
        } else {
            // `∀M. M(U8)` shows that `M` is a function.
            self.open_type(self.span(name.id))
        };
        self.introduce(name, &kind, variable(name));
        if let [condition, ..] = conditions[..] {
            self.note_later(self.span(condition.id));
        }
        let level = self.level(body);
        self.settle_kind(&kind);
        self.require_mention(name, body);
        self.context.environment = outer;
        universe(level)
    }
    /// Makes whatever a kind leaves open a type, as for the `A` in `∀M. ∀A. M(A)`.
    fn settle_kind(&mut self, kind: &ValueRef) {
        let mut pending = vec![Rc::clone(kind)];
        while let Some(kind) = pending.pop() {
            match &*self.force(&kind) {
                Value::Meta(meta) => {
                    self.decide(*meta, &universe(1));
                }
                Value::Function { parameter, result } => {
                    pending.extend([Rc::clone(parameter), Rc::clone(result)]);
                }
                _ => {}
            }
        }
    }
    /// Reports a name that no use of the type could decide, as in `∀T. U8`.
    fn require_mention(&mut self, name: Location, body: ExprId) {
        if self.has_failed() {
            return;
        }
        let body = self.value(body);
        let is_unclear = self.any(&body, &|value| {
            matches!(value, Value::Later | Value::Unknown)
        });
        if !is_unclear && !self.mentions(&body, &[name]) {
            self.report(DiagnosticKind::UnusedQuantifier, self.span(name.id));
        }
    }
    pub(crate) fn evaluate_for_all(
        &mut self,
        binder: Location,
        body: Location,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let Some(Quantified {
            name, conditions, ..
        }) = self.quantified(binder)
        else {
            return Ok(Rc::new(Value::Unknown));
        };
        if !conditions.is_empty() {
            return Ok(Rc::new(Value::Later));
        }
        let kind = self.locals.get(&name).cloned();
        let shown = self.evaluate(body, &environment.with(name, variable(name)))?;
        Ok(Rc::new(Value::ForAll(ForAll {
            name,
            kind: kind.unwrap_or_else(|| universe(1)),
            shown,
            body,
            environment: environment.clone(),
        })))
    }
    /// The type after the dot, for a certain value of the name.
    pub(crate) fn choose(&mut self, for_all: &ForAll, choice: ValueRef, span: Span) -> ValueRef {
        let environment = for_all.environment.with(for_all.name, Lazy::Ready(choice));
        let body = self.evaluate(for_all.body, &environment);
        self.or_report(body, span)
    }
    /// Leaves open what each leading `∀` stands for, to be decided by how the value is used.
    pub(crate) fn instantiate(&mut self, ty: ValueRef, span: Span) -> ValueRef {
        let mut ty = ty;
        while let Value::ForAll(for_all) = &*self.normal(&ty) {
            let choice = self.open_type(span);
            ty = self.choose(for_all, choice, span);
        }
        ty
    }
    /// Checks a value that must work for whatever the name stands for.
    pub(crate) fn check_for_all(&mut self, id: ExprId, for_all: &ForAll) {
        let outer = self.context.environment.clone();
        let choice = self.fixed(for_all.name);
        let ty = self.choose(for_all, Rc::clone(&choice), self.span(id));
        // The value can use the name too.
        self.locals.insert(for_all.name, Rc::clone(&for_all.kind));
        self.context.environment = outer.with(for_all.name, Lazy::Ready(choice));
        self.check(id, &ty);
        self.context.environment = outer;
    }
    /// Something that is only equal to itself, for a name that can stand for anything.
    fn fixed(&mut self, name: Location) -> ValueRef {
        self.variables += 1;
        Rc::new(Value::Variable(Variable {
            name,
            number: self.variables,
            birth: self.metas.len(),
        }))
    }
    /// Whether two `∀` types are the same apart from their names.
    pub(crate) fn unify_for_all(&mut self, left: &ForAll, right: &ForAll) -> bool {
        if !self.unify(&left.kind, &right.kind) {
            return false;
        }
        let choice = self.fixed(left.name);
        let mut bodies = [left, right].map(|for_all| {
            let choice = Lazy::Ready(Rc::clone(&choice));
            let environment = for_all.environment.with(for_all.name, choice);
            // A width that isn't valid was reported where the type was written, and too many
            // steps are reported at the end.
            let body = self.evaluate(for_all.body, &environment);
            body.unwrap_or_else(|_| Rc::new(Value::Unknown))
        });
        let [first, second] = &mut bodies;
        self.unify(first, second)
    }
}
