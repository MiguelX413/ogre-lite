use syntax::{Delimiter, Punct, Span};

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum LimitKind {
    Depth,
    Nodes,
    Diagnostics,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum DiagnosticKind {
    Lexical,
    ExpectedExpression,
    ExpectedMember,
    ExpectedPattern,
    /// Something in `match { ... }` isn't a closure.
    ExpectedClosure,
    /// `match value { ... }`, where the brace should follow `match`.
    ExpectedMatchBody,
    /// The class applied to a type, as in `Num(U24)`, is missing.
    ExpectedClassHead,
    ExpectedName,
    ExpectedTypeName,
    ExpectedType,
    ExpectedDeclaration,
    MissingAssignment,
    MissingSemicolon,
    MissingColon,
    /// `∀T T -> T`, where a dot should follow the name.
    MissingDot,
    MissingThen,
    ExpectedBlock,
    ReturnOutsideAction,
    BindOutsideAction,
    MissingComma,
    /// `f (x)` or `items [i]`, where the delimiter must touch what precedes it.
    SpaceBeforeArgument,
    MissingClosing(Delimiter),
    MismatchedClosing {
        expected: Delimiter,
        found: Delimiter,
    },
    UnsupportedOperator(Punct),
    UnexpectedToken,
    TrailingInput,
    Limit(LimitKind),
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum DetailKind {
    EmptyDigits,
    EmptyExponent,
    InvalidDigit,
    InvalidUnderscore,
    UppercaseInName,
    UnderscoreInProperName,
    /// A name such as `$wrapper`, which needs an uppercase letter after `$`.
    LowercaseUniverseName,
    UnterminatedLiteral,
    CharacterLineBreak,
    UnterminatedComment,
    UnknownText,
    OpeningDelimiter,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagnosticDetail {
    pub kind: DetailKind,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub span: Span,
    pub details: Vec<DiagnosticDetail>,
}

impl Diagnostic {
    pub(crate) fn syntax(kind: DiagnosticKind, span: Span) -> Self {
        Self {
            kind,
            span,
            details: Vec::new(),
        }
    }
    fn key(&self) -> (usize, bool) {
        (self.span.byte_start, self.kind != DiagnosticKind::Lexical)
    }
}

pub(crate) struct Diagnostics {
    items: Vec<Diagnostic>,
    max: usize,
    omitted: Option<Span>,
}

impl Diagnostics {
    pub(crate) fn new(max: usize) -> Self {
        Self {
            items: Vec::new(),
            max,
            omitted: None,
        }
    }
    fn omit(&mut self, span: Span) {
        if self
            .omitted
            .is_none_or(|old| span.byte_start < old.byte_start)
        {
            self.omitted = Some(span);
        }
    }
    pub(crate) fn push(&mut self, diagnostic: Diagnostic) {
        let i = self
            .items
            .partition_point(|old| old.key() <= diagnostic.key());
        if i >= self.max {
            self.omit(diagnostic.span);
            return;
        }
        self.items.insert(i, diagnostic);
        if self.items.len() > self.max {
            let removed = self.items.pop().expect("nonempty diagnostics");
            self.omit(removed.span);
        }
    }
    pub(crate) fn finish(mut self) -> Vec<Diagnostic> {
        if self.omitted.is_some() {
            if self.items.len() == self.max {
                let removed = self.items.pop().expect("positive diagnostic budget");
                self.omit(removed.span);
            }
            self.items.push(Diagnostic::syntax(
                DiagnosticKind::Limit(LimitKind::Diagnostics),
                self.omitted.expect("omission recorded"),
            ));
            self.items.sort_by_key(Diagnostic::key);
        }
        self.items
    }
}
