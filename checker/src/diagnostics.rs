use std::fmt::{Display, Formatter};
use syntax::{Lint, Severity, Span};

/// How a name is written, which shows what it stands for.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Spelling {
    /// `snake_case`, for values.
    Value,
    /// `TitleCase`, for types.
    Type,
    /// `$TitleCase`, for kinds.
    Kind,
}

/// A problem with types. Types are given as they would be written in the source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DiagnosticKind {
    Mismatch {
        expected: String,
        found: String,
    },
    /// A value where a type belongs.
    ExpectedType {
        found: String,
    },
    /// A call of something that isn't a function.
    NotAFunction {
        found: String,
    },
    /// Nothing decides a type, as in `const same := x => x;`.
    TypeNeeded,
    /// Only the body of a function decides the type of its parameter, and the constant that
    /// it belongs to doesn't state its type either.
    ParameterTypeNeeded {
        /// What the body needs, if that is known.
        ty: Option<String>,
    },
    /// A constant refers to itself and doesn't state its type.
    RecursiveTypeNeeded,
    /// No use of a `∀` type could decide what its name stands for.
    UnusedQuantifier,
    /// A name doesn't follow the spelling for what it stands for.
    WrongSpelling(Spelling),
    /// Two parts of a product or sum have the same name.
    RepeatedPart,
    /// A case is called `new`, which every `type` already has.
    ReservedCase,
    /// Nothing in a type has the name or position after `.` or `::`.
    NoSuchMember {
        ty: String,
        member: String,
    },
    /// A number is too large or too small for its type.
    NumberOutOfRange {
        ty: String,
    },
    /// A conversion of something other than an integer.
    NotConvertible {
        ty: String,
    },
    /// A divisor is zero.
    DivisionByZero,
    /// A subtraction of `Nat`s has a negative result.
    BelowZero,
    /// Patterns don't cover every value, such as the one in the example.
    NotCovered {
        example: String,
    },
    /// `-n`, where the type of `n` has no negative numbers.
    NoNegatives {
        ty: String,
    },
    /// An operator that a type doesn't have.
    UnsupportedOperand {
        ty: String,
    },
    /// An `if` without `else` outside `@{ }`.
    MissingElse,
    /// An integer type without bits, as in `U(0)`.
    InvalidWidth,
    /// Computing something at compile time needs its own result.
    DependsOnItself,
    /// Computing something at compile time takes too long.
    TooManySteps,
    /// A lint, whose severity comes from the lint levels.
    Lint(Lint),
}

impl Display for DiagnosticKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::Mismatch { expected, found } => {
                return write!(f, "expected `{expected}`, found `{found}`");
            }
            Self::ExpectedType { found } => {
                return write!(f, "expected a type, found a value of type `{found}`");
            }
            Self::ParameterTypeNeeded { ty: Some(ty) } => {
                return write!(f, "this must state its type, which seems to be `{ty}`");
            }
            Self::ParameterTypeNeeded { ty: None } => "this must state its type",
            Self::NotAFunction { found } => {
                return write!(f, "this isn't a function, but has type `{found}`");
            }
            Self::NumberOutOfRange { ty } => {
                return write!(f, "this number doesn't fit in `{ty}`");
            }
            Self::NotConvertible { ty } => {
                return write!(f, "only integers can be converted, not `{ty}`");
            }
            Self::NotCovered { example } => {
                return write!(f, "nothing covers `{example}`");
            }
            Self::NoNegatives { ty } => {
                return write!(f, "`{ty}` has no negative numbers");
            }
            Self::UnsupportedOperand { ty } => {
                return write!(f, "this operator can't be used on `{ty}`");
            }
            Self::MissingElse => "this `if` needs an `else`, since it has to have a value",
            Self::Lint(lint) => return lint.fmt(f),
            Self::TypeNeeded => "nothing decides the type of this, so it must be stated",
            Self::RecursiveTypeNeeded => {
                "this refers to itself, so its declaration must state its type"
            }
            Self::UnusedQuantifier => "nothing after the dot uses this, so no use could decide it",
            Self::WrongSpelling(Spelling::Value) => {
                "this is a value, so it needs a `snake_case` name"
            }
            Self::WrongSpelling(Spelling::Type) => "this is a type, so it needs a `TitleCase` name",
            Self::WrongSpelling(Spelling::Kind) => {
                "this is a kind, so it needs a name like `$Name`"
            }
            Self::NoSuchMember { ty, member } => {
                return write!(f, "`{ty}` has no `{member}`");
            }
            Self::ReservedCase => {
                "a case can't be called `new`, since every `type` has that already"
            }
            Self::RepeatedPart => "another part already has this name",
            Self::DivisionByZero => "this divides by zero",
            Self::BelowZero => "this goes below zero, which a `Nat` can't",
            Self::InvalidWidth => "an integer type needs at least one bit",
            Self::DependsOnItself => "computing this needs its own result",
            Self::TooManySteps => "computing this at compile time takes too many steps",
        };
        f.write_str(message)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub kind: DiagnosticKind,
    pub span: Span,
}
