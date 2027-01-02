//! Values that work for whatever the names after `∀` stand for, and types in which those names
//! are replaced while something is computed.

use crate::cases::{contents_in, tag_of};
use crate::classes::Constraint;
use crate::constraints::{Constrained, part_of};
use crate::declarations::Checker;
use crate::dependent::Dependent;
use crate::evaluate::Stop;
use crate::layouts::PartBody;
use crate::operators::{Operand, truth};
use crate::stuck::Step;
use crate::value::{EntryKind, Environment, ForAll, Lazy, Location, Part, Value, ValueRef};
use ast::UnaryOp;
use std::rc::Rc;

/// What the checker decided about `∀` at an expression.
#[derive(Clone, Debug, Default)]
pub(crate) struct Choices {
    /// The names that the expression must work for any value of.
    pub(crate) names: Vec<Location>,
    /// The names in the type of its value, in the same order as what they stand for.
    pub(crate) decided: Vec<Location>,
    /// What the names in the type of its value stand for here.
    pub(crate) chosen: Vec<ValueRef>,
}

/// A value of a `∀` type, before every name stands for something.
#[derive(Clone, Debug)]
pub(crate) struct Generic {
    pub(crate) at: Location,
    /// The names that don't stand for anything yet.
    pub(crate) names: Vec<Location>,
    pub(crate) environment: Environment,
}

