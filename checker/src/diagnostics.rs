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
    /// A step in `@{ }`, or the left side of `>>=`, that isn't an action.
    ExpectedAction {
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
    /// A value is used after it was given away.
    UsedAgain {
        name: String,
    },
    /// A function that has to have `->` gives away something that it only has once.
    GivesAway {
        name: String,
        /// How the function starts, such as `x => …`.
        function: String,
    },
    /// The same for an operator in parentheses, such as `(+)`.
    OperatorGivesAway,
    /// Something borrowed is used after the value was given away.
    BorrowedGone {
        name: String,
    },
    /// A borrowed value leaves the block or function that the value belongs to.
    BorrowedTooLong {
        /// This is `None` for a value without a name.
        name: Option<String>,
    },
    /// A lifetime in the type of a function that its body doesn't keep to.
    WrongLifetime,
    /// An `&` in a type whose lifetime can't be left out.
    LifetimeNeeded {
        /// Whether more than one could fit. Otherwise there is none.
        has_several: bool,
    },
    /// A class whose kind isn't a function to `$`.
    ClassKind,
    /// A class requires itself, possibly through another one.
    CircularClass,
    /// A class that isn't a function to a product whose parts all have names.
    ClassContents,
    /// Something other than a class after `is` or `instance`.
    NotAClass,
    /// A condition after `∀` does something else with a class than asking for it.
    ClassCondition,
    /// A type doesn't have an instance that it needs.
    NoInstance {
        ty: String,
        class: String,
    },
    /// Another instance could be for some of the same types.
    OverlappingInstance,
    /// An instance leaves out something that its class has.
    MissingOperation {
        name: String,
    },
    /// The default that an instance uses doesn't work for it.
    DefaultProblem {
        name: String,
        problem: String,
    },
    /// An instance defines something that its class doesn't have.
    UnknownOperation {
        name: String,
    },
    /// `instance Class(Type);` for something that no `type` made.
    NothingToInherit {
        ty: String,
    },
    /// An instance of `Copy` with a value.
    WrittenCopy,
    /// A class has an operator that no class can define.
    FixedOperator {
        name: String,
    },
    /// Several classes of a type have a member with this name.
    AmbiguousMember {
        classes: String,
    },
    /// Something other than `new` or a case takes a value apart in a pattern.
    NotAConstructor,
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
    /// Nothing shows that a number fits in the type it is converted to.
    MaybeOutOfRange {
        ty: String,
    },
    /// A conversion of something other than an integer.
    NotConvertible {
        ty: String,
    },
    /// A divisor is zero.
    DivisionByZero,
    /// Nothing shows that a divisor isn't zero.
    MaybeDivisionByZero,
    /// A value doesn't meet the condition of its type.
    UnmetCondition {
        ty: String,
    },
    /// Nothing shows that a value meets the condition of its type.
    MaybeUnmetCondition {
        ty: String,
    },
    /// The condition of a `claim` is false.
    FalseClaim,
    /// Nothing shows that the condition of a `claim` is true.
    UnprovenClaim,
    /// The condition of a `trust` is false.
    FalseTrust,
    /// A type takes over a class with laws about another one, but not that one.
    MustInherit {
        class: String,
        required: String,
    },
    /// A function that a proof uses might call itself forever.
    MightNotEnd {
        name: String,
    },
    /// A proof calls itself without making an argument smaller.
    EndlessProof,
    /// A proof uses a type with a function that takes the type itself.
    TakesItself {
        ty: String,
    },
    /// The values of a type would have values of the same type inside them.
    ContainsItself {
        ty: String,
    },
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
    /// The value of a constant depends on itself, as in `const a: U8 := a;`.
    CircularConstant,
    /// A type depends on a value that is only known at run time.
    RunTimeValue {
        name: String,
    },
    /// Something generic is used with a type whose values can have different sizes.
    OpenLayout {
        ty: String,
    },
    /// Computing something at compile time needs its own result.
    DependsOnItself,
    /// Computing something at compile time takes too long.
    TooManySteps,
    /// A lint, whose severity comes from the lint levels.
    Lint(Lint),
}

