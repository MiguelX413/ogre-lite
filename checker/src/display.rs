use crate::classes::{Constraint, DeclarationId};
use crate::constraints::Constrained;
use crate::declarations::Checker;
use crate::dependent::Dependent;
use crate::stuck::Step;
use crate::supplied::operator_name;
use crate::value::{ForAll, Location, Part, Value, ValueRef};
use ast::{Calls, Declaration, ExprKind};
use resolver::Builtin;
use std::fmt::Write;
use std::rc::Rc;

/// Longer types are cut off.
const MAX_LENGTH: usize = 160;

/// The name of something built in that stands for itself in a type.
fn builtin_name(builtin: Builtin) -> &'static str {
    match builtin {
        Builtin::Unsigned => "U",
        Builtin::Signed => "I",
        Builtin::Lifetime => "Lifetime",
        Builtin::Ref => "Ref",
        Builtin::Foreign => "foreign",
        _ => "IO",
    }
}

/// Where parentheses are needed, from loosest to tightest.
#[derive(Copy, Clone, Eq, Ord, PartialEq, PartialOrd)]
enum Place {
    Whole,
    Parameter,
    SumPart,
    ProductPart,
    Callee,
}

impl Checker<'_> {
    /// Writes a type as it would look in the source.
    pub(crate) fn show(&self, value: &ValueRef) -> String {
        if let Value::Meta(meta) = *self.force(value)
            && self.numeric.contains(&meta)
        {
            return "a number".to_owned();
        }
        let mut text = String::new();
        self.write(value, Place::Whole, &mut text);
        text
    }
    /// Writes `&T`. `& &T` has a space, since `&&` is something else.
    fn write_borrowed(&self, lifetime: &ValueRef, inner: &ValueRef, text: &mut String) {
        let lifetime = self.force(lifetime);
        if let Value::Variable(_) = *lifetime {
            return self.write_applied("Ref", &[lifetime, Rc::clone(inner)], text);
        }
        text.push('&');
        if let Value::Borrow { .. } = *self.force(inner) {
            text.push(' ');
        }
        self.write(inner, Place::Callee, text);
    }
    fn write(&self, value: &ValueRef, place: Place, text: &mut String) {
        if text.len() > MAX_LENGTH {
            if !text.ends_with('…') {
                text.push('…');
            }
            return;
        }
        crate::grow(|| match &*self.force(value) {
            Value::Stuck(stuck) => self.write_step(&stuck.step, place, text),
            Value::Unknown
            | Value::Later
            | Value::Meta(_)
            | Value::Calls(_)
            | Value::Lifetime(_) => text.push('_'),
            Value::Universe(level) => text.extend(std::iter::repeat_n('$', *level)),
            Value::Integer { signed, width } => self.write_integer(*signed, width, text),
            Value::Int => text.push_str("Int"),
            Value::Io(result) => {
                text.push_str("IO(");
                self.write(result, Place::Whole, text);
                text.push(')');
            }
            Value::Borrow { lifetime, inner } => self.write_borrowed(lifetime, inner, text),
            Value::Ref(lifetime) => self.write_applied("Ref", std::slice::from_ref(lifetime), text),
            function @ (Value::Function { .. } | Value::Dependent(_)) => {
                parenthesized(place > Place::Whole, text, |text| {
                    self.write_function(function, text);
                });
            }
            Value::ForAll(for_all) => parenthesized(place > Place::Whole, text, |text| {
                self.write_for_all(for_all, text);
            }),
            Value::Where(constrained) => {
                if let Some(name) = self.constant_name(constrained) {
                    return text.push_str(name);
                }
                parenthesized(place > Place::Parameter, text, |text| {
                    self.write_constrained(constrained, text);
                });
            }
            Value::Product(parts) if parts.is_empty() => text.push_str("Unit"),
            Value::Product(parts) => {
                // A single named part next to `->` would only name the argument.
                let ambiguous = parts.len() == 1 && place > Place::Whole;
                parenthesized(ambiguous || place > Place::SumPart, text, |text| {
                    self.write_parts(parts, " × ", Place::ProductPart, text);
                });
            }
            Value::Sum(parts) => {
                parenthesized(place > Place::Parameter, text, |text| {
                    self.write_parts(parts, " ⨿ ", Place::SumPart, text);
                });
            }
            Value::New {
                definition,
                arguments,
            } => {
                self.write_applied(self.name_text(definition.name), arguments, text);
            }
            Value::Class { class, arguments } => {
                self.write_applied(self.class_name(*class), arguments, text);
            }
            Value::Builtin(builtin) => text.push_str(builtin_name(*builtin)),
            Value::Variable(variable) => text.push_str(self.name_text(variable.name)),
            Value::Apply { function, argument } => {
                self.write(function, Place::Callee, text);
                text.push('(');
                self.write(argument, Place::Whole, text);
                text.push(')');
            }
            Value::Closure { .. }
            | Value::Match { .. }
            | Value::Constructor(_)
            | Value::Conversion { .. }
            | Value::Generic(_)
            | Value::Operator { .. } => text.push_str("(… => …)"),
            Value::Number(number) => {
                let _ = write!(text, "{number}");
            }
            Value::Tuple(values) => {
                text.push('(');
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        text.push_str(", ");
                    }
                    self.write(value, Place::Whole, text);
                }
                text.push(')');
            }
            Value::Case { index, contents } => {
                let _ = write!(text, "::{index}(");
                self.write(contents, Place::Whole, text);
                text.push(')');
            }
        });
    }
    /// Writes a type or class with the arguments it has.
    fn write_applied(&self, name: &str, arguments: &[ValueRef], text: &mut String) {
        text.push_str(name);
        for argument in arguments {
            text.push('(');
            self.write(argument, Place::Whole, text);
            text.push(')');
        }
    }
    /// Writes something like the width in `U(n + 1)`.
    fn write_step(&self, step: &Step, place: Place, text: &mut String) {
        match step {
            Step::Promised(value, _) => self.write(value, place, text),
            Step::Part(value, index) => {
                self.write(value, Place::Callee, text);
                let _ = write!(text, ".{index}");
            }
            Step::Binary {
                operator,
                left,
                right,
                ..
            } => parenthesized(place > Place::Whole, text, |text| {
                self.write(left, Place::Callee, text);
                let name = operator_name(*operator);
                let _ = write!(text, " {} ", &name[1..name.len() - 1]);
                self.write(right, Place::Callee, text);
            }),
            Step::Operation(constraint, name) => {
                if let Some(ty) = constraint.arguments.last() {
                    self.write(ty, Place::Callee, text);
                }
                let _ = write!(text, "::{name}");
            }
            _ => text.push('_'),
        }
    }
    /// An arrow with its spaces. One that is still open becomes `->` unless something needs `~>`.
    fn arrow(&self, calls: &ValueRef) -> &'static str {
        if matches!(*self.force(calls), Value::Calls(Calls::Once)) {
            " ~> "
        } else {
            " -> "
        }
    }
    fn write_function(&self, function: &Value, text: &mut String) {
        if function.is_unsafe() {
            text.push_str("unsafe ");
        }
        match function {
            Value::Function {
                calls,
                parameter,
                result,
                ..
            } => {
                self.write(parameter, Place::Parameter, text);
                text.push_str(self.arrow(calls));
                self.write(result, Place::Whole, text);
            }
            Value::Dependent(dependent) => self.write_dependent(dependent, text),
            _ => {}
        }
    }
    fn write_dependent(&self, dependent: &Dependent, text: &mut String) {
        match (self.named_type(dependent.binder), &*dependent.parameter) {
            (Some((name, _)), _) => {
                let _ = write!(text, "({}: ", self.part_name(name));
                self.write(&dependent.parameter, Place::Whole, text);
                text.push(')');
            }
            // The name is before its `where`.
            (None, Value::Where(constrained)) => self.write_constrained(constrained, text),
            _ => self.write(&dependent.parameter, Place::Parameter, text),
        }
        text.push_str(self.arrow(&dependent.calls));
        self.write(&dependent.shown, Place::Whole, text);
    }
    /// The name of a constant that is a constrained type, such as `Nat`.
    fn constant_name(&self, constrained: &Constrained) -> Option<&str> {
        let Location { file, id } = constrained.condition;
        let mut declarations = self.sources[file].declarations.iter();
        declarations.find_map(|declaration| {
            let Declaration::Const(binding) = declaration else {
                return None;
            };
            let at = |id| Location { file, id };
            let mut value = at(binding.initializer);
            while let ExprKind::Group { expression, .. } = self.kind(value) {
                value = at(*expression);
            }
            match (self.kind(value), self.kind(at(binding.pattern))) {
                (ExprKind::Where { condition, .. }, ExprKind::Name(name)) if *condition == id => {
                    Some(name.text)
                }
                _ => None,
            }
        })
    }
    /// Writes a constrained type with its condition as it was written.
    fn write_constrained(&self, constrained: &Constrained, text: &mut String) {
        if let Some((name, _)) = self.named_type(constrained.subject) {
            let _ = write!(text, "({}: ", self.part_name(name));
            self.write(&constrained.base, Place::Whole, text);
            text.push(')');
        } else {
            self.write(&constrained.base, Place::Parameter, text);
        }
        text.push_str(" where");
        let Location { file, id } = constrained.condition;
        let ast = self.sources[file].ast;
        let span = ast.get(id).expect("expression in this file").span;
        for word in ast.source()[span.byte_start..span.byte_end].split_whitespace() {
            text.push(' ');
            text.push_str(word);
        }
    }
    fn write_for_all(&self, for_all: &ForAll, text: &mut String) {
        text.push('∀');
        let name = self.name_text(for_all.name);
        if matches!(*self.force(&for_all.kind), Value::Universe(1)) {
            text.push_str(name);
        } else {
            let _ = write!(text, "({name}: ");
            self.write(&for_all.kind, Place::Whole, text);
            text.push(')');
        }
        for (index, constraint) in for_all.constraints.iter().enumerate() {
            text.push_str(if index == 0 { " where " } else { " && " });
            self.write_constraint(constraint, text);
        }
        text.push_str(". ");
        self.write(&for_all.shown, Place::Whole, text);
    }
    fn write_constraint(&self, constraint: &Constraint, text: &mut String) {
        if let Some((subject, arguments)) = constraint.arguments.split_last() {
            self.write(subject, Place::Callee, text);
            let class = Rc::new(Value::Class {
                class: constraint.class,
                arguments: arguments.to_vec(),
            });
            text.push_str(" is ");
            self.write(&class, Place::Callee, text);
        }
    }
    pub(crate) fn class_name(&self, class: DeclarationId) -> &str {
        let declaration = &self.sources[class.file].declarations[class.index];
        match declaration {
            Declaration::Class(binding) => self.name_text(Location {
                file: class.file,
                id: binding.pattern,
            }),
            _ => "_",
        }
    }
    fn write_integer(&self, signed: bool, width: &ValueRef, text: &mut String) {
        let letter = if signed { 'I' } else { 'U' };
        match &*self.force(width) {
            // Nearly every `U1` is the result of a condition, so this name helps more.
            Value::Number(width) if !signed && *width == 1_u32.into() => text.push_str("Bool"),
            Value::Number(width) => {
                let _ = write!(text, "{letter}{width}");
            }
            _ => {
                text.push(letter);
                text.push('(');
                self.write(width, Place::Whole, text);
                text.push(')');
            }
        }
    }
    fn write_parts(&self, parts: &[Part], operator: &str, place: Place, text: &mut String) {
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                text.push_str(operator);
            }
            if let Some(name) = &part.name {
                let _ = write!(text, "({name}: ");
                self.write(&part.ty, Place::Whole, text);
                text.push(')');
            } else {
                self.write(&part.ty, place, text);
            }
        }
    }
    pub(crate) fn name_text(&self, name: crate::value::Location) -> &str {
        match self.kind(name) {
            ExprKind::Name(name) => name.text,
            _ => "_",
        }
    }
}

fn parenthesized(needed: bool, text: &mut String, write: impl FnOnce(&mut String)) {
    if needed {
        text.push('(');
    }
    write(text);
    if needed {
        text.push(')');
    }
}
