//! Follows how long borrowed values last.
//!
//! Types are equal even if their lifetimes aren't. Comparing two types only remembers which
//! lifetimes met, so that whatever one of them borrows, the other one can borrow too. Every use of
//! a name and every call has lifetimes of its own, which keeps what one use needs away from others.
//! Once the types are known, `moves.rs` looks at which values are still borrowed where.

use crate::constraints::Constrained;
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::elision::Elided;
use crate::value::{Environment, Location, Part, Value, ValueRef};
use ast::{ExprId, ExprKind, UnaryOp};
use resolver::Builtin;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use syntax::Span;

/// What a lifetime is, to tell it apart from others.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Region {
    /// The `&` of a type or of a borrowed value.
    At(Location),
    /// One that is only found by following the others.
    Open(usize),
    /// A name, as in `∀(a: Lifetime)`.
    Named(Location),
}

/// Whatever the first lifetime borrows, the second one can borrow too.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Flow {
    from: Region,
    to: Region,
    /// The expression whose type was compared.
    span: Option<Span>,
}

/// The lifetimes that each one gets its borrowed values from.
#[derive(Debug, Default)]
pub(crate) struct Flows {
    into: HashMap<Region, Vec<Region>>,
    /// The `&`s that were found for each lifetime.
    found: HashMap<Region, Rc<Vec<ExprId>>>,
}

impl Flows {
    pub(crate) fn new(flows: &[Flow]) -> Self {
        let mut into: HashMap<Region, Vec<Region>> = HashMap::new();
        for flow in flows {
            into.entry(flow.to).or_default().push(flow.from);
        }
        Self {
            into,
            found: HashMap::new(),
        }
    }
    /// Every lifetime that one gets something from, and the lifetime itself. Nothing is followed
    /// through the ones where this should stop.
    fn sources(&self, region: Region, stops: impl Fn(Region) -> bool) -> Vec<Region> {
        let mut seen = HashSet::from([region]);
        let mut all = vec![region];
        let mut next = 0;
        while let Some(region) = all.get(next).copied() {
            next += 1;
            if !stops(region) {
                let sources = self.into.get(&region).into_iter().flatten();
                all.extend(sources.filter(|source| seen.insert(**source)));
            }
        }
        all
    }
    /// The `&`s in a file whose values something with this lifetime can borrow.
    pub(crate) fn borrows(&mut self, region: Region) -> Rc<Vec<ExprId>> {
        if let Some(found) = self.found.get(&region) {
            return Rc::clone(found);
        }
        let sources = self.sources(region, |_| false).into_iter();
        let found = sources.filter_map(|source| match source {
            Region::At(at) => Some(at.id),
            _ => None,
        });
        let found = Rc::new(found.collect());
        self.found.insert(region, Rc::clone(&found));
        found
    }
}

