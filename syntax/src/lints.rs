//! Warnings and the levels a programmer can give them.

/// Whether a diagnostic makes the program wrong.
#[derive(Copy, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Severity {
    Warning,
    Error,
}

/// A kind of warning.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum Lint {
    /// Statements after `ret`, which never run.
    StatementAfterReturn,
    /// A `let` name or closure argument that nothing uses. Names starting with `_` are
    /// exempt.
    UnusedName,
    /// A declaration with something that the type checker doesn't support yet.
    NotChecked,
    /// A value that a statement in a plain block computes and nothing uses.
    DiscardedValue,
    /// A step in `@{ }` with a result that nothing uses, other than `()`.
    DroppedResult,
    /// A closure in a `match` that is never called, since earlier ones cover its values.
    UnreachableClosure,
}

impl Lint {
    pub const ALL: [Self; 6] = [
        Self::StatementAfterReturn,
        Self::UnusedName,
        Self::NotChecked,
        Self::DiscardedValue,
        Self::DroppedResult,
        Self::UnreachableClosure,
    ];
}

#[derive(Copy, Clone, Debug, Default, Eq, Hash, PartialEq)]
pub enum LintLevel {
    Off,
    #[default]
    Warning,
    Error,
}

impl LintLevel {
    /// The severity of a diagnostic at this level, or `None` if it isn't reported.
    #[must_use]
    pub fn severity(self) -> Option<Severity> {
        match self {
            Self::Off => None,
            Self::Warning => Some(Severity::Warning),
            Self::Error => Some(Severity::Error),
        }
    }
}

/// The level of every lint. All of them are warnings by default.
#[derive(Copy, Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct LintLevels([LintLevel; Lint::ALL.len()]);

impl LintLevels {
    #[must_use]
    pub fn level(&self, lint: Lint) -> LintLevel {
        self.0[lint as usize]
    }
    /// Returns the same levels with one of them changed.
    #[must_use]
    pub fn with(mut self, lint: Lint, level: LintLevel) -> Self {
        self.0[lint as usize] = level;
        self
    }
}
