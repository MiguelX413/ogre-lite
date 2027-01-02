//! Checks patterns, and matches values against them.

use crate::borrows::borrowed_if;
use crate::constraints::part_of;
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::erased::Role;
use crate::evaluate::{Stop, variable};
use crate::infer::unit;
use crate::members::Target;
use crate::numbers::{ObligationKind, parse};
use crate::proofs::Claim;
use crate::stuck::Step;
use crate::value::{Environment, Lazy, Location, Part, Value, ValueRef};
use ast::{ExprId, ExprKind};
use num_bigint::BigInt;
use std::rc::Rc;
use syntax::Literal;

/// The result of matching a value against a pattern.
pub(crate) enum Fit {
    /// The names in the pattern have been added.
    Yes(Environment),
    No,
    /// The value isn't known well enough.
    Unclear,
}

impl Checker<'_> {
    /// Checks a pattern and introduces its names. The types of later parts can depend on the
    /// value that it takes apart, if there is one already.
    pub(crate) fn pattern(&mut self, id: ExprId, ty: &ValueRef, value: Option<&ValueRef>) {
        crate::grow(|| self.pattern_inner(id, ty, value));
        // The pattern inside parentheses has the whole type already.
        let whole = self.behind(ty);
        if matches!(*whole, Value::Where(_)) && self.inner_pattern(id).is_none() {
            self.given_by_type(id, &whole);
        }
    }
    /// The pattern in parentheses that only group it.
    fn inner_pattern(&self, id: ExprId) -> Option<ExprId> {
        match self.kind(self.at(id)) {
            ExprKind::Group { expression, .. } if !self.is_named(*expression) => Some(*expression),
            _ => None,
        }
    }
    fn pattern_inner(&mut self, id: ExprId, ty: &ValueRef, value: Option<&ValueRef>) {
        let at = self.at(id);
        let span = self.span(id);
        // What is taken out of a borrowed value is borrowed too.
        let (ty, is_borrowed) = if matches!(
            self.kind(at),
            ExprKind::Name(_) | ExprKind::Discard | ExprKind::Typed { .. }
        ) || self.inner_pattern(id).is_some()
        {
            (Rc::clone(ty), false)
        } else {
            let inner = self.behind(ty);
            let is_borrowed = !Rc::ptr_eq(&inner, &self.normal(ty));
            (inner, is_borrowed)
        };
        let ty = &ty;
        if self.number_in(at).is_some() {
            let number = self.number_in(at).unwrap_or_default();
            self.require(ty, span, ObligationKind::Holds(number));
            self.claim(ty, span, Claim::Holds(id));
            return;
        }
        let whole = self.normal(ty);
        let ty = &if let Value::Where(_) = &*whole
            && !matches!(self.kind(at), ExprKind::Name(_) | ExprKind::Typed { .. })
            && self.inner_pattern(id).is_none()
        {
            self.unconstrained(&whole)
        } else {
            Rc::clone(ty)
        };
        match self.kind(at) {
            ExprKind::Name(_) => {
                self.note_run_time(at);
                self.introduce(at, ty, variable(at));
            }
            ExprKind::Discard => self.note_run_time(at),
            ExprKind::Unit { .. } => {
                self.expect(ty, &unit(), span);
            }
            ExprKind::Group { expression, .. } => {
                if self.is_named(*expression) {
                    self.tuple_pattern(id, &[*expression], ty, value, is_borrowed);
                } else {
                    self.pattern(*expression, ty, value);
                }
            }
            ExprKind::Tuple { elements, .. } => {
                self.tuple_pattern(id, elements, ty, value, is_borrowed);
            }
            ExprKind::Typed {
                expression,
                ty: stated,
                ..
            } => {
                let (_, stated_type) = self.type_value(*stated);
                // A name can be used as less than what its value is.
                let ty = if matches!(*self.normal(&stated_type), Value::Where(_)) {
                    Rc::clone(ty)
                } else {
                    self.unconstrained(ty)
                };
                if self.expect(&ty, &stated_type, self.span(*stated)) {
                    self.pattern(*expression, &stated_type, value);
                } else {
                    self.pattern(*expression, &Rc::new(Value::Unknown), None);
                }
            }
            ExprKind::Call { callee, argument } => {
                let constructor = self.infer(*callee);
                let constructor = self.look(&constructor, self.span(*callee));
                if !self.has_failed()
                    && !matches!(
                        self.members.get(&at.sibling(*callee)),
                        Some(Target::New | Target::Case(_))
                    )
                {
                    self.report(DiagnosticKind::NotAConstructor, self.span(*callee));
                }
                let contents = if let Value::Function { parameter, result } = &*constructor {
                    self.expect(ty, result, span);
                    Rc::clone(parameter)
                } else {
                    Rc::new(Value::Unknown)
                };
                let is_case = matches!(
                    self.members.get(&at.sibling(*callee)),
                    Some(Target::Case(_))
                );
                let value = value.map(|value| self.without_promise(value));
                let value = match value.as_deref() {
                    Some(Value::Case { contents, .. }) if is_case => Some(Rc::clone(contents)),
                    _ if is_case => None,
                    _ => value,
                };
                let contents = borrowed_if(is_borrowed, contents);
                self.pattern(*argument, &contents, value.as_ref());
            }
            ExprKind::Error => self.note_unknown(),
            // A literal without a type yet, such as a string.
            _ => self.note_later(span),
        }
    }
    fn tuple_pattern(
        &mut self,
        id: ExprId,
        elements: &[ExprId],
        ty: &ValueRef,
        value: Option<&ValueRef>,
        is_borrowed: bool,
    ) {
        let span = self.span(id);
        let ty = self.look(ty, span);
        let parts = self.matching_parts(elements, &ty).unwrap_or_else(|| {
            let mut parts = Vec::with_capacity(elements.len());
            for element in elements {
                let (name, value) = self.element(*element);
                parts.push(Part {
                    name: name.map(|name| self.part_name(name)),
                    origin: None,
                    ty: self.open_type(self.span(value)),
                    body: None,
                });
            }
            self.expect(&ty, &Rc::new(Value::Product(parts.clone())), span);
            parts
        });
        for (index, element) in elements.iter().enumerate() {
            let (name, pattern) = self.element(*element);
            let whole = value.map_or_else(|| self.pattern_value(self.at(id)), Rc::clone);
            let ty = borrowed_if(is_borrowed, self.part_type(&parts, index, &whole));
            if let Some(name) = name {
                self.note_type(name, &ty);
            }
            let value = value.map(|value| part_of(&self.force(value), index));
            self.pattern(pattern, &ty, value.as_ref());
        }
    }
    /// The number that a literal pattern fits.
    pub(crate) fn number_in(&self, at: Location) -> Option<BigInt> {
        match self.kind(at) {
            ExprKind::Literal {
                text,
                kind: Literal::Int { base, .. },
            } => Some(parse(text, *base)),
            _ => None,
        }
    }

    pub(crate) fn fit(&mut self, at: Location, value: &ValueRef, environment: &Environment) -> Fit {
        crate::grow(|| self.fit_inner(at, value, environment))
    }
    fn fit_inner(&mut self, at: Location, value: &ValueRef, environment: &Environment) -> Fit {
        let value = self.force(value);
        if let Some(expected) = self.number_in(at) {
            return match &*value {
                Value::Number(number) if *number == expected => Fit::Yes(environment.clone()),
                Value::Number(_) => Fit::No,
                _ => Fit::Unclear,
            };
        }
        match self.kind(at) {
            // The type of a result can depend on what `_` stands for.
            ExprKind::Name(_) | ExprKind::Discard => {
                Fit::Yes(environment.with(at, Lazy::Ready(Rc::clone(&value))))
            }
            ExprKind::Unit { .. } => Fit::Yes(environment.clone()),
            ExprKind::Group { expression, .. } if self.is_named_in(at.sibling(*expression)) => {
                self.fit_parts(at, &[*expression], &value, environment)
            }
            ExprKind::Group { expression, .. } | ExprKind::Typed { expression, .. } => {
                self.fit(at.sibling(*expression), &value, environment)
            }
            ExprKind::Tuple { elements, .. } => self.fit_parts(at, elements, &value, environment),
            ExprKind::Call { callee, argument } => {
                let argument = at.sibling(*argument);
                match (self.members.get(&at.sibling(*callee)), &*value) {
                    (Some(Target::New), _) => self.fit(argument, &value, environment),
                    (Some(Target::Case(expected)), Value::Case { index, contents }) => {
                        if expected == index {
                            self.fit(argument, contents, environment)
                        } else {
                            Fit::No
                        }
                    }
                    _ => Fit::Unclear,
                }
            }
            _ => Fit::Unclear,
        }
    }
    fn fit_parts(
        &mut self,
        at: Location,
        elements: &[ExprId],
        value: &ValueRef,
        environment: &Environment,
    ) -> Fit {
        let parts;
        let values = match &**value {
            Value::Tuple(values) => values,
            _ if value.is_open() => {
                parts = (0..elements.len())
                    .map(|index| Rc::new(Step::Part(Rc::clone(value), index).into()))
                    .collect();
                &parts
            }
            _ => return Fit::Unclear,
        };
        let mut environment = environment.clone();
        let mut unclear = false;
        for (element, value) in elements.iter().zip(values) {
            let pattern = match self.kind(at.sibling(*element)) {
                ExprKind::Named { value, .. } => *value,
                _ => *element,
            };
            match self.fit(at.sibling(pattern), value, &environment) {
                Fit::Yes(inner) => environment = inner,
                Fit::No => return Fit::No,
                Fit::Unclear => unclear = true,
            }
        }
        if unclear {
            Fit::Unclear
        } else {
            Fit::Yes(environment)
        }
    }

    /// Gives the names in the pattern of a `let` values that are computed when needed, and
    /// that `wrap` can change.
    pub(crate) fn bind(
        &self,
        pattern: Location,
        value: Location,
        environment: &Environment,
        wrap: impl Fn(Location, Box<Lazy>) -> Lazy,
    ) -> Environment {
        let mut result = environment.clone();
        let mut pending = vec![pattern];
        while let Some(at) = pending.pop() {
            match self.kind(at) {
                ExprKind::Name(_) if at == pattern => {
                    let lazy = Lazy::Waiting(value, environment.clone());
                    return environment.with(at, wrap(at, Box::new(lazy)));
                }
                ExprKind::Name(_) => {
                    let part = Lazy::Part {
                        name: at,
                        pattern,
                        value,
                        environment: environment.clone(),
                    };
                    result = result.with(at, wrap(at, Box::new(part)));
                }
                ExprKind::Group { expression, .. } | ExprKind::Typed { expression, .. } => {
                    pending.push(at.sibling(*expression));
                }
                ExprKind::Named { value, .. } => pending.push(at.sibling(*value)),
                ExprKind::Call { argument, .. } => pending.push(at.sibling(*argument)),
                ExprKind::Tuple { elements, .. } => {
                    pending.extend(elements.iter().map(|element| at.sibling(*element)));
                }
                _ => {}
            }
        }
        result
    }
    /// Computes one name in the pattern of a `let`.
    pub(crate) fn evaluate_part_of(
        &mut self,
        name: Location,
        pattern: Location,
        value: Location,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let value = self.evaluate(value, environment)?;
        let Fit::Yes(names) = self.fit(pattern, &value, &Environment::default()) else {
            return Ok(Rc::new(Value::Later));
        };
        let entry = names.find(name).map(|entry| entry.borrow().clone());
        Ok(match entry {
            Some(Lazy::Ready(value)) => value,
            _ => Rc::new(Value::Later),
        })
    }

    /// The parts of a product, if a tuple with these elements can have that type. The names of
    /// the elements then refer to the parts.
    pub(crate) fn matching_parts(
        &mut self,
        elements: &[ExprId],
        product: &Value,
    ) -> Option<Vec<Part>> {
        let Value::Product(parts) = product else {
            return None;
        };
        let same_names = |(element, part): (&ExprId, &Part)| {
            let (name, _) = self.element(*element);
            name.map(|name| self.part_name(name)) == part.name
        };
        if elements.len() != parts.len() || !elements.iter().zip(parts).all(same_names) {
            return None;
        }
        for (element, part) in elements.iter().zip(parts) {
            if let (Some(name), _) = self.element(*element) {
                self.refer(name, part.origin);
            }
        }
        Some(parts.clone())
    }
    /// The name and the contents of an element of a tuple.
    pub(crate) fn element(&self, id: ExprId) -> (Option<Location>, ExprId) {
        match self.kind(self.at(id)) {
            ExprKind::Named { name, value, .. } => (Some(self.at(*name)), *value),
            _ => (None, id),
        }
    }
    /// An element of a tuple without its name.
    pub(crate) fn element_value(&self, element: Location) -> Location {
        match self.kind(element) {
            ExprKind::Named { value, .. } => element.sibling(*value),
            _ => element,
        }
    }
    pub(crate) fn is_named(&self, id: ExprId) -> bool {
        self.is_named_in(self.at(id))
    }
    pub(crate) fn is_named_in(&self, at: Location) -> bool {
        matches!(self.kind(at), ExprKind::Named { .. })
    }

    /// Checks `(a, b)`, or `(name := a)` with a single element.
    pub(crate) fn check_tuple(&mut self, id: ExprId, elements: &[ExprId], expected: &ValueRef) {
        let expected = self.look(expected, self.span(id));
        if let Some(parts) = self.matching_parts(elements, &expected) {
            let is_dependent = parts.iter().any(|part| part.body.is_some());
            if is_dependent {
                self.note_erased(id, Role::Mentioned, &expected);
            }
            let mut values = Vec::new();
            for (index, element) in elements.iter().enumerate() {
                let ty = self.part_type(&parts, index, &Rc::new(Value::Tuple(values.clone())));
                let value = self.check_element(*element, &parts[index], &ty);
                if is_dependent {
                    values.push(self.value_or_later(value));
                }
            }
            return;
        }
        let found = self.infer_tuple(elements);
        self.expect(&expected, &found, self.span(id));
    }
    /// Checks an element of a tuple, and returns it without its name.
    pub(crate) fn check_element(&mut self, element: ExprId, part: &Part, ty: &ValueRef) -> ExprId {
        let (name, value) = self.element(element);
        if part.body.is_some() {
            if self.is_unsupported(ty) {
                self.note_later(self.span(value));
            }
            self.require_known(ty, self.span(value));
        }
        self.check(value, ty);
        if let Some(name) = name {
            self.name(name, ty);
        }
        value
    }
    pub(crate) fn infer_tuple(&mut self, elements: &[ExprId]) -> ValueRef {
        let mut names = std::collections::HashSet::new();
        let mut parts = Vec::with_capacity(elements.len());
        for element in elements {
            let (name, value) = self.element(*element);
            let ty = self.infer(value);
            let text = name.map(|name| {
                self.name(name, &ty);
                self.part_name(name)
            });
            if let (Some(name), Some(text)) = (name, &text)
                && !names.insert(Rc::clone(text))
            {
                self.report(DiagnosticKind::RepeatedPart, self.span(name.id));
            }
            parts.push(Part {
                name: text,
                origin: None,
                ty,
                body: None,
            });
        }
        Rc::new(Value::Product(parts))
    }
}
