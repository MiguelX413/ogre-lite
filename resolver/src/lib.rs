//! Works out what each name in a file refers to.
//!
//! ```
//! use parser::parse_file;
//! use resolver::{DiagnosticKind, resolve};
//!
//! let file = parse_file("const a: U24 := b; const b: U24 := missing;");
//! let resolution = resolve(&file);
//! assert_eq!(resolution.diagnostics()[0].kind, DiagnosticKind::UnknownName);
//! ```

mod diagnostics;
mod scopes;
mod walk;

use ast::ExprId;
pub use diagnostics::{Diagnostic, DiagnosticKind};
use parser::{ParsedFile, parse_file};
use std::collections::HashMap;
use std::sync::LazyLock;
use syntax::{LintLevels, Severity};

/// A name that every file can use without defining it.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum Builtin {
    /// `U`, which makes an unsigned integer type from its width.
    Unsigned,
    /// `I`, which makes a signed integer type from its width.
    Signed,
    /// A type such as `U24` or `I13`, whose name gives its sign and width.
    Integer,
    Unit,
    /// Any whole number.
    Int,
    Io,
    /// How long something borrowed lasts.
    Lifetime,
    /// `Ref(a)(T)`, which is a `&T` that lasts for `a`.
    Ref,
    /// `foreign`, which gives a function written in C.
    Foreign,
}

impl Builtin {
    fn named(text: &str) -> Option<Self> {
        Some(match text {
            "U" => Self::Unsigned,
            "I" => Self::Signed,
            "Unit" => Self::Unit,
            "Int" => Self::Int,
            "IO" => Self::Io,
            "Lifetime" => Self::Lifetime,
            "Ref" => Self::Ref,
            "foreign" => Self::Foreign,
            _ if is_integer(text) => Self::Integer,
            _ => return None,
        })
    }
}

/// Whether a name has the form `U24` or `I13`. Widths have no leading zeros.
fn is_integer(text: &str) -> bool {
    text.strip_prefix(['U', 'I']).is_some_and(|width| {
        !width.is_empty()
            && (width == "0" || !width.starts_with('0'))
            && width.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// What a name refers to.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum Definition {
    Builtin(Builtin),
    /// An index into the file's declarations.
    Declaration(usize),
    /// An index into the declarations of the [`prelude`].
    Prelude(usize),
    /// An index into the file containing a documentation example.
    Enclosing(usize),
    /// The Name node that introduces a local name.
    Local(ExprId),
}

/// How a local name is introduced.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum LocalKind {
    /// In the pattern of a closure.
    Parameter,
    /// In the pattern of a `let`.
    Variable,
    /// In a block, by `type`.
    Type,
    /// By `∀`.
    Quantified,
    /// Before `->`, as in `(n: Nat) -> U(n)`.
    Argument,
    /// As a part of a product, which can also be used from outside, as in `point.x`.
    Part,
}

/// The meaning of the names in one file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resolution {
    definitions: HashMap<ExprId, Definition>,
    locals: HashMap<ExprId, LocalKind>,
    diagnostics: Vec<Diagnostic>,
}

impl Resolution {
    /// What a Name node refers to. This is `None` for a name that doesn't exist, and for a
    /// name where it is introduced.
    #[must_use]
    pub fn definition(&self, name: ExprId) -> Option<Definition> {
        self.definitions.get(&name).copied()
    }
    /// How a Name node introduces a local name. This is `None` for every other name.
    #[must_use]
    pub fn local(&self, name: ExprId) -> Option<LocalKind> {
        self.locals.get(&name).copied()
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

/// The standard file, whose names are visible in every other file.
#[must_use]
pub fn prelude() -> &'static ParsedFile<'static> {
    static PRELUDE: LazyLock<ParsedFile<'static>> =
        LazyLock::new(|| parse_file(include_str!("prelude.ogre")));
    &PRELUDE
}

/// Resolves the names in a file, including one with syntax errors. Names that the file
/// doesn't define can come from the [`prelude`]. Every lint has its default level.
///
/// Names after `.` and `::` and the names of parts need types, so they aren't resolved.
#[must_use]
pub fn resolve(file: &ParsedFile<'_>) -> Resolution {
    resolve_with_lints(file, LintLevels::default())
}

/// Resolves the names in a file, using the given level for each lint.
#[must_use]
pub fn resolve_with_lints(file: &ParsedFile<'_>, lints: LintLevels) -> Resolution {
    walk::Resolver::new(file, Some(prelude()), lints).finish()
}

#[cfg(test)]
mod tests;

/// Resolves an example, allowing its declarations to hide names from the surrounding file.
#[must_use]
pub fn resolve_example(
    example: &parser::ParsedExample<'_>,
    enclosing: &ParsedFile<'_>,
    lints: LintLevels,
) -> Resolution {
    walk::Resolver::example(example, enclosing, lints).finish()
}
