//! Works out the type of every expression.

use crate::declarations::{Checker, PRELUDE};
use crate::diagnostics::DiagnosticKind;
use crate::erased::Role;
use crate::evaluate::variable;
use crate::lifetimes::Region;
use crate::numbers::{ObligationKind, parse};
use crate::operators::boolean_type;
use crate::proofs::Claim;
use crate::unsafety::Unsafety;
use crate::value::{Lazy, Location, Value, ValueRef};
use ast::{BinaryOp, Calls, CompoundOp, Declaration, ExprId, ExprKind, Name, Operator, UnaryOp};
use resolver::{Builtin, Definition};
use std::rc::Rc;
use syntax::{Literal, Span};

/// `parameter -> result`
pub(crate) fn function(parameter: ValueRef, result: ValueRef) -> ValueRef {
    function_called(Calls::Many, parameter, result)
}
pub(crate) fn function_called(calls: Calls, parameter: ValueRef, result: ValueRef) -> ValueRef {
    Rc::new(Value::Function {
        is_unsafe: false,
        calls: Rc::new(Value::Calls(calls)),
        parameter,
        result,
    })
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
        let expected = &self.normal(expected);
        self.note_by_type(id, expected);
        self.types.insert(self.at(id), Rc::clone(expected));
        crate::grow(|| match self.kind(self.at(id)) {
            _ if let Value::ForAll(for_all) = &**expected => self.check_for_all(id, for_all),
            _ if matches!(**expected, Value::Where(_)) && !self.passes_type_on(id) => {
                let base = self.unconstrained(expected);
                self.check(id, &base);
                self.require_conditions(id, expected);
            }
            ExprKind::Closure {
                parameter, body, ..
            } => self.check_closure(id, *parameter, *body, expected),
            ExprKind::Match { closures, .. } => self.check_match(id, closures, expected),
            ExprKind::Tuple { elements, .. } => self.check_tuple(id, elements, expected),
            ExprKind::Group { expression, .. } if self.is_named(*expression) => {
                self.check_tuple(id, &[*expression], expected);
            }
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
                self.where_given(*condition, true, |checker| {
                    checker.check(*then_branch, expected);
                });
                if let Some(branch) = else_branch {
                    self.where_given(*condition, false, |checker| {
                        checker.check(branch.expression, expected);
                    });
                } else {
                    self.report(DiagnosticKind::MissingElse, self.span(id));
                }
            }
            ExprKind::Block {
                unsafety,
                marker,
                statements,
                tail,
                ..
            } => {
                let is_unsafe = self.context.is_unsafe;
                self.context.is_unsafe |= unsafety.is_some();
                match marker {
                    Some(marker) => {
                        self.check_action_block(id, *marker, statements, *tail, expected);
                    }
                    None => self.check_block(id, statements, *tail, expected),
                }
                self.context.is_unsafe = is_unsafe;
            }
            ExprKind::Call { callee, argument } if self.is_foreign(self.at(*callee)) => {
                self.check_foreign(id, *argument, expected);
            }
            ExprKind::Call { callee, argument } if self.is_match(*callee) => {
                self.match_value(*callee, *argument, expected);
                self.require_layout(expected, id);
            }
            ExprKind::Call { callee, .. } if self.is_operator(*callee) => {
                self.check_as_closure(id, expected);
            }
            ExprKind::Call { callee, argument } => {
                let found = self.call(*callee, *argument, Some(expected));
                let found = self.inferred(id, found);
                self.require_layout(&found, id);
                self.expect(expected, &found, self.span(id));
            }
            ExprKind::Unary {
                op: UnaryOp::Borrow,
                operand,
                ..
            } if let Value::Borrow { lifetime, inner } = &**expected => {
                self.context.compared_at = Some(self.span(id));
                if let Some(region) = self.region(lifetime) {
                    self.meet(Region::At(self.at(id)), region);
                }
                self.check(*operand, inner);
            }
            ExprKind::Operator { .. } | ExprKind::Associated { .. } => {
                self.check_as_closure(id, expected);
            }
            _ => {
                let found = self.infer(id);
                self.expect(expected, &found, self.span(id));
            }
        });
    }
    /// Whether an expression has the type of an expression inside it, which can know more.
    fn passes_type_on(&self, id: ExprId) -> bool {
        match self.kind(self.at(id)) {
            ExprKind::If { .. } | ExprKind::Block { marker: None, .. } => true,
            ExprKind::Call { callee, .. } => self.is_match(*callee),
            ExprKind::Group { expression, .. } => {
                !self.is_named(*expression) && self.named_type(self.at(id)).is_none()
            }
            _ => false,
        }
    }
    /// Reports a type that isn't the expected one, and returns whether it is.
    pub(crate) fn expect(&mut self, expected: &ValueRef, found: &ValueRef, span: Span) -> bool {
        self.saw_later = false;
        self.context.compared_at = Some(span);
        let is_expected = self.fits(expected, found);
        if !is_expected {
            let kind = DiagnosticKind::Mismatch {
                expected: self.show(expected),
                found: self.show(found),
            };
            self.report(kind, span);
        } else if self.saw_later {
            self.note_later(span);
        }
        is_expected
    }
    pub(crate) fn infer(&mut self, id: ExprId) -> ValueRef {
        let ty = crate::grow(|| self.infer_inner(id));
        self.inferred(id, ty)
    }
    /// The type that an expression can be used with. Conditions are remembered separately,
    /// since operations work on the type under them.
    fn inferred(&mut self, id: ExprId, ty: ValueRef) -> ValueRef {
        let ty = self.instantiate(id, ty);
        self.note_use(id, &ty);
        self.types.insert(self.at(id), Rc::clone(&ty));
        self.note_member(self.at(id), &ty);
        self.note_by_type(id, &ty);
        if self.needed.contains_key(&self.at(id)) {
            self.note_erased(id, Role::Instances, &ty);
        }
        if !matches!(*self.normal(&ty), Value::Where(_)) {
            return ty;
        }
        let base = self.unconstrained(&ty);
        self.promised.insert(self.at(id), ty);
        base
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
                let ty = self.number_type(span);
                self.require(&ty, span, ObligationKind::Holds(parse(text, *base)));
                self.claim(&ty, span, Claim::Holds(id));
                ty
            }
            ExprKind::Closure { .. }
            | ExprKind::Match { .. }
            | ExprKind::If { .. }
            | ExprKind::Block { .. } => {
                let ty = self.open_type(span);
                self.check(id, &ty);
                ty
            }
            ExprKind::Tuple { elements, .. } => self.infer_tuple(elements),
            ExprKind::Member { base, member, .. } => self.member(id, *base, member.as_ref()),
            ExprKind::Associated { base, member, .. } => {
                self.associated(id, *base, member.as_ref())
            }
            ExprKind::Group { expression, .. } if self.is_named(*expression) => {
                self.infer_tuple(&[*expression])
            }
            ExprKind::Group { expression, .. } => {
                if let Some((name, ty)) = self.named_type(self.at(id)) {
                    let (level, ty) = self.type_value(ty.id);
                    self.check_default(self.at(id), &ty);
                    self.name(name, &ty);
                    universe(level)
                } else {
                    self.infer(*expression)
                }
            }
            ExprKind::Call { callee, argument } => self.infer_call(id, *callee, *argument),
            ExprKind::Arrow {
                parameter, result, ..
            } => {
                let outer = self.context.environment.clone();
                let level = self.binder_level(*parameter);
                let level = level.max(self.level(*result));
                self.context.environment = outer;
                universe(level)
            }
            ExprKind::Where { .. } => {
                let outer = self.context.environment.clone();
                let level = self.binder_level(id);
                self.context.environment = outer;
                universe(level)
            }
            ExprKind::ForAll { binder, body, .. } => self.for_all(*binder, *body),
            ExprKind::Compound { op, parts, .. } => {
                let outer = self.context.environment.clone();
                let level = self.parts_level(*op, parts);
                self.context.environment = outer;
                universe(level)
            }
            ExprKind::Is { ty, class, .. } => {
                self.check_application(*class, *ty);
                boolean_type()
            }
            ExprKind::Operator { op, .. } => self.operator_function(id, *op),
            ExprKind::Unary { op, operand, .. } => self.unary(id, *op, *operand),
            ExprKind::Binary {
                op: BinaryOp::Bind,
                op_span,
                left,
                right,
            } => self.join(*op_span, *left, *right),
            ExprKind::Binary {
                op, left, right, ..
            } => self.binary(id, *op, *left, *right),
            ExprKind::CompareChain { first, links } => {
                let ty = self.infer(*first);
                let ty = self.unborrowed(&ty);
                for link in links {
                    self.check_compared(link.next, &ty);
                }
                // A chain has either `==` and `!=`, or the others, so they share an operation.
                if let Some(link) = links.first() {
                    self.operand(id, &ty, self.supplied(id, Operator::Comparison(link.op)));
                }
                boolean_type()
            }
            _ => {
                self.note_later(span);
                Rc::new(Value::Unknown)
            }
        }
    }
    pub(crate) fn condition(&mut self, id: ExprId) {
        self.check(id, &boolean_type());
    }
    /// Remembers the result of a condition for what follows.
    pub(crate) fn given(&mut self, condition: ExprId, result: bool) {
        let environment = self.context.environment.clone();
        let condition = Lazy::Waiting(self.at(condition), environment.clone());
        self.context.environment = environment.given(condition, result);
    }
    /// Checks something that only runs if a condition has a certain result.
    pub(crate) fn where_given(
        &mut self,
        condition: ExprId,
        result: bool,
        check: impl FnOnce(&mut Self),
    ) {
        let outer = self.context.environment.clone();
        self.given(condition, result);
        check(self);
        self.context.environment = outer;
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
                if let Some(ty) = self.locals.get(&at.sibling(local)).cloned() {
                    return self.used_type(&ty);
                }
                self.note_later(span);
                Rc::new(Value::Unknown)
            }
            Some(Definition::Declaration(index)) => self.infer_declaration(at.file, index, span),
            Some(Definition::Prelude(index)) => self.infer_declaration(PRELUDE, index, span),
            Some(Definition::Enclosing(index)) => {
                self.infer_declaration(crate::declarations::ENCLOSING, index, span)
            }
            Some(Definition::Builtin(builtin)) => match builtin {
                Builtin::Foreign => {
                    self.report(Unsafety::ForeignName, span);
                    Rc::new(Value::Unknown)
                }
                Builtin::Unsigned | Builtin::Signed => {
                    let width = self.standard_constant("Nat");
                    function(self.or_report(width, span), universe(1))
                }
                Builtin::Io => function(universe(1), universe(1)),
                Builtin::Ref => {
                    let lifetime = Rc::new(Value::Builtin(Builtin::Lifetime));
                    function(lifetime, function(universe(1), universe(1)))
                }
                Builtin::Integer if name.text.is_empty() => Rc::new(Value::Unknown),
                Builtin::Integer | Builtin::Unit | Builtin::Int | Builtin::Lifetime => universe(1),
            },
        }
    }
    fn infer_declaration(&mut self, file: usize, index: usize, span: Span) -> ValueRef {
        if self.is_inferring(file, index) {
            let declaration = &self.sources[file].declarations[index];
            let kind = if matches!(declaration, Declaration::Class(_)) {
                DiagnosticKind::CircularClass
            } else {
                DiagnosticKind::RecursiveTypeNeeded
            };
            self.report(kind, span);
            return Rc::new(Value::Unknown);
        }
        let ty = self.signature(file, index);
        self.look_whole(&ty, span)
    }
    fn infer_call(&mut self, id: ExprId, callee: ExprId, argument: ExprId) -> ValueRef {
        if self.is_foreign(self.at(callee)) {
            self.report(Unsafety::ForeignType, self.span(id));
            return Rc::new(Value::Unknown);
        }
        let result = if self.is_match(callee) {
            let result = self.open_type(self.span(id));
            self.match_value(callee, argument, &result);
            result
        } else {
            self.call(callee, argument, None)
        };
        self.require_layout(&result, id);
        result
    }
    fn is_match(&self, id: ExprId) -> bool {
        let id = self.without_parentheses(id);
        matches!(self.kind(self.at(id)), ExprKind::Match { .. })
    }
    fn is_operator(&self, id: ExprId) -> bool {
        let id = self.without_parentheses(id);
        matches!(self.kind(self.at(id)), ExprKind::Operator { .. })
    }
    /// Checks `match { ... }(value)`. The type of the value comes first, since its conditions
    /// can rule out some cases.
    fn match_value(&mut self, callee: ExprId, argument: ExprId, result: &ValueRef) {
        let ty = self.infer_whole(argument);
        self.require_layout(&ty, argument);
        self.check(callee, &function_called(Calls::Once, ty, Rc::clone(result)));
    }
    /// The type of an expression with its conditions.
    pub(crate) fn infer_whole(&mut self, id: ExprId) -> ValueRef {
        let ty = self.infer(id);
        let inner = self.at(self.without_parentheses(id));
        self.promised.get(&inner).cloned().unwrap_or(ty)
    }
    fn call(&mut self, callee: ExprId, argument: ExprId, expected: Option<&ValueRef>) -> ValueRef {
        self.note_argument(callee, argument);
        self.note_recursion(callee, argument);
        let ty = self.infer(callee);
        let ty = self.look(&ty, self.span(callee));
        let ty = self.called(ty);
        let ty = self.for_call(&ty);
        if ty.is_unsafe() && !self.context.is_unsafe {
            self.report(Unsafety::UnsafeCall, self.span(callee));
        }
        match &*ty {
            Value::Function {
                parameter, result, ..
            } => {
                // `Option::some(5)` has to know that it makes an `Option(NonZero)`.
                if let Some(expected) = expected
                    && self.any(expected, &|value| matches!(value, Value::Where(_)))
                {
                    self.unify(expected, result);
                }
                self.check(argument, parameter);
                self.require_argument(parameter, argument, result);
                Rc::clone(result)
            }
            Value::Dependent(dependent) => {
                self.check(argument, &dependent.parameter);
                self.note_erased(argument, Role::Mentioned, &dependent.parameter);
                let value = self.value_or_later(argument);
                let result = self.result_of(&ty, &value);
                let result = result.unwrap_or_else(|| Rc::new(Value::Unknown));
                self.require_argument(&dependent.parameter, argument, &result);
                let argument = self.without_parentheses(argument);
                if self.is_unsupported(&result) {
                    self.note_later(self.span(argument));
                }
                self.require_known(&result, self.span(argument));
                result
            }
            Value::Meta(meta) if !self.numeric.contains(meta) => {
                let parameter = self.infer(argument);
                let result = self.open_type(self.span(callee));
                let function = self.open_function(parameter, Rc::clone(&result));
                self.decide(*meta, &function);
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
    /// The type of a function behind a `&`, if that can be called without taking the function.
    fn called(&mut self, ty: ValueRef) -> ValueRef {
        if !matches!(*ty, Value::Borrow { .. }) {
            return ty;
        }
        let inner = self.unborrowed(&ty);
        let many = Rc::new(Value::Calls(Calls::Many));
        let can_be_called = inner
            .parameter()
            .is_some_and(|(calls, _)| self.unify(calls, &many));
        if can_be_called { inner } else { ty }
    }
    /// Requires the compiler to know what it has to about an argument.
    fn require_argument(&mut self, parameter: &ValueRef, argument: ExprId, result: &ValueRef) {
        if self.is_type_level(parameter) && !self.is_type_level(result) {
            let choice = self.value_or_later(argument);
            self.type_arguments.insert(self.at(argument), choice);
        }
        if !matches!(*self.normal(parameter), Value::Universe(_)) {
            self.require_layout(parameter, argument);
        } else if !self.is_type_level(result) {
            let choice = self.value_or_later(argument);
            let span = self.span(argument);
            let environment = self.context.environment.clone();
            let kind = ObligationKind::Chosen(choice, environment);
            self.require(parameter, span, kind);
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
        if self.is_unsupported(&value) {
            self.note_later(self.span(id));
        }
        self.require_known(&value, self.span(id));
        (level, value)
    }
    /// Requires an expression to be a type, and returns the level of its universe.
    pub(crate) fn level(&mut self, id: ExprId) -> usize {
        self.known_level(id).unwrap_or(1)
    }
    fn known_level(&mut self, id: ExprId) -> Option<usize> {
        let span = self.span(id);
        let ty = self.infer(id);
        let ty = self.look(&ty, span);
        match &*ty {
            Value::Universe(level) => Some(*level),
            Value::Unknown => None,
            Value::Meta(meta) if !self.numeric.contains(meta) => {
                self.decide(*meta, &universe(1));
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
        match self.kind(at) {
            ExprKind::Compound {
                op: op @ CompoundOp::Product,
                parts,
                ..
            } => self.parts_level(*op, parts),
            ExprKind::Where {
                base, condition, ..
            } => {
                let level = self.binder_level(*base);
                self.condition(*condition);
                self.note_erased(*condition, Role::Condition, &boolean_type());
                self.given(*condition, true);
                // Conditions on types only work in `∀` and classes.
                if level > 1 {
                    self.note_later(self.span(*condition));
                }
                level
            }
            _ => self.level(id),
        }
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
            if op == CompoundOp::Coproduct && &*self.part_name(name) == "new" {
                self.report(DiagnosticKind::ReservedCase, self.span(name.id));
            }
            let (level, ty) = self.type_value(ty.id);
            highest = highest.max(level);
            self.check_default(self.at(*part), &ty);
            if op == CompoundOp::Product {
                self.introduce(name, &ty, variable(name));
            } else {
                self.name(name, &ty);
            }
        }
        highest
    }
}
