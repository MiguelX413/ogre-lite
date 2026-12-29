use super::{
    BindingName, Delimiter, DiagnosticKind, ExprId, ExprKind, NameKind, Parameter, Parser, Punct,
    Span, TokenType, boundary, cover, name, point,
};

impl<'src> Parser<'src> {
    pub(super) fn binding_name(&mut self, proper: bool, discard: bool) -> BindingName<'src> {
        let token = self.current();
        if let Some(name) = name(token) {
            self.take();
            if matches!(name.kind, NameKind::Proper { .. }) != proper {
                self.diagnose(
                    if proper {
                        DiagnosticKind::ExpectedTypeName
                    } else {
                        DiagnosticKind::ExpectedValueName
                    },
                    token.span,
                );
            }
            BindingName::Named {
                name,
                span: token.span,
            }
        } else if token.token_type == TokenType::Punct(Punct::Underscore) {
            self.take();
            if !discard {
                self.diagnose(
                    if proper {
                        DiagnosticKind::ExpectedTypeName
                    } else {
                        DiagnosticKind::ExpectedValueName
                    },
                    token.span,
                );
            }
            BindingName::Discard(token.span)
        } else {
            self.diagnose(
                if proper {
                    DiagnosticKind::ExpectedTypeName
                } else {
                    DiagnosticKind::ExpectedValueName
                },
                point(token.span),
            );
            BindingName::Missing(point(token.span))
        }
    }

    pub(super) fn lambda(&mut self, depth: usize) -> Option<ExprId> {
        let open = self.take().span;
        let (parameters, commas) = self.lambda_parameters(depth)?;
        let close = self.eat_punct(Punct::Or);
        if close.is_none() {
            let location = point(self.current_span());
            self.delimiter_diagnostic(DiagnosticKind::MissingBar, location, open);
        }
        let result = self
            .annotation(Punct::FatArrow, depth + 1)
            .ok()?
            .map(Box::new);
        self.lambda_depth += 1;
        let body = self.expression(0, depth + 1)?;
        self.lambda_depth -= 1;
        self.alloc(
            ExprKind::Lambda {
                parameters,
                commas,
                open,
                close,
                result,
                body,
            },
            cover(open, self.span(body)),
        )
    }
    fn lambda_parameters(&mut self, depth: usize) -> Option<(Vec<Parameter<'src>>, Vec<Span>)> {
        let mut parameters = Vec::new();
        let mut commas = Vec::new();
        loop {
            let token = self.current();
            if token.token_type == TokenType::Punct(Punct::Or)
                || boundary(token.token_type) && token.token_type != TokenType::Punct(Punct::Comma)
            {
                break;
            }
            if matches!(
                token.token_type,
                TokenType::Punct(Punct::FatArrow) | TokenType::Delimiter(Delimiter::CurlyLeft)
            ) {
                break;
            }
            if !matches!(
                token.token_type,
                TokenType::Ident { .. }
                    | TokenType::ProperIdent { .. }
                    | TokenType::Punct(Punct::Underscore | Punct::Comma | Punct::Colon)
            ) {
                break;
            }
            let start = token.span;
            let before = self.cursor;
            let name = self.binding_name(false, true);
            let annotation = self.annotation(Punct::Colon, depth + 1).ok()?;
            let end = annotation
                .as_ref()
                .map_or_else(|| binding_name_span(name), |a| a.ty.span);
            parameters.push(Parameter {
                name,
                annotation,
                span: cover(start, end),
            });
            if let Some(comma) = self.eat_punct(Punct::Comma) {
                commas.push(comma);
                continue;
            }
            if matches!(
                self.current().token_type,
                TokenType::Ident { .. }
                    | TokenType::ProperIdent { .. }
                    | TokenType::Punct(Punct::Underscore)
            ) {
                let location = point(self.current_span());
                self.diagnose(DiagnosticKind::MissingComma, location);
                continue;
            }
            if self.cursor == before {
                break;
            }
            break;
        }
        Some((parameters, commas))
    }
}

pub(super) fn binding_name_span(name: BindingName<'_>) -> Span {
    match name {
        BindingName::Named { span, .. }
        | BindingName::Discard(span)
        | BindingName::Missing(span) => span,
    }
}
