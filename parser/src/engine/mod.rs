mod blocks;
mod classes;
mod conditionals;
mod functions;
mod matches;
mod types;

use crate::diagnostics::Diagnostics;
use crate::{
    DetailKind, Diagnostic, DiagnosticDetail, DiagnosticKind, LimitKind, ParseOptions,
    ParsedExpression, ParsedFile,
};
use ast::{
    Annotation, AstBuilder, AstComment, BinaryOp, Binding, Calls, ComparisonLink, ComparisonOp,
    CompoundOp, Declaration, ElseBranch, ExprId, ExprKind, IfForm, Inherited, MemberKind,
    MemberName, Name, NameKind, PartDefault, StmtId, StmtKind, UnaryOp,
};
use conditionals::Conditionals;
use std::collections::BTreeMap;
use syntax::{Comment, Delimiter, Keyword, Lint, Literal, Punct, Severity, Span, Token, TokenType};

const POSTFIX: u8 = 35;
const PREFIX: u8 = 30;
const RELATIONAL: u8 = 23;
const PRODUCT: u8 = 9;
const COPRODUCT: u8 = 7;
const WHERE: u8 = 5;
const ARROW: u8 = 3;
const TRAILING_IF: u8 = 1;

enum Infix {
    Arrow(Calls),
    Where,
    Is,
    Compound(CompoundOp, u8),
    Binary(BinaryOp, u8, bool),
    Compare(ComparisonOp, u8),
}
fn infix(kind: TokenType) -> Option<Infix> {
    let p = match kind {
        TokenType::Punct(p) => p,
        TokenType::Keyword(Keyword::Where) => return Some(Infix::Where),
        TokenType::Keyword(Keyword::Is) => return Some(Infix::Is),
        _ => return None,
    };
    Some(match p {
        Punct::RArrow => Infix::Arrow(Calls::Many),
        Punct::TildeArrow => Infix::Arrow(Calls::Once),
        Punct::Coproduct => Infix::Compound(CompoundOp::Coproduct, COPRODUCT),
        Punct::Product => Infix::Compound(CompoundOp::Product, PRODUCT),
        Punct::StarStar => Infix::Binary(BinaryOp::Power, 31, true),
        Punct::Star => Infix::Binary(BinaryOp::Star, 29, false),
        Punct::Slash => Infix::Binary(BinaryOp::Slash, 29, false),
        Punct::Percent => Infix::Binary(BinaryOp::Percent, 29, false),
        Punct::Plus => Infix::Binary(BinaryOp::Plus, 27, false),
        Punct::Minus => Infix::Binary(BinaryOp::Minus, 27, false),
        Punct::Shl => Infix::Binary(BinaryOp::Shl, 25, false),
        Punct::Shr => Infix::Binary(BinaryOp::Shr, 25, false),
        Punct::Lt => Infix::Compare(ComparisonOp::Lt, RELATIONAL),
        Punct::Le => Infix::Compare(ComparisonOp::Le, RELATIONAL),
        Punct::Gt => Infix::Compare(ComparisonOp::Gt, RELATIONAL),
        Punct::Ge => Infix::Compare(ComparisonOp::Ge, RELATIONAL),
        Punct::EqEq => Infix::Compare(ComparisonOp::Eq, 21),
        Punct::NotEq => Infix::Compare(ComparisonOp::Ne, 21),
        Punct::And => Infix::Binary(BinaryOp::And, 19, false),
        Punct::Caret => Infix::Binary(BinaryOp::Caret, 17, false),
        Punct::Or => Infix::Binary(BinaryOp::Or, 15, false),
        Punct::AndAnd => Infix::Binary(BinaryOp::AndAnd, 13, false),
        Punct::OrOr => Infix::Binary(BinaryOp::OrOr, 11, false),
        Punct::Bind => Infix::Binary(BinaryOp::Bind, 10, false),
        _ => return None,
    })
}
fn closing(kind: TokenType) -> Option<Delimiter> {
    match kind {
        TokenType::Delimiter(
            d @ (Delimiter::ParRight | Delimiter::SquareRight | Delimiter::CurlyRight),
        ) => Some(d),
        _ => None,
    }
}
fn opening(kind: TokenType) -> Option<Delimiter> {
    match kind {
        TokenType::Delimiter(Delimiter::ParLeft) => Some(Delimiter::ParRight),
        TokenType::Delimiter(Delimiter::SquareLeft) => Some(Delimiter::SquareRight),
        TokenType::Delimiter(Delimiter::CurlyLeft) => Some(Delimiter::CurlyRight),
        _ => None,
    }
}
fn delimiter_index(delimiter: Delimiter) -> usize {
    match delimiter {
        Delimiter::ParLeft | Delimiter::ParRight => 0,
        Delimiter::SquareLeft | Delimiter::SquareRight => 1,
        Delimiter::CurlyLeft | Delimiter::CurlyRight => 2,
    }
}
fn point(span: Span) -> Span {
    Span::new(span.start, span.start, span.byte_start, span.byte_start)
}
fn cover(first: Span, last: Span) -> Span {
    Span::new(first.start, last.end, first.byte_start, last.byte_end)
}
fn name(token: Token<'_>) -> Option<Name<'_>> {
    let kind = match token.token_type {
        TokenType::Ident { uppercase } => NameKind::Ordinary { uppercase },
        TokenType::ProperIdent { underscore } => NameKind::Proper { underscore },
        TokenType::UniverseIdent {
            lowercase,
            underscore,
        } => NameKind::Universe {
            lowercase,
            underscore,
        },
        _ => return None,
    };
    Some(Name {
        text: token.lexeme,
        kind,
    })
}
/// Reads the name or position after `.` or `::`.
fn member_name(token: Token<'_>) -> Option<MemberName<'_>> {
    let kind = if let Some(name) = name(token) {
        MemberKind::Name(name.kind)
    } else if matches!(token.token_type, TokenType::Literal(Literal::Int { .. }))
        && token.lexeme.bytes().all(|byte| byte.is_ascii_digit())
        && (token.lexeme == "0" || !token.lexeme.starts_with('0'))
    {
        MemberKind::Position
    } else {
        return None;
    };
    Some(MemberName {
        text: token.lexeme,
        kind,
        span: token.span,
    })
}
fn starts_expression(kind: TokenType) -> bool {
    matches!(
        kind,
        TokenType::Ident { .. }
            | TokenType::ProperIdent { .. }
            | TokenType::Universe
            | TokenType::UniverseIdent { .. }
            | TokenType::Literal(_)
            | TokenType::Keyword(Keyword::If | Keyword::Match | Keyword::Unsafe)
            | TokenType::Delimiter(Delimiter::ParLeft | Delimiter::CurlyLeft)
            | TokenType::Punct(
                Punct::Plus
                    | Punct::Minus
                    | Punct::Not
                    | Punct::Tilde
                    | Punct::Underscore
                    | Punct::ForAll
            )
    )
}
/// Whether the first token other than a comment opens a block.
fn opens_block(tokens: &[Token<'_>]) -> bool {
    tokens
        .iter()
        .find(|token| !matches!(token.token_type, TokenType::Comment(_)))
        .is_some_and(|token| token.token_type == TokenType::Delimiter(Delimiter::CurlyLeft))
}
/// Whether the first token is an `@` or `unsafe` that belongs to a block.
fn marks_block(tokens: &[Token<'_>]) -> bool {
    let Some((first, rest)) = tokens.split_first() else {
        return false;
    };
    match first.token_type {
        TokenType::Punct(Punct::At) => opens_block(rest),
        TokenType::Keyword(Keyword::Unsafe) => {
            let comments = rest
                .iter()
                .take_while(|token| matches!(token.token_type, TokenType::Comment(_)));
            let rest = &rest[comments.count()..];
            opens_block(rest)
                || rest.first().is_some_and(|token| {
                    token.token_type == TokenType::Punct(Punct::At) && marks_block(rest)
                })
        }
        _ => false,
    }
}
fn issue_span(token: Token<'_>, offset: usize, missing: bool) -> Span {
    let mut start = token.span.start;
    start.advance(&token.lexeme[..offset]);
    let width = if missing {
        0
    } else {
        token.lexeme[offset..]
            .chars()
            .next()
            .map_or(0, char::len_utf8)
    };
    let mut end = token.span.start;
    end.advance(&token.lexeme[..offset + width]);
    Span::new(
        start,
        end,
        token.span.byte_start + offset,
        token.span.byte_start + offset + width,
    )
}
fn lexical(token: Token<'_>) -> Option<Diagnostic> {
    let mut details = Vec::new();
    let mut add = |kind, offset: Option<usize>, missing| {
        if let Some(offset) = offset {
            details.push(DiagnosticDetail {
                kind,
                span: issue_span(token, offset, missing),
            });
        }
    };
    match token.token_type {
        TokenType::Ident { uppercase } => add(DetailKind::UppercaseInName, uppercase, false),
        TokenType::ProperIdent { underscore } => {
            add(DetailKind::UnderscoreInProperName, underscore, false);
        }
        TokenType::UniverseIdent {
            lowercase,
            underscore,
        } => {
            add(DetailKind::LowercaseUniverseName, lowercase, false);
            add(DetailKind::UnderscoreInProperName, underscore, false);
        }
        TokenType::Literal(Literal::Int { issues, .. } | Literal::Float { issues, .. }) => {
            add(DetailKind::EmptyDigits, issues.empty_digits, true);
            add(DetailKind::EmptyExponent, issues.empty_exponent, true);
            add(DetailKind::InvalidDigit, issues.invalid_digit, false);
            add(
                DetailKind::InvalidUnderscore,
                issues.invalid_underscore,
                false,
            );
        }
        TokenType::Literal(Literal::String { unterminated }) => {
            add(DetailKind::UnterminatedLiteral, unterminated, true);
        }
        TokenType::Literal(Literal::Character {
            unterminated,
            line_break,
        }) => {
            add(DetailKind::UnterminatedLiteral, unterminated, true);
            add(DetailKind::CharacterLineBreak, line_break, true);
        }
        TokenType::Comment(Comment::Block { unterminated, .. }) => {
            add(DetailKind::UnterminatedComment, unterminated, true);
        }
        TokenType::Unknown => details.push(DiagnosticDetail {
            kind: DetailKind::UnknownText,
            span: token.span,
        }),
        _ => {}
    }
    if details.is_empty() {
        None
    } else {
        Some(Diagnostic {
            severity: Severity::Error,
            kind: DiagnosticKind::Lexical,
            span: token.span,
            details,
        })
    }
}

fn statement_start(kind: TokenType) -> bool {
    matches!(
        kind,
        TokenType::Keyword(
            Keyword::Let | Keyword::Type | Keyword::Ret | Keyword::Claim | Keyword::Trust
        )
    ) || starts_file_item(kind)
}
/// Declarations that can't appear in blocks, so they end an unclosed one.
fn starts_file_item(kind: TokenType) -> bool {
    matches!(
        kind,
        TokenType::Keyword(Keyword::Const | Keyword::Class | Keyword::Instance)
    )
}
fn boundary(kind: TokenType) -> bool {
    kind == TokenType::Eof
        || closing(kind).is_some()
        || statement_start(kind)
        || matches!(kind, TokenType::Punct(Punct::Comma | Punct::Semi))
}

struct Frame {
    close: Delimiter,
    comma: bool,
}
struct Parser<'src> {
    source: &'src str,
    tokens: Vec<Token<'src>>,
    cursor: usize,
    builder: AstBuilder<'src>,
    diagnostics: Diagnostics,
    options: ParseOptions,
    frames: Vec<Frame>,
    aborted: Option<Span>,
    nodes: usize,
    file_mode: bool,
    conditionals: Conditionals,
    /// The delimiter depth of a binding's type, where `<-` ends the type.
    bind_arrow_ends: Option<usize>,
    /// The delimiter depth of a `∀` condition, where a dot before a space ends it.
    binder_dot_ends: Option<usize>,
    /// Diagnostics for `_` and `: Type`, by position, unless their surroundings
    /// accept them.
    misplaced: BTreeMap<usize, (DiagnosticKind, Span)>,
}

impl<'src> Parser<'src> {
    fn current(&mut self) -> Token<'src> {
        while matches!(self.tokens[self.cursor].token_type, TokenType::Comment(_)) {
            self.cursor += 1;
        }
        self.tokens[self.cursor]
    }
    fn take(&mut self) -> Token<'src> {
        let token = self.current();
        if token.token_type != TokenType::Eof {
            self.cursor += 1;
        }
        token
    }
    /// The last token taken, ignoring comments.
    fn previous(&self) -> Option<&Token<'src>> {
        self.tokens[..self.cursor]
            .iter()
            .rev()
            .find(|token| !matches!(token.token_type, TokenType::Comment(_)))
    }
    fn span(&self, id: ExprId) -> Span {
        self.builder.get(id).expect("allocated expression").span
    }
    fn kind(&self, id: ExprId) -> &ExprKind<'src> {
        &self.builder.get(id).expect("allocated expression").kind
    }
    fn diagnose(&mut self, kind: DiagnosticKind, span: Span) {
        self.diagnostics.push(Diagnostic::syntax(kind, span));
    }
    fn lint(&mut self, lint: Lint, span: Span) {
        if let Some(severity) = self.options.lints.level(lint).severity() {
            self.diagnostics.push(Diagnostic {
                severity,
                ..Diagnostic::syntax(DiagnosticKind::Lint(lint), span)
            });
        }
    }
    fn delimiter_diagnostic(&mut self, kind: DiagnosticKind, span: Span, open: Span) {
        self.diagnostics.push(Diagnostic {
            severity: Severity::Error,
            kind,
            span,
            details: vec![DiagnosticDetail {
                kind: DetailKind::OpeningDelimiter,
                span: open,
            }],
        });
    }
    fn reserve(&mut self, span: Span) -> Option<()> {
        if self.nodes >= self.options.max_nodes.get() {
            self.aborted = Some(span);
            self.diagnose(DiagnosticKind::Limit(LimitKind::Nodes), span);
            return None;
        }
        self.nodes += 1;
        Some(())
    }
    fn enter(&mut self, depth: usize) -> Option<()> {
        if depth > self.options.max_depth.get() {
            let span = point(self.current().span);
            self.aborted = Some(span);
            self.diagnose(DiagnosticKind::Limit(LimitKind::Depth), span);
            None
        } else {
            Some(())
        }
    }
    fn alloc(&mut self, kind: ExprKind<'src>, span: Span) -> Option<ExprId> {
        self.reserve(span)?;
        Some(self.builder.alloc(kind, span).expect("the node is valid"))
    }
    fn alloc_statement(&mut self, kind: StmtKind, span: Span) -> Option<StmtId> {
        self.reserve(span)?;
        Some(
            self.builder
                .alloc_statement(kind, span)
                .expect("the statement is valid"),
        )
    }
    fn outer_closer(&self, close: Delimiter) -> bool {
        self.frames
            .iter()
            .take(self.frames.len().saturating_sub(1))
            .any(|frame| frame.close == close)
    }
    fn outer_comma(&self) -> bool {
        self.frames
            .iter()
            .take(self.frames.len().saturating_sub(1))
            .any(|frame| frame.comma)
    }
    fn closer_ahead(&self, expected: Delimiter) -> bool {
        let mut nested = Vec::new();
        for token in &self.tokens[self.cursor..] {
            if let Some(close) = opening(token.token_type) {
                nested.push(close);
            } else if let Some(close) = closing(token.token_type) {
                if nested.last() == Some(&close) {
                    nested.pop();
                } else {
                    return nested.is_empty() && close == expected;
                }
            }
        }
        false
    }
    fn synchronize(&mut self, expected: Option<Delimiter>, stop_comma: bool) {
        let mut nested = Vec::new();
        let mut pending = [0_usize; 3];
        loop {
            let token = self.current();
            if token.token_type == TokenType::Eof
                || (nested.is_empty() && statement_start(token.token_type))
            {
                break;
            }
            if nested.is_empty() && stop_comma && token.token_type == TokenType::Punct(Punct::Comma)
            {
                break;
            }
            if let Some(close) = closing(token.token_type) {
                let matches_top = nested
                    .last()
                    .is_some_and(|(expected, _)| *expected == close);
                if !matches_top
                    && (nested.is_empty() || Some(close) == expected || self.outer_closer(close))
                {
                    break;
                }
                // Counts avoid rescanning the stack for each unmatched closer.
                let has_match = pending[delimiter_index(close)] > 0;
                while let Some((expected, open)) = nested.pop() {
                    pending[delimiter_index(expected)] -= 1;
                    if expected == close {
                        break;
                    }
                    self.delimiter_diagnostic(
                        DiagnosticKind::MismatchedClosing {
                            expected,
                            found: close,
                        },
                        token.span,
                        open,
                    );
                    if !has_match {
                        break;
                    }
                }
            } else if let Some(close) = opening(token.token_type) {
                nested.push((close, token.span));
                pending[delimiter_index(close)] += 1;
            }
            self.take();
        }
    }
    fn finish_close(&mut self, expected: Delimiter, open: Span) -> (Option<Span>, Span) {
        let token = self.current();
        if closing(token.token_type) == Some(expected) {
            self.take();
            return (Some(token.span), token.span);
        }
        if let Some(found) = closing(token.token_type) {
            self.delimiter_diagnostic(
                DiagnosticKind::MismatchedClosing { expected, found },
                token.span,
                open,
            );
            if !self.outer_closer(found) {
                self.take();
                return (None, token.span);
            }
        } else {
            self.delimiter_diagnostic(
                DiagnosticKind::MissingClosing(expected),
                point(token.span),
                open,
            );
        }
        (None, point(token.span))
    }
    fn extra_text(&mut self, expected: Delimiter) {
        let token = self.current();
        if boundary(token.token_type) && token.token_type != TokenType::Punct(Punct::Comma) {
            return;
        }
        let stop_comma = self.outer_comma() && !self.closer_ahead(expected);
        if stop_comma && token.token_type == TokenType::Punct(Punct::Comma) {
            return;
        }
        self.diagnose(DiagnosticKind::UnexpectedToken, token.span);
        self.synchronize(Some(expected), stop_comma);
    }
    fn at_expression(&mut self) -> bool {
        starts_expression(self.current().token_type) || self.at_action_block()
    }
    fn recover_operand(&mut self, first: Token<'src>) -> Span {
        let mut end = first.span;
        loop {
            let token = self.current();
            if boundary(token.token_type)
                || self.conditionals.is_paired(self.cursor)
                || infix(token.token_type).is_some()
                || matches!(
                    token.token_type,
                    TokenType::Delimiter(Delimiter::ParLeft | Delimiter::SquareLeft)
                        | TokenType::Punct(Punct::Dot | Punct::ColonColon)
                        | TokenType::Keyword(Keyword::If)
                )
            {
                break;
            }
            end = self.take().span;
        }
        cover(first.span, end)
    }
    fn primary(&mut self, depth: usize) -> Option<ExprId> {
        let token = self.current();
        match token.token_type {
            TokenType::Literal(kind) => {
                self.take();
                self.alloc(
                    ExprKind::Literal {
                        text: token.lexeme,
                        kind,
                    },
                    token.span,
                )
            }
            TokenType::Ident { .. }
            | TokenType::ProperIdent { .. }
            | TokenType::UniverseIdent { .. } => {
                self.take();
                self.alloc(
                    ExprKind::Name(name(token).expect("identifier token")),
                    token.span,
                )
            }
            TokenType::Universe => {
                self.take();
                let level = token.lexeme.len();
                self.alloc(ExprKind::Universe { level }, token.span)
            }
            TokenType::Delimiter(Delimiter::ParLeft) => self.parenthesized(depth),
            TokenType::Punct(Punct::Underscore) => {
                self.take();
                self.only_if_accepted(DiagnosticKind::ExpectedExpression, token.span);
                self.alloc(ExprKind::Discard, token.span)
            }
            TokenType::Punct(
                p @ (Punct::Plus
                | Punct::Minus
                | Punct::Not
                | Punct::Tilde
                | Punct::And
                | Punct::Star),
            ) => {
                self.take();
                if p == Punct::Minus && self.at_touching_number(token.span) {
                    return self.negative_number(token.span);
                }
                let op = match p {
                    Punct::Plus => UnaryOp::Plus,
                    Punct::Minus => UnaryOp::Minus,
                    Punct::Not => UnaryOp::Not,
                    Punct::And => UnaryOp::Borrow,
                    Punct::Star => UnaryOp::Copy,
                    _ => UnaryOp::Tilde,
                };
                let operand = self.expression(PREFIX, depth + 1)?;
                self.alloc(
                    ExprKind::Unary {
                        op,
                        op_span: token.span,
                        operand,
                    },
                    cover(token.span, self.span(operand)),
                )
            }
            TokenType::Keyword(Keyword::Then | Keyword::Else) => self.branch_keyword(depth),
            _ => {
                if boundary(token.token_type) || self.at_binder_dot() {
                    self.diagnose(DiagnosticKind::ExpectedExpression, token.span);
                    return self.alloc(ExprKind::Error, point(token.span));
                }
                let kind = if let TokenType::Punct(p) = token.token_type {
                    DiagnosticKind::UnsupportedOperator(p)
                } else {
                    DiagnosticKind::ExpectedExpression
                };
                self.diagnose(kind, token.span);
                self.take();
                let span = self.recover_operand(token);
                self.alloc(ExprKind::Error, span)
            }
        }
    }
    fn at_touching_number(&mut self, sign: Span) -> bool {
        let token = self.current();
        token.span.byte_start == sign.byte_end
            && matches!(
                token.token_type,
                TokenType::Literal(Literal::Int { .. } | Literal::Float { .. })
            )
    }
    fn negative_number(&mut self, sign: Span) -> Option<ExprId> {
        let number = self.take();
        let TokenType::Literal(kind) = number.token_type else {
            unreachable!("only called at a number");
        };
        let span = cover(sign, number.span);
        let text = &self.source[span.byte_start..span.byte_end];
        self.alloc(ExprKind::Literal { text, kind }, span)
    }
    /// Parses `()`, `(a)`, `(a, b)`, or `(+)`, whether grouping or passed to a function.
    fn parenthesized(&mut self, depth: usize) -> Option<ExprId> {
        if let Some(op) = self.parenthesized_operator() {
            return self.operator_function(op);
        }
        let open = self.take().span;
        self.frames.push(Frame {
            close: Delimiter::ParRight,
            comma: true,
        });
        let mut elements = Vec::new();
        let mut commas = Vec::new();
        loop {
            let token = self.current();
            if boundary(token.token_type) && token.token_type != TokenType::Punct(Punct::Comma) {
                break;
            }
            elements.push(self.element(depth)?);
            let next = self.current();
            if next.token_type == TokenType::Punct(Punct::Comma) {
                commas.push(self.take().span);
                continue;
            }
            if boundary(next.token_type) {
                break;
            }
            if self.at_expression() {
                self.diagnose(DiagnosticKind::MissingComma, point(next.span));
                continue;
            }
            self.diagnose(DiagnosticKind::UnexpectedToken, next.span);
            self.synchronize(Some(Delimiter::ParRight), true);
            if self.current().token_type == TokenType::Punct(Punct::Comma) {
                commas.push(self.take().span);
            } else {
                break;
            }
        }
        if let [element] = elements[..]
            && !commas.is_empty()
            && !matches!(self.kind(element), ExprKind::Error)
        {
            // `(a,)` is neither a group nor a tuple.
            let location = point(self.current().span);
            self.diagnose(DiagnosticKind::ExpectedExpression, location);
        }
        if let [element] = elements[..]
            && commas.is_empty()
        {
            self.accept_part(element);
        }
        let (close, end) = self.finish_close(Delimiter::ParRight, open);
        self.frames.pop();
        let kind = match elements[..] {
            [] => ExprKind::Unit { open, close },
            [expression] if commas.is_empty() => ExprKind::Group {
                expression,
                open,
                close,
            },
            _ => ExprKind::Tuple {
                elements,
                commas,
                open,
                close,
            },
        };
        self.alloc(kind, cover(open, end))
    }
    /// Parses an expression in parentheses: `a`, `a: Type`, or `a := value`.
    fn element(&mut self, depth: usize) -> Option<ExprId> {
        let expression = self.expression(0, depth + 1)?;
        if let Some(assignment) = self.eat_punct(Punct::Assign) {
            let span = self.span(expression);
            if !matches!(
                self.kind(expression),
                ExprKind::Name(_) | ExprKind::Operator { .. } | ExprKind::Error
            ) {
                self.diagnose(DiagnosticKind::ExpectedName, span);
            }
            let value = self.expression(0, depth + 1)?;
            return self.alloc(
                ExprKind::Named {
                    name: expression,
                    assignment,
                    value,
                },
                cover(span, self.span(value)),
            );
        }
        let Some(colon) = self.eat_punct(Punct::Colon) else {
            return Some(expression);
        };
        self.only_if_accepted(DiagnosticKind::UnexpectedToken, colon);
        let ty = self.type_expression(depth + 1)?;
        let mut default = None;
        if let Some(assignment) = self.eat_punct(Punct::Assign) {
            self.only_if_accepted(DiagnosticKind::MisplacedDefault, assignment);
            let value = self.expression(0, depth + 1)?;
            default = Some(PartDefault { assignment, value });
        }
        let end = default.map_or(ty, |default| default.value);
        self.alloc(
            ExprKind::Typed {
                expression,
                colon,
                ty,
                default,
            },
            cover(self.span(expression), self.span(end)),
        )
    }
    /// Whether the current `(` or `[` applies to the expression before it.
    fn applies(&mut self, base: ExprId) -> bool {
        let token = self.current();
        if !matches!(
            token.token_type,
            TokenType::Delimiter(Delimiter::ParLeft | Delimiter::SquareLeft)
        ) {
            return false;
        }
        if token.span.byte_start == self.span(base).byte_end {
            return true;
        }
        // After `}`, a separate delimiter starts another expression.
        if self
            .previous()
            .is_some_and(|token| token.token_type == TokenType::Delimiter(Delimiter::CurlyRight))
        {
            return false;
        }
        if !matches!(self.kind(base), ExprKind::Error) {
            self.diagnose(DiagnosticKind::SpaceBeforeArgument, token.span);
        }
        true
    }
    fn call(&mut self, callee: ExprId, depth: usize) -> Option<ExprId> {
        let argument = self.parenthesized(depth)?;
        self.alloc(
            ExprKind::Call { callee, argument },
            cover(self.span(callee), self.span(argument)),
        )
    }
    fn index(&mut self, base: ExprId, depth: usize) -> Option<ExprId> {
        let open = self.take().span;
        self.frames.push(Frame {
            close: Delimiter::SquareRight,
            comma: false,
        });
        let index = self.expression(0, depth + 1)?;
        self.extra_text(Delimiter::SquareRight);
        let (close, end) = self.finish_close(Delimiter::SquareRight, open);
        self.frames.pop();
        self.alloc(
            ExprKind::Index {
                base,
                index,
                open,
                close,
            },
            cover(self.span(base), end),
        )
    }
    /// Parses the rest of `value.name` or `Type::name`, or the same with a position.
    fn member(&mut self, base: ExprId) -> Option<ExprId> {
        let separator = self.take();
        let token = self.current();
        let member = member_name(token);
        let end = if member.is_some() {
            self.take();
            token.span
        } else {
            self.diagnose(DiagnosticKind::ExpectedMember, point(token.span));
            if !statement_start(token.token_type)
                && !self.conditionals.is_paired(self.cursor)
                && matches!(
                    token.token_type,
                    TokenType::Keyword(_)
                        | TokenType::Literal(_)
                        | TokenType::Unknown
                        | TokenType::Punct(Punct::Underscore)
                )
            {
                self.take();
                token.span
            } else {
                separator.span
            }
        };
        let kind = if separator.token_type == TokenType::Punct(Punct::Dot) {
            ExprKind::Member {
                base,
                dot: separator.span,
                member,
            }
        } else {
            ExprKind::Associated {
                base,
                colons: separator.span,
                member,
            }
        };
        self.alloc(kind, cover(self.span(base), end))
    }
    /// Parses the rest of a chain of comparisons with the same precedence.
    fn comparison(&mut self, first: ExprId, bp: u8, depth: usize) -> Option<ExprId> {
        let mut links = Vec::new();
        let mut end = self.span(first);
        while let Some(Infix::Compare(op, next_bp)) = infix(self.current().token_type) {
            if next_bp != bp {
                break;
            }
            let op_span = self.take().span;
            let next = self.expression(bp + 1, depth + 1)?;
            end = self.span(next);
            links.push(ComparisonLink { op, op_span, next });
        }
        self.alloc(
            ExprKind::CompareChain { first, links },
            cover(self.span(first), end),
        )
    }
    fn expression(&mut self, min_bp: u8, depth: usize) -> Option<ExprId> {
        stacker::maybe_grow(64 * 1024, 1024 * 1024, || {
            self.expression_inner(min_bp, depth)
        })
    }
    fn expression_inner(&mut self, min_bp: u8, depth: usize) -> Option<ExprId> {
        self.enter(depth)?;
        let mut left = match self.current().token_type {
            TokenType::Delimiter(Delimiter::CurlyLeft) => self.block(None, None, depth)?,
            TokenType::Punct(Punct::At) => self.action_block(None, depth)?,
            TokenType::Keyword(Keyword::Unsafe) => self.unsafe_expression(depth)?,
            TokenType::Punct(Punct::ForAll) => self.for_all(depth)?,
            TokenType::Keyword(Keyword::If) => self.conditional(depth)?,
            TokenType::Keyword(Keyword::Match) => self.match_function(depth)?,
            _ => self.primary(depth)?,
        };
        loop {
            let token = self.current();
            if POSTFIX >= min_bp {
                if matches!(
                    token.token_type,
                    TokenType::Punct(Punct::Dot | Punct::ColonColon)
                ) {
                    if self.at_binder_dot() {
                        break;
                    }
                    left = self.member(left)?;
                    continue;
                }
                if self.applies(left) {
                    left = if token.token_type == TokenType::Delimiter(Delimiter::ParLeft) {
                        self.call(left, depth)?
                    } else {
                        self.index(left, depth)?
                    };
                    continue;
                }
            }
            // The body extends as far as it can, whatever precedes the parameter.
            if token.token_type == TokenType::Punct(Punct::FatArrow) {
                left = self.closure(left, depth)?;
                continue;
            }
            if TRAILING_IF >= min_bp && self.at_trailing_if() {
                left = self.trailing_conditional(left, depth)?;
                continue;
            }
            if self.bind_arrow_ends == Some(self.frames.len()) && self.at_bind_arrow() {
                break;
            }
            match infix(token.token_type) {
                Some(Infix::Arrow(calls)) if ARROW >= min_bp => {
                    left = self.arrow(None, left, calls, depth)?;
                }
                Some(Infix::Compound(op, bp)) if bp >= min_bp => {
                    left = self.compound(left, op, bp, depth)?;
                }
                Some(Infix::Where) if WHERE >= min_bp => {
                    left = self.constrained(left, depth)?;
                }
                Some(Infix::Is) if RELATIONAL >= min_bp => {
                    self.take();
                    let class = self.expression(RELATIONAL + 1, depth + 1)?;
                    left = self.alloc(
                        ExprKind::Is {
                            ty: left,
                            keyword: token.span,
                            class,
                        },
                        cover(self.span(left), self.span(class)),
                    )?;
                }
                Some(Infix::Binary(op, bp, right)) if bp >= min_bp => {
                    self.take();
                    let rhs = self.expression(if right { bp } else { bp + 1 }, depth + 1)?;
                    left = self.alloc(
                        ExprKind::Binary {
                            op,
                            op_span: token.span,
                            left,
                            right: rhs,
                        },
                        cover(self.span(left), self.span(rhs)),
                    )?;
                }
                Some(Infix::Compare(_, bp)) if bp >= min_bp => {
                    left = self.comparison(left, bp, depth)?;
                }
                _ => break,
            }
        }
        Some(left)
    }
    /// Parses the rest of `parameter -> result`.
    fn arrow(
        &mut self,
        unsafety: Option<Span>,
        parameter: ExprId,
        calls: Calls,
        depth: usize,
    ) -> Option<ExprId> {
        let arrow = self.take().span;
        self.check_named_value(parameter);
        let result = self.expression(ARROW, depth + 1)?;
        let start = unsafety.unwrap_or(self.span(parameter));
        self.alloc(
            ExprKind::Arrow {
                unsafety,
                calls,
                parameter,
                arrow,
                result,
            },
            cover(start, self.span(result)),
        )
    }
    /// Parses `unsafe { ... }`, or a function type such as `unsafe A -> B`.
    fn unsafe_expression(&mut self, depth: usize) -> Option<ExprId> {
        let keyword = self.take().span;
        match self.current().token_type {
            TokenType::Delimiter(Delimiter::CurlyLeft) => {
                return self.block(Some(keyword), None, depth);
            }
            TokenType::Punct(Punct::At) => return self.action_block(Some(keyword), depth),
            _ => {}
        }
        let parameter = self.expression(ARROW + 1, depth + 1)?;
        if let Some(Infix::Arrow(calls)) = infix(self.current().token_type) {
            return self.arrow(Some(keyword), parameter, calls, depth);
        }
        // What follows has its own problem if it isn't an expression.
        if !matches!(self.kind(parameter), ExprKind::Error) {
            self.diagnose(DiagnosticKind::MisplacedUnsafe, keyword);
        }
        Some(parameter)
    }
    fn retain_comments(&mut self) {
        for token in &self.tokens {
            if let TokenType::Comment(kind) = token.token_type {
                self.builder
                    .add_comment(AstComment {
                        text: token.lexeme,
                        kind,
                        span: token.span,
                    })
                    .expect("comments are in source order");
            }
        }
    }
    fn finish(mut self) -> ParsedExpression<'src> {
        let root = if let Some(root) = self.expression(0, 1) {
            self.report_misplaced();
            let next = self.current();
            if next.token_type != TokenType::Eof {
                let last = self.tokens[self.cursor..]
                    .iter()
                    .rev()
                    .find(|t| !matches!(t.token_type, TokenType::Comment(_) | TokenType::Eof))
                    .expect("trailing token")
                    .span;
                self.diagnose(DiagnosticKind::TrailingInput, cover(next.span, last));
                self.cursor = self.tokens.len() - 1;
            }
            root
        } else {
            self.builder = AstBuilder::new(self.source);
            self.builder
                .alloc(
                    ExprKind::Error,
                    self.aborted.expect("only a limit stops the parser"),
                )
                .expect("the root is valid")
        };
        self.retain_comments();
        ParsedExpression {
            ast: self.builder.finish(),
            root,
            tokens: self.tokens,
            diagnostics: self.diagnostics.finish(),
        }
    }
}

fn parser<'src>(
    source: &'src str,
    tokens: Vec<Token<'src>>,
    options: ParseOptions,
) -> Parser<'src> {
    let mut diagnostics = Diagnostics::new(options.max_diagnostics.get());
    for token in &tokens {
        if let Some(diagnostic) = lexical(*token) {
            diagnostics.push(diagnostic);
        }
    }
    Parser {
        source,
        conditionals: Conditionals::new(&tokens),
        tokens,
        cursor: 0,
        builder: AstBuilder::new(source),
        diagnostics,
        options,
        frames: Vec::new(),
        aborted: None,
        nodes: 0,
        file_mode: false,
        bind_arrow_ends: None,
        binder_dot_ends: None,
        misplaced: BTreeMap::new(),
    }
}

pub(crate) fn parse<'src>(
    source: &'src str,
    tokens: Vec<Token<'src>>,
    options: ParseOptions,
) -> ParsedExpression<'src> {
    parser(source, tokens, options).finish()
}

pub(crate) fn parse_file<'src>(
    source: &'src str,
    tokens: Vec<Token<'src>>,
    options: ParseOptions,
) -> ParsedFile<'src> {
    parser(source, tokens, options).finish_file()
}
