use crate::ExprId;
use syntax::Span;

/// The index of a statement, which only means something in its own `Ast`.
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
    /// A name for `const`, `type`, and `class`, a call for `instance`, or any pattern
    /// for `let`.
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
    /// `class Name := ...;`, a function from a type to the product of its operations.
    Class(Binding),
    /// `instance Class(Type) := ...;`, whose pattern is the class applied to the type.
    Instance(Binding),
    /// `instance Class(Type);`, which takes over the instance of what the type contains.
    Inherited(Inherited),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Inherited {
    pub keyword: Span,
    /// The class applied to the type.
    pub head: ExprId,
    pub semicolon: Span,
    pub span: Span,
}

impl Declaration {
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::Const(binding)
            | Self::Type(binding)
            | Self::Class(binding)
            | Self::Instance(binding) => binding.span,
            Self::Inherited(inherited) => inherited.span,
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
    /// `claim condition;`, which the compiler must prove.
    Claim {
        keyword: Span,
        condition: ExprId,
        semicolon: Option<Span>,
    },
    /// `trust condition;`, which the compiler believes.
    Trust {
        keyword: Span,
        condition: ExprId,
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
