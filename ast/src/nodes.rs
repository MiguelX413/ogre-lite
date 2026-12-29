use crate::{ExprId, Name};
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypeExpr<'src> {
    pub kind: TypeKind<'src>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TypeKind<'src> {
    Error,
    Name(Name<'src>),
    Unit {
        open: Span,
        close: Option<Span>,
    },
    Group {
        ty: Box<TypeExpr<'src>>,
        open: Span,
        close: Option<Span>,
    },
    /// Multiple parameters preserve source sugar for curried arrow types.
    Function {
        parameters: Vec<TypeExpr<'src>>,
        commas: Vec<Span>,
        open: Span,
        close: Option<Span>,
        arrow: Option<Span>,
        result: Box<TypeExpr<'src>>,
    },
}

/// An annotation's separator is `:` or `=>`, depending on its syntax position.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Annotation<'src> {
    pub separator: Option<Span>,
    pub ty: TypeExpr<'src>,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum BindingName<'src> {
    Named { name: Name<'src>, span: Span },
    Discard(Span),
    Missing(Span),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Parameter<'src> {
    pub name: BindingName<'src>,
    pub annotation: Option<Annotation<'src>>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Binding<'src> {
    pub keyword: Span,
    pub name: BindingName<'src>,
    pub annotation: Option<Annotation<'src>>,
    pub assignment: Option<Span>,
    pub initializer: ExprId,
    pub semicolon: Option<Span>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypeAlias<'src> {
    pub keyword: Span,
    pub name: BindingName<'src>,
    pub assignment: Option<Span>,
    pub target: TypeExpr<'src>,
    pub semicolon: Option<Span>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Declaration<'src> {
    Const(Binding<'src>),
    Type(TypeAlias<'src>),
}

impl Declaration<'_> {
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::Const(b) => b.span,
            Self::Type(a) => a.span,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stmt<'src> {
    pub kind: StmtKind<'src>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StmtKind<'src> {
    Let(Binding<'src>),
    Type(TypeAlias<'src>),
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