impl Checker<'_> {
    /// Evaluates an expression with `∀` in its type, or in the type of what it uses.
    pub(crate) fn evaluate_with_choices(
        &mut self,
        at: Location,
        choices: &Choices,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        if let Some(name) = choices.names.first()
            && environment.find(*name).is_none()
        {
            return Ok(Rc::new(Value::Generic(Generic {
                at,
                names: choices.names.clone(),
                environment: environment.clone(),
            })));
        }
        let mut value = self.evaluate_inner(at, environment)?;
        for choice in &choices.chosen {
            let choice = self.replace(choice, environment)?;
            value = self.choose_value(&value, &choice)?;
        }
        Ok(value)
    }
    /// The value for a certain choice of the first name after `∀`.
    pub(crate) fn choose_value(
        &mut self,
        value: &ValueRef,
        choice: &ValueRef,
    ) -> Result<ValueRef, Stop> {
        let value = self.force(value);
        let Value::Generic(generic) = &*value else {
            let (function, argument) = (Rc::clone(&value), Rc::clone(choice));
            return Ok(match &*value {
                Value::Unknown => value,
                Value::Stuck(_) => Rc::new(Step::Call { function, argument }.into()),
                Value::Variable(_) | Value::Apply { .. } => {
                    Rc::new(Value::Apply { function, argument })
                }
                _ => Rc::new(Value::Later),
            });
        };
        let mut generic = generic.clone();
        let name = generic.names.remove(0);
        let choice = Lazy::Ready(Rc::clone(choice));
        generic.environment = generic.environment.with(name, choice);
        if generic.names.is_empty() {
            return self.nested(|checker| checker.evaluate(generic.at, &generic.environment));
        }
        Ok(Rc::new(Value::Generic(generic)))
    }

    /// Replaces the names in a type that was found while checking by what they are in a call.
    pub(crate) fn replace(
        &mut self,
        ty: &ValueRef,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let ty = self.force(ty);
        // Most operators work on these.
        match &*ty {
            Value::Int | Value::Number(_) | Value::Universe(_) => return Ok(ty),
            Value::Integer { width, .. } if matches!(**width, Value::Number(_)) => return Ok(ty),
            _ => {}
        }
        if !self.step() {
            return Err(Stop::TooManySteps);
        }
        crate::grow(|| self.replace_inner(&ty, environment))
    }
    fn replace_inner(
        &mut self,
        ty: &ValueRef,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        Ok(Rc::new(match &**ty {
            Value::Variable(variable) => {
                let Some(entry) = environment.find(variable.name) else {
                    return Ok(Rc::clone(ty));
                };
                let lazy = entry.borrow().clone();
                return self.compute_lazy(&lazy);
            }
            // A call decides how long its argument lasts.
            Value::Lifetime(at) => {
                return Ok(Rc::clone(environment.lifetime(*at).unwrap_or(ty)));
            }
            Value::Integer { signed, width } => Value::Integer {
                signed: *signed,
                width: self.replace(width, environment)?,
            },
            Value::Io(result) => Value::Io(self.replace(result, environment)?),
            Value::Borrow { lifetime, inner } => Value::Borrow {
                lifetime: self.replace(lifetime, environment)?,
                inner: self.replace(inner, environment)?,
            },
            Value::Ref(lifetime) => Value::Ref(self.replace(lifetime, environment)?),
            Value::Function {
                is_unsafe,
                calls,
                parameter,
                result,
            } => Value::Function {
                is_unsafe: *is_unsafe,
                calls: Rc::clone(calls),
                parameter: self.replace(parameter, environment)?,
                result: self.replace(result, environment)?,
            },
            Value::Apply { function, argument } => {
                let function = self.replace(function, environment)?;
                let argument = self.replace(argument, environment)?;
                return self.apply(&function, &argument);
            }
            Value::New {
                definition,
                arguments,
            } => Value::New {
                definition: Rc::clone(definition),
                arguments: self.replace_all(arguments, environment)?,
            },
            Value::Class { class, arguments } => Value::Class {
                class: *class,
                arguments: self.replace_all(arguments, environment)?,
            },
            Value::Product(parts) => Value::Product(self.replace_parts(parts, environment)?),
            Value::Sum(parts) => Value::Sum(self.replace_parts(parts, environment)?),
            Value::Tuple(values) => Value::Tuple(self.replace_all(values, environment)?),
            Value::Case { index, contents } => Value::Case {
                index: *index,
                contents: self.replace(contents, environment)?,
            },
            Value::Dependent(_) | Value::ForAll(_) | Value::Where(_) => {
                return self.replace_in_scope(ty, environment);
            }
            Value::Stuck(stuck) => return self.replace_step(&stuck.step, environment),
            _ if ty.is_function() => return self.replace_in_function(ty, environment),
            _ => return Ok(Rc::clone(ty)),
        }))
    }
    /// Replaces names in a type that has its own.
    fn replace_in_scope(
        &mut self,
        ty: &ValueRef,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        Ok(Rc::new(match &**ty {
            Value::Dependent(dependent) => Value::Dependent(Dependent {
                is_unsafe: dependent.is_unsafe,
                calls: Rc::clone(&dependent.calls),
                parameter: self.replace(&dependent.parameter, environment)?,
                binder: dependent.binder,
                names: dependent.names.clone(),
                shown: self.replace(&dependent.shown, environment)?,
                body: dependent.body,
                environment: dependent.environment.replaced(environment),
            }),
            Value::ForAll(for_all) => {
                let mut constraints = Vec::with_capacity(for_all.constraints.len());
                for constraint in &for_all.constraints {
                    constraints.push(self.replace_constraint(constraint, environment)?);
                }
                Value::ForAll(ForAll {
                    name: for_all.name,
                    kind: self.replace(&for_all.kind, environment)?,
                    conditions: for_all.conditions.clone(),
                    constraints,
                    shown: self.replace(&for_all.shown, environment)?,
                    body: for_all.body,
                    environment: for_all.environment.replaced(environment),
                })
            }
            Value::Where(constrained) => Value::Where(Constrained {
                base: self.replace(&constrained.base, environment)?,
                subject: constrained.subject,
                condition: constrained.condition,
                environment: constrained.environment.replaced(environment),
            }),
            _ => return Ok(Rc::clone(ty)),
        }))
    }
    fn replace_in_function(
        &mut self,
        function: &ValueRef,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        Ok(Rc::new(match &**function {
            Value::Closure {
                closure,
                environment: inner,
            } => Value::Closure {
                closure: *closure,
                environment: inner.replaced(environment),
            },
            Value::Match {
                closures,
                environment: inner,
            } => Value::Match {
                closures: *closures,
                environment: inner.replaced(environment),
            },
            Value::Generic(generic) => Value::Generic(Generic {
                environment: generic.environment.replaced(environment),
                ..generic.clone()
            }),
            Value::Conversion {
                at,
                environment: inner,
            } => Value::Conversion {
                at: *at,
                environment: inner.replaced(environment),
            },
            Value::Operator {
                operator,
                first,
                environment: inner,
            } => Value::Operator {
                operator: *operator,
                first: match first {
                    Some(first) => Some(self.replace(first, environment)?),
                    None => None,
                },
                environment: inner.replaced(environment),
            },
            _ => return Ok(Rc::clone(function)),
        }))
    }
    fn replace_all(
        &mut self,
        values: &[ValueRef],
        environment: &Environment,
    ) -> Result<Vec<ValueRef>, Stop> {
        let values = values.iter();
        values
            .map(|value| self.replace(value, environment))
            .collect()
    }
    fn replace_parts(
        &mut self,
        parts: &[Part],
        environment: &Environment,
    ) -> Result<Vec<Part>, Stop> {
        let mut found = Vec::with_capacity(parts.len());
        for part in parts {
            let body = part.body.as_ref().map(|body| {
                Rc::new(PartBody {
                    at: body.at,
                    names: body.names.clone(),
                    environment: body.environment.replaced(environment),
                })
            });
            found.push(Part {
                name: part.name.clone(),
                origin: part.origin,
                ty: self.replace(&part.ty, environment)?,
                body,
            });
        }
        Ok(found)
    }
    pub(crate) fn replace_constraint(
        &mut self,
        constraint: &Constraint,
        environment: &Environment,
    ) -> Result<Constraint, Stop> {
        Ok(Constraint {
            class: constraint.class,
            arguments: self.replace_all(&constraint.arguments, environment)?,
        })
    }
    /// Takes a step again, which may be possible now.
    fn replace_step(&mut self, step: &Step, environment: &Environment) -> Result<ValueRef, Stop> {
        let lazily = |lazy: &Lazy| lazy.replaced(environment);
        match step {
            Step::Binary {
                operator,
                operand,
                left,
                right,
            } => {
                let operand = self.replace_operand(operand, environment)?;
                let left = self.replace(left, environment)?;
                let right = self.replace(right, environment)?;
                self.compute(&operand, *operator, &left, &right)
            }
            Step::Negate {
                inverts,
                ty,
                operand,
            } => {
                let op = if *inverts {
                    UnaryOp::Tilde
                } else {
                    UnaryOp::Minus
                };
                let ty = self.replace(ty, environment)?;
                let operand = self.replace(operand, environment)?;
                Ok(Rc::new(self.compute_unary(Some(&ty), op, &operand)?))
            }
            Step::Not(value) => {
                let value = self.replace(value, environment)?;
                Ok(Rc::new(self.compute_unary(None, UnaryOp::Not, &value)?))
            }
            Step::Short {
                continues_if,
                left,
                right,
            } => {
                let left = self.replace(left, environment)?;
                self.short(*continues_if, left, lazily(right))
            }
            Step::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let condition = self.replace(condition, environment)?;
                self.either(condition, lazily(then_branch), lazily(else_branch))
            }
            // What the type says was only there because the value wasn't known.
            Step::Promised(value, _) => self.replace(value, environment),
            Step::Tag(value) => Ok(tag_of(&self.replace(value, environment)?)),
            Step::Contents(value, case) => {
                Ok(contents_in(&self.replace(value, environment)?, *case))
            }
            Step::Part(value, index) => Ok(part_of(&self.replace(value, environment)?, *index)),
            Step::Convert {
                conversion,
                from,
                to,
                argument,
            } => {
                let from = self.replace(from, environment)?;
                let to = self.replace(to, environment)?;
                let argument = self.replace(argument, environment)?;
                Ok(Rc::new(self.convert(*conversion, &from, &to, &argument)?))
            }
            Step::Operation(constraint, name) => {
                let constraint = self.replace_constraint(constraint, environment)?;
                self.operation_value(constraint, name)
            }
            Step::Call { function, argument } => {
                let function = self.replace(function, environment)?;
                let argument = self.replace(argument, environment)?;
                self.apply(&function, &argument)
            }
        }
    }
    pub(crate) fn replace_operand(
        &mut self,
        operand: &Operand,
        environment: &Environment,
    ) -> Result<Operand, Stop> {
        let ty = match &operand.ty {
            Some(ty) => Some(self.replace(ty, environment)?),
            None => None,
        };
        // Numbers always use the operators of the compiler.
        let constraint = match &operand.constraint {
            Some(constraint) if !ty.as_ref().is_some_and(|ty| ty.has_numbers()) => {
                Some(Rc::new(self.replace_constraint(constraint, environment)?))
            }
            _ => None,
        };
        Ok(Operand { ty, constraint })
    }
    /// `left && right` if it continues when the left side is true, or `left || right`.
    pub(crate) fn short(
        &mut self,
        continues_if: bool,
        left: ValueRef,
        right: Lazy,
    ) -> Result<ValueRef, Stop> {
        match truth(&self.force(&left)) {
            Some(known) if known == continues_if => self.compute_lazy(&right),
            Some(_) => Ok(left),
            None => Ok(Rc::new(
                Step::Short {
                    continues_if,
                    left,
                    right,
                }
                .into(),
            )),
        }
    }
    /// `if condition then a else b`
    pub(crate) fn either(
        &mut self,
        condition: ValueRef,
        then_branch: Lazy,
        else_branch: Lazy,
    ) -> Result<ValueRef, Stop> {
        match truth(&self.force(&condition)) {
            Some(true) => self.compute_lazy(&then_branch),
            Some(false) => self.compute_lazy(&else_branch),
            None => Ok(Rc::new(
                Step::If {
                    condition,
                    then_branch,
                    else_branch,
                }
                .into(),
            )),
        }
    }
}

impl Lazy {
    /// The same value, where names are replaced once it is computed.
    fn replaced(&self, environment: &Environment) -> Self {
        Self::Replaced(Box::new(self.clone()), environment.clone())
    }
}

impl Environment {
    /// The same scope, where names are replaced by what they are in another one.
    pub(crate) fn replaced(&self, environment: &Self) -> Self {
        let entries: Vec<_> = self.entries().collect();
        let mut replaced = Self::default();
        for entry in entries.into_iter().rev() {
            replaced = match &entry.kind {
                EntryKind::Name(name, value) => {
                    replaced.with(*name, value.borrow().replaced(environment))
                }
                EntryKind::Fact(condition, holds) => {
                    replaced.given(condition.replaced(environment), *holds)
                }
                EntryKind::Lifetime(at, lifetime) => {
                    replaced.with_lifetime(*at, Rc::clone(lifetime))
                }
            };
        }
        // The type is computed again from how it was written.
        for entry in environment.entries() {
            if let EntryKind::Lifetime(at, lifetime) = &entry.kind {
                replaced = replaced.with_lifetime(*at, Rc::clone(lifetime));
            }
        }
        replaced
    }
}
