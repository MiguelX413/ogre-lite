//! Checks `∀`, and picks what it stands for at each use.

use crate::choices::Choices;
use crate::classes::Constraint;
use crate::constraints::Constrained;
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::entailment::Answer;
use crate::erased::Role;
use crate::evaluate::{Stop, variable};
use crate::infer::universe;
use crate::numbers::ObligationKind;
use crate::operators::boolean_type;
use crate::value::{Environment, ForAll, Lazy, Location, Value, ValueRef, Variable};
use ast::{BinaryOp, ExprId, ExprKind};
use std::rc::Rc;

/// What comes between `∀` and the dot.
pub(crate) struct Quantified {
    pub(crate) name: Location,
    /// The type after the name, as in `∀(n: Nat).`
    pub(crate) kind: Option<Location>,
    /// The conditions about classes.
    pub(crate) conditions: Vec<Location>,
    /// The name with its type, which the other conditions are about.
    subject: Location,
    /// The conditions about values, as in `∀(n: Nat) where n != 0.`
    limits: Vec<Location>,
}

impl Quantified {
    /// The type of the name with the conditions about its value.
    fn limited(&self, kind: ValueRef, environment: &Environment) -> ValueRef {
        self.limits.iter().fold(kind, |base, condition| {
            Rc::new(Value::Where(Constrained {
                base,
                subject: self.subject,
                condition: *condition,
                environment: environment.clone(),
            }))
        })
    }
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
        let subject = at;
        let (mut classes, mut limits) = (Vec::new(), Vec::new());
        while let Some(at) = conditions.pop() {
            match self.kind(at) {
                ExprKind::Group { expression, .. } => conditions.push(at.sibling(*expression)),
                ExprKind::Binary {
                    op: BinaryOp::AndAnd,
                    left,
                    right,
                    ..
                } => conditions.extend([at.sibling(*right), at.sibling(*left)]),
                _ if self.mentions_class(at) => classes.push(at),
                _ => limits.push(at),
            }
        }
        let (name, kind) = match self.named_type(at) {
            Some((name, kind)) => (name, Some(kind)),
            None => (at, None),
        };
        matches!(self.kind(name), ExprKind::Name(_)).then_some(Quantified {
            name,
            kind,
            conditions: classes,
            subject,
            limits,
        })
    }
    fn mentions_class(&self, at: Location) -> bool {
        let ast = self.sources[at.file].ast;
        let mut inside = ast.within(at.id);
        inside.any(|(_, expression)| matches!(expression.kind, ExprKind::Is { .. }))
    }
    /// Checks a name after `∀` or in the kind of a class, and leaves it in scope. Returns its
    /// type.
    pub(crate) fn introduce_limited(
        &mut self,
        quantified: &Quantified,
        kind: &ValueRef,
    ) -> ValueRef {
        let name = quantified.name;
        let outer = self.context.environment.clone();
        self.introduce(name, kind, variable(name));
        for limit in &quantified.limits {
            self.condition(limit.id);
            self.note_erased(limit.id, Role::Condition, &boolean_type());
            self.given(limit.id, true);
        }
        let limited = quantified.limited(Rc::clone(kind), &outer);
        self.locals.insert(name, Rc::clone(&limited));
        self.check_conditions(&quantified.conditions);
        limited
    }
    /// Checks a `∀` type and returns the level of its universe.
    pub(crate) fn for_all(&mut self, binder: ExprId, body: ExprId) -> ValueRef {
        let outer = self.context.environment.clone();
        let assumptions = Rc::clone(&self.context.assumptions);
        let Some((quantified, kind)) = self.introduce_quantified(binder) else {
            return Rc::new(Value::Unknown);
        };
        let level = self.level(body);
        self.settle_kind(&kind);
        self.require_mention(quantified.name, body);
        self.context.environment = outer;
        self.context.assumptions = assumptions;
        universe(level)
    }
    /// Checks what comes between `∀` and the dot. This leaves the name in scope, with what the
    /// conditions say about it. Its kind can stay open, since `∀M. M(U8)` only shows later that
    /// `M` is a function.
    pub(crate) fn introduce_quantified(
        &mut self,
        binder: ExprId,
    ) -> Option<(Quantified, ValueRef)> {
        let Some(quantified) = self.quantified(self.at(binder)) else {
            self.note_unknown();
            return None;
        };
        let name = quantified.name;
        let kind = if let Some(kind) = quantified.kind {
            self.type_value(kind.id).1
        } else {
            if !quantified.limits.is_empty() {
                self.report(DiagnosticKind::TypeNeeded, self.span(name.id));
                return None;
            }
            self.open_type(self.span(name.id))
        };
        let kind = self.introduce_limited(&quantified, &kind);
        Some((quantified, kind))
    }
    /// Makes whatever a kind leaves open a type, as for the `A` in `∀M. ∀A. M(A)`.
    pub(crate) fn settle_kind(&mut self, kind: &ValueRef) {
        let mut pending = vec![Rc::clone(kind)];
        while let Some(kind) = pending.pop() {
            match &*self.force(&kind) {
                Value::Meta(meta) => {
                    self.decide(*meta, &universe(1));
                }
                Value::Function {
                    parameter, result, ..
                } => {
                    pending.extend([Rc::clone(parameter), Rc::clone(result)]);
                }
                _ => {}
            }
        }
    }
    /// Reports a name that no use of the type could decide, as in `∀T. U8`.
    fn require_mention(&mut self, name: Location, body_id: ExprId) {
        if self.has_failed() {
            return;
        }
        let body = self.value(body_id);
        let is_unclear = self.any(&body, &|value| {
            matches!(value, Value::Later | Value::Unknown)
        });
        if !is_unclear && !self.depends_on(self.at(body_id), &body, &[name]) {
            self.report(DiagnosticKind::UnusedQuantifier, self.span(name.id));
        }
    }
    pub(crate) fn evaluate_for_all(
        &mut self,
        binder: Location,
        body: Location,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let Some(quantified) = self.quantified(binder) else {
            return Ok(Rc::new(Value::Unknown));
        };
        let name = quantified.name;
        // The type of the name can use the names before it.
        let kind = match quantified.kind {
            Some(kind) => {
                let kind = self.evaluate(kind, environment)?;
                Some(quantified.limited(kind, environment))
            }
            None => self.locals.get(&name).cloned(),
        };
        let conditions = quantified.conditions;
        let inner = environment.with(name, variable(name));
        let mut constraints = Vec::new();
        for condition in &conditions {
            match self.constraints(*condition, &inner)? {
                Some(found) => constraints.extend(found),
                // This was reported at the condition.
                None => return Ok(Rc::new(Value::Unknown)),
            }
        }
        let shown = self.evaluate(body, &inner)?;
        Ok(Rc::new(Value::ForAll(ForAll {
            name,
            kind: kind.unwrap_or_else(|| universe(1)),
            conditions,
            constraints,
            shown,
            body,
            environment: environment.clone(),
        })))
    }
    /// The type after the dot and the conditions before it, for a certain value of the name.
    /// Problems were already reported where the type was written, except for too many steps,
    /// which are reported at the end.
    fn choose(&mut self, for_all: &ForAll, choice: &ValueRef) -> (ValueRef, Vec<Constraint>) {
        let choice = Lazy::Ready(Rc::clone(choice));
        let environment = for_all.environment.with(for_all.name, choice);
        let body = self.evaluate(for_all.body, &environment);
        let mut constraints = Vec::new();
        for condition in &for_all.conditions {
            if let Ok(Some(found)) = self.constraints(*condition, &environment) {
                constraints.extend(found);
            }
        }
        let body = body.unwrap_or_else(|_| Rc::new(Value::Unknown));
        (body, constraints)
    }
    /// Leaves open what each leading `∀` stands for, to be decided by how the value is used.
    pub(crate) fn instantiate(&mut self, id: ExprId, ty: ValueRef) -> ValueRef {
        let span = self.span(id);
        let mut ty = ty;
        while let Value::ForAll(for_all) = &*self.normal(&ty) {
            let choice = if self.is_lifetime_type(&for_all.kind) {
                self.open_lifetime()
            } else {
                self.open_type(span)
            };
            self.require(
                &for_all.kind,
                span,
                ObligationKind::Chosen(Rc::clone(&choice), self.context.environment.clone()),
            );
            let choices = self.choices_at(id);
            choices.decided.push(for_all.name);
            choices.chosen.push(Rc::clone(&choice));
            let (body, constraints) = self.choose(for_all, &choice);
            for constraint in constraints {
                let at = self.at(id);
                self.needed.entry(at).or_default().push(constraint.clone());
                self.require_instance(constraint, span);
            }
            ty = body;
        }
        ty
    }
    fn choices_at(&mut self, id: ExprId) -> &mut Choices {
        let at = self.at(id);
        Rc::make_mut(self.choices.entry(at).or_default())
    }
    /// Checks a value that must work for whatever the name stands for.
    pub(crate) fn check_for_all(&mut self, id: ExprId, for_all: &ForAll) {
        let outer = self.context.environment.clone();
        self.choices_at(id).names.push(for_all.name);
        let choice = self.fixed(for_all.name);
        let (ty, constraints) = self.choose(for_all, &choice);
        let assumptions = Rc::clone(&self.context.assumptions);
        self.assume(constraints);
        // The value can use the name too.
        self.locals.insert(for_all.name, Rc::clone(&for_all.kind));
        self.context.environment = outer.with(for_all.name, Lazy::Ready(Rc::clone(&choice)));
        // Its conditions can be about the names before it too.
        self.given_by(&for_all.kind, &choice);
        self.check(id, &ty);
        self.context.environment = outer;
        self.context.assumptions = assumptions;
    }
    /// Something that is only equal to itself, for a name that can stand for anything.
    pub(crate) fn fixed(&mut self, name: Location) -> ValueRef {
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
        let (left, left_given) = self.choose(left, &choice);
        let (right, right_given) = self.choose(right, &choice);
        self.implies(&left_given, &right_given)
            && self.implies(&right_given, &left_given)
            && self.unify(&left, &right)
    }
    /// Whether some conditions are enough for others.
    fn implies(&mut self, given: &[Constraint], needed: &[Constraint]) -> bool {
        if needed.is_empty() {
            return true;
        }
        let assumptions = Rc::clone(&self.context.assumptions);
        self.assume(given.to_vec());
        let holds = needed
            .iter()
            .all(|constraint| self.has_instance(constraint) != Answer::No);
        self.context.assumptions = assumptions;
        holds
    }
}
