//! Checks types such as `(n: U24) where n != 0`.

use crate::arithmetic::Formula;
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::entailment::Answer;
use crate::erased::Role;
use crate::facts::{Proof, Terms};
use crate::numbers::ObligationKind;
use crate::operators::truth;
use crate::proofs::Claim;
use crate::stuck::Step;
use crate::value::{EntryKind, Environment, Lazy, Location, Value, ValueRef};
use ast::{ExprId, ExprKind};
use std::rc::Rc;
use syntax::Span;

/// The values of a type for which a condition is true.
#[derive(Clone, Debug)]
pub(crate) struct Constrained {
    /// This can be constrained too.
    pub(crate) base: ValueRef,
    /// The type before `where` as it was written, which names the value or its parts.
    pub(crate) subject: Location,
    pub(crate) condition: Location,
    pub(crate) environment: Environment,
}

impl Checker<'_> {
    /// The type under any conditions.
    pub(crate) fn unconstrained(&mut self, ty: &ValueRef) -> ValueRef {
        let mut ty = self.normal(ty);
        while let Value::Where(constrained) = &*ty {
            ty = self.normal(&constrained.base);
        }
        ty
    }
    /// A type before any `where`, as it was written.
    pub(crate) fn before_where(&self, mut at: Location) -> Location {
        while let ExprKind::Where { base, .. } = self.kind(at) {
            at = at.sibling(*base);
        }
        at
    }
    /// The condition of a constrained type for a certain value, before it is computed.
    fn condition_for(&mut self, constrained: &Constrained, value: &ValueRef) -> Lazy {
        let subject = self.before_where(constrained.subject);
        let environment = self.with_subject(subject, &constrained.environment, value);
        Lazy::Waiting(constrained.condition, environment)
    }
    /// The conditions that a type has for a certain value, including those of the `type`s
    /// and other constrained types in it.
    pub(crate) fn conditions_for(&mut self, ty: &ValueRef, value: &ValueRef) -> Vec<Lazy> {
        let mut found = Vec::new();
        let mut ty = self.normal(ty);
        while self.step() {
            ty = match &*ty {
                Value::Where(constrained) => {
                    found.push(self.condition_for(constrained, value));
                    self.normal(&constrained.base)
                }
                Value::Borrow { inner, .. } => self.normal(inner),
                Value::New {
                    definition,
                    arguments,
                } => match self.contents(definition, arguments) {
                    Ok(contents) => self.normal(&contents),
                    Err(_) => break,
                },
                _ => break,
            };
        }
        found
    }
    /// The statement that a value meets the conditions of its type, or that it doesn't.
    pub(crate) fn meets(
        &mut self,
        terms: &mut Terms,
        ty: &ValueRef,
        value: &ValueRef,
        holds: bool,
    ) -> Formula {
        let conditions = self.conditions_for(ty, value).into_iter();
        let formulas = conditions.map(|condition| {
            let condition = self.compute_lazy(&condition);
            self.formula(terms, condition, holds)
        });
        if holds {
            Formula::All(formulas.collect())
        } else {
            Formula::Any(formulas.collect())
        }
    }

    /// Whether a value meets the conditions of its type, if that can be computed.
    pub(crate) fn meets_directly(&mut self, ty: &ValueRef, value: &ValueRef) -> Option<bool> {
        let mut all = Some(true);
        for condition in self.conditions_for(ty, value) {
            let result = self.attempt(|checker| checker.compute_lazy(&condition));
            match result.and_then(|result| truth(&self.force(&result))) {
                Some(true) => {}
                Some(false) => return Some(false),
                None => all = None,
            }
        }
        all
    }
    /// Requires the value of an expression to meet the conditions of a type.
    pub(crate) fn require_conditions(&mut self, id: ExprId, ty: &ValueRef) {
        self.note_erased(id, Role::Mentioned, ty);
        let environment = self.context.environment.clone();
        let claim = Claim::Meets(id);
        self.require(
            ty,
            self.span(id),
            ObligationKind::Proven(claim, environment),
        );
    }
    pub(crate) fn prove_conditions(
        &mut self,
        ty: &ValueRef,
        span: Span,
        id: ExprId,
        environment: &Environment,
    ) {
        let at = self.at(id);
        // A value of the same type needs no proof.
        if let Some(found) = self.promised.get(&at).cloned()
            && self.is_same(&[Rc::clone(ty)], &[found])
        {
            return;
        }
        let value = self.attempt(|checker| checker.evaluate(at, environment));
        self.prove_meets(ty, span, value, environment);
    }
    /// Reports a value that doesn't meet the conditions of a type, or might not.
    pub(crate) fn prove_meets(
        &mut self,
        ty: &ValueRef,
        span: Span,
        value: Option<ValueRef>,
        environment: &Environment,
    ) {
        let value = value.unwrap_or_else(|| Rc::new(Value::Later));
        let proof = self.find_proof(environment, |checker, terms| {
            checker.meets(terms, ty, &value, false)
        });
        // Even something false is proven where the code can't be reached.
        let is_false = proof != Proof::Found && self.meets_directly(ty, &value) == Some(false);
        let ty = self.show(ty);
        if is_false {
            return self.report(DiagnosticKind::UnmetCondition { ty }, span);
        }
        self.require_proof(proof, DiagnosticKind::MaybeUnmetCondition { ty }, span);
    }
    /// Checks what a name in `∀` stands for, once that is decided.
    pub(crate) fn check_choice(
        &mut self,
        ty: &ValueRef,
        span: Span,
        choice: &ValueRef,
        environment: &Environment,
    ) {
        let choice = self.force(choice);
        // Something generic treats all values of the type as if they had one layout.
        if matches!(*self.unconstrained(ty), Value::Universe(_)) && self.has_open_layout(&choice) {
            let ty = self.show(&choice);
            return self.report(DiagnosticKind::OpenLayout { ty }, span);
        }
        if matches!(*self.normal(ty), Value::Where(_))
            && !matches!(*choice, Value::Meta(_) | Value::Unknown)
        {
            self.prove_meets(ty, span, Some(choice), environment);
        }
    }
    /// Whether a value meets the conditions of its type, without reporting anything.
    pub(crate) fn can_choose(&mut self, ty: &ValueRef, choice: &ValueRef) -> Answer {
        let choice = self.force(choice);
        if !matches!(*self.normal(ty), Value::Where(_)) {
            return Answer::Yes;
        }
        if matches!(*choice, Value::Meta(_) | Value::Unknown) {
            return Answer::Open;
        }
        match self.meets_directly(ty, &choice) {
            Some(true) => return Answer::Yes,
            Some(false) => return Answer::No,
            None => {}
        }
        let proof = self.find_proof(&Environment::default(), |checker, terms| {
            checker.meets(terms, ty, &choice, false)
        });
        if proof == Proof::Found {
            Answer::Yes
        } else {
            Answer::Later
        }
    }
    /// Whether two constrained types have the same values, if their bases do.
    pub(crate) fn have_same_conditions(&mut self, left: &ValueRef, right: &ValueRef) -> bool {
        self.implies_conditions(left, right) && self.implies_conditions(right, left)
    }
    fn implies_conditions(&mut self, given: &ValueRef, needed: &ValueRef) -> bool {
        let (Value::Where(first), Value::Where(second)) = (&**given, &**needed) else {
            return false;
        };
        if first.condition == second.condition
            && self.is_same_environment(&first.environment, &second.environment)
        {
            return true;
        }
        let value = self.fixed(first.subject);
        let proof = self.find_proof(&Environment::default(), |checker, terms| {
            Formula::All(vec![
                checker.meets(terms, given, &value, true),
                checker.meets(terms, needed, &value, false),
            ])
        });
        self.saw_later |= proof == Proof::Later;
        proof != Proof::NotFound
    }

    /// Remembers that the value of a pattern meets the conditions of its type.
    pub(crate) fn given_by_type(&mut self, pattern: ExprId, ty: &ValueRef) {
        let value = self.pattern_value(self.at(pattern));
        self.given_by(ty, &value);
    }
    /// Remembers that the value of an expression meets the conditions of its type.
    pub(crate) fn given_by_value(&mut self, id: ExprId, ty: &ValueRef) {
        if matches!(*self.normal(ty), Value::Where(_)) {
            let value = self.value_or_later(id);
            self.given_by(ty, &value);
        }
    }
    pub(crate) fn given_by(&mut self, ty: &ValueRef, value: &ValueRef) {
        for condition in self.conditions_for(ty, value) {
            self.context.environment = self.context.environment.given(condition, true);
        }
    }
    /// The value that fits a pattern, made from the names in it.
    pub(crate) fn pattern_value(&self, at: Location) -> ValueRef {
        if let Some(number) = self.number_in(at) {
            return Rc::new(Value::Number(number));
        }
        let parts = |elements: &[ExprId]| {
            let values = elements
                .iter()
                .map(|element| self.pattern_value(at.sibling(*element)));
            Rc::new(Value::Tuple(values.collect()))
        };
        match self.kind(at) {
            ExprKind::Name(_) | ExprKind::Discard => match crate::evaluate::variable(at) {
                Lazy::Ready(value) => value,
                _ => Rc::new(Value::Later),
            },
            ExprKind::Unit { .. } => parts(&[]),
            ExprKind::Group { expression, .. } if self.is_named_in(at.sibling(*expression)) => {
                parts(&[*expression])
            }
            ExprKind::Tuple { elements, .. } => parts(elements),
            ExprKind::Group { expression, .. }
            | ExprKind::Typed { expression, .. }
            | ExprKind::Named {
                value: expression, ..
            } => self.pattern_value(at.sibling(*expression)),
            ExprKind::Call { callee, argument } => {
                let contents = self.pattern_value(at.sibling(*argument));
                match self.members.get(&at.sibling(*callee)) {
                    Some(crate::members::Target::New) => contents,
                    Some(crate::members::Target::Case(index)) => Rc::new(Value::Case {
                        index: *index,
                        contents,
                    }),
                    _ => Rc::new(Value::Later),
                }
            }
            _ => Rc::new(Value::Later),
        }
    }

    /// Adds what the type of a call says about its result, if that isn't computed.
    pub(crate) fn with_promise(
        &mut self,
        at: Location,
        value: ValueRef,
        environment: &Environment,
    ) -> ValueRef {
        let Some(ty) = self.promised.get(&at).cloned() else {
            return value;
        };
        if !matches!(*value, Value::Stuck(_)) {
            return value;
        }
        // A type with names from around it could mean something else in another call.
        let ty = if self.is_closed(&ty) {
            Some(ty)
        } else {
            self.type_here(at, environment)
        };
        match ty {
            Some(ty) => Rc::new(Step::Promised(value, ty).into()),
            None => value,
        }
    }
    /// Whether the conditions of a type use nothing that isn't known.
    fn is_closed(&mut self, ty: &ValueRef) -> bool {
        let mut ty = self.normal(ty);
        while let Value::Where(constrained) = &*ty {
            let entries: Vec<_> = constrained.environment.entries().cloned().collect();
            for entry in entries {
                let EntryKind::Name(_, value) = &entry.kind else {
                    continue;
                };
                let Lazy::Ready(value) = value.borrow().clone() else {
                    return false;
                };
                if self.is_unclear(&value) {
                    return false;
                }
            }
            ty = self.normal(&constrained.base);
        }
        !self.is_unclear(&ty)
    }
    fn is_unclear(&mut self, value: &ValueRef) -> bool {
        self.any(value, &|value| {
            value.is_later() || matches!(value, Value::Variable(_) | Value::Meta(_))
        })
    }
    /// What the types of a value, and of the values it is a part of, say about it.
    pub(crate) fn promises(&mut self, terms: &mut Terms, value: &ValueRef) -> Vec<Formula> {
        let mut found = Vec::new();
        let mut value = self.force(value);
        loop {
            if let Some(ty) = self.type_of(&value)
                && terms.begin_promise(self, &value)
            {
                found.push(self.meets(terms, &ty, &value, true));
                terms.end_promise();
            }
            let Value::Stuck(stuck) = &*value else {
                return found;
            };
            value = match &stuck.step {
                Step::Part(base, _) | Step::Promised(base, _) => self.force(base),
                _ => return found,
            };
        }
    }
    /// The type of something that isn't known, if it can be found without checking it again.
    pub(crate) fn type_of(&mut self, value: &Value) -> Option<ValueRef> {
        match value {
            Value::Variable(variable) => self.locals.get(&variable.name).cloned(),
            Value::Apply { function, argument } => {
                let ty = self.type_of(&self.force(function))?;
                let ty = self.normal(&ty);
                self.result_of(&ty, argument)
            }
            Value::Stuck(stuck) => match &stuck.step {
                Step::Promised(_, ty) => Some(Rc::clone(ty)),
                Step::Part(base, index) => {
                    let mut ty = self.type_of(&self.force(base))?;
                    while self.step() {
                        ty = self.unconstrained(&ty);
                        ty = match &*ty {
                            Value::New {
                                definition,
                                arguments,
                            } => self.contents(definition, arguments).ok()?,
                            Value::Product(parts) => {
                                parts.get(*index)?;
                                return Some(self.part_type(parts, *index, base));
                            }
                            _ => return None,
                        };
                    }
                    None
                }
                _ => None,
            },
            _ => None,
        }
    }
}

/// A part of the value of a product.
pub(crate) fn part_of(value: &ValueRef, index: usize) -> ValueRef {
    match &**value {
        Value::Tuple(values) => values.get(index).cloned(),
        _ if value.is_open() => Some(Rc::new(Step::Part(Rc::clone(value), index).into())),
        _ => None,
    }
    .unwrap_or_else(|| Rc::new(Value::Later))
}
