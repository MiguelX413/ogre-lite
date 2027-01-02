use crate::choices::Generic;
use crate::classes::{Constraint, DeclarationId};
use crate::constraints::Constrained;
use crate::dependent::Dependent;
use crate::layouts::PartBody;
use crate::stuck::Stuck;
use ast::{Calls, ExprId};
use num_bigint::BigInt;
use resolver::Builtin;
use std::cell::RefCell;
use std::rc::Rc;

/// An expression in one of the files being checked.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Location {
    pub(crate) file: usize,
    pub(crate) id: ExprId,
}

pub(crate) type ValueRef = Rc<Value>;

/// The result of evaluating an expression at compile time. Types are values too.
#[derive(Debug)]
pub(crate) enum Value {
    /// Something with an error, which fits anything so that it causes no further errors.
    Unknown,
    /// Something that a later version will support. It fits anything.
    Later,
    /// Something that depends on a value that isn't known, such as `n + 1`.
    Stuck(Stuck),
    /// A type to be worked out, by its index in the checker.
    Meta(usize),
    /// `$`, `$$`, and so on.
    Universe(usize),
    Integer {
        signed: bool,
        width: ValueRef,
    },
    Int,
    Io(ValueRef),
    /// `&T`, which only looks at a value that something else has.
    Borrow {
        lifetime: ValueRef,
        inner: ValueRef,
    },
    /// How long the value of an `&` lasts, either where it is written in a type or where it borrows
    /// something. Types are equal even if their lifetimes aren't, which are compared later.
    Lifetime(Location),
    /// `Ref(a)`, which makes a type like `&T` from a type.
    Ref(ValueRef),
    /// How often a function can be called. This is part of its type.
    Calls(Calls),
    Function {
        /// Whether it can only be called in `unsafe { }`.
        is_unsafe: bool,
        calls: ValueRef,
        parameter: ValueRef,
        result: ValueRef,
    },
    /// `(n: Nat) -> U(n)`
    Dependent(Dependent),
    Product(Vec<Part>),
    Sum(Vec<Part>),
    /// A type made by `type`, applied to the arguments so far.
    New {
        definition: Rc<NewType>,
        arguments: Vec<ValueRef>,
    },
    /// `U`, `I` or `IO` without an argument.
    Builtin(Builtin),
    /// `∀T. T -> T`
    ForAll(ForAll),
    /// `(n: U24) where n != 0`
    Where(Constrained),
    /// Something whose value isn't known, such as an argument.
    Variable(Variable),
    /// A call of a function whose value isn't known.
    Apply {
        function: ValueRef,
        argument: ValueRef,
    },
    /// A class with all its arguments except for the last one.
    Class {
        class: DeclarationId,
        arguments: Vec<ValueRef>,
    },
    Closure {
        closure: Location,
        environment: Environment,
    },
    /// `match { ... }`
    Match {
        closures: Location,
        environment: Environment,
    },
    /// `Type::name`, where a case has an index and `new` doesn't.
    Constructor(Option<usize>),
    /// `U8::from` and the like.
    Conversion {
        at: Location,
        environment: Environment,
    },
    Number(BigInt),
    /// The values of the parts of a product, which is empty for `()`.
    Tuple(Vec<ValueRef>),
    /// A value of a sum.
    Case {
        index: usize,
        contents: ValueRef,
    },
    /// `(+)`, with the argument it has so far.
    Operator {
        operator: Location,
        first: Option<ValueRef>,
        environment: Environment,
    },
    /// A value of a `∀` type.
    Generic(Generic),
}

/// A type for every choice of a name.
#[derive(Debug)]
pub(crate) struct ForAll {
    pub(crate) name: Location,
    /// The type of the name.
    pub(crate) kind: ValueRef,
    /// The conditions before the dot that are about classes. Others are in the type of the name.
    pub(crate) conditions: Vec<Location>,
    /// What the conditions ask for, where the name is only a variable.
    pub(crate) constraints: Vec<Constraint>,
    /// The type after the dot, where the name is only a variable.
    pub(crate) shown: ValueRef,
    /// The same type before it is computed, to compute it for a certain choice.
    pub(crate) body: Location,
    pub(crate) environment: Environment,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) struct Variable {
    pub(crate) name: Location,
    /// Tells apart the things that one name stands for. It is 0 within a type.
    pub(crate) number: usize,
    /// How many open types there were before it. Those can't depend on it.
    pub(crate) birth: usize,
}

/// Equal only to itself.
#[derive(Debug)]
pub(crate) struct NewType {
    pub(crate) name: Location,
    pub(crate) initializer: Location,
    /// Its index if it isn't local.
    pub(crate) declaration: Option<usize>,
    /// What it can use, which is nothing unless it is local.
    pub(crate) environment: Environment,
}

#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub(crate) name: Option<Rc<str>>,
    /// Where a type gives the name.
    pub(crate) origin: Option<Location>,
    /// Its type, where the names of earlier parts are only variables.
    pub(crate) ty: ValueRef,
    /// How to compute its type, if that depends on earlier parts.
    pub(crate) body: Option<Rc<PartBody>>,
}

