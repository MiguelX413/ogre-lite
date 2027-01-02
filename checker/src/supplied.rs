//! Finds the classes that supply the operators of types other than integers.

use crate::classes::Constraint;
use crate::declarations::{Checker, PRELUDE};
use crate::diagnostics::DiagnosticKind;
use crate::entailment::Answer;
use crate::infer::{function, function_called, universe};
use crate::numbers::ObligationKind;
use crate::operators::boolean_type;
use crate::value::{Location, Part, Value, ValueRef};
use ast::{BinaryOp, Calls, ComparisonOp, ExprId, ExprKind, Operator};
use std::rc::Rc;
use syntax::Span;

/// What a class can say about an operator.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum Role {
    /// `T -> T -> T`
    Computes,
    /// `&T -> &T -> Bool`
    Compares,
    /// Another operator decides what it does, or it only works on `Bool`.
    Fixed,
    /// `>>=`, which always uses the standard `Monad`.
    Joins,
    /// `T -> T -> T`, where the arguments can have conditions.
    Divides,
}

const OPERATORS: [(Operator, &str); 20] = [
    (Operator::Binary(BinaryOp::Plus), "(+)"),
    (Operator::Binary(BinaryOp::Minus), "(-)"),
    (Operator::Binary(BinaryOp::Star), "(*)"),
    (Operator::Binary(BinaryOp::Slash), "(/)"),
    (Operator::Binary(BinaryOp::Percent), "(%)"),
    (Operator::Binary(BinaryOp::Power), "(**)"),
    (Operator::Binary(BinaryOp::And), "(&)"),
    (Operator::Binary(BinaryOp::AndAnd), "(&&)"),
    (Operator::Binary(BinaryOp::Or), "(|)"),
    (Operator::Binary(BinaryOp::OrOr), "(||)"),
    (Operator::Binary(BinaryOp::Caret), "(^)"),
    (Operator::Binary(BinaryOp::Shl), "(<<)"),
    (Operator::Binary(BinaryOp::Shr), "(>>)"),
    (Operator::Binary(BinaryOp::Bind), "(>>=)"),
    (Operator::Comparison(ComparisonOp::Lt), "(<)"),
    (Operator::Comparison(ComparisonOp::Le), "(<=)"),
    (Operator::Comparison(ComparisonOp::Gt), "(>)"),
    (Operator::Comparison(ComparisonOp::Ge), "(>=)"),
    (Operator::Comparison(ComparisonOp::Eq), "(==)"),
    (Operator::Comparison(ComparisonOp::Ne), "(!=)"),
];

/// The name of a part that is an operator, however it was written. `≤` is `<=`.
pub(crate) fn operator_name(operator: Operator) -> &'static str {
    let mut operators = OPERATORS.iter();
    operators
        .find(|(other, _)| *other == operator)
        .map_or("_", |(_, name)| name)
}
/// The operation that an operator uses. Every comparison comes from `==` or `<=`.
pub(crate) fn operation(operator: Operator) -> &'static str {
    operator_name(match operator {
        Operator::Comparison(ComparisonOp::Ne) => Operator::Comparison(ComparisonOp::Eq),
        Operator::Comparison(ComparisonOp::Lt | ComparisonOp::Gt | ComparisonOp::Ge) => {
            Operator::Comparison(ComparisonOp::Le)
        }
        other => other,
    })
}

fn role(operator: Operator) -> Role {
    match operator {
        Operator::Comparison(ComparisonOp::Eq | ComparisonOp::Le) => Role::Compares,
        Operator::Comparison(_) | Operator::Binary(BinaryOp::AndAnd | BinaryOp::OrOr) => {
            Role::Fixed
        }
        Operator::Binary(BinaryOp::Slash | BinaryOp::Percent) => Role::Divides,
        Operator::Binary(BinaryOp::Bind) => Role::Joins,
        Operator::Binary(_) => Role::Computes,
    }
}

