use super::{
    DiagnosticKind, ExprId, ExprKind, Parser, Punct, Span, TokenType, WHERE, boundary, cover, point,
};
use ast::{Annotation, CompoundOp};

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
    /// Parses the rest of `base where condition`.
    pub(super) fn constrained(&mut self, base: ExprId, depth: usize) -> Option<ExprId> {
        self.accept_named(base);
        let keyword = self.take().span;
        let condition = self.expression(WHERE + 1, depth + 1)?;
        self.alloc(
            ExprKind::Where {
                base,
                keyword,
                condition,
            },
            cover(self.span(base), self.span(condition)),
        )
    }
    /// Parses the rest of a product or coproduct, whose parts may be named.
    pub(super) fn compound(
        &mut self,
        first: ExprId,
        op: CompoundOp,
        power: u8,
        depth: usize,
    ) -> Option<ExprId> {
        let punct = match op {
            CompoundOp::Product => Punct::Product,
            CompoundOp::Coproduct => Punct::Coproduct,
        };
        self.accept_named(first);
        let mut parts = vec![first];
        let mut op_spans = Vec::new();
        let mut last = first;
        while let Some(op_span) = self.eat_punct(punct) {
            op_spans.push(op_span);
            last = self.expression(power + 1, depth + 1)?;
            self.accept_named(last);
            parts.push(last);
        }
        self.alloc(
            ExprKind::Compound {
                op,
                parts,
                op_spans,
            },
            cover(self.span(first), self.span(last)),
        )
    }
    pub(super) fn eat_punct(&mut self, punct: Punct) -> Option<Span> {
        (self.current().token_type == TokenType::Punct(punct)).then(|| self.take().span)
    }
    pub(super) fn current_span(&mut self) -> Span {
        self.current().span
    }
}
