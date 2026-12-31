use super::{
    Delimiter, DiagnosticKind, ExprId, ExprKind, Frame, Keyword, Parser, Punct, Span, TokenType,
    boundary, closing, cover, opening, point,
};

impl Parser<'_> {
    /// Parses `match { pattern => body, ... }`.
    pub(super) fn match_function(&mut self, depth: usize) -> Option<ExprId> {
        let keyword = self.take();
        let next = self.current();
        if next.token_type != TokenType::Delimiter(Delimiter::CurlyLeft) {
            self.diagnose(DiagnosticKind::ExpectedMatchBody, point(next.span));
            let Some(body) = self.match_body_ahead() else {
                let span = self.recover_operand(keyword);
                return self.alloc(ExprKind::Error, span);
            };
            self.cursor = body;
        }
        let open = self.take().span;
        self.frames.push(Frame {
            close: Delimiter::CurlyRight,
            comma: true,
        });
        let mut closures = Vec::new();
        let mut commas = Vec::new();
        loop {
            let kind = self.current().token_type;
            if boundary(kind) && !matches!(kind, TokenType::Punct(Punct::Comma | Punct::Semi)) {
                break;
            }
            let closure = self.expression(0, depth + 1)?;
            if !matches!(
                self.kind(closure),
                ExprKind::Closure { .. } | ExprKind::Error
            ) {
                self.diagnose(DiagnosticKind::ExpectedClosure, self.span(closure));
            }
            closures.push(closure);
            if !self.match_separator(&mut commas) {
                break;
            }
        }
        let (close, end) = self.finish_close(Delimiter::CurlyRight, open);
        self.frames.pop();
        self.alloc(
            ExprKind::Match {
                keyword: keyword.span,
                closures,
                commas,
                open,
                close,
            },
            cover(keyword.span, end),
        )
    }
    /// Takes the comma after a closure, and reports whether another closure may follow.
    fn match_separator(&mut self, commas: &mut Vec<Span>) -> bool {
        if let Some(comma) = self.eat_punct(Punct::Comma) {
            commas.push(comma);
            return true;
        }
        let next = self.current();
        if next.token_type == TokenType::Punct(Punct::Semi) {
            self.diagnose(DiagnosticKind::MissingComma, next.span);
            self.take();
            return true;
        }
        if boundary(next.token_type) {
            return false;
        }
        if self.at_expression() {
            self.diagnose(DiagnosticKind::MissingComma, point(next.span));
            return true;
        }
        self.diagnose(DiagnosticKind::UnexpectedToken, next.span);
        self.synchronize(Some(Delimiter::CurlyRight), true);
        self.eat_punct(Punct::Comma).is_some_and(|comma| {
            commas.push(comma);
            true
        })
    }
    /// Finds the brace in `match value { ... }`, by token index.
    fn match_body_ahead(&self) -> Option<usize> {
        let mut nested = 0_usize;
        for (index, token) in self.tokens.iter().enumerate().skip(self.cursor) {
            let kind = token.token_type;
            if nested == 0 && kind == TokenType::Delimiter(Delimiter::CurlyLeft) {
                return Some(index);
            }
            // Stopping at the next `match` keeps repeated searches short.
            if kind == TokenType::Keyword(Keyword::Match)
                || nested == 0 && (boundary(kind) || self.conditionals.is_paired(index))
            {
                return None;
            }
            if opening(kind).is_some() {
                nested += 1;
            } else if closing(kind).is_some() {
                nested -= 1;
            }
        }
        None
    }
}
