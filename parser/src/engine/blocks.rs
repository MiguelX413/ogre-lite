use super::{
    Annotation, Binding, Declaration, Delimiter, DiagnosticKind, ExprId, ExprKind, Frame, Keyword,
    ParsedFile, Parser, Punct, Span, StmtId, StmtKind, TokenType, TypeAlias, boundary, closing,
    cover, functions, opening, point,
};

enum BlockItem {
    Statement(StmtId),
    Tail(ExprId),
}

impl<'src> Parser<'src> {
    pub(super) fn semicolon(&mut self) -> Option<Span> {
        let semi = self.eat_punct(Punct::Semi);
        if semi.is_none() {
            let location = point(self.current_span());
            self.diagnose(DiagnosticKind::MissingSemicolon, location);
        }
        semi
    }
    fn assignment(&mut self) -> Option<Span> {
        if let Some(span) = self.eat_punct(Punct::Assign) {
            return Some(span);
        }
        let location = self.current_span();
        self.diagnose(DiagnosticKind::MissingAssignment, point(location));
        self.eat_punct(Punct::Eq);
        None
    }
    pub(super) fn binding(&mut self, depth: usize, constant: bool) -> Option<Binding<'src>> {
        let keyword = self.take().span;
        let name = self.binding_name(false, !constant);
        let mut annotation = self.annotation(Punct::Colon, depth + 1).ok()?;
        if annotation.is_none()
            && matches!(self.current().token_type, TokenType::ProperIdent { .. })
        {
            let location = point(self.current_span());
            self.diagnose(DiagnosticKind::MissingColon, location);
            annotation = Some(Annotation {
                separator: None,
                ty: *self.parse_type(depth + 1)?,
            });
        }
        let assignment = self.assignment();
        let initializer = self.expression(0, depth + 1)?;
        if constant && annotation.is_none() && !self.complete_lambda(initializer) {
            self.diagnose(
                DiagnosticKind::MissingConstType,
                functions::binding_name_span(name),
            );
        }
        let semicolon = self.semicolon();
        let span = cover(keyword, semicolon.unwrap_or(self.span(initializer)));
        Some(Binding {
            keyword,
            name,
            annotation,
            assignment,
            initializer,
            semicolon,
            span,
        })
    }
    fn complete_lambda(&self, mut id: ExprId) -> bool {
        loop {
            match &self.builder.get(id).expect("allocated initializer").kind {
                ExprKind::Group { expression, .. } => id = *expression,
                ExprKind::Lambda {
                    parameters, result, ..
                } => return result.is_some() && parameters.iter().all(|p| p.annotation.is_some()),
                _ => return false,
            }
        }
    }
    pub(super) fn alias(&mut self, depth: usize) -> Option<TypeAlias<'src>> {
        let keyword = self.take().span;
        let name = self.binding_name(true, false);
        let assignment = self.assignment();
        let target = *self.parse_type(depth + 1)?;
        let semicolon = self.semicolon();
        let span = cover(keyword, semicolon.unwrap_or(target.span));
        Some(TypeAlias {
            keyword,
            name,
            assignment,
            target,
            semicolon,
            span,
        })
    }
    fn return_statement(&mut self, depth: usize) -> Option<StmtId> {
        let keyword = self.take().span;
        if self.lambda_depth == 0 {
            self.diagnose(DiagnosticKind::ReturnOutsideFunction, keyword);
        }
        let value = if boundary(self.current().token_type) {
            None
        } else {
            Some(self.expression(0, depth + 1)?)
        };
        let semicolon = self.semicolon();
        let end = semicolon
            .or_else(|| value.map(|id| self.span(id)))
            .unwrap_or(keyword);
        self.alloc_statement(
            StmtKind::Return {
                keyword,
                value,
                semicolon,
            },
            cover(keyword, end),
        )
    }
    pub(super) fn block(&mut self, depth: usize) -> Option<ExprId> {
        let open = self.take().span;
        self.frames.push(Frame {
            close: Delimiter::CurlyRight,
            comma: false,
        });
        let mut statements = Vec::new();
        let mut tail = None;
        let mut has_closer = None;
        loop {
            let token = self.current();
            if token.token_type == TokenType::Eof
                || closing(token.token_type).is_some()
                || token.token_type == TokenType::Keyword(Keyword::Const)
            {
                break;
            }
            if self.file_mode
                && token.token_type == TokenType::Keyword(Keyword::Type)
                && !*has_closer.get_or_insert_with(|| self.closer_ahead(Delimiter::CurlyRight))
            {
                break;
            }
            let before = self.cursor;
            match self.block_item(depth, token)? {
                BlockItem::Statement(statement) => statements.push(statement),
                BlockItem::Tail(expression) => {
                    tail = Some(expression);
                    break;
                }
            }
            if self.cursor == before {
                self.take();
            }
        }
        let (close, end) = self.finish_close(Delimiter::CurlyRight, open);
        self.frames.pop();
        self.alloc(
            ExprKind::Block {
                statements,
                tail,
                open,
                close,
            },
            cover(open, end),
        )
    }
    fn block_item(&mut self, depth: usize, token: super::Token<'src>) -> Option<BlockItem> {
        let statement = match token.token_type {
            TokenType::Keyword(Keyword::Let) => self.let_statement(depth)?,
            TokenType::Keyword(Keyword::Type) => self.alias_statement(depth)?,
            TokenType::Keyword(Keyword::Ret) => self.return_statement(depth + 1)?,
            TokenType::Punct(Punct::Semi) => self.empty_statement()?,
            _ => return self.block_expression(depth),
        };
        Some(BlockItem::Statement(statement))
    }
    fn let_statement(&mut self, depth: usize) -> Option<StmtId> {
        let binding = self.binding(depth + 1, false)?;
        let span = binding.span;
        self.alloc_statement(StmtKind::Let(binding), span)
    }
    fn alias_statement(&mut self, depth: usize) -> Option<StmtId> {
        let alias = self.alias(depth + 1)?;
        let span = alias.span;
        self.alloc_statement(StmtKind::Type(alias), span)
    }
    fn empty_statement(&mut self) -> Option<StmtId> {
        let semicolon = self.take().span;
        self.alloc_statement(StmtKind::Empty { semicolon }, semicolon)
    }
    fn block_expression(&mut self, depth: usize) -> Option<BlockItem> {
        let expression = self.expression(0, depth + 1)?;
        let semi = self.eat_punct(Punct::Semi);
        if semi.is_none()
            && (self.current().token_type == TokenType::Eof
                || closing(self.current().token_type).is_some()
                || self.current().token_type == TokenType::Keyword(Keyword::Const))
        {
            return Some(BlockItem::Tail(expression));
        }
        if semi.is_none()
            && !matches!(
                self.builder.get(expression).expect("expression").kind,
                ExprKind::Block { .. }
            )
        {
            let location = point(self.current_span());
            self.diagnose(DiagnosticKind::MissingSemicolon, location);
        }
        let statement = self.alloc_statement(
            StmtKind::Expression {
                expression,
                semicolon: semi,
            },
            cover(self.span(expression), semi.unwrap_or(self.span(expression))),
        )?;
        Some(BlockItem::Statement(statement))
    }
    pub(super) fn finish_file(mut self) -> ParsedFile<'src> {
        self.file_mode = true;
        let mut declarations = Vec::new();
        loop {
            let token = self.current();
            if token.token_type == TokenType::Eof {
                break;
            }
            let result = match token.token_type {
                TokenType::Keyword(Keyword::Const) => {
                    if self.reserve(token.span).is_none() {
                        break;
                    }
                    self.binding(1, true).map(Declaration::Const)
                }
                TokenType::Keyword(Keyword::Type) => {
                    if self.reserve(token.span).is_none() {
                        break;
                    }
                    self.alias(1).map(Declaration::Type)
                }
                _ => {
                    self.diagnose(DiagnosticKind::ExpectedDeclaration, token.span);
                    self.skip_file_junk();
                    continue;
                }
            };
            let Some(declaration) = result else {
                break;
            };
            self.builder
                .validate_declaration(&declaration)
                .expect("source-bounded file declaration");
            declarations.push(declaration);
        }
        self.retain_comments();
        ParsedFile {
            ast: self.builder.finish(),
            declarations,
            tokens: self.tokens,
            diagnostics: self.diagnostics.finish(),
        }
    }
    fn skip_file_junk(&mut self) {
        let mut nested = Vec::new();
        loop {
            let token = self.current();
            if token.token_type == TokenType::Eof
                || nested.is_empty()
                    && matches!(
                        token.token_type,
                        TokenType::Keyword(Keyword::Const | Keyword::Type)
                    )
            {
                break;
            }
            if let Some(close) = opening(token.token_type) {
                nested.push(close);
            }
            if closing(token.token_type).is_some() {
                nested.pop();
            }
            self.take();
        }
    }
}
