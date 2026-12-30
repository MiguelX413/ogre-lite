use super::{
    DiagnosticKind, ExprId, ExprKind, NameKind, POSTFIX, Parser, Punct, Span, TokenType, cover,
    name, point,
};

/// What a binding or declaration introduces.
#[derive(Copy, Clone, Eq, PartialEq)]
pub(super) enum Target {
    Const,
    Let,
    Type,
}

impl Parser<'_> {
    /// Parses the rest of `parameter => body`.
    pub(super) fn closure(&mut self, parameter: ExprId, depth: usize) -> Option<ExprId> {
        let arrow = self.take().span;
        self.check_pattern(parameter);
        let body = self.expression(0, depth + 1)?;
        self.alloc(
            ExprKind::Closure {
                parameter,
                arrow,
                body,
            },
            cover(self.span(parameter), self.span(body)),
        )
    }
    /// Parses the name after `const` or `type`, or the pattern after `let`.
    pub(super) fn target(&mut self, target: Target, depth: usize) -> Option<ExprId> {
        let token = self.current();
        let expected = match target {
            Target::Const => DiagnosticKind::ExpectedName,
            Target::Let => DiagnosticKind::ExpectedPattern,
            Target::Type => DiagnosticKind::ExpectedTypeName,
        };
        if name(token).is_none()
            && !matches!(
                token.token_type,
                TokenType::Punct(Punct::Underscore)
                    | TokenType::Delimiter(super::Delimiter::ParLeft)
            )
        {
            self.diagnose(expected, point(token.span));
            return self.alloc(ExprKind::Error, point(token.span));
        }
        let id = self.expression(POSTFIX, depth)?;
        if target == Target::Let {
            self.check_pattern(id);
            return Some(id);
        }
        let span = self.span(id);
        let accepted = match self.kind(id) {
            ExprKind::Name(name) => {
                target == Target::Const || matches!(name.kind, NameKind::Proper { .. })
            }
            _ => false,
        };
        if !accepted {
            self.diagnose(expected, span);
            self.misplaced.remove(&span.byte_start);
        }
        Some(id)
    }
    /// Reports parts that can't be matched against, and accepts `_` and `: Type`.
    fn check_pattern(&mut self, pattern: ExprId) {
        let mut pending = vec![pattern];
        while let Some(id) = pending.pop() {
            let span = self.span(id);
            match self.kind(id) {
                ExprKind::Name(_) | ExprKind::Unit { .. } | ExprKind::Error => {}
                ExprKind::Discard => {
                    self.misplaced.remove(&span.byte_start);
                }
                ExprKind::Group { expression, .. } => pending.push(*expression),
                ExprKind::Tuple { elements, .. } => pending.extend(elements),
                ExprKind::Typed {
                    expression, colon, ..
                } => {
                    let colon = colon.byte_start;
                    pending.push(*expression);
                    self.misplaced.remove(&colon);
                }
                _ => self.diagnose(DiagnosticKind::ExpectedPattern, span),
            }
        }
    }
    /// Records syntax that is valid only if a pattern around it is found later.
    pub(super) fn only_in_pattern(&mut self, kind: DiagnosticKind, span: Span) {
        self.misplaced.insert(span.byte_start, (kind, span));
    }
    /// Reports the recorded syntax that no pattern has accepted.
    pub(super) fn report_misplaced(&mut self) {
        for (kind, span) in std::mem::take(&mut self.misplaced).into_values() {
            self.diagnose(kind, span);
        }
    }
}
