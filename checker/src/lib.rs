//! Checks the types in a file.
//!
//! Types are ordinary values that exist only at compile time, so checking a type can mean
//! running code. The checker works out the type of every expression, and evaluates the
//! ones that name types.
//!
//! ```
//! use checker::{DiagnosticKind, check};
//! use parser::parse_file;
//! use resolver::resolve;
//!
//! let file = parse_file("const Endo: $ -> $ := T => T -> T; const f: Endo(U24) := x => x;");
//! let checked = check(&file, &resolve(&file));
//! assert_eq!(checked.diagnostics(), []);
//! assert_eq!(checked.type_of(1), Some("U24 -> U24"));
//! ```

mod actions;
mod arithmetic;
mod blocks;
mod borrows;
mod boxes;
mod cases;
mod choices;
mod classes;
mod constraints;
mod conversions;
mod coverage;
mod declarations;
mod defaults;
mod dependent;
mod diagnostics;
mod display;
mod elision;
mod endings;
mod entailment;
mod erased;
mod evaluate;
mod examples;
mod facts;
pub use examples::{check_example, example_problems, problems_in_example};
mod foreign;
mod freeing;
mod generics;
mod growth;
mod infer;
mod layouts;
mod lifetimes;
mod matches;
mod members;
mod moves;
mod names;
mod numbers;
mod operations;
mod operators;
mod ownership;
mod patterns;
mod positivity;
mod problems;
mod proofs;
mod recursion;
mod stated;
mod stuck;
mod supplied;
mod unify;
mod unsafety;
mod value;
mod widths;

use ast::ExprId;
pub use diagnostics::{Diagnostic, DiagnosticKind, Spelling};
pub use names::{Member, NameInfo};
pub use ownership::Ownership;
use parser::ParsedFile;
pub use problems::{Problem, problems};
use resolver::{Resolution, prelude, resolve};
use std::collections::HashMap;
use std::sync::LazyLock;
use syntax::{LintLevels, Severity};
pub use unsafety::Unsafety;

/// Stack for checking one file. Types can nest deeply even in a short file.
const STACK: usize = 256 * 1024 * 1024;

/// The types of a file's declarations and names, and the problems found.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Checked {
    types: Vec<Option<String>>,
    names: HashMap<ExprId, NameInfo>,
    diagnostics: Vec<Diagnostic>,
}

impl Checked {
    /// The type of a declaration, by index. This is `None` if it isn't known, and for
    /// an instance.
    #[must_use]
    pub fn type_of(&self, declaration: usize) -> Option<&str> {
        self.types.get(declaration)?.as_deref()
    }
    /// The diagnostics in source order.
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
    /// Whether any diagnostic is an error rather than a warning.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    }
}

/// Checks a file, including one with errors, which cause no further errors here. Every
/// lint has its default level.
#[must_use]
pub fn check(file: &ParsedFile<'_>, resolution: &Resolution) -> Checked {
    check_with_lints(file, resolution, LintLevels::default())
}

/// Checks a file, using the given level for each lint.
#[must_use]
pub fn check_with_lints(
    file: &ParsedFile<'_>,
    resolution: &Resolution,
    lints: LintLevels,
) -> Checked {
    static PRELUDE: LazyLock<Resolution> = LazyLock::new(|| resolve(prelude()));
    let sources = vec![
        declarations::Source::new(file, resolution),
        declarations::Source::new(prelude(), &PRELUDE),
    ];
    stacker::grow(STACK, || {
        declarations::Checker::new(sources, lints).finish()
    })
}

/// Runs a recursive step, moving to a new stack when little is left.
fn grow<T>(step: impl FnOnce() -> T) -> T {
    stacker::maybe_grow(64 * 1024, 1024 * 1024, step)
}

#[cfg(test)]
mod foreign_tests;
#[cfg(test)]
mod freeing_tests;
#[cfg(test)]
mod growth_tests;
#[cfg(test)]
mod lifetime_tests;
#[cfg(test)]
mod move_tests;
#[cfg(test)]
mod proof_tests;
#[cfg(test)]
mod tests;
