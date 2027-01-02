//! Runs expressions at compile time.

use crate::classes::{Constraint, DeclarationId};
use crate::constraints::Constrained;
use crate::declarations::{Checker, Progress};
use crate::dependent::Dependent;
use crate::entailment::Answer;
use crate::layouts::PartBody;
use crate::members::Target;
use crate::operators::boolean;
use crate::patterns::Fit;
use crate::stuck::Step;
use crate::value::{Environment, Lazy, Location, NewType, Part, Value, ValueRef, Variable};
use ast::{CompoundOp, Declaration, ExprId, ExprKind, MemberName};
use num_bigint::Sign;
use resolver::{Builtin, Definition};
use std::rc::Rc;
use syntax::{Base, Literal};

/// Calls can't nest deeper than this while something is computed.
const MAX_CALLS: usize = 2_000;

/// Why a value can't be computed.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum Stop {
    TooManySteps,
    DependsOnItself,
    /// This needs a constant whose value depends on itself, which is reported there.
    Circular,
}

/// What happens when `pattern => body` is called.
enum Called {
    Result(ValueRef),
    /// The pattern doesn't fit.
    Unfit,
    /// The argument isn't known well enough.
    Unclear,
}

/// A call whose result can't be known without knowing more about the function or argument.
fn unclear(function: &ValueRef, argument: &ValueRef) -> Value {
    Step::Call {
        function: Rc::clone(function),
        argument: Rc::clone(argument),
    }
    .into()
}

/// The type of an argument, with the names that it gives to the result type.
pub(crate) struct Binder {
    ty: ValueRef,
    names: Vec<Location>,
    environment: Environment,
}

