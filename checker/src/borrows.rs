//! Checks borrowed values, as in `&x`, whose types are written `&T`.
//!
//! Only the types differ. At compile time, a borrowed value is the value itself.

use crate::classes::Constraint;
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::elision::Elided;
use crate::evaluate::Stop;
use crate::infer::universe;
use crate::ownership::Ownership;
use crate::value::{Environment, Location, Value, ValueRef};
use ast::{ExprId, ExprKind, NameKind, UnaryOp};
use std::rc::Rc;

/// The type of something taken out of a value.
pub(crate) fn borrowed_if(lifetime: Option<&ValueRef>, ty: ValueRef) -> ValueRef {
    match lifetime {
        Some(lifetime) => Rc::new(Value::Borrow {
            lifetime: Rc::clone(lifetime),
            inner: ty,
        }),
        None => ty,
    }
}

impl Checker<'_> {
    /// The type of `&x`, or the kind of `&T`.
    pub(crate) fn borrow(&mut self, id: ExprId, operand: ExprId) -> ValueRef {
        let ty = self.infer_whole(operand);
        let ty = self.look_whole(&ty, self.span(operand));
        if let Value::Meta(meta) = *ty
            && self.is_spelled_as_type(operand)
        {
            self.decide(meta, &universe(1));
        }
        let ty = self.force(&ty);
        self.operands.insert(self.at(id), Rc::clone(&ty));
        match &*ty {
            Value::Unknown => ty,
            Value::Universe(1) => {
                self.check_elided(id);
                universe(1)
            }
            _ if self.is_type_level(&ty) => {
                let ty = self.show(&ty);
                self.report(DiagnosticKind::UnsupportedOperand { ty }, self.span(id));
                Rc::new(Value::Unknown)
            }
            _ => self.borrowed_at(id, ty),
        }
    }
    /// The type of `*x`, which needs a borrowed value of a type with `Copy`.
    pub(crate) fn copied(&mut self, operand: ExprId) -> ValueRef {
        let span = self.span(operand);
        let found = self.infer(operand);
        let found = self.look(&found, span);
        let ty = if let Value::Borrow { inner, .. } = &*found {
            Rc::clone(inner)
        } else {
            let inner = self.open_type(span);
            let expected = self.borrowed_at(operand, Rc::clone(&inner));
            self.expect(&expected, &found, span);
            inner
        };
        let constraint = Constraint {
            class: self.standard_class_id("Copy"),
            arguments: vec![self.unconstrained(&ty)],
        };
        self.require_instance(constraint, span);
        ty
    }
    /// Whether something with an open type, such as the `T` after `∀T.`, has the name of a type.
    fn is_spelled_as_type(&self, id: ExprId) -> bool {
        let (name, _) = self.applied(self.at(id));
        matches!(self.kind(name), ExprKind::Name(name) if matches!(name.kind, NameKind::Proper { .. }))
    }
    /// The value of `&x`, given the type and the value of `x`.
    pub(crate) fn borrowed_value(
        &mut self,
        at: Location,
        ty: Option<&ValueRef>,
        value: ValueRef,
        environment: &Environment,
    ) -> Result<ValueRef, Stop> {
        let is_type = match ty.map(|ty| self.normal(ty)) {
            Some(ty) => matches!(*ty, Value::Universe(_)),
            None => value.is_type(),
        };
        if !is_type {
            return Ok(value);
        }
        let at = match self.elided(at) {
            Some(Elided::LikeThis(like)) => at.sibling(like),
            _ => at,
        };
        let lifetime = if let Some(lifetime) = environment.lifetime(at) {
            Rc::clone(lifetime)
        } else if let ExprKind::Name(_) = self.kind(at) {
            self.local_value(at, environment)?
        } else {
            Rc::new(Value::Lifetime(at))
        };
        Ok(borrowed_if(Some(&lifetime), value))
    }
    /// The type of something borrowed by this expression.
    pub(crate) fn borrowed_at(&self, id: ExprId, ty: ValueRef) -> ValueRef {
        borrowed_if(Some(&Rc::new(Value::Lifetime(self.at(id)))), ty)
    }
    /// Reports an `&` in a type that leaves out a lifetime which has to be there.
    fn check_elided(&mut self, id: ExprId) {
        let has_several = match self.elided(self.at(id)) {
            Some(Elided::Missing) => false,
            Some(Elided::Several) => true,
            _ => return,
        };
        self.report(Ownership::LifetimeNeeded { has_several }, self.span(id));
    }
    /// The type of what a borrowed value looks at, or the type itself.
    pub(crate) fn behind(&mut self, ty: &ValueRef) -> ValueRef {
        let mut ty = self.normal(ty);
        while let Value::Borrow { inner, .. } = &*ty {
            ty = self.normal(inner);
        }
        ty
    }
    /// The type of what a borrowed value looks at, without any conditions.
    pub(crate) fn unborrowed(&mut self, ty: &ValueRef) -> ValueRef {
        self.without_borrows(ty).0
    }
    /// Like `unborrowed`, together with the lifetime of the value if it is borrowed.
    pub(crate) fn without_borrows(&mut self, ty: &ValueRef) -> (ValueRef, Option<ValueRef>) {
        let mut ty = self.unconstrained(ty);
        let mut borrowed = None;
        while let Value::Borrow { lifetime, inner } = &*ty {
            borrowed.get_or_insert_with(|| Rc::clone(lifetime));
            ty = self.unconstrained(inner);
        }
        (ty, borrowed)
    }
    /// Checks the other side of a comparison. Either side can be borrowed.
    pub(crate) fn check_compared(&mut self, id: ExprId, expected: &ValueRef) {
        let inner = self.without_parentheses(id);
        let can_be_borrowed = matches!(
            self.kind(self.at(inner)),
            ExprKind::Name(_)
                | ExprKind::Member { .. }
                | ExprKind::Call { .. }
                | ExprKind::Unary {
                    op: UnaryOp::Borrow,
                    ..
                }
        );
        if !can_be_borrowed {
            return self.check(id, expected);
        }
        let found = self.infer(id);
        let found = self.unborrowed(&found);
        self.expect(expected, &found, self.span(id));
    }
}
