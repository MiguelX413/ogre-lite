use super::{
    Delimiter, DiagnosticKind, ExprId, ExprKind, NameKind, POSTFIX, Parser, TokenType, cover, name,
    point,
};
use ast::Operator;

impl Parser<'_> {
    /// Parses the `Class(Type)` that an instance defines.
    pub(super) fn instance_head(&mut self, depth: usize) -> Option<ExprId> {
        let token = self.current();
        if name(token).is_none() {
            self.diagnose(DiagnosticKind::ExpectedClassHead, point(token.span));
            return self.alloc(ExprKind::Error, point(token.span));
        }
        let head = self.expression(POSTFIX, depth)?;
        let mut callee = head;
        while let ExprKind::Call { callee: inner, .. } = *self.kind(callee) {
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
    /// Accepts a single operation, as in `T => (show: T -> Text)`. Several operations
    /// form a product, which accepts its own names.
    pub(super) fn accept_single_operation(&mut self, class: ExprId) {
        let mut body = class;
        while let ExprKind::Closure { body: inner, .. } = *self.kind(body) {
            body = inner;
        }
        self.accept_part(body);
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
