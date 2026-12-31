use syntax::{Lint, Severity, Span};

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum DiagnosticKind {
    UnknownName,
    /// Two declarations in a file have the same name.
    AlreadyDeclared,
    /// A pattern uses a name twice, as in `(a, a) => a`.
    RepeatedInPattern,
    /// A definition of a name such as `U24`.
    ReservedInteger,
    /// A lint, whose severity comes from the lint levels.
    Lint(Lint),
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub kind: DiagnosticKind,
    pub span: Span,
    /// The earlier definition of a repeated name.
    pub earlier: Option<Span>,
}
