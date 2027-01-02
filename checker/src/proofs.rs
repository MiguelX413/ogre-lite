//! Checks what must be proven, such as that a divisor isn't zero.

use crate::arithmetic::{Formula, Linear};
use crate::conversions::Conversion;
use crate::declarations::Checker;
use crate::dependent::Dependent;
use crate::diagnostics::DiagnosticKind;
use crate::evaluate::{Stop, variable};
use crate::facts::Proof;
use crate::members::Target;
use crate::numbers::ObligationKind;
use crate::operators::truth;
use crate::supplied::operator_name;
use crate::value::{Environment, Lazy, Value, ValueRef};
use ast::{ExprId, ExprKind, Operator};
use num_bigint::{BigInt, Sign};
use std::rc::Rc;
use syntax::Span;

/// Something that must be proven about an operation.
#[derive(Copy, Clone, Debug)]
pub(crate) enum Claim {
    /// The divisor of this operator isn't zero. `(/)` has to work for every one that it can get.
    Nonzero(ExprId, Option<ExprId>),
    /// The result of this conversion is in its type. If nothing is converted here, that must be
    /// so for every argument.
    Fits(ExprId),
    /// The type of this number, which is an expression or a pattern, has it.
    Holds(ExprId),
    /// The condition of a `claim` is true.
    Stated(ExprId),
    /// The condition of a `trust` isn't known to be false.
    Trusted(ExprId),
    /// A value meets the conditions of the type it is used as.
    Meets(ExprId),
}

