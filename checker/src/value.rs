use crate::classes::{Constraint, DeclarationId};
use ast::ExprId;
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
    /// A type to be worked out, by its index in the checker.
    Meta(usize),
    /// `$`, `$$`, and so on.
    Universe(usize),
    Integer {
        signed: bool,
        width: ValueRef,
    },
    Int,
    Nat,
    Io(ValueRef),
    Function {
        parameter: ValueRef,
        result: ValueRef,
    },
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
    Conversion(Location),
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
    },
}

/// A type for every choice of a name.
#[derive(Debug)]
pub(crate) struct ForAll {
    pub(crate) name: Location,
    /// The type of the name.
    pub(crate) kind: ValueRef,
    /// The conditions before the dot, all of them about classes.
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
    pub(crate) ty: ValueRef,
}

/// The values of the local names in scope, innermost first.
#[derive(Clone, Debug, Default)]
pub(crate) struct Environment(Option<Rc<Entry>>);

#[derive(Debug)]
pub(crate) struct Entry {
    name: Location,
    pub(crate) value: RefCell<Lazy>,
    next: Environment,
}

/// A value that is only computed when something needs it.
#[derive(Clone, Debug)]
pub(crate) enum Lazy {
    Ready(ValueRef),
    Waiting(Location, Environment),
    /// A name in a pattern, whose value is a part of another one.
    Part {
        pattern: Location,
        value: Location,
        environment: Environment,
    },
}

impl Value {
    /// Whether this is a type of whole numbers.
    pub(crate) fn has_numbers(&self) -> bool {
        matches!(self, Self::Int | Self::Nat | Self::Integer { .. })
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
        Self(Some(Rc::new(Entry {
            name,
            value: RefCell::new(value),
            next: self.clone(),
        })))
    }
    pub(crate) fn find(&self, name: Location) -> Option<Rc<Entry>> {
        let mut entry = self.0.as_ref();
        while let Some(current) = entry {
            if current.name == name {
                return Some(Rc::clone(current));
            }
            entry = current.next.0.as_ref();
        }
        None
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
