use super::{
    CompoundOp, Delimiter, DiagnosticKind, ExprId, ExprKind, Keyword, NameKind, POSTFIX, Parser,
    Punct, Span, TokenType, cover, name, point,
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
                ExprKind::Name(_)
                | ExprKind::Literal { .. }
                | ExprKind::Unit { .. }
                | ExprKind::Error => {}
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
        self.quantified(depth, |parser| parser.expression(0, depth + 1))
    }
    /// Parses a `∀` with the given parser for what comes after the dot.
    pub(super) fn quantified(
        &mut self,
        depth: usize,
        body: impl FnOnce(&mut Self) -> Option<ExprId>,
    ) -> Option<ExprId> {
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
        let named = self.typed_name(binder).unwrap_or(binder);
        if !matches!(self.kind(named), ExprKind::Name(_)) {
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
        let body = body(self)?;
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
    /// Accepts the `: Type` of a named part, which has its own parentheses.
    pub(super) fn accept_part(&mut self, element: ExprId) {
        if let ExprKind::Typed {
            expression, colon, ..
        } = *self.kind(element)
            && matches!(
                self.kind(expression),
                ExprKind::Name(_) | ExprKind::Operator { .. }
            )
        {
            self.misplaced.remove(&colon.byte_start);
        }
    }
    /// Accepts the defaults of the parts of a class, whose value this is.
    pub(super) fn accept_defaults(&mut self, value: ExprId) {
        let mut pending = vec![value];
        while let Some(id) = pending.pop() {
            match self.kind(id) {
                ExprKind::Group { expression, .. } => pending.push(*expression),
                ExprKind::Closure { body, .. } => pending.push(*body),
                ExprKind::Compound {
                    op: CompoundOp::Product,
                    parts,
                    ..
                } => {
                    let parts = parts
                        .iter()
                        .filter(|part| self.typed_name(**part).is_some());
                    pending.extend(parts);
                }
                ExprKind::Typed {
                    default: Some(default),
                    ..
                } => {
                    let start = default.assignment.byte_start;
                    self.misplaced.remove(&start);
                }
                _ => {}
            }
        }
    }
    /// Reports an operator in `((+): Type)` where the parentheses name a single value.
    /// Only the parts of a product can be named by an operator.
    pub(super) fn check_named_value(&mut self, id: ExprId) {
        if let Some(name) = self.typed_name(id)
            && matches!(self.kind(name), ExprKind::Operator { .. })
        {
            self.diagnose(DiagnosticKind::ExpectedName, self.span(name));
        }
    }
    /// The name in `(name: Type)`.
    fn typed_name(&self, id: ExprId) -> Option<ExprId> {
        let ExprKind::Group { expression, .. } = *self.kind(id) else {
            return None;
        };
        match *self.kind(expression) {
            ExprKind::Typed { expression, .. } => Some(expression),
            _ => None,
        }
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
