use super::{
    Delimiter, DiagnosticKind, ExprId, ExprKind, Frame, NameKind, POSTFIX, Parser, Punct, Span,
    TokenType, closing, cover, name, opening, point, starts_file_item,
};
use ast::{ClassEntry, ClassItem, Operator};

/// Entries are `name: Type;` in a class and `name := value;` in an instance.
#[derive(Copy, Clone, Eq, PartialEq)]
pub(super) enum ClassForm {
    Class,
    Instance,
}

impl Parser<'_> {
    pub(super) fn class_item(&mut self, form: ClassForm) -> Option<ClassItem> {
        let keyword = self.take().span;
        let head = self.class_head(form)?;
        let opening_token = self.current();
        if opening_token.token_type != TokenType::Delimiter(Delimiter::CurlyLeft) {
            self.diagnose(DiagnosticKind::ExpectedBlock, point(opening_token.span));
            return Some(ClassItem {
                keyword,
                head,
                open: None,
                entries: Vec::new(),
                close: None,
                span: cover(keyword, self.span(head)),
            });
        }
        let open = self.take().span;
        self.frames.push(Frame {
            close: Delimiter::CurlyRight,
            comma: false,
        });
        let mut entries = Vec::new();
        loop {
            let kind = self.current().token_type;
            if kind == TokenType::Eof || closing(kind).is_some() || starts_file_item(kind) {
                break;
            }
            if self.at_entry_name() {
                entries.push(self.class_entry(form)?);
            } else {
                let location = self.current().span;
                self.diagnose(DiagnosticKind::ExpectedName, location);
                self.skip_class_entry();
            }
        }
        let (close, end) = self.finish_close(Delimiter::CurlyRight, open);
        self.frames.pop();
        Some(ClassItem {
            keyword,
            head,
            open: Some(open),
            entries,
            close,
            span: cover(keyword, end),
        })
    }
    /// Parses `Name(T)` for a class, or `Name(Type)` for an instance.
    fn class_head(&mut self, form: ClassForm) -> Option<ExprId> {
        let token = self.current();
        if name(token).is_none() {
            self.diagnose(DiagnosticKind::ExpectedClassHead, point(token.span));
            return self.alloc(ExprKind::Error, point(token.span));
        }
        let head = self.expression(POSTFIX, 2)?;
        let mut callee = head;
        while let ExprKind::Call {
            callee: inner,
            argument,
        } = *self.kind(callee)
        {
            if form == ClassForm::Class && !self.is_class_parameter(argument) {
                self.diagnose(DiagnosticKind::ExpectedName, self.span(argument));
            }
            callee = inner;
        }
        let named = matches!(
            self.kind(callee),
            ExprKind::Name(name) if matches!(name.kind, NameKind::Proper { .. })
        );
        if callee == head || !named {
            self.diagnose(DiagnosticKind::ExpectedClassHead, self.span(head));
        }
        Some(head)
    }
    /// Whether an argument is `(T)` or `(T: Kind)`.
    fn is_class_parameter(&mut self, argument: ExprId) -> bool {
        let ExprKind::Group { expression, .. } = *self.kind(argument) else {
            return false;
        };
        matches!(self.kind(expression), ExprKind::Name(_)) || self.accept_named(argument)
    }
    fn at_entry_name(&mut self) -> bool {
        name(self.current()).is_some() || self.parenthesized_operator().is_some()
    }
    fn class_entry(&mut self, form: ClassForm) -> Option<ClassEntry> {
        let start = self.current().span;
        let name = self.primary(2)?;
        let (expected, other, missing) = match form {
            ClassForm::Class => (Punct::Colon, Punct::Assign, DiagnosticKind::MissingColon),
            ClassForm::Instance => (
                Punct::Assign,
                Punct::Colon,
                DiagnosticKind::MissingAssignment,
            ),
        };
        let separator = self.eat_punct(expected);
        if separator.is_none() {
            let location = point(self.current_span());
            self.diagnose(missing, location);
            self.eat_punct(other);
        }
        let value = if form == ClassForm::Class {
            self.type_expression(2)?
        } else {
            self.expression(0, 2)?
        };
        let mut semicolon = self.eat_punct(Punct::Semi);
        if semicolon.is_none() {
            let location = point(self.current().span);
            self.diagnose(DiagnosticKind::MissingSemicolon, location);
            if !self.at_entry_name() {
                semicolon = self.skip_class_entry();
            }
        }
        let end = semicolon.unwrap_or(self.span(value));
        Some(ClassEntry {
            name,
            separator,
            value,
            semicolon,
            span: cover(start, end),
        })
    }
    /// Skips to the end of the entry and takes its semicolon.
    fn skip_class_entry(&mut self) -> Option<Span> {
        let mut nested = Vec::new();
        loop {
            let kind = self.current().token_type;
            if kind == TokenType::Eof || starts_file_item(kind) {
                return None;
            }
            if nested.is_empty() {
                if kind == TokenType::Punct(Punct::Semi) {
                    return Some(self.take().span);
                }
                if closing(kind).is_some() {
                    return None;
                }
            }
            if let Some(close) = opening(kind) {
                nested.push(close);
            } else if closing(kind).is_some() {
                nested.pop();
            }
            self.take();
        }
    }
    /// Recognizes the operator in `(+)` without taking any tokens.
    pub(super) fn parenthesized_operator(&mut self) -> Option<Operator> {
        self.current();
        let mut kinds = self.tokens[self.cursor..]
            .iter()
            .map(|token| token.token_type)
            .filter(|kind| !matches!(kind, TokenType::Comment(_)));
        if kinds.next() != Some(TokenType::Delimiter(Delimiter::ParLeft)) {
            return None;
        }
        let operator = match super::infix(kinds.next()?)? {
            super::Infix::Binary(op, ..) => Operator::Binary(op),
            super::Infix::Compare(op, _) => Operator::Comparison(op),
            _ => return None,
        };
        (kinds.next() == Some(TokenType::Delimiter(Delimiter::ParRight))).then_some(operator)
    }
    /// Parses the `(+)` recognized by `parenthesized_operator`.
    pub(super) fn operator_function(&mut self, op: Operator) -> Option<ExprId> {
        let open = self.take().span;
        let op_span = self.take().span;
        let close = self.take().span;
        self.alloc(
            ExprKind::Operator {
                op,
                open,
                op_span,
                close,
            },
            cover(open, close),
        )
    }
}
