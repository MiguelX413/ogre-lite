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
    /// An argument whose value isn't known, by the name that introduces it.
    Variable(Location),
    /// A call of a function whose value isn't known.
    Apply {
        function: ValueRef,
        argument: ValueRef,
    },
    Closure {
        closure: Location,
        environment: Environment,
    },
    Number(BigInt),
    /// The value `()`.
    Empty,
}

/// Equal only to itself.
#[derive(Debug)]
pub(crate) struct NewType {
    pub(crate) name: Location,
}

#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub(crate) name: Option<Rc<str>>,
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
    #[expect(dead_code, reason = "used once `let` is checked")]
    Waiting(Location, Environment),
}

impl Environment {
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
