use super::{DiagnosticKind, ExprId, ExprKind, Parser, Punct, Span, TokenType, boundary, point};
use ast::Annotation;

impl Parser<'_> {
    /// Types are ordinary expressions. Only a missing one is reported differently.
    pub(super) fn type_expression(&mut self, depth: usize) -> Option<ExprId> {
        let token = self.current();
        if !boundary(token.token_type)
            && !matches!(
                token.token_type,
                TokenType::Punct(Punct::Assign | Punct::Eq | Punct::FatArrow | Punct::Lt)
            )
        {
            return self.expression(0, depth);
        }
        let location = point(token.span);
        self.diagnose(DiagnosticKind::ExpectedType, location);
        self.alloc(ExprKind::Error, location)
    }
    /// `Err` means that a resource limit stopped parsing.
    pub(super) fn annotation(&mut self, depth: usize) -> Result<Option<Annotation>, ()> {
        let Some(colon) = self.eat_punct(Punct::Colon) else {
            return Ok(None);
        };
        Ok(Some(Annotation {
            colon: Some(colon),
            ty: self.type_expression(depth).ok_or(())?,
        }))
    }
    pub(super) fn eat_punct(&mut self, punct: Punct) -> Option<Span> {
        (self.current().token_type == TokenType::Punct(punct)).then(|| self.take().span)
    }
    pub(super) fn current_span(&mut self) -> Span {
        self.current().span
    }
}
