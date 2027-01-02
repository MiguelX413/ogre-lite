//! Computes the operations of instances, and compares products and sums by their parts.

use crate::classes::{Constraint, DeclarationId};
use crate::constraints::part_of;
use crate::declarations::{Checker, PRELUDE};
use crate::entailment::Answer;
use crate::evaluate::Stop;
use crate::operators::{Operand, boolean, truth};
use crate::stuck::Step;
use crate::supplied::operator_name;
use crate::value::{Environment, Lazy, Location, Part, Value, ValueRef};
use ast::{ComparisonOp, Declaration, ExprId, Operator, UnaryOp};
use std::rc::Rc;

/// Where an operation of a class comes from for a certain type.
enum Source {
    Value(ValueRef),
    /// The type takes over the instance of what it contains.
    Inherited(Constraint),
    /// Nothing says which instance it is.
    Open,
}

/// The position of an operation in a class.
pub(crate) fn position(operations: &Value, name: &str) -> Option<usize> {
    let Value::Product(parts) = operations else {
        return None;
    };
    parts
        .iter()
        .position(|part| part.name.as_deref() == Some(name))
}

impl Checker<'_> {
    /// Computes an operator that a class supplies.
    pub(crate) fn compute_supplied(
        &mut self,
        operand: &Operand,
        operator: Operator,
        left: &ValueRef,
        right: &ValueRef,
    ) -> Result<ValueRef, Stop> {
        // Every comparison comes from `==` or `<=`.
        let (name, swaps, negates) = match operator {
            Operator::Comparison(ComparisonOp::Ne) => (ComparisonOp::Eq, false, true),
            Operator::Comparison(ComparisonOp::Gt) => (ComparisonOp::Le, false, true),
            Operator::Comparison(ComparisonOp::Ge) => (ComparisonOp::Le, true, false),
            Operator::Comparison(ComparisonOp::Lt) => (ComparisonOp::Le, true, true),
            _ => return self.run_operation(operand, operator, left, right),
        };
        let (left, right) = if swaps { (right, left) } else { (left, right) };
        let result = self.run_operation(operand, Operator::Comparison(name), left, right)?;
        if negates {
            return Ok(Rc::new(self.compute_unary(None, UnaryOp::Not, &result)?));
        }
        Ok(result)
    }
    fn run_operation(
        &mut self,
        operand: &Operand,
        operator: Operator,
        left: &ValueRef,
        right: &ValueRef,
    ) -> Result<ValueRef, Stop> {
        let Some(mut constraint) = self.supplier(operand, operator) else {
            return Ok(Rc::new(Value::Later));
        };
        while self.step() {
            let Some(ty) = constraint.arguments.pop() else {
                return Ok(Rc::new(Value::Later));
            };
            let ty = self.unconstrained(&ty);
            constraint.arguments.push(Rc::clone(&ty));
            if constraint.class.file == PRELUDE && ty.has_numbers() {
                return self.compute(&Operand::of(ty), operator, left, right);
            }
            if self.is_automatic(&constraint) {
                let found = self.nested(|checker| {
                    let is_equality = operator == Operator::Comparison(ComparisonOp::Eq);
                    checker.compare_parts(&constraint, is_equality, left, right)
                })?;
                if !matches!(*found, Value::Later) {
                    return Ok(found);
                }
                // Looking at the parts has no end for a type that contains itself.
                if self.is_same_value(left, right) && self.is_supplied(&constraint) {
                    return Ok(Rc::new(boolean(true)));
                }
                break;
            }
            match self.source(&constraint, operator_name(operator))? {
                Source::Value(function) => {
                    let partial = self.apply(&function, left)?;
                    return self.apply(&partial, right);
                }
                Source::Inherited(contents) => constraint = contents,
                Source::Open => break,
            }
        }
        // A type that takes over the operator works like its contents, so comparing two `Box`es is
        // the same as comparing what is in them.
        let operand = Operand {
            ty: constraint.arguments.last().cloned(),
            constraint: Some(Rc::new(constraint)),
        };
        Ok(Rc::new(
            Step::Binary {
                operator,
                operand,
                left: Rc::clone(left),
                right: Rc::clone(right),
            }
            .into(),
        ))
    }
    /// The class that an operator uses. In a type, this can be needed before the operator is
    /// checked.
    pub(crate) fn supplier(&mut self, operand: &Operand, operator: Operator) -> Option<Constraint> {
        if let Some(constraint) = &operand.constraint {
            return Some(Constraint::clone(constraint));
        }
        let ty = self.unconstrained(operand.ty.as_ref()?);
        let mut found = Vec::new();
        for class in self.all_classes() {
            if self.classes.get(&class).map(|class| class.arity()) != Some(1) {
                continue;
            }
            let constraint = Constraint {
                class,
                arguments: vec![Rc::clone(&ty)],
            };
            // Nothing has decided the types of the numbers in `(1, 2) == (1, 2)` yet.
            if matches!(self.has_instance(&constraint), Answer::Yes | Answer::Open)
                && let Ok(operations) = self.operations(&constraint)
                && position(&operations, operator_name(operator)).is_some()
            {
                found.push(constraint);
            }
        }
        // If there are several, that is reported once the operator is checked.
        if found.len() == 1 { found.pop() } else { None }
    }
    pub(crate) fn standard_class_id(&self, name: &str) -> DeclarationId {
        let index = self.standard(name, |declaration| match declaration {
            Declaration::Class(binding) => Some(binding),
            _ => None,
        });
        DeclarationId {
            file: PRELUDE,
            index,
        }
    }
    /// The value of `Class(Type)::name`.
    pub(crate) fn operation_value(
        &mut self,
        mut constraint: Constraint,
        name: &str,
    ) -> Result<ValueRef, Stop> {
        while self.step() {
            // Cloning only gives something else if someone wrote that.
            if constraint.class == self.standard_class_id("Clone") {
                if self.is_supplied(&constraint) {
                    return Ok(Rc::new(Value::Constructor(None)));
                }
                if self.is_automatic(&constraint) {
                    return Ok(Rc::new(Value::Later));
                }
            }
            match self.source(&constraint, name)? {
                Source::Value(value) => return Ok(value),
                Source::Inherited(contents) => constraint = contents,
                Source::Open => break,
            }
        }
        // An open type can still get an instance, and an instance can still be unchecked.
        let mut arguments = constraint.arguments.iter();
        let is_open = arguments.any(|ty| self.any(ty, &|value| matches!(value, Value::Meta(_))));
        if is_open || self.instance_for(&constraint).is_some() {
            return Ok(Rc::new(Value::Later));
        }
        Ok(Rc::new(Step::Operation(constraint, name.into()).into()))
    }
    fn source(&mut self, constraint: &Constraint, name: &str) -> Result<Source, Stop> {
        let Some((id, environment)) = self.instance_for(constraint) else {
            return Ok(Source::Open);
        };
        // This is where the types of operators in it are found.
        if !self.check_body(id.file, id.index) {
            return Ok(Source::Open);
        }
        let Declaration::Instance(binding) = &self.sources[id.file].declarations[id.index] else {
            return self.inherited(constraint);
        };
        let at = Location {
            file: id.file,
            id: binding.initializer,
        };
        let values = self.nested(|checker| checker.evaluate(at, &environment))?;
        let Value::Tuple(values) = &*self.force(&values) else {
            return Ok(Source::Open);
        };
        let found = self.find_operation(constraint, at, values, name)?;
        Ok(found.map_or(Source::Open, Source::Value))
    }
    /// The contents of a type that takes over their instance.
    pub(crate) fn inherits_from(&mut self, constraint: &Constraint) -> Option<Constraint> {
        let (id, _) = self.instance_for(constraint)?;
        let declaration = &self.sources[id.file].declarations[id.index];
        if !matches!(declaration, Declaration::Inherited(_)) {
            return None;
        }
        match self.inherited(constraint) {
            Ok(Source::Inherited(contents)) => Some(contents),
            _ => None,
        }
    }
    fn inherited(&mut self, constraint: &Constraint) -> Result<Source, Stop> {
        let mut constraint = constraint.clone();
        let ty = constraint.arguments.pop().map(|ty| self.normal(&ty));
        let Some(Value::New {
            definition,
            arguments,
        }) = ty.as_deref()
        else {
            return Ok(Source::Open);
        };
        let contents = self.contents(definition, arguments)?;
        constraint.arguments.push(self.unconstrained(&contents));
        Ok(Source::Inherited(constraint))
    }

    /// Compares products or sums by their parts. Returns `Later` if nothing can be said.
    fn compare_parts(
        &mut self,
        constraint: &Constraint,
        is_equality: bool,
        left: &ValueRef,
        right: &ValueRef,
    ) -> Result<ValueRef, Stop> {
        let (left, right) = (self.without_promise(left), self.without_promise(right));
        let ty = constraint.arguments.last().map(|ty| self.force(ty));
        match ty.as_deref() {
            Some(Value::Product(parts)) if is_equality => self.equal_parts(parts, &left, &right),
            Some(Value::Product(parts)) => self.ordered_parts(parts, &left, &right),
            Some(Value::Sum(parts)) => {
                let (
                    Value::Case { index, contents },
                    Value::Case {
                        index: other_index,
                        contents: other,
                    },
                ) = (&*left, &*right)
                else {
                    return Ok(Rc::new(Value::Later));
                };
                match parts.get(*index) {
                    Some(part) if index == other_index => {
                        self.compare_part(is_equality, &part.ty, contents, other)
                    }
                    _ => Ok(Rc::new(boolean(!is_equality && index < other_index))),
                }
            }
            _ => Ok(Rc::new(Value::Later)),
        }
    }
    fn equal_parts(
        &mut self,
        parts: &[Part],
        left: &ValueRef,
        right: &ValueRef,
    ) -> Result<ValueRef, Stop> {
        let mut all = Rc::new(boolean(true));
        for index in 0..parts.len() {
            // This only matters if the earlier parts are equal, so either side gives the type.
            let ty = self.part_type(parts, index, left);
            let (left, right) = (part_of(left, index), part_of(right, index));
            let result = self.compare_part(true, &ty, &left, &right)?;
            if truth(&self.force(&result)) == Some(false) {
                return Ok(result);
            }
            all = self.both(all, result)?;
        }
        Ok(all)
    }
    /// The first part that differs decides.
    fn ordered_parts(
        &mut self,
        parts: &[Part],
        left: &ValueRef,
        right: &ValueRef,
    ) -> Result<ValueRef, Stop> {
        let mut unclear = Vec::new();
        let mut result = Rc::new(boolean(true));
        for index in 0..parts.len() {
            let ty = self.part_type(parts, index, left);
            let (left, right) = (part_of(left, index), part_of(right, index));
            let is_last = index + 1 == parts.len();
            let equal = if is_last {
                Rc::new(boolean(false))
            } else {
                self.compare_part(true, &ty, &left, &right)?
            };
            let known = truth(&self.force(&equal));
            if known == Some(true) {
                continue;
            }
            let ordered = self.compare_part(false, &ty, &left, &right)?;
            if known == Some(false) {
                result = ordered;
                break;
            }
            unclear.push((equal, ordered));
        }
        for (equal, ordered) in unclear.into_iter().rev() {
            result = self.either(equal, Lazy::Ready(result), Lazy::Ready(ordered))?;
        }
        Ok(result)
    }
    pub(crate) fn compare_part(
        &mut self,
        is_equality: bool,
        ty: &ValueRef,
        left: &ValueRef,
        right: &ValueRef,
    ) -> Result<ValueRef, Stop> {
        let (class, op) = if is_equality {
            ("Eq", ComparisonOp::Eq)
        } else {
            ("Ord", ComparisonOp::Le)
        };
        let ty = self.unconstrained(ty);
        let constraint = Constraint {
            class: self.standard_class_id(class),
            arguments: vec![Rc::clone(&ty)],
        };
        let operand = Operand {
            ty: Some(ty),
            constraint: Some(Rc::new(constraint)),
        };
        self.compute(&operand, Operator::Comparison(op), left, right)
    }
    /// `left && right`, where both are already computed.
    pub(crate) fn both(&mut self, left: ValueRef, right: ValueRef) -> Result<ValueRef, Stop> {
        if truth(&self.force(&right)) == Some(true) {
            return Ok(left);
        }
        self.short(true, left, Lazy::Ready(right))
    }

    /// What an operator at an expression works on, in a call with these values.
    pub(crate) fn operand_at(
        &mut self,
        at: Location,
        environment: &Environment,
    ) -> Result<Operand, Stop> {
        let operand = Operand {
            ty: self.operands.get(&at).cloned(),
            constraint: self.suppliers.get(&at).cloned(),
        };
        self.replace_operand(&operand, environment)
    }
    /// Remembers which class supplies the operator or the member at an expression.
    pub(crate) fn note_supplier(&mut self, id: ExprId, constraint: &Constraint) {
        let at = self.at(id);
        self.suppliers.insert(at, Rc::new(constraint.clone()));
    }
}
