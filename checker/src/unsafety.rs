//! Problems with functions that the compiler can't check.

use std::fmt::{Display, Formatter};

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Unsafety {
    /// A call of an unsafe function outside `unsafe { }`.
    UnsafeCall,
    /// A use of `foreign` without the name of a C function in quotes.
    ForeignName,
    /// A foreign function whose type isn't stated, or isn't that of an unsafe function.
    ForeignType,
    /// A foreign function whose result has a condition.
    UnprovenResult,
}

impl Display for Unsafety {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UnsafeCall => "this function is unsafe, so it can only be called in `unsafe { }`",
            Self::ForeignName => {
                "`foreign` needs the name of a C function, as in `foreign(\"putchar\")`"
            }
            Self::ForeignType => {
                "a foreign function needs a stated type such as `unsafe CInt -> IO(CInt)`"
            }
            Self::UnprovenResult => {
                "nothing proves the condition on the result, since C doesn't check it"
            }
        })
    }
}
