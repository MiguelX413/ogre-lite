//! Checks and runs the statements in `{ }`.

use crate::declarations::Checker;
use crate::erased::Role;
use crate::evaluate::Stop;
use crate::infer::unit;
use crate::operators::boolean_type;
use crate::proofs::Claim;
use crate::value::{Environment, Lazy, Location, NewType, Value, ValueRef};
use ast::{Binding, ExprId, ExprKind, StmtId, StmtKind};
use std::rc::Rc;
use syntax::Lint;

impl<'a> Checker<'a> {
    pub(crate) fn statement(&self, file: usize, id: StmtId) -> &'a StmtKind {
        let ast = self.sources[file].ast;
        &ast.statement(id).expect("statement in this file").kind
    }
    pub(crate) fn check_block(
        &mut self,
        id: ExprId,
        statements: &[StmtId],
        tail: Option<ExprId>,
        expected: &ValueRef,
    ) {
        let outer = self.context.environment.clone();
        for statement in statements {
            self.check_statement(*statement);
        }
        if let Some(tail) = tail {
            self.check(tail, expected);
        } else {
            let base = self.unconstrained(expected);
            self.expect(&base, &unit(), self.span(id));
            if matches!(**expected, Value::Where(_)) {
                self.require_conditions(id, expected);
            }
        }
        self.context.environment = outer;
    }
    pub(crate) fn check_statement(&mut self, id: StmtId) {
        match self.statement(self.context.file, id) {
            StmtKind::Let(binding) => self.check_let(binding),
            StmtKind::Type(binding) => self.check_local_type(binding),
            StmtKind::Expression { expression, .. } => self.check_discarded(*expression),
            StmtKind::Claim { condition, .. } => {
                self.condition(*condition);
                self.note_erased(*condition, Role::Proof, &boolean_type());
                let claim = Claim::Stated(*condition);
                self.claim(&boolean_type(), self.span(*condition), claim);
                self.given(*condition, true);
            }
            StmtKind::Trust { condition, .. } => {
                self.condition(*condition);
                self.note_erased(*condition, Role::Proof, &boolean_type());
                let span = self.span(*condition);
                self.claim(&boolean_type(), span, Claim::Trusted(*condition));
                self.lint(Lint::TrustedCondition, span);
                self.given(*condition, true);
            }
            StmtKind::Empty { .. } => {}
            // The parser reports these outside `@{ }`.
            StmtKind::Bind(_) | StmtKind::Return { .. } | StmtKind::Error => self.note_unknown(),
        }
    }
    /// Checks a statement that only computes a value. It is there for what the type of the value
    /// promises, or for nothing.
    fn check_discarded(&mut self, id: ExprId) {
        let ty = self.infer_whole(id);
        if matches!(*self.normal(&ty), Value::Where(_)) {
            self.given_by_value(id, &ty);
        } else if !matches!(self.kind(self.at(id)), ExprKind::Error) {
            self.lint(Lint::DiscardedValue, self.span(id));
        }
    }
    fn check_let(&mut self, binding: &Binding) {
        let outer = self.context.environment.clone();
        let ty = if let Some(annotation) = &binding.annotation {
            let (_, ty) = self.type_value(annotation.ty);
            self.check(binding.initializer, &ty);
            ty
        } else {
            self.infer_whole(binding.initializer)
        };
        let ast = self.sources[self.context.file].ast;
        for (name, _) in ast.within(binding.pattern) {
            let value = self.at(binding.initializer);
            self.let_values.insert(self.at(name), value);
        }
        // The names have a type first, and then the values that the pattern gives them.
        let is_name = matches!(
            self.kind(self.at(binding.pattern)),
            ExprKind::Name(_) | ExprKind::Discard
        );
        let value = (!is_name).then(|| self.value_or_later(binding.initializer));
        self.require_layout(&ty, binding.initializer);
        self.pattern(binding.pattern, &ty, value.as_ref());
        self.require_coverage(&ty, vec![binding.pattern], self.span(binding.pattern));
        let value = self.at(binding.initializer);
        self.context.environment = outer;
        self.given_by_value(binding.initializer, &ty);
        let known = self.context.environment.clone();
        self.context.environment = self.bind(self.at(binding.pattern), value, &known, Lazy::Named);
    }
    fn check_local_type(&mut self, binding: &Binding) {
        let kind = self.kind_of_type(binding);
        self.check(binding.initializer, &kind);
        let name = self.at(binding.pattern);
        let initializer = self.at(binding.initializer);
        let value = local_type(name, initializer, &self.context.environment);
        self.introduce(name, &kind, value);
    }
    pub(crate) fn evaluate_block(
        &mut self,
        at: Location,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let ExprKind::Block {
            marker,
            statements,
            tail,
            ..
        } = self.kind(at)
        else {
            return Ok(Rc::new(Value::Later));
        };
        if marker.is_some() {
            return self.evaluate_first_step(at, statements, *tail, environment);
        }
        let Some(tail) = *tail else {
            return Ok(Rc::new(Value::Tuple(Vec::new())));
        };
        let mut environment = environment.clone();
        for statement in statements {
            environment = self.enter(at, *statement, environment);
        }
        self.evaluate(at.sibling(tail), &environment)
    }
    /// Evaluates the part of `@{ }` that its value needs. Later steps are in a function that
    /// only runs with the action, and the action itself isn't computed.
    fn evaluate_first_step(
        &mut self,
        at: Location,
        statements: &[StmtId],
        tail: Option<ExprId>,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let mut environment = environment.clone();
        let mut first = tail;
        for statement in statements {
            match self.statement(at.file, *statement) {
                StmtKind::Bind(binding) => {
                    first = Some(binding.initializer);
                    break;
                }
                StmtKind::Expression { expression, .. } => {
                    first = Some(*expression);
                    break;
                }
                StmtKind::Return { value, .. } => {
                    first = *value;
                    break;
                }
                _ => environment = self.enter(at, *statement, environment),
            }
        }
        if let Some(first) = first {
            self.evaluate(at.sibling(first), &environment)?;
        }
        Ok(Rc::new(Value::Later))
    }
    /// Adds the names that a statement defines.
    fn enter(&mut self, at: Location, statement: StmtId, environment: Environment) -> Environment {
        match self.statement(at.file, statement) {
            StmtKind::Let(binding) => {
                let value = at.sibling(binding.initializer);
                self.bind(
                    at.sibling(binding.pattern),
                    value,
                    &environment,
                    |_, value| *value,
                )
            }
            StmtKind::Type(binding) => {
                let name = at.sibling(binding.pattern);
                let value = local_type(name, at.sibling(binding.initializer), &environment);
                environment.with(name, value)
            }
            _ => environment,
        }
    }
}

fn local_type(name: Location, initializer: Location, environment: &Environment) -> Lazy {
    Lazy::Ready(Rc::new(Value::New {
        definition: Rc::new(NewType {
            name,
            initializer,
            declaration: None,
            environment: environment.clone(),
        }),
        arguments: Vec::new(),
    }))
}