impl Checker<'_> {
    /// Requires a type to have an operator, given what is known here.
    pub(crate) fn supplied(&self, id: ExprId, operator: Operator) -> ObligationKind {
        ObligationKind::Supplied(operator, id, Rc::clone(&self.context.assumptions))
    }
    pub(crate) fn check_supplied(
        &mut self,
        id: ExprId,
        ty: &ValueRef,
        span: Span,
        operator: Operator,
    ) {
        let ty = self.look(ty, span);
        match &*ty {
            Value::Unknown | Value::Meta(_) => return,
            _ if ty.has_numbers() => return,
            // Classes are about the types of values.
            Value::Universe(_) => {
                let ty = self.show(&ty);
                return self.report(DiagnosticKind::UnsupportedOperand { ty }, span);
            }
            _ => {}
        }
        let name = operation(operator);
        let mut found = self.classes_with(&ty, &universe(1), name, span);
        if found.len() > 1 {
            let classes: Vec<_> = found.iter().map(|(found, ..)| found.class).collect();
            let classes = self.class_names(&classes);
            return self.report(DiagnosticKind::AmbiguousMember { classes }, span);
        }
        match found.pop() {
            Some((_, Answer::Later, _)) => self.note_later(span),
            Some((_, Answer::TooDeep, _)) => self.report(DiagnosticKind::TooManySteps, span),
            // An operator says nothing about the other arguments of its class.
            Some((constraint, Answer::Open, _)) if constraint.arguments.len() > 1 => {
                self.report(DiagnosticKind::TypeNeeded, span);
            }
            Some((constraint, ..)) => self.note_supplier(id, &constraint),
            None => {
                let ty = self.show(&ty);
                let kind = match self.standard_class(name, span) {
                    Some(class) => DiagnosticKind::NoInstance { ty, class },
                    None => DiagnosticKind::UnsupportedOperand { ty },
                };
                self.report(kind, span);
            }
        }
    }
    /// The name of the class in the standard file that has an operation.
    fn standard_class(&mut self, name: &str, span: Span) -> Option<String> {
        let classes = self.all_classes();
        let class = classes.into_iter().find(|class| {
            let constraint = Constraint {
                class: *class,
                arguments: vec![Rc::new(Value::Unknown)],
            };
            class.file == PRELUDE && self.operation(&constraint, name, span).is_some()
        })?;
        Some(self.class_name(class).to_owned())
    }
    /// Whether this is about a class that a product or sum has if all its parts do.
    /// `Unit` has instances in the standard file.
    pub(crate) fn is_automatic(&self, constraint: &Constraint) -> bool {
        let class = constraint.class;
        let ty = constraint.arguments.last().map(|ty| self.force(ty));
        if class.file != PRELUDE {
            return false;
        }
        match (self.class_name(class), ty.as_deref()) {
            ("Eq" | "Ord" | "Clone" | "Copy", Some(Value::Product(parts) | Value::Sum(parts))) => {
                !parts.is_empty()
            }
            // Several parts would be a C struct.
            ("Foreign", Some(Value::Product(parts))) => parts.len() == 1,
            _ => false,
        }
    }

    /// A type for each argument of a class, called what the class calls it.
    pub(crate) fn sample_arguments(&mut self, class: Location, arity: usize) -> Vec<ValueRef> {
        let mut names = self.argument_names(class, arity);
        names.resize(arity, class);
        names.into_iter().map(|name| self.fixed(name)).collect()
    }
    /// What a class calls its arguments, as far as it is written as a function.
    pub(crate) fn argument_names(&self, mut class: Location, arity: usize) -> Vec<Location> {
        let mut names = Vec::new();
        while names.len() < arity
            && let ExprKind::Closure {
                parameter, body, ..
            } = self.kind(self.inside(class))
        {
            names.push(class.sibling(*parameter));
            class = class.sibling(*body);
        }
        names
    }
    fn inside(&self, mut at: Location) -> Location {
        while let ExprKind::Group { expression, .. } = self.kind(at)
            && self.named_type(at).is_none()
        {
            at = at.sibling(*expression);
        }
        at
    }
    /// Checks the operators of a class, whose contents these are for `subject`.
    pub(crate) fn check_class_operators(
        &mut self,
        class: ExprId,
        parts: &[Part],
        subject: &ValueRef,
    ) {
        for (index, part) in parts.iter().enumerate() {
            let mut operators = OPERATORS.iter();
            let operator = operators.find(|(_, name)| part.name.as_deref() == Some(name));
            let Some((operator, name)) = operator else {
                continue;
            };
            let span = self.class_part(class, index);
            let role = role(*operator);
            let result = match role {
                Role::Computes | Role::Divides => Rc::clone(subject),
                Role::Compares => boolean_type(),
                Role::Fixed => {
                    let name = (*name).to_owned();
                    self.report(DiagnosticKind::FixedOperator { name }, span);
                    continue;
                }
                Role::Joins => continue,
            };
            let side = if role == Role::Compares {
                self.borrowed_at(class, Rc::clone(subject))
            } else {
                Rc::clone(subject)
            };
            // A call can give away the first side when it gets the second one.
            let inner = [Calls::Once, Calls::Many]
                .map(|calls| function_called(calls, Rc::clone(&side), Rc::clone(&result)));
            let mut expected = inner
                .map(|inner| function(Rc::clone(&side), inner))
                .to_vec();
            if role == Role::Compares {
                expected.remove(0);
            }
            let plain = (role == Role::Divides).then(|| self.without_conditions(&part.ty, 2));
            let plain = plain
                .flatten()
                .map_or(Rc::clone(&part.ty), |(plain, ..)| plain);
            let mut all = expected.iter().cloned();
            if !all.any(|expected| self.is_same(&[expected], &[Rc::clone(&plain)])) {
                let kind = DiagnosticKind::Mismatch {
                    expected: self.show(&expected[0]),
                    found: self.show(&part.ty),
                };
                self.report(kind, span);
            }
        }
    }
    /// Where a part of a class is, or the whole class if that is written in another way.
    fn class_part(&self, class: ExprId, index: usize) -> Span {
        let parts = self.class_parts(self.at(class));
        let named = parts.get(index).and_then(|part| self.named_type(*part));
        self.span(named.map_or(class, |(name, _)| name.id))
    }
    /// The parts that a class writes one by one.
    pub(crate) fn class_parts(&self, class: Location) -> Vec<Location> {
        let mut at = self.inside(class);
        while let ExprKind::Closure { body, .. } = self.kind(at) {
            at = self.inside(at.sibling(*body));
        }
        match self.kind(at) {
            ExprKind::Compound { parts, .. } => {
                parts.iter().map(|part| at.sibling(*part)).collect()
            }
            _ => vec![at],
        }
    }
}
