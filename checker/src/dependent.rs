//! Function types whose result depends on the argument, such as `(n: Nat) -> U(n)`.

use crate::arithmetic::Formula;
use crate::declarations::{Checker, ENCLOSING, PRELUDE};
use crate::diagnostics::DiagnosticKind;
use crate::facts::Proof;
use crate::numbers::ObligationKind;
use crate::stuck::Step;
use crate::value::{Environment, ForAll, Lazy, Location, Value, ValueRef};
use ast::{CompoundOp, ExprId, ExprKind};
use resolver::Definition;
use std::collections::HashSet;
use std::rc::Rc;
use syntax::Span;

#[derive(Debug)]
pub(crate) struct Dependent {
    pub(crate) is_unsafe: bool,
    pub(crate) calls: ValueRef,
    pub(crate) parameter: ValueRef,
    /// The type before the arrow as it was written, which names the argument or its parts.
    pub(crate) binder: Location,
    pub(crate) names: Vec<Location>,
    /// The type of the result, where those names are only variables.
    pub(crate) shown: ValueRef,
    /// The same type before it is computed, to compute it for a certain argument.
    pub(crate) body: Location,
    pub(crate) environment: Environment,
}

impl Checker<'_> {
    /// The type of the result of a function for a certain argument, or `None` if this isn't
    /// the type of a function.
    pub(crate) fn result_of(&mut self, function: &Value, argument: &ValueRef) -> Option<ValueRef> {
        match function {
            Value::Function { result, .. } => Some(Rc::clone(result)),
            Value::Dependent(dependent) => {
                let subject = self.before_where(dependent.binder);
                let environment = self.with_subject(subject, &dependent.environment, argument);
                let result = self.evaluate(dependent.body, &environment);
                // Too many steps are reported at the end.
                Some(result.unwrap_or_else(|_| Rc::new(Value::Unknown)))
            }
            _ => None,
        }
    }
    /// The types of the results of two functions for the same argument.
    pub(crate) fn results_of(
        &mut self,
        left: &Value,
        right: &Value,
    ) -> Option<(ValueRef, ValueRef)> {
        let name = [left, right]
            .into_iter()
            .find_map(|function| match function {
                Value::Dependent(dependent) => dependent.names.first().copied(),
                _ => None,
            });
        // Without a name, neither result depends on the argument.
        let argument = name.map_or_else(|| Rc::new(Value::Unknown), |name| self.fixed(name));
        Some((
            self.result_of(left, &argument)?,
            self.result_of(right, &argument)?,
        ))
    }
    /// Whether two values are equal, where one is something like `n + 1`. Numbers need a proof.
    pub(crate) fn unify_stuck(&mut self, left: &ValueRef, right: &ValueRef) -> bool {
        if self.is_same_value(left, right) {
            return true;
        }
        let is_open = |value: &Value| matches!(value, Value::Meta(_) | Value::Later);
        let has_numbers = self.is_calculation(left) || self.is_calculation(right);
        if !has_numbers || self.any(left, &is_open) || self.any(right, &is_open) {
            self.saw_later = true;
            return true;
        }
        let proof = self.find_proof(&Environment::default(), |checker, terms| {
            let int = Rc::new(Value::Int);
            let mut all = Vec::new();
            let left = checker.number(terms, Ok(Rc::clone(left)), &int, &mut all);
            let right = checker.number(terms, Ok(Rc::clone(right)), &int, &mut all);
            all.push(Formula::differ(&left, &right));
            Formula::All(all)
        });
        self.saw_later |= proof == Proof::Later;
        proof != Proof::NotFound
    }
    /// Whether this is certainly a number, and not something like a type chosen by `if`.
    fn is_calculation(&mut self, value: &ValueRef) -> bool {
        let value = self.force(value);
        let Value::Stuck(stuck) = &*value else {
            return matches!(*value, Value::Number(_));
        };
        match &stuck.step {
            Step::Promised(value, _) => self.is_calculation(value),
            Step::Binary { .. } | Step::Negate { .. } | Step::Convert { .. } => true,
            Step::Part(..) => self
                .type_of(&value)
                .is_some_and(|ty| self.unconstrained(&ty).has_numbers()),
            _ => false,
        }
    }
    /// The names that a type before `->` gives to the argument or its parts.
    pub(crate) fn binder_names(&self, at: Location) -> Vec<Location> {
        let subject = self.before_where(at);
        if let Some((name, _)) = self.named_type(subject) {
            return vec![name];
        }
        let ExprKind::Compound {
            op: CompoundOp::Product,
            parts,
            ..
        } = self.kind(subject)
        else {
            return Vec::new();
        };
        let names = parts
            .iter()
            .filter_map(|part| Some(self.named_type(at.sibling(*part))?.0));
        names.collect()
    }
    /// Adds the names that a type before `->` or `where` gives to a value or its parts.
    pub(crate) fn with_subject(
        &mut self,
        subject: Location,
        environment: &Environment,
        value: &ValueRef,
    ) -> Environment {
        let mut environment = environment.clone();
        if let Some((name, _)) = self.named_type(subject) {
            environment = environment.with(name, Lazy::Ready(Rc::clone(value)));
        } else if let ExprKind::Compound {
            op: CompoundOp::Product,
            parts,
            ..
        } = self.kind(subject)
        {
            let value = self.force(value);
            for (index, part) in parts.iter().enumerate() {
                if let Some((name, _)) = self.named_type(subject.sibling(*part)) {
                    let part = Lazy::Ready(crate::constraints::part_of(&value, index));
                    environment = environment.with(name, part);
                }
            }
        }
        environment
    }
    /// The type of a call for the values that its arguments have here. The type found while
    /// checking it is about the names around it.
    pub(crate) fn type_here(
        &mut self,
        at: Location,
        environment: &Environment,
    ) -> Option<ValueRef> {
        match self.kind(at) {
            ExprKind::Group { expression, .. } => {
                self.type_here(at.sibling(*expression), environment)
            }
            ExprKind::Call { callee, argument } => {
                let function = self.type_here(at.sibling(*callee), environment)?;
                let argument = self.evaluate(at.sibling(*argument), environment).ok()?;
                let function = self.normal(&function);
                self.result_of(&function, &argument)
            }
            ExprKind::Name(_) => match self.definition(at)? {
                Definition::Declaration(index) => Some(self.signature(at.file, index)),
                Definition::Prelude(index) => Some(self.signature(PRELUDE, index)),
                Definition::Enclosing(index) => Some(self.signature(ENCLOSING, index)),
                Definition::Builtin(_) | Definition::Local(_) => None,
            },
            _ => None,
        }
    }

    /// Whether a type has a part that isn't supported yet. A width can be something like
    /// `n + 1`.
    pub(crate) fn is_unsupported(&mut self, ty: &ValueRef) -> bool {
        let mut pending = vec![Rc::clone(ty)];
        while let Some(ty) = pending.pop() {
            if !self.step() {
                return false;
            }
            let ty = self.force(&ty);
            match &*ty {
                Value::Later | Value::Stuck(_) => return true,
                Value::Integer { width: value, .. }
                | Value::Apply {
                    argument: value, ..
                } => {
                    if self.any(value, &|value| matches!(value, Value::Later)) {
                        return true;
                    }
                }
                Value::New { arguments, .. } | Value::Class { arguments, .. } => {
                    for argument in arguments {
                        if self.any(argument, &|value| matches!(value, Value::Later)) {
                            return true;
                        }
                    }
                }
                other => pending.extend(parts_of_type(other)),
            }
        }
        false
    }

    /// Requires the values that a type needs to be known when compiling. Conditions can use
    /// any others.
    pub(crate) fn require_known(&mut self, ty: &ValueRef, span: Span) {
        if !self.run_time.is_empty() && self.run_time_name(ty).is_some() {
            self.require(ty, span, ObligationKind::Known);
        }
    }
    pub(crate) fn check_known(&mut self, ty: &ValueRef, span: Span) {
        if let Some(name) = self.run_time_name(ty) {
            let name = self.part_name(name).to_string();
            self.report(DiagnosticKind::RunTimeValue { name }, span);
        }
    }
    fn run_time_name(&mut self, ty: &ValueRef) -> Option<Location> {
        let mut names = self.names_in(ty);
        names.retain(|name| self.run_time.contains(name));
        // Always the same one if there are several.
        names
            .into_iter()
            .min_by_key(|name| self.span(name.id).byte_start)
    }
    /// Remembers a name that a pattern gives to a value, which is usually only known at run
    /// time.
    pub(crate) fn note_run_time(&mut self, name: Location) {
        self.run_time.insert(name);
    }
    /// The argument of a function must be known when compiling if the type of its result
    /// is stated to depend on it, or if the function makes types.
    pub(crate) fn allow_in_types(&mut self, pattern: ExprId, result: &ValueRef, is_stated: bool) {
        let makes_types = self.is_type_level(result);
        let used = if is_stated {
            self.names_in(result)
        } else {
            HashSet::new()
        };
        let pattern = self.at(pattern);
        let ast = self.sources[pattern.file].ast;
        for (id, _) in ast.within(pattern.id) {
            let name = pattern.sibling(id);
            let ty = self.locals.get(&name).cloned();
            if makes_types || used.contains(&name) || ty.is_some_and(|ty| self.is_type_level(&ty)) {
                self.run_time.remove(&name);
            }
        }
    }
    /// Whether this is `$`, or the type of a function that finally returns a type.
    pub(crate) fn is_type_level(&mut self, ty: &ValueRef) -> bool {
        let mut ty = self.normal(ty);
        while let Value::Function { result, .. }
        | Value::Dependent(Dependent { shown: result, .. })
        | Value::ForAll(ForAll { shown: result, .. }) = &*ty
        {
            ty = self.normal(result);
        }
        matches!(*ty, Value::Universe(_))
    }
    /// The names that a type needs the values of, apart from its conditions.
    pub(crate) fn names_in(&mut self, ty: &ValueRef) -> HashSet<Location> {
        let mut found = HashSet::new();
        let mut pending = vec![Rc::clone(ty)];
        while let Some(value) = pending.pop() {
            if !self.step() {
                break;
            }
            let value = self.force(&value);
            match &*value {
                Value::Variable(variable) => {
                    found.insert(variable.name);
                }
                Value::Integer { width: value, .. } => pending.push(Rc::clone(value)),
                Value::Apply { function, argument } => {
                    pending.extend([Rc::clone(function), Rc::clone(argument)]);
                }
                Value::New { arguments, .. } | Value::Tuple(arguments) => {
                    pending.extend(arguments.iter().cloned());
                }
                Value::Case { contents, .. } => pending.push(Rc::clone(contents)),
                Value::Stuck(stuck) => {
                    pending.extend(stuck.step.values().into_iter().cloned());
                    for lazy in stuck.step.lazy_values() {
                        pending.extend(self.attempt(|checker| checker.compute_lazy(lazy)));
                    }
                }
                other => pending.extend(parts_of_type(other)),
            }
        }
        found
    }
}

/// The types directly inside another one.
fn parts_of_type(ty: &Value) -> Vec<ValueRef> {
    match ty {
        Value::Function {
            parameter, result, ..
        } => vec![Rc::clone(parameter), Rc::clone(result)],
        Value::Dependent(dependent) => {
            vec![Rc::clone(&dependent.parameter), Rc::clone(&dependent.shown)]
        }
        Value::ForAll(for_all) => vec![Rc::clone(&for_all.kind), Rc::clone(&for_all.shown)],
        Value::Io(inner) | Value::Ref(inner) => vec![Rc::clone(inner)],
        Value::Borrow { lifetime, inner } => vec![Rc::clone(lifetime), Rc::clone(inner)],
        Value::Where(constrained) => vec![Rc::clone(&constrained.base)],
        Value::Product(parts) | Value::Sum(parts) => {
            parts.iter().map(|part| Rc::clone(&part.ty)).collect()
        }
        _ => Vec::new(),
    }
}