impl Checker<'_> {
    pub(crate) fn evaluate(
        &mut self,
        at: Location,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        if !self.step() {
            return Err(Stop::TooManySteps);
        }
        if let Some(choices) = self.choices.get(&at).cloned() {
            return crate::grow(|| self.evaluate_with_choices(at, &choices, environment));
        }
        crate::grow(|| self.evaluate_inner(at, environment))
    }
    pub(crate) fn evaluate_inner(
        &mut self,
        at: Location,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let inner = |id: ExprId| at.sibling(id);
        Ok(Rc::new(match self.kind(at) {
            ExprKind::Error => Value::Unknown,
            ExprKind::Unit { .. } => Value::Tuple(Vec::new()),
            ExprKind::Universe { level } => Value::Universe(*level),
            ExprKind::Name(name) => return self.evaluate_name(at, name.text, environment),
            ExprKind::Literal {
                text,
                kind: Literal::Int { base, .. },
            } => Value::Number(crate::numbers::parse(text, *base)),
            ExprKind::Closure { .. } => Value::Closure {
                closure: at,
                environment: environment.clone(),
            },
            ExprKind::Group { expression, .. } => {
                if matches!(self.kind(inner(*expression)), ExprKind::Typed { .. }) {
                    Value::Product(vec![self.evaluate_part(at, environment)?.0])
                } else if self.is_named_in(inner(*expression)) {
                    Value::Tuple(vec![self.evaluate(inner(*expression), environment)?])
                } else {
                    return self.evaluate(inner(*expression), environment);
                }
            }
            ExprKind::Call { callee, .. } if self.is_foreign(inner(*callee)) => {
                self.foreign_value(at)
            }
            ExprKind::Call { callee, argument } => {
                let callee = self.evaluate(inner(*callee), environment)?;
                let argument = self.evaluate(inner(*argument), environment)?;
                let result = self.apply(&callee, &argument)?;
                return Ok(self.with_promise(at, result, environment));
            }
            ExprKind::Arrow { .. } => return self.evaluate_arrow(at, environment),
            ExprKind::Where {
                base, condition, ..
            } => return self.evaluate_where(inner(*base), inner(*condition), environment),
            ExprKind::ForAll { binder, body, .. } => {
                return self.evaluate_for_all(inner(*binder), inner(*body), environment);
            }
            ExprKind::Compound { op, parts, .. } => {
                return self.evaluate_parts(at, *op, parts, environment);
            }
            ExprKind::Named { value, .. } => return self.evaluate(inner(*value), environment),
            ExprKind::Tuple { elements, .. } => {
                let mut values = Vec::with_capacity(elements.len());
                for element in elements {
                    values.push(self.evaluate(inner(*element), environment)?);
                }
                Value::Tuple(values)
            }
            ExprKind::Member { base, .. } => {
                let base = self.evaluate(inner(*base), environment)?;
                match (&*self.force(&base), self.members.get(&at)) {
                    (Value::Tuple(values), Some(Target::Part(index))) => {
                        // A value with an error can have fewer parts than its type.
                        let value = values.get(*index).cloned();
                        return Ok(value.unwrap_or_else(|| Rc::new(Value::Unknown)));
                    }
                    (open, Some(Target::Part(index))) if open.is_open() => {
                        Step::Part(Rc::clone(&base), *index).into()
                    }
                    _ => Value::Later,
                }
            }
            ExprKind::Associated { member, .. } => {
                return self.evaluate_associated(at, member.as_ref(), environment);
            }
            ExprKind::Match { .. } => Value::Match {
                closures: at,
                environment: environment.clone(),
            },
            ExprKind::Operator { .. } => Value::Operator {
                operator: at,
                first: None,
                environment: environment.clone(),
            },
            ExprKind::Is { ty, class, .. } => {
                return self.evaluate_is(inner(*ty), inner(*class), environment);
            }
            ExprKind::Unary { .. } | ExprKind::Binary { .. } | ExprKind::CompareChain { .. } => {
                return self.evaluate_operator(at, environment);
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch: Some(branch),
                ..
            } => {
                let branches = [inner(*then_branch), inner(branch.expression)];
                return self.evaluate_if(inner(*condition), branches, environment);
            }
            ExprKind::Block { .. } => return self.evaluate_block(at, environment),
            _ => Value::Later,
        }))
    }
    fn evaluate_arrow(
        &mut self,
        at: Location,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let ExprKind::Arrow {
            unsafety,
            calls,
            parameter,
            result,
            ..
        } = self.kind(at)
        else {
            return Ok(Rc::new(Value::Later));
        };
        let is_unsafe = unsafety.is_some();
        let (parameter, result) = (at.sibling(*parameter), at.sibling(*result));
        let binder = self.evaluate_binder(parameter, environment)?;
        let ty = self.evaluate(result, &binder.environment)?;
        Ok(Rc::new(if !self.depends_on(result, &ty, &binder.names) {
            Value::Function {
                is_unsafe,
                calls: Rc::new(Value::Calls(*calls)),
                parameter: binder.ty,
                result: ty,
            }
        } else if ty.is_later() {
            Value::Later
        } else {
            Value::Dependent(Dependent {
                is_unsafe,
                calls: Rc::new(Value::Calls(*calls)),
                parameter: binder.ty,
                binder: parameter,
                names: binder.names,
                shown: ty,
                body: result,
                environment: environment.clone(),
            })
        }))
    }
    fn evaluate_where(
        &mut self,
        subject: Location,
        condition: Location,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let base = self.evaluate_binder(subject, environment)?.ty;
        let under = self.normal(&base);
        Ok(match &*under {
            Value::Unknown | Value::Later | Value::Stuck(_) => under,
            Value::Universe(_) => Rc::new(Value::Later),
            _ => Rc::new(Value::Where(Constrained {
                base,
                subject,
                condition,
                environment: environment.clone(),
            })),
        })
    }
    /// Whether a type has an instance, unless that depends on what an argument is.
    fn evaluate_is(
        &mut self,
        ty: Location,
        class: Location,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let Some(constraint) = self.constraint(class, ty, environment)? else {
            return Ok(Rc::new(Value::Later));
        };
        let answer = self.has_instance(&constraint);
        let mut arguments = constraint.arguments.iter();
        let is_fixed = !arguments.any(|argument| {
            self.any(argument, &|value| {
                matches!(value, Value::Variable(_) | Value::Meta(_))
            })
        });
        Ok(Rc::new(match answer {
            Answer::Yes => boolean(true),
            Answer::No if is_fixed => boolean(false),
            Answer::TooDeep => return Err(Stop::TooManySteps),
            _ => Value::Later,
        }))
    }
    /// Evaluates `Type::member`.
    fn evaluate_associated(
        &mut self,
        at: Location,
        member: Option<&MemberName<'_>>,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        if let Some(constraint) = self.suppliers.get(&at).cloned()
            && let Some(member) = member
        {
            let constraint = self.replace_constraint(&constraint, environment)?;
            return self.operation_value(constraint, member.text);
        }
        Ok(Rc::new(match self.members.get(&at) {
            Some(Target::New) => Value::Constructor(None),
            Some(Target::Case(index)) => Value::Constructor(Some(*index)),
            Some(Target::Convert(_)) => Value::Conversion {
                at,
                environment: environment.clone(),
            },
            Some(Target::Part(_)) | None => Value::Later,
        }))
    }
    fn evaluate_if(
        &mut self,
        condition: Location,
        [then_branch, else_branch]: [Location; 2],
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let condition = self.evaluate(condition, environment)?;
        let branch = |at| Lazy::Waiting(at, environment.clone());
        self.either(condition, branch(then_branch), branch(else_branch))
    }
    fn evaluate_parts(
        &mut self,
        at: Location,
        op: CompoundOp,
        parts: &[ExprId],
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let outer = environment;
        let mut environment = environment.clone();
        let (mut names, mut earlier) = (Vec::new(), Vec::new());
        let mut values = Vec::with_capacity(parts.len());
        for (index, part_id) in parts.iter().enumerate() {
            let at = at.sibling(*part_id);
            let (mut part, name) = self.evaluate_part(at, &environment)?;
            if self.depends_on(at, &part.ty, &earlier) {
                if part.ty.is_later() {
                    return Ok(Rc::new(Value::Later));
                }
                part.body = Some(Rc::new(PartBody {
                    at: self.named_type(at).map_or(at, |(_, ty)| ty),
                    names: names.clone(),
                    environment: outer.clone(),
                }));
            }
            if let Some(name) = name
                && op == CompoundOp::Product
            {
                environment = environment.with(name, variable(name));
                names.push((index, name));
                earlier.push(name);
            }
            values.push(part);
        }
        Ok(Rc::new(match op {
            CompoundOp::Product => Value::Product(values),
            CompoundOp::Coproduct => Value::Sum(values),
        }))
    }
    /// Evaluates a part of a product or sum, and returns the node that names it.
    fn evaluate_part(
        &mut self,
        at: Location,
        environment: &Environment,
    ) -> Result<(Part, Option<Location>), Stop> {
        if let Some((name, ty)) = self.named_type(at) {
            let ty = self.evaluate(ty, environment)?;
            let part = Part {
                name: Some(self.part_name(name)),
                origin: Some(name),
                ty,
                body: None,
            };
            return Ok((part, Some(name)));
        }
        let ty = self.evaluate(at, environment)?;
        let part = Part {
            name: None,
            origin: None,
            ty,
            body: None,
        };
        Ok((part, None))
    }
    /// Evaluates what comes before `->`.
    fn evaluate_binder(&mut self, at: Location, environment: &Environment) -> Result<Binder, Stop> {
        let ty = match self.named_type(at) {
            Some((_, ty)) => self.evaluate(ty, environment)?,
            None => self.evaluate(at, environment)?,
        };
        let names = self.binder_names(at);
        let mut environment = environment.clone();
        for name in &names {
            environment = environment.with(*name, variable(*name));
        }
        Ok(Binder {
            ty,
            names,
            environment,
        })
    }
    pub(crate) fn local_value(
        &mut self,
        name: Location,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let Some(entry) = environment.find(name) else {
            return Ok(Rc::new(Value::Later));
        };
        let lazy = entry.borrow().clone();
        let value = self.compute_lazy(&lazy)?;
        // What isn't known yet can depend on types that aren't decided.
        if !matches!(*value, Value::Later) {
            *entry.borrow_mut() = Lazy::Ready(Rc::clone(&value));
        }
        Ok(value)
    }
    fn evaluate_name(
        &mut self,
        at: Location,
        text: &str,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        match self.definition(at) {
            None => Ok(Rc::new(Value::Unknown)),
            Some(Definition::Local(id)) => self.local_value(at.sibling(id), environment),
            Some(Definition::Declaration(index)) => self.declaration_value(at.file, index),
            Some(Definition::Prelude(index)) => {
                self.declaration_value(crate::declarations::PRELUDE, index)
            }
            Some(Definition::Enclosing(index)) => {
                self.declaration_value(crate::declarations::ENCLOSING, index)
            }
            Some(Definition::Builtin(builtin)) => Ok(Rc::new(match builtin {
                // Only a call of it is anything.
                Builtin::Foreign => Value::Unknown,
                Builtin::Unit => Value::Product(Vec::new()),
                Builtin::Int => Value::Int,
                Builtin::Integer => Value::Integer {
                    signed: text.starts_with('I'),
                    width: Rc::new(Value::Number(crate::numbers::parse(
                        &text[1..],
                        Base::Decimal,
                    ))),
                },
                Builtin::Unsigned
                | Builtin::Signed
                | Builtin::Io
                | Builtin::Lifetime
                | Builtin::Ref => Value::Builtin(builtin),
            })),
        }
    }
    pub(crate) fn compute_lazy(&mut self, lazy: &Lazy) -> Result<ValueRef, Stop> {
        match lazy {
            Lazy::Ready(value) => Ok(Rc::clone(value)),
            Lazy::Waiting(at, environment) => self.evaluate(*at, environment),
            Lazy::Part {
                name,
                pattern,
                value,
                environment,
            } => self.evaluate_part_of(*name, *pattern, *value, environment),
            Lazy::Replaced(lazy, environment) => {
                let value = self.compute_lazy(lazy)?;
                self.replace(&value, environment)
            }
            Lazy::Named(name, lazy) => {
                let value = self.compute_lazy(lazy)?;
                let is_unclear = match &*value {
                    Value::Later => true,
                    Value::Stuck(stuck) => matches!(stuck.step, Step::Call { .. }),
                    _ => false,
                };
                if is_unclear && self.is_ordinary(*name) {
                    return self.compute_lazy(&variable(*name));
                }
                Ok(value)
            }
        }
    }
    /// Whether a name stands for something other than a type or a function.
    fn is_ordinary(&self, name: Location) -> bool {
        self.locals.get(&name).is_some_and(|ty| {
            let ty = self.force(ty);
            !ty.is_later()
                && !matches!(
                    *ty,
                    Value::Unknown
                        | Value::Meta(_)
                        | Value::Universe(_)
                        | Value::Function { .. }
                        | Value::Dependent(_)
                        | Value::ForAll(_)
                )
        })
    }
    /// The value of a declaration, computed the first time it is needed.
    pub(crate) fn declaration_value(
        &mut self,
        file: usize,
        index: usize,
    ) -> Result<ValueRef, Stop> {
        match &self.values[file][index] {
            Progress::Done(value) => return Ok(Rc::clone(value)),
            Progress::Started => {
                self.circular.insert(DeclarationId { file, index });
                return Err(Stop::Circular);
            }
            Progress::New => {}
        }
        let signature = self.signature(file, index);
        if matches!(*signature, Value::Unknown) || signature.is_later() {
            return Ok(signature);
        }
        let value = match &self.sources[file].declarations[index] {
            Declaration::Type(binding) => Rc::new(Value::New {
                definition: Rc::new(NewType {
                    name: Location {
                        file,
                        id: binding.pattern,
                    },
                    initializer: Location {
                        file,
                        id: binding.initializer,
                    },
                    declaration: Some(index),
                    environment: Environment::default(),
                }),
                arguments: Vec::new(),
            }),
            Declaration::Const(binding) => {
                // The types of the numbers in it are only known once it is checked.
                if !self.check_body(file, index) {
                    return Err(Stop::DependsOnItself);
                }
                self.values[file][index] = Progress::Started;
                let at = Location {
                    file,
                    id: binding.initializer,
                };
                // It has its own limit, so that the result doesn't depend on who needs it.
                let steps = std::mem::take(&mut self.context.steps);
                let value = self.evaluate(at, &Environment::default());
                self.context.steps = steps;
                // The first use reports the problem, and later ones find nothing.
                let kept = value
                    .as_ref()
                    .map_or_else(|_| Rc::new(Value::Unknown), Rc::clone);
                self.values[file][index] = Progress::Done(kept);
                return value;
            }
            Declaration::Class(_) => Rc::new(Value::Class {
                class: DeclarationId { file, index },
                arguments: Vec::new(),
            }),
            Declaration::Instance(_) | Declaration::Inherited(_) => Rc::new(Value::Unknown),
        };
        self.values[file][index] = Progress::Done(Rc::clone(&value));
        Ok(value)
    }
    /// Calls a function with an argument.
    pub(crate) fn apply(
        &mut self,
        function: &ValueRef,
        argument: &ValueRef,
    ) -> Result<ValueRef, Stop> {
        let function = self.normal(function);
        Ok(Rc::new(match &*function {
            Value::Unknown => Value::Unknown,
            Value::Closure {
                closure,
                environment,
            } => match self.call_closure(*closure, environment, argument)? {
                Called::Result(result) => return Ok(result),
                Called::Unfit => Value::Unknown,
                Called::Unclear => unclear(&function, argument),
            },
            Value::Match {
                closures: at,
                environment,
            } => {
                if let ExprKind::Match { closures, .. } = self.kind(*at) {
                    for closure in closures {
                        let closure = at.sibling(*closure);
                        match self.call_closure(closure, environment, argument)? {
                            Called::Result(result) => return Ok(result),
                            Called::Unfit => {}
                            Called::Unclear => return Ok(Rc::new(unclear(&function, argument))),
                        }
                    }
                }
                Value::Unknown
            }
            Value::Constructor(None) => return Ok(Rc::clone(argument)),
            Value::Constructor(Some(index)) => Value::Case {
                index: *index,
                contents: Rc::clone(argument),
            },
            Value::Conversion { at, environment } => self.convert_at(*at, environment, argument)?,
            Value::Generic(_) => return self.choose_value(&function, argument),
            Value::New {
                definition,
                arguments,
            } => {
                let mut arguments = arguments.clone();
                arguments.push(Rc::clone(argument));
                Value::New {
                    definition: Rc::clone(definition),
                    arguments,
                }
            }
            Value::Class { class, arguments } => {
                let mut arguments = arguments.clone();
                arguments.push(Rc::clone(argument));
                let class = *class;
                let arity = self.classes.get(&class).map(|class| class.arity());
                if arity == Some(arguments.len()) {
                    return self.operations(&Constraint { class, arguments });
                }
                Value::Class { class, arguments }
            }
            Value::Builtin(Builtin::Io) => Value::Io(Rc::clone(argument)),
            Value::Builtin(Builtin::Ref) => Value::Ref(Rc::clone(argument)),
            Value::Ref(lifetime) => Value::Borrow {
                lifetime: Rc::clone(lifetime),
                inner: Rc::clone(argument),
            },
            Value::Builtin(builtin) => {
                let width = self.force(argument);
                // This isn't a `Nat`, which is reported there.
                if matches!(&*width, Value::Number(width) if width.sign() == Sign::Minus) {
                    return Ok(Rc::new(Value::Unknown));
                }
                Value::Integer {
                    signed: *builtin == Builtin::Signed,
                    width,
                }
            }
            Value::Operator {
                operator,
                first: None,
                environment,
            } => Value::Operator {
                operator: *operator,
                first: Some(Rc::clone(argument)),
                environment: environment.clone(),
            },
            Value::Operator {
                operator,
                first: Some(first),
                environment,
            } => {
                let ExprKind::Operator { op, .. } = self.kind(*operator) else {
                    return Ok(Rc::new(Value::Later));
                };
                let operand = self.operand_at(*operator, environment)?;
                return self.compute(&operand, *op, first, argument);
            }
            Value::Variable(_) | Value::Apply { .. } | Value::Meta(_) => Value::Apply {
                function: Rc::clone(&function),
                argument: Rc::clone(argument),
            },
            Value::Stuck(_) => unclear(&function, argument),
            _ => Value::Later,
        }))
    }
    /// Calls `pattern => body`.
    fn call_closure(
        &mut self,
        closure: Location,
        environment: &Environment,
        argument: &ValueRef,
    ) -> Result<Called, Stop> {
        let ExprKind::Closure {
            parameter, body, ..
        } = self.kind(closure)
        else {
            return Ok(Called::Result(Rc::new(Value::Later)));
        };
        let environment = match self.fit(closure.sibling(*parameter), argument, environment) {
            Fit::Yes(environment) => environment,
            Fit::No => return Ok(Called::Unfit),
            Fit::Unclear => return Ok(Called::Unclear),
        };
        let body = closure.sibling(*body);
        self.nested(|checker| checker.evaluate(body, &environment))
            .map(Called::Result)
    }
    /// Computes something inside a call, unless there are too many around it.
    pub(crate) fn nested(
        &mut self,
        compute: impl FnOnce(&mut Self) -> Result<ValueRef, Stop>,
    ) -> Result<ValueRef, Stop> {
        if self.calls >= MAX_CALLS {
            return Err(Stop::TooManySteps);
        }
        self.calls += 1;
        let result = crate::grow(|| compute(self));
        self.calls -= 1;
        result
    }
}

/// The value of an argument while the function around it is checked.
pub(crate) fn variable(name: Location) -> Lazy {
    Lazy::Ready(Rc::new(Value::Variable(Variable {
        name,
        number: 0,
        birth: 0,
    })))
}