impl DiagnosticKind {
    /// The message of a problem that is always described in the same way.
    fn fixed_message(&self) -> Option<&'static str> {
        let message = match self {
            Self::ParameterTypeNeeded { ty: None } => "this must state its type",
            Self::MissingElse => "this `if` needs an `else`, since it has to have a value",
            Self::TypeNeeded => "nothing decides the type of this, so it must be stated",
            Self::RecursiveTypeNeeded => {
                "this refers to itself, so its declaration must state its type"
            }
            Self::ClassKind => "a class takes a type, so it needs a kind such as `$ -> $`",
            Self::CircularClass => "a class can't require itself, even through another class",
            Self::ClassContents => "a class must give a product whose parts all have names",
            Self::NotAClass => "this isn't a class that is only missing its type",
            Self::ClassCondition => {
                "a condition about classes can only ask for them, as in `T is Eq && T is Num`"
            }
            Self::OverlappingInstance => {
                "another instance could be for the same type, and there can only be one"
            }
            Self::NotAConstructor => "only `new` or a case can take a value apart",
            Self::UnusedQuantifier => "nothing after the dot uses this, so no use could decide it",
            Self::WrongSpelling(Spelling::Value) => {
                "this is a value, so it needs a `snake_case` name"
            }
            Self::WrongSpelling(Spelling::Type) => "this is a type, so it needs a `TitleCase` name",
            Self::WrongSpelling(Spelling::Kind) => {
                "this is a kind, so it needs a name like `$Name`"
            }
            Self::ReservedCase => {
                "a case can't be called `new`, since every `type` has that already"
            }
            Self::OperatorGivesAway => {
                "this gives its first argument away, so it needs `~>` after that"
            }
            Self::BorrowedTooLong { name: None } => {
                "this borrows a value that doesn't last long enough"
            }
            Self::WrongLifetime => "this might not last as long as the type of the function says",
            Self::LifetimeNeeded { has_several: true } => {
                "several lifetimes could fit here, so this must name one, as in `Ref(a)(T)`"
            }
            Self::LifetimeNeeded { has_several: false } => {
                "nothing says how long this lasts, so it must name a lifetime, as in `Ref(a)(T)`"
            }
            Self::RepeatedPart => "another part already has this name",
            Self::WrittenCopy => {
                "only a `type` can have `Copy`, without a value, as in `instance Copy(Type);`"
            }
            Self::DivisionByZero => "this divides by zero",
            Self::MaybeDivisionByZero => "this could divide by zero",
            Self::FalseClaim => "this claim is false",
            Self::FalseTrust => "this is false, so it can't be trusted",
            Self::UnprovenClaim => "this claim can't be proven",
            Self::EndlessProof => {
                "this might never end, since nothing shows that an argument gets smaller"
            }
            Self::CircularConstant => "the value of this constant depends on itself",
            Self::DependsOnItself => "computing this needs its own result",
            Self::TooManySteps => "computing this at compile time takes too many steps",
            Self::Mismatch { .. }
            | Self::ExpectedType { .. }
            | Self::ExpectedAction { .. }
            | Self::ParameterTypeNeeded { ty: Some(_) }
            | Self::NotAFunction { .. }
            | Self::UsedAgain { .. }
            | Self::BorrowedGone { .. }
            | Self::BorrowedTooLong { name: Some(_) }
            | Self::GivesAway { .. }
            | Self::NumberOutOfRange { .. }
            | Self::MaybeOutOfRange { .. }
            | Self::NotConvertible { .. }
            | Self::UnmetCondition { .. }
            | Self::MaybeUnmetCondition { .. }
            | Self::MustInherit { .. }
            | Self::MightNotEnd { .. }
            | Self::TakesItself { .. }
            | Self::ContainsItself { .. }
            | Self::NotCovered { .. }
            | Self::NoNegatives { .. }
            | Self::UnsupportedOperand { .. }
            | Self::NoInstance { .. }
            | Self::MissingOperation { .. }
            | Self::DefaultProblem { .. }
            | Self::NothingToInherit { .. }
            | Self::FixedOperator { .. }
            | Self::UnknownOperation { .. }
            | Self::AmbiguousMember { .. }
            | Self::NoSuchMember { .. }
            | Self::RunTimeValue { .. }
            | Self::OpenLayout { .. }
            | Self::Lint(_) => return None,
        };
        Some(message)
    }
    /// Writes a message about classes and instances.
    fn write_about_classes(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MustInherit { class, required } => {
                write!(
                    f,
                    "`{class}` has laws that can be about `{required}`, so this type must take over \
                     that too"
                )
            }
            Self::NoInstance { ty, class } => {
                write!(f, "`{ty}` has no instance of `{class}`")
            }
            Self::MissingOperation { name } => {
                write!(f, "this instance needs a `{name}`")
            }
            Self::DefaultProblem { name, problem } => {
                write!(
                    f,
                    "this instance needs its own `{name}`, since the default has a problem: \
                     {problem}"
                )
            }
            Self::NothingToInherit { ty } => {
                write!(
                    f,
                    "`{ty}` isn't a `type`, so it has no contents to take this from"
                )
            }
            Self::FixedOperator { name } => {
                write!(
                    f,
                    "no class can have `{name}`: {}",
                    match name.as_str() {
                        "(&&)" | "(||)" => "it only works on `Bool`",
                        "(!=)" => "it is always the opposite of `==`",
                        _ => "it always follows from `<=`",
                    }
                )
            }
            Self::UnknownOperation { name } => {
                write!(f, "the class has no `{name}`")
            }
            Self::AmbiguousMember { classes } => {
                write!(f, "{classes} both have this, so the class must be named")
            }
            _ => Ok(()),
        }
    }
}

