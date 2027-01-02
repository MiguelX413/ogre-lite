//! Problems with who has a value, and for how long others can look at it.

use std::fmt::{Display, Formatter};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Ownership {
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
    /// A value is given away before something that borrows it is freed, which can still look at it.
    FreedLate {
        /// This is `None` for a value without a name.
        name: Option<String>,
        borrowed: String,
    },
    /// A value whose type has `Drop` is taken apart.
    TakenApart {
        ty: String,
    },
    /// An instance of `Drop` that isn't for every value of a `type`.
    PartialDrop,
    /// A type with both `Copy` and `Drop`.
    CopiedDrop,
    InheritedDrop,
    CalledDrop,
    /// A lifetime in the type of a function that its body doesn't keep to.
    WrongLifetime,
    /// An `&` in a type whose lifetime can't be left out.
    LifetimeNeeded {
        /// Whether more than one could fit. Otherwise there is none.
        has_several: bool,
    },
    /// An instance with a value, of a class that only the contents of a `type` can give it.
    WrittenInstance {
        class: String,
    },
}

impl Display for Ownership {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OperatorGivesAway => {
                f.write_str("this gives its first argument away, so it needs `~>` after that")
            }
            Self::BorrowedTooLong { name: None } => {
                f.write_str("this borrows a value that doesn't last long enough")
            }
            Self::PartialDrop => f.write_str(
                "only a whole `type` can have `Drop`, as in `instance ∀T. Drop(Type(T))`",
            ),
            Self::CopiedDrop => {
                f.write_str("a type with `Copy` can't have `Drop`, which would run for every copy")
            }
            Self::InheritedDrop => f.write_str(
                "the contents run their own `drop` already, so this needs one of its own",
            ),
            Self::CalledDrop => {
                f.write_str("`drop` runs by itself when a value is freed, so it can't be called")
            }
            Self::WrongLifetime => {
                f.write_str("this might not last as long as the type of the function says")
            }
            Self::LifetimeNeeded { has_several: true } => f.write_str(
                "several lifetimes could fit here, so this must name one, as in `Ref(a)(T)`",
            ),
            Self::LifetimeNeeded { has_several: false } => f.write_str(
                "nothing says how long this lasts, so it must name a lifetime, as in `Ref(a)(T)`",
            ),
            Self::WrittenInstance { class } => write!(
                f,
                "only a `type` can have `{class}`, without a value, as in `instance {class}(Type);`"
            ),
            Self::UsedAgain { name } => {
                write!(f, "`{name}` was already given away")
            }
            Self::BorrowedGone { name } => {
                write!(f, "this borrows `{name}`, which was already given away")
            }
            Self::FreedLate { name, borrowed } => {
                let name = name.as_ref().map(|name| format!("`{name}`"));
                let name = name.as_deref().unwrap_or("this");
                write!(
                    f,
                    "`{borrowed}` was given away before {name}, which borrows it, is freed"
                )
            }
            Self::TakenApart { ty } => {
                write!(f, "`{ty}` has `Drop`, so its values can't be taken apart")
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
        }
    }
}
