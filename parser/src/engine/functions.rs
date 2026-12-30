use super::{
    Delimiter, DiagnosticKind, ExprId, ExprKind, Keyword, NameKind, POSTFIX, Parser, Punct, Span,
    TokenType, cover, name, point,
};

/// What a binding or declaration introduces.
#[derive(Copy, Clone, Eq, PartialEq)]
pub(super) enum Target {
    Const,
    Let,
    Type,
    Class,
    Instance,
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
    /// Parses the name after `const`, `type`, or `class`, the head after `instance`, or
    /// the pattern after `let`.
    pub(super) fn target(&mut self, target: Target, depth: usize) -> Option<ExprId> {
        if target == Target::Instance {
            return self.instance_head(depth);
        }
        let token = self.current();
        let expected = match target {
            Target::Const => DiagnosticKind::ExpectedName,
            Target::Let => DiagnosticKind::ExpectedPattern,
            Target::Type | Target::Class => DiagnosticKind::ExpectedTypeName,
            Target::Instance => DiagnosticKind::ExpectedClassHead,
        };
        if name(token).is_none()
            && !matches!(
                token.token_type,
                TokenType::Punct(Punct::Underscore) | TokenType::Delimiter(Delimiter::ParLeft)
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
                ExprKind::Named { value, .. } => pending.push(*value),
                // `Type::name(pattern)` takes apart what the same call makes.
                ExprKind::Call { callee, argument }
                    if matches!(self.kind(*callee), ExprKind::Associated { .. }) =>
                {
                    pending.push(*argument);
                }
                _ => self.diagnose(DiagnosticKind::ExpectedPattern, span),
            }
        }
    }
    /// Parses `∀T. body` or `∀(n: Type). body`, with an optional `where` before the dot.
    pub(super) fn for_all(&mut self, depth: usize) -> Option<ExprId> {
        let keyword = self.take().span;
        let token = self.current();
        let mut binder = if name(token).is_some()
            || token.token_type == TokenType::Delimiter(Delimiter::ParLeft)
        {
            // Postfix syntax would take the dot as member access.
            self.primary(depth + 1)?
        } else {
            self.alloc(ExprKind::Error, point(token.span))?
        };
        if !matches!(self.kind(binder), ExprKind::Name(_)) && !self.accept_named(binder) {
            self.diagnose(DiagnosticKind::ExpectedName, self.span(binder));
        }
        let outer = self.binder_dot_ends.replace(self.frames.len());
        while self.current().token_type == TokenType::Keyword(Keyword::Where) {
            binder = self.constrained(binder, depth)?;
        }
        self.binder_dot_ends = outer;
        let dot = self.eat_punct(Punct::Dot);
        if dot.is_none() {
            let location = point(self.current_span());
            self.diagnose(DiagnosticKind::MissingDot, location);
        }
        let body = self.expression(0, depth + 1)?;
        self.alloc(
            ExprKind::ForAll {
                keyword,
                binder,
                dot,
                body,
            },
            cover(keyword, self.span(body)),
        )
    }
    /// Whether the current dot ends the condition of a `∀`. A dot that touches the next
    /// token reads a member instead.
    pub(super) fn at_binder_dot(&mut self) -> bool {
        let dot = self.current();
        dot.token_type == TokenType::Punct(Punct::Dot)
            && self.binder_dot_ends == Some(self.frames.len())
            && self.tokens[self.cursor + 1..]
                .iter()
                .find(|token| !matches!(token.token_type, TokenType::Comment(_)))
                .is_none_or(|next| next.span.byte_start > dot.span.byte_end)
    }
    /// Accepts the `: Type` in `(name: Type)`, and reports whether `id` has that form.
    pub(super) fn accept_named(&mut self, id: ExprId) -> bool {
        let named = self
            .typed_name(id)
            .is_some_and(|(name, _)| matches!(self.kind(name), ExprKind::Name(_)));
        if named {
            self.accept_part(id);
        }
        named
    }
    /// Accepts the `: Type` of a part, whose name can also be an operator.
    pub(super) fn accept_part(&mut self, id: ExprId) {
        if let Some((name, colon)) = self.typed_name(id)
            && matches!(
                self.kind(name),
                ExprKind::Name(_) | ExprKind::Operator { .. }
            )
        {
            self.misplaced.remove(&colon.byte_start);
        }
    }
    /// The name and colon in `(name: Type)`.
    fn typed_name(&self, id: ExprId) -> Option<(ExprId, Span)> {
        let ExprKind::Group { expression, .. } = *self.kind(id) else {
            return None;
        };
        let ExprKind::Typed {
            expression, colon, ..
        } = *self.kind(expression)
        else {
            return None;
        };
        Some((expression, colon))
    }
    /// Records syntax that is an error unless something around it accepts it later.
    pub(super) fn only_if_accepted(&mut self, kind: DiagnosticKind, span: Span) {
        self.misplaced.insert(span.byte_start, (kind, span));
    }
    /// Reports the recorded syntax that nothing has accepted.
    pub(super) fn report_misplaced(&mut self) {
        for (kind, span) in std::mem::take(&mut self.misplaced).into_values() {
            self.diagnose(kind, span);
        }
    }
}
