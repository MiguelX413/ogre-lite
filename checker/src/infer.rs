//! Works out the type of every expression.

use crate::declarations::{Checker, PRELUDE};
use crate::diagnostics::DiagnosticKind;
use crate::evaluate::variable;
use crate::numbers::{ObligationKind, parse};
use crate::operators::boolean_type;
use crate::value::{Lazy, Location, Value, ValueRef};
use ast::{CompoundOp, ExprId, ExprKind, Name};
use resolver::{Builtin, Definition};
use std::rc::Rc;
use syntax::{Literal, Span};

pub(crate) fn function(parameter: ValueRef, result: ValueRef) -> ValueRef {
    Rc::new(Value::Function { parameter, result })
}
pub(crate) fn universe(level: usize) -> ValueRef {
    Rc::new(Value::Universe(level))
}
pub(crate) fn unit() -> ValueRef {
    Rc::new(Value::Product(Vec::new()))
}

impl Checker<'_> {
    /// Checks an expression whose type is known.
    pub(crate) fn check(&mut self, id: ExprId, expected: &ValueRef) {
        crate::grow(|| match self.kind(self.at(id)) {
            ExprKind::Closure {
                parameter, body, ..
            } => self.check_closure(id, *parameter, *body, expected),
            ExprKind::Group { expression, .. } if self.named_type(self.at(id)).is_none() => {
                self.check(*expression, expected);
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.condition(*condition);
                self.check(*then_branch, expected);
                if let Some(branch) = else_branch {
                    self.check(branch.expression, expected);
                } else {
                    self.report(DiagnosticKind::MissingElse, self.span(id));
                }
            }
            ExprKind::Block {
                marker: None,
                statements,
                tail,
                ..
            } => self.check_block(id, statements, *tail, expected),
            _ => {
                let found = self.infer(id);
                self.expect(expected, &found, self.span(id));
            }
        });
    }
    /// Reports a type that isn't the expected one.
    pub(crate) fn expect(&mut self, expected: &ValueRef, found: &ValueRef, span: Span) {
        self.saw_later = false;
        if !self.unify(expected, found) {
            let kind = DiagnosticKind::Mismatch {
                expected: self.show(expected),
                found: self.show(found),
            };
            self.report(kind, span);
        } else if self.saw_later {
            self.note_later(span);
        }
    }
    pub(crate) fn infer(&mut self, id: ExprId) -> ValueRef {
        crate::grow(|| self.infer_inner(id))
    }
    fn infer_inner(&mut self, id: ExprId) -> ValueRef {
        let span = self.span(id);
        match self.kind(self.at(id)) {
            ExprKind::Error => {
                self.note_unknown();
                Rc::new(Value::Unknown)
            }
            ExprKind::Unit { .. } => unit(),
            ExprKind::Universe { level } => universe(level + 1),
            ExprKind::Name(name) => self.infer_name(id, name),
            ExprKind::Literal {
                text,
                kind: Literal::Int { base, .. },
            } => {
                let ty = self.open_type(span);
                self.require(&ty, span, ObligationKind::Holds(parse(text, *base)));
                ty
            }
            ExprKind::Closure {
                parameter, body, ..
            } => {
                let ty = function(self.open_type(self.span(*parameter)), self.open_type(span));
                self.check_closure(id, *parameter, *body, &ty);
                ty
            }
            ExprKind::Group { expression, .. } => {
                if let Some((name, ty)) = self.named_type(self.at(id)) {
                    let (level, ty) = self.type_value(ty.id);
                    self.name(name, &ty);
                    universe(level)
                } else {
                    self.infer(*expression)
                }
            }
            ExprKind::Call { callee, argument } => self.call(*callee, *argument),
            ExprKind::Arrow {
                parameter, result, ..
            } => {
                let outer = self.context.environment.clone();
                let level = self.binder_level(*parameter);
                let level = level.max(self.level(*result));
                self.context.environment = outer;
                universe(level)
            }
            ExprKind::Compound { op, parts, .. } => {
                let outer = self.context.environment.clone();
                let level = self.parts_level(*op, parts);
                self.context.environment = outer;
                universe(level)
            }
            ExprKind::If { .. } | ExprKind::Block { marker: None, .. } => {
                let ty = self.open_type(span);
                self.check(id, &ty);
                ty
            }
            ExprKind::Operator { op, .. } => self.operator_function(id, *op),
            ExprKind::Unary { op, operand, .. } => self.unary(id, *op, *operand),
            ExprKind::Binary {
                op, left, right, ..
            } => self.binary(id, *op, *left, *right),
            ExprKind::CompareChain { first, links } => {
                let ty = self.infer(*first);
                for link in links {
                    self.check(link.next, &ty);
                }
                self.operand(id, &ty, ObligationKind::Compared);
                boolean_type()
            }
            _ => {
                self.note_later(span);
                Rc::new(Value::Unknown)
            }
        }
    }
    fn condition(&mut self, id: ExprId) {
        self.check(id, &boolean_type());
    }
    fn infer_name(&mut self, id: ExprId, name: &Name<'_>) -> ValueRef {
        let at = self.at(id);
        let span = self.span(id);
        match self.definition(at) {
            None => {
                self.note_unknown();
                Rc::new(Value::Unknown)
            }
            Some(Definition::Local(local)) => {
                let ty = self.locals.get(&at.sibling(local)).cloned();
                ty.unwrap_or_else(|| {
                    self.note_later(span);
                    Rc::new(Value::Unknown)
                })
            }
            Some(Definition::Declaration(index)) => self.infer_declaration(at.file, index, span),
            Some(Definition::Prelude(index)) => self.infer_declaration(PRELUDE, index, span),
            Some(Definition::Builtin(builtin)) => match builtin {
                Builtin::Unsigned | Builtin::Signed => function(Rc::new(Value::Nat), universe(1)),
                Builtin::Io => function(universe(1), universe(1)),
                Builtin::Integer if name.text.is_empty() => Rc::new(Value::Unknown),
                Builtin::Integer | Builtin::Unit | Builtin::Nat => universe(1),
            },
        }
    }
    fn infer_declaration(&mut self, file: usize, index: usize, span: Span) -> ValueRef {
        if self.is_inferring(file, index) {
            self.report(DiagnosticKind::RecursiveTypeNeeded, span);
            return Rc::new(Value::Unknown);
        }
        let ty = self.signature(file, index);
        self.look(&ty, span)
    }
    fn call(&mut self, callee: ExprId, argument: ExprId) -> ValueRef {
        let ty = self.infer(callee);
        let ty = self.look(&ty, self.span(callee));
        match &*ty {
            Value::Function { parameter, result } => {
                self.check(argument, parameter);
                Rc::clone(result)
            }
            Value::Meta(meta) => {
                let parameter = self.infer(argument);
                let result = self.open_type(self.span(callee));
                self.solve(*meta, function(parameter, Rc::clone(&result)));
                result
            }
            _ => {
                if !matches!(*ty, Value::Unknown) {
                    let found = self.show(&ty);
                    self.report(DiagnosticKind::NotAFunction { found }, self.span(callee));
                }
                self.infer(argument);
                Rc::new(Value::Unknown)
            }
        }
    }
    fn check_closure(&mut self, id: ExprId, parameter: ExprId, body: ExprId, expected: &ValueRef) {
        let expected = self.look(expected, self.span(id));
        let unknown = || Rc::new(Value::Unknown);
        let (parameter_type, result) = match &*expected {
            Value::Function { parameter, result } => (Rc::clone(parameter), Rc::clone(result)),
            Value::Meta(meta) => {
                let parameter = self.open_type(self.span(parameter));
                let result = self.open_type(self.span(id));
                self.solve(*meta, function(Rc::clone(&parameter), Rc::clone(&result)));
                (parameter, result)
            }
            Value::Unknown => (unknown(), unknown()),
            _ => {
                let kind = DiagnosticKind::Mismatch {
                    expected: self.show(&expected),
                    found: "a function".to_owned(),
                };
                self.report(kind, self.span(id));
                (unknown(), unknown())
            }
        };
        let outer = self.context.environment.clone();
        self.pattern(parameter, &parameter_type);
        self.check(body, &result);
        self.context.environment = outer;
    }
    /// Checks a pattern and introduces its names, whose values aren't known.
    pub(crate) fn pattern(&mut self, id: ExprId, ty: &ValueRef) {
        let at = self.at(id);
        match self.kind(at) {
            ExprKind::Name(_) => self.introduce(at, ty, variable(at)),
            ExprKind::Discard | ExprKind::Error => {}
            ExprKind::Unit { .. } => self.expect(ty, &unit(), self.span(id)),
            ExprKind::Group { expression, .. } => self.pattern(*expression, ty),
            ExprKind::Typed {
                expression,
                ty: stated,
                ..
            } => {
                let (_, stated_type) = self.type_value(*stated);
                self.expect(ty, &stated_type, self.span(*stated));
                self.pattern(*expression, &stated_type);
            }
            _ => self.note_later(self.span(id)),
        }
    }
    pub(crate) fn introduce(&mut self, name: Location, ty: &ValueRef, value: Lazy) {
        self.locals.insert(name, Rc::clone(ty));
        self.name(name, ty);
        self.context.environment = self.context.environment.with(name, value);
    }
    /// The level of the universe of a type, and the type.
    pub(crate) fn type_value(&mut self, id: ExprId) -> (usize, ValueRef) {
        let Some(level) = self.known_level(id) else {
            return (1, Rc::new(Value::Unknown));
        };
        let value = self.value(id);
        if self.any(&value, &|value| matches!(value, Value::Later)) {
            self.note_later(self.span(id));
        }
        (level, value)
    }
    /// Requires an expression to be a type, and returns the level of its universe.
    fn level(&mut self, id: ExprId) -> usize {
        self.known_level(id).unwrap_or(1)
    }
    fn known_level(&mut self, id: ExprId) -> Option<usize> {
        let span = self.span(id);
        let ty = self.infer(id);
        let ty = self.look(&ty, span);
        match &*ty {
            Value::Universe(level) => Some(*level),
            Value::Unknown => None,
            Value::Meta(meta) => {
                self.solve(*meta, universe(1));
                Some(1)
            }
            _ => {
                let found = self.show(&ty);
                self.report(DiagnosticKind::ExpectedType { found }, span);
                None
            }
        }
    }
    /// Checks the type before `->`, and leaves the names that it gives in scope.
    fn binder_level(&mut self, id: ExprId) -> usize {
        let at = self.at(id);
        if let Some((name, ty)) = self.named_type(at) {
            let (level, ty) = self.type_value(ty.id);
            self.introduce(name, &ty, variable(name));
            return level;
        }
        if let ExprKind::Compound {
            op: op @ CompoundOp::Product,
            parts,
            ..
        } = self.kind(at)
        {
            return self.parts_level(*op, parts);
        }
        self.level(id)
    }
    /// Checks the parts of a product or sum. Later parts of a product can use the names of
    /// earlier ones.
    fn parts_level(&mut self, op: CompoundOp, parts: &[ExprId]) -> usize {
        let mut names = std::collections::HashSet::new();
        let mut highest = 1;
        for part in parts {
            let Some((name, ty)) = self.named_type(self.at(*part)) else {
                highest = highest.max(self.level(*part));
                continue;
            };
            if !names.insert(self.part_name(name)) {
                self.report(DiagnosticKind::RepeatedPart, self.span(name.id));
            }
            let (level, ty) = self.type_value(ty.id);
            highest = highest.max(level);
            if op == CompoundOp::Product {
                self.introduce(name, &ty, variable(name));
            } else {
                self.name(name, &ty);
            }
        }
        highest
    }
}