impl Display for DiagnosticKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mismatch { expected, found } => {
                write!(f, "expected `{expected}`, found `{found}`")
            }
            Self::UsedAgain { name } => {
                write!(f, "`{name}` was already given away")
            }
            Self::BorrowedGone { name } => {
                write!(f, "this borrows `{name}`, which was already given away")
            }
            Self::BorrowedTooLong { name: Some(name) } => {
                write!(f, "this borrows `{name}`, which doesn't last long enough")
            }
            Self::GivesAway { name, function } => {
                write!(
                    f,
                    "this gives away `{name}`, so the type of `{function}` needs `~>`"
                )
            }
            Self::ExpectedType { found } => {
                write!(f, "expected a type, found a value of type `{found}`")
            }
            Self::ExpectedAction { found } => {
                write!(f, "expected an action, found `{found}`")
            }
            Self::ParameterTypeNeeded { ty: Some(ty) } => {
                write!(f, "this must state its type, which seems to be `{ty}`")
            }
            Self::NotAFunction { found } => {
                write!(f, "this isn't a function, but has type `{found}`")
            }
            Self::NumberOutOfRange { ty } => {
                write!(f, "this number doesn't fit in `{ty}`")
            }
            Self::MaybeOutOfRange { ty } => {
                write!(f, "this number might not fit in `{ty}`")
            }
            Self::UnmetCondition { ty } => {
                write!(f, "this doesn't meet the condition of `{ty}`")
            }
            Self::MaybeUnmetCondition { ty } => {
                write!(f, "this might not meet the condition of `{ty}`")
            }
            Self::NotConvertible { ty } => {
                write!(f, "only integers can be converted, not `{ty}`")
            }
            Self::MightNotEnd { name } => {
                write!(
                    f,
                    "`{name}` might never end, so only code that runs can use it"
                )
            }
            Self::TakesItself { ty } => {
                write!(
                    f,
                    "a function in `{ty}` takes a `{ty}`, so only code that runs can use it"
                )
            }
            Self::ContainsItself { ty } => {
                write!(
                    f,
                    "`{ty}` contains itself, so the inner one must be in a `Box`"
                )
            }
            Self::NotCovered { example } => {
                write!(f, "nothing covers `{example}`")
            }
            Self::NoNegatives { ty } => {
                write!(f, "`{ty}` has no negative numbers")
            }
            Self::UnsupportedOperand { ty } => {
                write!(f, "this operator can't be used on `{ty}`")
            }
            Self::NoSuchMember { ty, member } => {
                write!(f, "`{ty}` has no `{member}`")
            }
            Self::RunTimeValue { name } if name == "_" => {
                write!(f, "this type needs a value that is only known at run time")
            }
            Self::RunTimeValue { name } => {
                write!(
                    f,
                    "this type needs the value of `{name}`, which is only known at run time"
                )
            }
            Self::OpenLayout { ty } => {
                write!(
                    f,
                    "the values of `{ty}` have different sizes, so generic code can't use them"
                )
            }
            Self::Lint(lint) => lint.fmt(f),
            _ => match self.fixed_message() {
                Some(message) => f.write_str(message),
                None => self.write_about_classes(f),
            },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub kind: DiagnosticKind,
    pub span: Span,
}