/// The values of the local names in scope and the conditions known there, innermost first.
#[derive(Clone, Debug, Default)]
pub(crate) struct Environment(Option<Rc<Entry>>);

#[derive(Debug)]
pub(crate) struct Entry {
    pub(crate) kind: EntryKind,
    pub(crate) next: Environment,
}

#[derive(Debug)]
pub(crate) enum EntryKind {
    Name(Location, RefCell<Lazy>),
    /// A condition that has this result.
    Fact(Lazy, bool),
    /// How long an `&` in the type of a function lasts for one call.
    Lifetime(Location, ValueRef),
}

/// A value that is only computed when something needs it.
#[derive(Clone, Debug)]
pub(crate) enum Lazy {
    Ready(ValueRef),
    Waiting(Location, Environment),
    /// A name in a pattern, whose value is a part of another one.
    Part {
        name: Location,
        pattern: Location,
        value: Location,
        environment: Environment,
    },
    /// A name in the code being checked, which stands for itself if its value can't be computed.
    Named(Location, Box<Lazy>),
    /// A value in which names are replaced by what they are in an environment.
    Replaced(Box<Lazy>, Environment),
}

impl Value {
    /// How often a function of this type can be called, and the type of its argument.
    pub(crate) fn parameter(&self) -> Option<(&ValueRef, &ValueRef)> {
        match self {
            Self::Function {
                calls, parameter, ..
            }
            | Self::Dependent(Dependent {
                calls, parameter, ..
            }) => Some((calls, parameter)),
            _ => None,
        }
    }
    /// Whether this is the type of a function that can only be called in `unsafe { }`.
    pub(crate) fn is_unsafe(&self) -> bool {
        matches!(
            self,
            Self::Function {
                is_unsafe: true,
                ..
            } | Self::Dependent(Dependent {
                is_unsafe: true,
                ..
            })
        )
    }
    /// Whether this can't be used as a type yet.
    pub(crate) fn is_later(&self) -> bool {
        matches!(self, Self::Later | Self::Stuck(_))
    }
    /// Whether this is a function other than a type, a class or something that isn't known.
    pub(crate) fn is_function(&self) -> bool {
        matches!(
            self,
            Self::Closure { .. }
                | Self::Match { .. }
                | Self::Constructor(_)
                | Self::Conversion { .. }
                | Self::Operator { .. }
                | Self::Generic(_)
        )
    }
    /// Whether this is certainly a type.
    pub(crate) fn is_type(&self) -> bool {
        matches!(
            self,
            Self::Universe(_)
                | Self::Integer { .. }
                | Self::Int
                | Self::Io(_)
                | Self::Borrow { .. }
                | Self::Function { .. }
                | Self::Dependent(_)
                | Self::Product(_)
                | Self::Sum(_)
                | Self::New { .. }
                | Self::ForAll(_)
                | Self::Where(_)
        )
    }
    /// Whether this is a type of whole numbers.
    pub(crate) fn has_numbers(&self) -> bool {
        matches!(self, Self::Int | Self::Integer { .. })
    }
}

impl Environment {
    /// Whether both are the same scope, not just scopes with equal values.
    pub(crate) fn is(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(entry), Some(other)) => Rc::ptr_eq(entry, other),
            _ => false,
        }
    }
    pub(crate) fn with(&self, name: Location, value: Lazy) -> Self {
        self.entry(EntryKind::Name(name, RefCell::new(value)))
    }
    /// Decides how long an `&` in a type lasts.
    pub(crate) fn with_lifetime(&self, at: Location, lifetime: ValueRef) -> Self {
        self.entry(EntryKind::Lifetime(at, lifetime))
    }
    pub(crate) fn lifetime(&self, at: Location) -> Option<&ValueRef> {
        self.entries().find_map(|entry| match &entry.kind {
            EntryKind::Lifetime(found, lifetime) if *found == at => Some(lifetime),
            _ => None,
        })
    }
    /// Remembers the result of a condition.
    pub(crate) fn given(&self, condition: Lazy, result: bool) -> Self {
        self.entry(EntryKind::Fact(condition, result))
    }
    fn entry(&self, kind: EntryKind) -> Self {
        let next = self.clone();
        Self(Some(Rc::new(Entry { kind, next })))
    }
    pub(crate) fn entries(&self) -> impl Iterator<Item = &Rc<Entry>> {
        std::iter::successors(self.0.as_ref(), |entry| entry.next.0.as_ref())
    }
    pub(crate) fn find(&self, name: Location) -> Option<&RefCell<Lazy>> {
        self.entries().find_map(|entry| match &entry.kind {
            EntryKind::Name(found, value) if *found == name => Some(value),
            _ => None,
        })
    }
}

impl Drop for Entry {
    /// Drops a long chain without recursion.
    fn drop(&mut self) {
        let mut next = self.next.0.take();
        while let Some(mut entry) = next.and_then(|entry| Rc::try_unwrap(entry).ok()) {
            next = entry.next.0.take();
        }
    }
}
