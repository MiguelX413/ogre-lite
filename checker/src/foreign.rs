//! Checks functions written in C, which `foreign("name")` gives.
//!
//! Nothing can check what C does, so its functions are unsafe. Their types are believed, except
//! that C can only take and return types with `Foreign`.

use crate::classes::Constraint;
use crate::declarations::Checker;
use crate::unsafety::Unsafety;
use crate::value::{Location, Value, ValueRef, Variable};
use ast::{ExprId, ExprKind};
use resolver::{Builtin, Definition};
use std::collections::HashSet;
use std::rc::Rc;
use syntax::{Literal, Span};

impl Checker<'_> {
    /// Whether this is the name `foreign`.
    pub(crate) fn is_foreign(&self, at: Location) -> bool {
        matches!(self.kind(at), ExprKind::Name(_))
            && self.definition(at) == Some(Definition::Builtin(Builtin::Foreign))
    }
    /// The function that `foreign("name")` gives. Nothing is known about it, but the same arguments
    /// give the same result.
    pub(crate) fn foreign_value(&mut self, at: Location) -> Value {
        self.note_run_time(at);
        Value::Variable(Variable {
            name: at,
            number: 0,
            birth: 0,
        })
    }
    /// Checks `foreign("name")`, whose type has to be stated.
    pub(crate) fn check_foreign(&mut self, id: ExprId, argument: ExprId, expected: &ValueRef) {
        let span = self.span(id);
        let name = self.without_parentheses(argument);
        if !matches!(self.kind(self.at(name)), ExprKind::Literal { text, kind: Literal::String { .. } }
            if is_c_name(text))
        {
            self.report(Unsafety::ForeignName, self.span(argument));
        }
        let (parameter, result) = match &**expected {
            Value::Unknown | Value::Later | Value::Stuck(_) => return,
            Value::Function {
                is_unsafe: true,
                parameter,
                result,
                ..
            } => (parameter, result),
            Value::Dependent(dependent) if dependent.is_unsafe => {
                (&dependent.parameter, &dependent.shown)
            }
            _ => return self.report(Unsafety::ForeignType, span),
        };
        self.locals.insert(self.at(id), Rc::clone(expected));
        let parameter = self.unconstrained(parameter);
        if let Value::Product(parts) = &*parameter {
            for part in parts {
                self.require_passable(&part.ty, span);
            }
        } else {
            self.require_passable(&parameter, span);
        }
        let result = self.normal(result);
        let result = match &*result {
            Value::Io(result) => result,
            _ => &result,
        };
        if self.has_condition(result) {
            return self.report(Unsafety::UnprovenResult, span);
        }
        self.require_foreign(result, span);
    }
    /// Requires a type that C can take. A `&T` becomes a pointer there.
    fn require_passable(&mut self, ty: &ValueRef, span: Span) {
        let ty = self.unconstrained(ty);
        match &*ty {
            Value::Borrow { inner, .. } => self.require_foreign(inner, span),
            _ => self.require_foreign(&ty, span),
        }
    }
    fn require_foreign(&mut self, ty: &ValueRef, span: Span) {
        let constraint = Constraint {
            class: self.standard_class_id("Foreign"),
            arguments: vec![self.unconstrained(ty)],
        };
        self.require_instance(constraint, span);
    }
    /// Whether the values of a type that C can return have to meet a condition.
    fn has_condition(&mut self, ty: &ValueRef) -> bool {
        let mut opened = HashSet::new();
        let mut ty = self.normal(ty);
        loop {
            let inner = match &*ty {
                Value::Where(_) => return true,
                Value::Product(parts) if parts.len() == 1 => Rc::clone(&parts[0].ty),
                Value::New {
                    definition,
                    arguments,
                } if opened.insert(definition.name) => {
                    let Ok(contents) = self.contents(definition, arguments) else {
                        return false;
                    };
                    contents
                }
                _ => return false,
            };
            ty = self.normal(&inner);
        }
    }
}

/// Whether a string is the name of something in C.
fn is_c_name(text: &str) -> bool {
    let name = text
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'));
    name.is_some_and(|name| {
        !name.is_empty()
            && !name.starts_with(|first: char| first.is_ascii_digit())
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    })
}
