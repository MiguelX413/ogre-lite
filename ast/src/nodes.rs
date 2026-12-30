use crate::ExprId;
use syntax::Span;

/// A statement index, valid only in the arena that created it.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub struct StmtId(pub(crate) usize);

impl StmtId {
    #[must_use]
    pub fn index(self) -> usize {
        self.0
    }
}

/// A type after `:`, which is `None` when missing.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Annotation {
    pub colon: Option<Span>,
    pub ty: ExprId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Binding {
    pub keyword: Span,
    /// A name for `const` and `type`, or any pattern for `let`.
    pub pattern: ExprId,
    pub annotation: Option<Annotation>,
    pub assignment: Option<Span>,
    pub initializer: ExprId,
    pub semicolon: Option<Span>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Declaration {
    Const(Binding),
    /// `type Name := ...;`, which declares a type distinct from every other.
    Type(Binding),
}

impl Declaration {
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::Const(binding) | Self::Type(binding) => binding.span,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StmtKind {
    Let(Binding),
    /// `let name <- action;`, whose `assignment` is the `<-` span.
    Bind(Binding),
    Type(Binding),
    Return {
        keyword: Span,
        value: Option<ExprId>,
        semicolon: Option<Span>,
    },
    Expression {
        expression: ExprId,
        semicolon: Option<Span>,
    },
    Empty {
        semicolon: Span,
    },
    Error,
}