impl Checker<'_> {
    /// A lifetime to be worked out. Nothing has to decide it.
    pub(crate) fn open_lifetime(&mut self) -> ValueRef {
        self.open_lifetimes.insert(self.metas.len());
        self.unlisted_type()
    }
    /// What stands for an argument that is left out.
    pub(crate) fn open_argument(&mut self, function: &Value, span: Span) -> ValueRef {
        let parameter = function.parameter().map(|(_, parameter)| parameter);
        if parameter.is_some_and(|parameter| self.is_lifetime_type(parameter)) {
            self.open_lifetime()
        } else {
            self.open_type(span)
        }
    }
    pub(crate) fn is_lifetime_type(&self, ty: &ValueRef) -> bool {
        matches!(*self.force(ty), Value::Builtin(Builtin::Lifetime))
    }
    pub(crate) fn region(&self, value: &ValueRef) -> Option<Region> {
        match &*self.force(value) {
            Value::Lifetime(at) => Some(Region::At(*at)),
            Value::Meta(meta) if self.open_lifetimes.contains(meta) => Some(Region::Open(*meta)),
            Value::Variable(variable) => {
                let ty = self.locals.get(&variable.name)?;
                self.is_lifetime_type(ty)
                    .then_some(Region::Named(variable.name))
            }
            _ => None,
        }
    }
    /// Whether something can have any lifetime here, which the caller of a function decides.
    fn is_fixed(&self, region: Region) -> bool {
        match region {
            Region::Named(_) => true,
            Region::At(at) => self.elided(at) == Some(Elided::Argument),
            Region::Open(_) => false,
        }
    }
    fn flow(&mut self, from: Region, to: Region) {
        // While something is only tried, nothing is used yet.
        if from != to && self.frozen.is_none() {
            let span = self.context.compared_at;
            self.context.flows.push(Flow { from, to, span });
        }
    }
    /// Remembers that two lifetimes are those of the same type.
    pub(crate) fn meet(&mut self, left: Region, right: Region) {
        self.flow(left, right);
        self.flow(right, left);
    }

    /// Replaces the lifetimes of the values in a type. A function has none of its own, since those
    /// in its type belong to its arguments and results.
    fn change_lifetimes(
        &mut self,
        ty: &ValueRef,
        change: &mut dyn FnMut(&mut Self, Region, &ValueRef) -> ValueRef,
    ) -> ValueRef {
        let ty = self.normal(ty);
        if !self.step() {
            return ty;
        }
        if let Some(region) = self.region(&ty) {
            return change(self, region, &ty);
        }
        crate::grow(|| self.change_inside(&ty, change))
    }
    fn change_inside(
        &mut self,
        ty: &ValueRef,
        change: &mut dyn FnMut(&mut Self, Region, &ValueRef) -> ValueRef,
    ) -> ValueRef {
        let parts: Vec<&ValueRef> = match &**ty {
            Value::Borrow { lifetime, inner } => vec![lifetime, inner],
            Value::Ref(inner) | Value::Io(inner) => vec![inner],
            Value::Where(constrained) => vec![&constrained.base],
            Value::Apply { function, argument } => vec![function, argument],
            Value::New { arguments, .. } => arguments.iter().collect(),
            Value::Product(parts) | Value::Sum(parts) => {
                parts.iter().map(|part| &part.ty).collect()
            }
            _ => return Rc::clone(ty),
        };
        let mut is_changed = false;
        let mut changed = Vec::with_capacity(parts.len());
        for part in parts {
            let new = self.change_lifetimes(part, change);
            is_changed |= !Rc::ptr_eq(&new, &self.normal(part));
            changed.push(new);
        }
        if !is_changed {
            return Rc::clone(ty);
        }
        let with_types = |parts: &[Part], types: Vec<ValueRef>| {
            let parts = parts.iter().cloned().zip(types);
            parts.map(|(part, ty)| Part { ty, ..part }).collect()
        };
        let mut next = changed.iter().cloned();
        let mut take = || next.next().expect("as many as there were");
        Rc::new(match &**ty {
            Value::Borrow { .. } => Value::Borrow {
                lifetime: take(),
                inner: take(),
            },
            Value::Ref(_) => Value::Ref(take()),
            Value::Io(_) => Value::Io(take()),
            Value::Where(constrained) => Value::Where(Constrained {
                base: take(),
                ..constrained.clone()
            }),
            Value::Apply { .. } => Value::Apply {
                function: take(),
                argument: take(),
            },
            Value::New { definition, .. } => Value::New {
                definition: Rc::clone(definition),
                arguments: changed,
            },
            Value::Product(parts) => Value::Product(with_types(parts, changed)),
            Value::Sum(parts) => Value::Sum(with_types(parts, changed)),
            _ => return Rc::clone(ty),
        })
    }
    /// The lifetimes of the values in a type.
    pub(crate) fn regions(&mut self, ty: &ValueRef) -> Vec<Region> {
        let mut found = Vec::new();
        self.change_lifetimes(ty, &mut |_, region, lifetime| {
            if !found.contains(&region) {
                found.push(region);
            }
            Rc::clone(lifetime)
        });
        found
    }
    /// The type of a name where it is used. What is done with it there only matters to that use.
    pub(crate) fn used_type(&mut self, ty: &ValueRef) -> ValueRef {
        self.change_lifetimes(ty, &mut |checker, region, _| {
            let used = checker.open_lifetime();
            if let Some(used) = checker.region(&used) {
                checker.flow(region, used);
            }
            used
        })
    }
    /// The same type without the lifetimes of arguments, for an open type. Otherwise a function
    /// whose type was open would seem to work for any lifetime.
    pub(crate) fn without_fixed(&mut self, ty: &ValueRef) -> ValueRef {
        self.change_lifetimes(ty, &mut |checker, region, lifetime| {
            if !checker.is_fixed(region) {
                return Rc::clone(lifetime);
            }
            let open = checker.open_lifetime();
            if let Some(open) = checker.region(&open) {
                checker.meet(region, open);
            }
            open
        })
    }
    /// The type of a function for one call, which decides how long its argument lasts.
    pub(crate) fn for_call(&mut self, function: &ValueRef) -> ValueRef {
        let Some((_, parameter)) = function.parameter() else {
            return Rc::clone(function);
        };
        let mut environment = Environment::default();
        let mut is_changed = false;
        for region in self.regions(parameter) {
            if let Region::At(at) = region
                && self.is_fixed(region)
            {
                environment = environment.with_lifetime(at, self.open_lifetime());
                is_changed = true;
            }
        }
        if !is_changed {
            return Rc::clone(function);
        }
        // Too many steps are reported at the end.
        self.replace(function, &environment)
            .unwrap_or_else(|_| Rc::new(Value::Unknown))
    }

    /// Reports an `&` in the type that a constant stands for, such as `const R := &U8;`. Without a
    /// name, nobody could say how long that lasts.
    pub(crate) fn check_named(&mut self, initializer: ExprId, ty: &ValueRef) {
        if !self.is_type_level(ty) {
            return;
        }
        let ast = self.sources[self.context.file].ast;
        for (id, expression) in ast.within(initializer) {
            let at = self.at(id);
            let is_type = |ty: &ValueRef| matches!(*self.force(ty), Value::Universe(_));
            if let ExprKind::Unary {
                op: UnaryOp::Borrow,
                ..
            } = expression.kind
                && self.types.get(&at).is_some_and(is_type)
                && self.elided(at).is_none()
            {
                let kind = DiagnosticKind::LifetimeNeeded { has_several: false };
                self.report(kind, expression.span);
            }
        }
    }
    /// Reports a function without a stated type that returns something borrowed. Nobody who calls it
    /// could see how long that lasts.
    pub(crate) fn check_results(&mut self, initializer: ExprId, ty: &ValueRef) {
        let results = RefCell::new(Vec::new());
        self.any(ty, &|value| {
            if let Value::Function { result, .. } = value {
                results.borrow_mut().push(Rc::clone(result));
            }
            false
        });
        for result in results.into_inner() {
            let regions = self.regions(&result);
            if regions.into_iter().any(|region| !self.is_fixed(region)) {
                let kind = DiagnosticKind::LifetimeNeeded { has_several: false };
                return self.report(kind, self.span(initializer));
            }
        }
    }
    /// Reports what doesn't last as long as the type of a function says. The caller decides how
    /// long that is, so nothing inside the function can promise it. `borrows` has the `&`s that
    /// borrow a value which doesn't last forever.
    pub(crate) fn check_lifetimes(&mut self, flows: &Flows, borrows: &HashSet<ExprId>, root: Span) {
        let mut reported = HashSet::new();
        for Flow { from, to, span } in std::mem::take(&mut self.context.flows) {
            if !self.is_fixed(to) {
                continue;
            }
            let sources = flows.sources(from, |region| self.is_fixed(region));
            let is_wrong = sources.into_iter().any(|source| match source {
                Region::At(at) if borrows.contains(&at.id) => true,
                _ => source != to && self.is_fixed(source),
            });
            let span = span.unwrap_or(root);
            if is_wrong && reported.insert((span.byte_start, span.byte_end)) {
                self.report(DiagnosticKind::WrongLifetime, span);
            }
        }
    }
}
