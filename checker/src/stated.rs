//! Finds the types that a constant has to state, since nothing at file level is guessed.

use crate::constraints::Constrained;
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::value::{Value, ValueRef};
use std::collections::HashSet;
use std::rc::Rc;
use syntax::Span;

/// A type that was open at first, and where it is in the type of a constant.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
struct Opened {
    meta: usize,
    in_parameter: bool,
}

impl Checker<'_> {
    /// Every type in this one that is open, or was at first.
    fn opened_in(&mut self, ty: &ValueRef) -> Vec<Opened> {
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        let mut pending = vec![(Rc::clone(ty), false)];
        while let Some((value, in_parameter)) = pending.pop() {
            if !self.step() {
                break;
            }
            match &*value {
                Value::Meta(meta) => {
                    let opened = Opened {
                        meta: *meta,
                        in_parameter,
                    };
                    if seen.insert(opened) {
                        found.push(opened);
                        pending.extend(self.metas[*meta].clone().map(|ty| (ty, in_parameter)));
                    }
                }
                Value::Function {
                    parameter, result, ..
                } => {
                    pending.push((Rc::clone(result), in_parameter));
                    pending.push((Rc::clone(parameter), true));
                }
                Value::Dependent(dependent) => {
                    pending.push((Rc::clone(&dependent.shown), in_parameter));
                    pending.push((Rc::clone(&dependent.parameter), true));
                }
                Value::Product(parts) | Value::Sum(parts) => {
                    let types = parts.iter().rev().map(|part| Rc::clone(&part.ty));
                    pending.extend(types.map(|ty| (ty, in_parameter)));
                }
                Value::New { arguments, .. } => {
                    let types = arguments.iter().rev().cloned();
                    pending.extend(types.map(|ty| (ty, in_parameter)));
                }
                Value::Apply { function, argument } => {
                    pending.push((Rc::clone(argument), in_parameter));
                    pending.push((Rc::clone(function), in_parameter));
                }
                Value::Io(inner)
                | Value::Borrow { inner, .. }
                | Value::Where(Constrained { base: inner, .. }) => {
                    pending.push((Rc::clone(inner), in_parameter));
                }
                _ => {}
            }
        }
        found
    }
    /// The types that a pattern leaves open, if they could end up in the type of a constant
    /// that doesn't state it.
    pub(crate) fn left_open(&mut self, parameter: &ValueRef) -> Vec<usize> {
        if !self.context.is_unstated {
            return Vec::new();
        }
        let opened = self.opened_in(parameter).into_iter();
        opened
            .map(|opened| opened.meta)
            .filter(|meta| self.metas[*meta].is_none())
            .collect()
    }
    /// Remembers which of these types the body of a closure has decided.
    pub(crate) fn note_decided(&mut self, open: &[usize], parameter: Span) {
        for meta in open {
            let ty = self.force(&Rc::new(Value::Meta(*meta)));
            if !matches!(*ty, Value::Meta(_)) {
                self.decided_by_body.insert(*meta, parameter);
            }
        }
    }
    /// Reports what a constant without a stated type leaves unclear.
    pub(crate) fn require_clear(&mut self, ty: &ValueRef) {
        if self.has_failed() {
            return;
        }
        let opened = self.opened_in(ty);
        for Opened { meta, in_parameter } in &opened {
            if *in_parameter && let Some(span) = self.decided_by_body.get(meta).copied() {
                let ty = Rc::new(Value::Meta(*meta));
                let is_known = !self.any(&ty, &|value| {
                    value.is_later() || matches!(value, Value::Meta(_) | Value::Unknown)
                });
                let ty = is_known.then(|| self.show(&ty));
                self.report(DiagnosticKind::ParameterTypeNeeded { ty }, span);
                break;
            }
        }
        for Opened { meta, .. } in opened {
            if self.metas[meta].is_some() || !self.numeric.contains(&meta) {
                continue;
            }
            if !self.has_failed() {
                // The smallest place with this type is the clearest one.
                let places = self.context.open.iter().filter(|(open, _)| {
                    let ty = self.force(&Rc::new(Value::Meta(*open)));
                    matches!(*ty, Value::Meta(open) if open == meta)
                });
                let smallest = places.min_by_key(|(_, span)| span.byte_end - span.byte_start);
                if let Some((_, span)) = smallest.copied() {
                    self.report(DiagnosticKind::TypeNeeded, span);
                }
            }
            // Otherwise it would become an `Int`.
            self.solve(meta, Rc::new(Value::Unknown));
        }
    }
}
