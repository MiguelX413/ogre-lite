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

/// `class Head { entries }` or `instance Head { entries }`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClassItem {
    pub keyword: Span,
    /// The class name applied to its parameters or to the implementing types.
    pub head: ExprId,
    pub open: Option<Span>,
    pub entries: Vec<ClassEntry>,
    pub close: Option<Span>,
    pub span: Span,
}

/// `name: Type;` in a class, or `name := value;` in an instance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClassEntry {
    /// A Name or an Operator.
    pub name: ExprId,
    pub separator: Option<Span>,
    pub value: ExprId,
    pub semicolon: Option<Span>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Declaration {
    Const(Binding),
    /// `type Name := ...;`, which declares a type distinct from every other.
    Type(Binding),
    Class(ClassItem),
    Instance(ClassItem),
}

impl Declaration {
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::Const(binding) | Self::Type(binding) => binding.span,
            Self::Class(item) | Self::Instance(item) => item.span,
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