impl Checker<'_> {
    /// Requires a proof about numbers of a type.
    pub(crate) fn claim(&mut self, ty: &ValueRef, span: Span, claim: Claim) {
        let environment = self.context.environment.clone();
        self.require(ty, span, ObligationKind::Proven(claim, environment));
    }
    /// Remembers what a conversion or `(/)(a)` is called with, to check that it fits.
    pub(crate) fn note_argument(&mut self, callee: ExprId, argument: ExprId) {
        let callee = self.without_parentheses(callee);
        if let ExprKind::Associated { .. } = self.kind(self.at(callee)) {
            let argument = self.without_parentheses(argument);
            self.arguments.insert(self.at(callee), argument);
        } else if let ExprKind::Call { callee, .. } = self.kind(self.at(callee)) {
            let operator = self.at(self.without_parentheses(*callee));
            if let ExprKind::Operator { .. } = self.kind(operator) {
                let argument = self.without_parentheses(argument);
                self.arguments.insert(operator, argument);
            }
        }
    }
    /// Checks `(/)`, `(/)(a)` or `U8::from` as if it were `a => b => a / b`, `b => a / b` or
    /// `n => U8::from(n)`. So it can be a function whose arguments have conditions, and a proof
    /// can use those.
    pub(crate) fn check_as_closure(&mut self, id: ExprId, expected: &ValueRef) {
        let first = self.context.obligations.len();
        let found = self.infer(id);
        let operation = match self.kind(self.at(id)) {
            ExprKind::Call { callee, .. } => self.without_parentheses(*callee),
            _ => id,
        };
        let at = self.at(id);
        let count = match (self.kind(at), self.members.get(&at)) {
            (ExprKind::Operator { .. }, _) => 2,
            (ExprKind::Call { .. }, _) | (_, Some(Target::Convert(_))) => 1,
            _ => 0,
        };
        let Some((plain, last, environment)) = self.without_conditions(expected, count) else {
            self.expect(expected, &found, self.span(id));
            return;
        };
        self.expect(&plain, &found, self.span(id));
        for obligation in &mut self.context.obligations[first..] {
            // The arguments that are already there have their own.
            if let ObligationKind::Proven(Claim::Nonzero(own, None) | Claim::Fits(own), known) =
                &mut obligation.kind
                && *own == operation
            {
                obligation.ty = Rc::clone(&last);
                known.clone_from(&environment);
            }
        }
    }
    /// A function type without the conditions of its first arguments, with the type of the last
    /// one of those, and what is known about the others. This is `None` if there are no
    /// conditions, or if it can't be written like that.
    pub(crate) fn without_conditions(
        &mut self,
        ty: &ValueRef,
        count: usize,
    ) -> Option<(ValueRef, ValueRef, Environment)> {
        let mut parameters = Vec::new();
        let mut names = Vec::new();
        let mut environment = self.context.environment.clone();
        let mut result = self.normal(ty);
        for index in 0..count {
            let is_unsafe = result.is_unsafe();
            let (calls, parameter, inner) = match &*result {
                Value::Function {
                    calls,
                    parameter,
                    result,
                    ..
                } => (Rc::clone(calls), Rc::clone(parameter), Rc::clone(result)),
                Value::Dependent(dependent) => {
                    if let [name] = dependent.names[..]
                        && index + 1 < count
                        && let Lazy::Ready(value) = variable(name)
                    {
                        for condition in self.conditions_for(&dependent.parameter, &value) {
                            environment = environment.given(condition, true);
                        }
                    }
                    names.extend(dependent.names.iter().copied());
                    let parameter = Rc::clone(&dependent.parameter);
                    (
                        Rc::clone(&dependent.calls),
                        parameter,
                        Rc::clone(&dependent.shown),
                    )
                }
                _ => return None,
            };
            parameters.push((is_unsafe, calls, parameter));
            result = self.normal(&inner);
        }
        let last = Rc::clone(&parameters.last()?.2);
        let mut has_conditions = false;
        let mut plain = result;
        for (is_unsafe, calls, parameter) in parameters.iter().rev() {
            has_conditions |= matches!(*self.normal(parameter), Value::Where(_));
            plain = Rc::new(Value::Function {
                is_unsafe: *is_unsafe,
                calls: Rc::clone(calls),
                parameter: self.unconstrained(parameter),
                result: plain,
            });
        }
        let is_possible = has_conditions && !self.mentions(&plain, &names);
        is_possible.then_some((plain, last, environment))
    }
    pub(crate) fn without_parentheses(&self, mut id: ExprId) -> ExprId {
        while let ExprKind::Group { expression, .. } = self.kind(self.at(id)) {
            id = *expression;
        }
        id
    }
    pub(crate) fn prove(
        &mut self,
        ty: &ValueRef,
        span: Span,
        claim: Claim,
        environment: &Environment,
    ) {
        if let Claim::Meets(id) = claim {
            return self.prove_conditions(ty, span, id, environment);
        }
        let given = ty;
        let ty = self.unconstrained(given);
        // Other types can't be used here, which is checked separately.
        if !ty.has_numbers() {
            if let Claim::Nonzero(operator, right) = claim {
                self.prove_division(given, span, operator, right, environment);
            }
            return;
        }
        // Without an argument, this is about any that the type allows.
        let argument = match claim {
            Claim::Nonzero(operator, None) | Claim::Fits(operator) => {
                let at = self.at(operator);
                let argument = self.arguments.get(&at).copied();
                if argument.is_none() {
                    let value = self.fixed(at);
                    let mut known = environment.clone();
                    for condition in self.conditions_for(given, &value) {
                        known = known.given(condition, true);
                    }
                    return self.prove_operation(&ty, span, claim, (None, Some(value)), &known);
                }
                argument
            }
            Claim::Nonzero(_, divisor) => divisor,
            _ => None,
        };
        if let Some(argument) = argument {
            let value = self.attempt(|checker| checker.evaluate(checker.at(argument), environment));
            let argument = (Some(argument), value);
            return self.prove_operation(&ty, span, claim, argument, environment);
        }
        match claim {
            Claim::Stated(condition) => self.prove_stated(span, condition, environment),
            Claim::Trusted(condition) => self.check_trusted(span, condition, environment),
            Claim::Holds(id) => {
                if let Some(number) = self.number_in(self.at(id)) {
                    self.prove_holds(&ty, span, &number, environment);
                }
            }
            Claim::Meets(_) | Claim::Nonzero(..) | Claim::Fits(_) => {}
        }
    }
    /// Proves that the sides of an operator meet the conditions of the operation that a class
    /// has for it. Those that aren't written can be anything that the type allows.
    fn prove_division(
        &mut self,
        given: &ValueRef,
        span: Span,
        operator: ExprId,
        right: Option<ExprId>,
        environment: &Environment,
    ) {
        let at = self.at(operator);
        let (left, name) = match self.kind(at) {
            ExprKind::Binary { op, left, .. } => (Some(*left), Operator::Binary(*op)),
            ExprKind::Operator { op, .. } => (None, *op),
            _ => return,
        };
        let constraint = self.operand_at(at, environment).ok();
        let operation = constraint
            .and_then(|operand| operand.constraint)
            .and_then(|constraint| self.operation(&constraint, operator_name(name), span));
        let Some(operation) = operation else {
            // Without a type, something else is reported.
            if !matches!(*self.normal(given), Value::Unknown | Value::Meta(_)) {
                self.note_later(span);
            }
            return;
        };
        let right = right.or_else(|| self.arguments.get(&at).copied());
        let mut ty = self.normal(&operation.ty);
        let mut known = environment.clone();
        for (side, is_right) in [(left, false), (right, true)] {
            let (value, span) = if let Some(side) = side {
                let side = self.at(side);
                let value = self.attempt(|checker| checker.evaluate(side, environment));
                (value, self.span(side.id))
            } else {
                let value = self.fixed(at);
                if is_right {
                    for condition in self.conditions_for(given, &value) {
                        known = known.given(condition, true);
                    }
                }
                (Some(value), span)
            };
            let (Value::Function { parameter, .. } | Value::Dependent(Dependent { parameter, .. })) =
                &*ty
            else {
                return;
            };
            if matches!(*self.normal(parameter), Value::Where(_)) {
                self.prove_meets(parameter, span, value.clone(), &known);
            }
            let value = value.unwrap_or_else(|| Rc::new(Value::Later));
            let Some(result) = self.result_of(&ty, &value) else {
                return;
            };
            ty = self.normal(&result);
        }
    }
    /// Proves that an operation works for an argument, which is written somewhere or can be any
    /// that fits what is known. It has no value if that takes too long to compute.
    fn prove_operation(
        &mut self,
        ty: &ValueRef,
        span: Span,
        claim: Claim,
        (argument, value): (Option<ExprId>, Option<ValueRef>),
        environment: &Environment,
    ) {
        if let Claim::Fits(conversion) = claim {
            let span = argument.map_or(span, |argument| self.span(argument));
            self.prove_fits(ty, span, conversion, value.as_ref(), environment);
        } else {
            self.prove_nonzero(ty, span, value.as_ref(), environment);
        }
    }
    fn number_in_value(&self, value: Option<&ValueRef>) -> Option<BigInt> {
        match &*self.force(value?) {
            Value::Number(number) => Some(number.clone()),
            _ => None,
        }
    }
    fn prove_nonzero(
        &mut self,
        ty: &ValueRef,
        span: Span,
        divisor: Option<&ValueRef>,
        environment: &Environment,
    ) {
        if let Some(number) = self.number_in_value(divisor) {
            if number.sign() == Sign::NoSign {
                self.report(DiagnosticKind::DivisionByZero, span);
            }
            return;
        }
        let proof = self.find_proof(environment, |checker, terms| {
            let mut all = Vec::new();
            let divisor = checker.number(
                terms,
                divisor.cloned().ok_or(Stop::TooManySteps),
                ty,
                &mut all,
            );
            all.push(Formula::equal(&divisor, &Linear::default()));
            Formula::All(all)
        });
        self.require_proof(proof, DiagnosticKind::MaybeDivisionByZero, span);
    }
    fn prove_fits(
        &mut self,
        source: &ValueRef,
        span: Span,
        conversion: ExprId,
        argument: Option<&ValueRef>,
        environment: &Environment,
    ) {
        let at = self.at(conversion);
        let (Some(target), Some(Target::Convert(kind))) = (
            self.operands.get(&at).cloned(),
            self.members.get(&at).copied(),
        ) else {
            return;
        };
        let fits = kind != Conversion::Exact
            || self.holds_all(&target, source)
            || self.is_same(&[Rc::clone(&target)], &[Rc::clone(source)]);
        if !fits {
            self.prove_in_range(source, &target, span, argument, environment);
        }
        let whole = self.converted.get(&at).map(|types| Rc::clone(&types.to));
        if let Some(whole) = whole
            && matches!(*whole, Value::Where(_))
            && !self.has_failed()
        {
            let value = self.attempt(|checker| {
                let argument = argument.ok_or(Stop::TooManySteps)?;
                let converted = checker.convert_at(at, environment, argument);
                converted.map(Rc::new)
            });
            self.prove_meets(&whole, span, value, environment);
        }
    }
    fn prove_in_range(
        &mut self,
        source: &ValueRef,
        target: &ValueRef,
        span: Span,
        argument: Option<&ValueRef>,
        environment: &Environment,
    ) {
        if let Some(number) = self.number_in_value(argument) {
            return self.prove_holds(target, span, &number, environment);
        }
        let proof = self.find_proof(environment, |checker, terms| {
            let mut all = Vec::new();
            let number = checker.number(
                terms,
                argument.cloned().ok_or(Stop::TooManySteps),
                source,
                &mut all,
            );
            if checker.has_known_range(target) {
                all.push(checker.outside(&number, target, true));
            }
            let is_wider = checker.exceeds(terms, source, target, &number, &mut all);
            all.extend(is_wider);
            Formula::All(all)
        });
        let ty = self.show(target);
        self.require_proof(proof, DiagnosticKind::MaybeOutOfRange { ty }, span);
    }
    fn prove_stated(&mut self, span: Span, condition: ExprId, environment: &Environment) {
        let at = self.at(condition);
        let proof = self.find_proof(environment, |checker, terms| {
            let value = checker.evaluate(at, environment);
            checker.formula(terms, value, false)
        });
        // Even something false is proven where the code can't be reached.
        if proof != Proof::Found {
            let value = self.attempt(|checker| checker.evaluate(at, environment));
            if value.is_some_and(|value| truth(&self.force(&value)) == Some(false)) {
                return self.report(DiagnosticKind::FalseClaim, span);
            }
        }
        self.require_proof(proof, DiagnosticKind::UnprovenClaim, span);
    }
    /// Reports a condition that is believed, but that is certainly false.
    fn check_trusted(&mut self, span: Span, condition: ExprId, environment: &Environment) {
        let at = self.at(condition);
        let [is_false, is_true] = [true, false].map(|opposite| {
            let proof = self.find_proof(environment, |checker, terms| {
                let value = checker.evaluate(at, environment);
                checker.formula(terms, value, opposite)
            });
            proof == Proof::Found
        });
        // Where the code can't be reached, everything is proven.
        if is_false && !is_true {
            self.report(DiagnosticKind::FalseTrust, span);
        }
    }
    pub(crate) fn require_proof(&mut self, proof: Proof, problem: DiagnosticKind, span: Span) {
        match proof {
            Proof::Found => {}
            Proof::NotFound => self.report(problem, span),
            Proof::Later => self.note_later(span),
        }
    }
}
