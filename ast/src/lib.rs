//! The syntax tree, which borrows from the source.

mod documentation;
mod nodes;
mod validation;

pub use documentation::{Documentation, DocumentationExample};
pub use nodes::{Annotation, Binding, Declaration, Inherited, Stmt, StmtId, StmtKind};

use std::fmt::{Display, Formatter};
use syntax::{Comment, Literal, Span};

/// The index of an expression, which only means something in its own `Ast`.
#[derive(Copy, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ExprId(usize);

impl ExprId {
    #[must_use]
    pub fn index(self) -> usize {
        self.0
    }
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum NameKind {
    Ordinary {
        uppercase: Option<usize>,
    },
    Proper {
        underscore: Option<usize>,
    },
    /// `$Name`, in a universe above ordinary types.
    Universe {
        lowercase: Option<usize>,
        underscore: Option<usize>,
    },
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub struct Name<'src> {
    pub text: &'src str,
    pub kind: NameKind,
}

/// What follows `.` or `::`.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum MemberKind {
    Name(NameKind),
    /// The position of a part, counting from 0.
    Position,
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub struct MemberName<'src> {
    pub text: &'src str,
    pub kind: MemberKind,
    pub span: Span,
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum UnaryOp {
    Plus,
    Minus,
    Not,
    Tilde,
    /// `&x`, or the type `&T`.
    Borrow,
    /// `*x`, a copy of a borrowed value.
    Copy,
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum BinaryOp {
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Power,
    /// `&`, which combines bits.
    And,
    /// `|`, which combines bits.
    Or,
    /// `&&`, short for `if a then b else false`.
    AndAnd,
    /// `||`, short for `if a then true else b`.
    OrOr,
    /// `>>=`, which passes the result of an action to the function on its right.
    Bind,
    Caret,
    Shl,
    Shr,
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum ComparisonOp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

impl ComparisonOp {
    #[must_use]
    pub fn is_equality(self) -> bool {
        matches!(self, Self::Eq | Self::Ne)
    }
}

/// An operator that can be used as a function.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum Operator {
    Binary(BinaryOp),
    Comparison(ComparisonOp),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ComparisonLink {
    pub op: ComparisonOp,
    pub op_span: Span,
    pub next: ExprId,
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum CompoundOp {
    /// `×`: a value of each type.
    Product,
    /// `⨿`: a value of one of the types.
    Coproduct,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum IfForm {
    /// `if condition then a else b`. A missing `then` is `None`.
    Leading { then: Option<Span> },
    /// `a if condition else b`.
    Trailing,
}

/// What a part of a class is for instances that leave it out.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct PartDefault {
    pub assignment: Span,
    pub value: ExprId,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ElseBranch {
    pub keyword: Span,
    pub expression: ExprId,
}

/// How often a function can be called.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Calls {
    /// `A -> B`
    Many,
    /// `A ~> B`
    Once,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExprKind<'src> {
    Error,
    Unit {
        open: Span,
        close: Option<Span>,
    },
    /// `{ ... }`, or `@{ ... }` when it has an `@` marker. Either can have `unsafe` before it.
    Block {
        unsafety: Option<Span>,
        marker: Option<Span>,
        statements: Vec<StmtId>,
        tail: Option<ExprId>,
        open: Span,
        close: Option<Span>,
    },
    /// `parameter => body`. The parameter is a pattern written as an expression.
    Closure {
        parameter: ExprId,
        arrow: Span,
        body: ExprId,
    },
    /// `match { closure, closure }`, a function that calls the first closure whose
    /// pattern fits its argument.
    Match {
        keyword: Span,
        closures: Vec<ExprId>,
        commas: Vec<Span>,
        open: Span,
        close: Option<Span>,
    },
    /// `_`, which is only meaningful in a pattern.
    Discard,
    /// `(name: Type)`, as an element inside the parentheses. A part of a class can have a
    /// default, as in `(name: Type := value)`.
    Typed {
        expression: ExprId,
        colon: Span,
        ty: ExprId,
        default: Option<PartDefault>,
    },
    /// `(name := value)`, as an element inside the parentheses.
    Named {
        name: ExprId,
        assignment: Span,
        value: ExprId,
    },
    /// The type `A × B × C` or `A ⨿ B ⨿ C`. Parentheses around some of the parts
    /// make a different type, so the parts aren't nested in pairs.
    Compound {
        op: CompoundOp,
        parts: Vec<ExprId>,
        op_spans: Vec<Span>,
    },
    /// The function type `parameter -> result` or `parameter ~> result`, with `unsafe` before it
    /// if calling the function is.
    Arrow {
        unsafety: Option<Span>,
        calls: Calls,
        parameter: ExprId,
        arrow: Span,
        result: ExprId,
    },
    /// `∀binder. body`. The binder is a Name or a Group around a Typed name, inside a
    /// Where if it has a condition.
    ForAll {
        keyword: Span,
        binder: ExprId,
        dot: Option<Span>,
        body: ExprId,
    },
    /// `ty is class`: whether the type has an instance of the class.
    Is {
        ty: ExprId,
        keyword: Span,
        class: ExprId,
    },
    /// `base where condition`: the values of `base` for which the condition is true.
    Where {
        base: ExprId,
        keyword: Span,
        condition: ExprId,
    },
    /// `$`, `$$`, and so on. The level counts the `$` characters.
    Universe {
        level: usize,
    },
    If {
        form: IfForm,
        keyword: Span,
        condition: ExprId,
        then_branch: ExprId,
        else_branch: Option<ElseBranch>,
    },
    Name(Name<'src>),
    /// `(+)`, the function that applies an operator.
    Operator {
        op: Operator,
        open: Span,
        op_span: Span,
        close: Span,
    },
    /// The text of a negative number includes its `-`, but the offsets in `kind` don't count it.
    Literal {
        text: &'src str,
        kind: Literal,
    },
    Group {
        expression: ExprId,
        open: Span,
        close: Option<Span>,
    },
    /// `(a, b)`. Fewer than two elements occur only in malformed syntax.
    Tuple {
        elements: Vec<ExprId>,
        commas: Vec<Span>,
        open: Span,
        close: Option<Span>,
    },
    Unary {
        op: UnaryOp,
        op_span: Span,
        operand: ExprId,
    },
    Binary {
        op: BinaryOp,
        op_span: Span,
        left: ExprId,
        right: ExprId,
    },
    CompareChain {
        first: ExprId,
        links: Vec<ComparisonLink>,
    },
    /// The argument is the Unit, Group, or Tuple node touching the callee.
    Call {
        callee: ExprId,
        argument: ExprId,
    },
    /// `value.name` or `value.0`, a part of a value.
    Member {
        base: ExprId,
        dot: Span,
        member: Option<MemberName<'src>>,
    },
    /// `Type::name` or `Type::0`, a name or case belonging to a type.
    Associated {
        base: ExprId,
        colons: Span,
        member: Option<MemberName<'src>>,
    },
    Index {
        base: ExprId,
        index: ExprId,
        open: Span,
        close: Option<Span>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Expr<'src> {
    pub kind: ExprKind<'src>,
    pub span: Span,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct AstComment<'src> {
    pub text: &'src str,
    pub kind: Comment,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ast<'src> {
    source: &'src str,
    nodes: Vec<Expr<'src>>,
    statements: Vec<Stmt>,
    comments: Vec<AstComment<'src>>,
}

impl<'src> Ast<'src> {
    #[must_use]
    pub fn source(&self) -> &'src str {
        self.source
    }
    #[must_use]
    pub fn get(&self, id: ExprId) -> Option<&Expr<'src>> {
        self.nodes.get(id.0)
    }
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (ExprId, &Expr<'src>)> {
        self.nodes
            .iter()
            .enumerate()
            .map(|(i, node)| (ExprId(i), node))
    }
    /// An expression and everything inside it. Those are stored right before it.
    pub fn within(&self, id: ExprId) -> impl Iterator<Item = (ExprId, &Expr<'src>)> {
        let outer = self.get(id).map(|expression| expression.span);
        let expressions = (0..=id.0).rev().map(ExprId);
        expressions.map_while(move |inner| {
            let expression = self.get(inner)?;
            let outer = outer?;
            let is_inside = expression.span.byte_start >= outer.byte_start
                && expression.span.byte_end <= outer.byte_end;
            is_inside.then_some((inner, expression))
        })
    }
    #[must_use]
    pub fn comments(&self) -> &[AstComment<'src>] {
        &self.comments
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum BuildError {
    InvalidSpan,
    InvalidChild,
    InvalidText,
    InvalidComparison,
    UnorderedComment,
}

impl Display for BuildError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidSpan => "invalid source span",
            Self::InvalidChild => "a child must be added before its parent",
            Self::InvalidText => "text does not match its source span",
            Self::InvalidComparison => "a chain needs comparisons, all of the same precedence",
            Self::UnorderedComment => "comments must be in source order and can't overlap",
        })
    }
}
impl std::error::Error for BuildError {}

/// Makes an `Ast`. Children are added before their parent, so there can't be cycles. Line and
/// column numbers aren't checked against the source.
#[derive(Debug)]
pub struct AstBuilder<'src> {
    ast: Ast<'src>,
}

impl<'src> AstBuilder<'src> {
    #[must_use]
    pub fn new(source: &'src str) -> Self {
        Self {
            ast: Ast {
                source,
                nodes: Vec::new(),
                statements: Vec::new(),
                comments: Vec::new(),
            },
        }
    }
    #[must_use]
    pub fn len(&self) -> usize {
        self.ast.len()
    }
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ast.is_empty()
    }
    #[must_use]
    pub fn get(&self, id: ExprId) -> Option<&Expr<'src>> {
        self.ast.get(id)
    }

    pub(crate) fn valid_span(&self, span: Span) -> bool {
        span.byte_start <= span.byte_end
            && span.byte_end <= self.ast.source.len()
            && self.ast.source.is_char_boundary(span.byte_start)
            && self.ast.source.is_char_boundary(span.byte_end)
            && (span.start.line, span.start.column) <= (span.end.line, span.end.column)
    }

    /// Adds an expression, whose children must come from this builder.
    /// # Errors
    /// Returns an error if a span, text, child or chain of comparisons isn't valid.
    pub fn alloc(&mut self, kind: ExprKind<'src>, span: Span) -> Result<ExprId, BuildError> {
        if !self.valid_span(span) {
            return Err(BuildError::InvalidSpan);
        }
        let child = |id: ExprId| id.0 < self.ast.nodes.len();
        let children_valid = match &kind {
            ExprKind::Group { expression, .. }
            | ExprKind::Unary {
                operand: expression,
                ..
            }
            | ExprKind::Member {
                base: expression, ..
            }
            | ExprKind::Associated {
                base: expression, ..
            } => child(*expression),
            ExprKind::Binary { left, right, .. }
            | ExprKind::Index {
                base: left,
                index: right,
                ..
            } => child(*left) && child(*right),
            ExprKind::Call { callee, argument } => child(*callee) && child(*argument),
            ExprKind::CompareChain { first, links } => {
                child(*first) && links.iter().all(|link| child(link.next))
            }
            _ => true,
        };
        if !children_valid {
            return Err(BuildError::InvalidChild);
        }
        let within = |s: Span| {
            self.valid_span(s) && s.byte_start >= span.byte_start && s.byte_end <= span.byte_end
        };
        let spans_valid = match &kind {
            ExprKind::Group { open, close, .. } | ExprKind::Index { open, close, .. } => {
                within(*open) && close.is_none_or(within)
            }
            ExprKind::Unary { op_span, .. } | ExprKind::Binary { op_span, .. } => within(*op_span),
            ExprKind::Member {
                dot: separator,
                member,
                ..
            }
            | ExprKind::Associated {
                colons: separator,
                member,
                ..
            } => within(*separator) && member.is_none_or(|name| within(name.span)),
            ExprKind::CompareChain { links, .. } => links.iter().all(|link| within(link.op_span)),
            _ => true,
        };
        if !spans_valid {
            return Err(BuildError::InvalidSpan);
        }
        match &kind {
            ExprKind::Name(name)
                if self.ast.source[span.byte_start..span.byte_end] != *name.text =>
            {
                return Err(BuildError::InvalidText);
            }
            ExprKind::Literal { text, .. }
                if self.ast.source[span.byte_start..span.byte_end] != **text =>
            {
                return Err(BuildError::InvalidText);
            }
            ExprKind::Member {
                member: Some(name), ..
            }
            | ExprKind::Associated {
                member: Some(name), ..
            } if self.ast.source[name.span.byte_start..name.span.byte_end] != *name.text => {
                return Err(BuildError::InvalidText);
            }
            ExprKind::CompareChain { links, .. }
                if links.is_empty()
                    || links
                        .iter()
                        .any(|link| link.op.is_equality() != links[0].op.is_equality()) =>
            {
                return Err(BuildError::InvalidComparison);
            }
            _ => {}
        }
        self.validate_extended(&kind, span)?;
        let id = ExprId(self.ast.nodes.len());
        self.ast.nodes.push(Expr { kind, span });
        Ok(id)
    }

    /// Adds a comment.
    /// # Errors
    /// Returns an error if its span or text isn't valid, or if it isn't after the last comment.
    pub fn add_comment(&mut self, comment: AstComment<'src>) -> Result<(), BuildError> {
        if !self.valid_span(comment.span) {
            return Err(BuildError::InvalidSpan);
        }
        if self.ast.source[comment.span.byte_start..comment.span.byte_end] != *comment.text {
            return Err(BuildError::InvalidText);
        }
        if self
            .ast
            .comments
            .last()
            .is_some_and(|last| last.span.byte_end > comment.span.byte_start)
        {
            return Err(BuildError::UnorderedComment);
        }
        self.ast.comments.push(comment);
        Ok(())
    }

    #[must_use]
    pub fn finish(self) -> Ast<'src> {
        self.ast
    }
}

#[cfg(test)]
mod tests;
