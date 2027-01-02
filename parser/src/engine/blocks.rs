use super::{
    Annotation, Binding, Declaration, Delimiter, DiagnosticKind, ExprId, ExprKind, Frame,
    Inherited, Keyword, Lint, POSTFIX, ParsedFile, Parser, Punct, Span, StmtId, StmtKind,
    TokenType, boundary, closing, cover, functions::Target, opening, opens_block, point,
    starts_file_item,
};

/// What directly contains a binding or return.
#[derive(Copy, Clone, Eq, PartialEq)]
enum Scope {
    File,
    /// `{ ... }`
    Plain,
    /// `@{ ... }`
    Action,
}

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
        if self.eat_punct(Punct::Eq).is_none() {
            self.eat_bind_arrow();
        }
        None
    }
    /// `<-` isn't a token, so that `a <-b` stays a comparison elsewhere.
    fn eat_bind_arrow(&mut self) -> Option<Span> {
        if !self.at_bind_arrow() {
            return None;
        }
        let first = self.take().span;
        Some(cover(first, self.take().span))
    }
    pub(super) fn at_bind_arrow(&mut self) -> bool {
        let first = self.current();
        let second = self.tokens.get(self.cursor + 1);
        first.token_type == TokenType::Punct(Punct::Lt)
            && second.is_some_and(|second| {
                second.token_type == TokenType::Punct(Punct::Minus)
                    && second.span.byte_start == first.span.byte_end
            })
    }
    /// Parses the type of a binding, which ends before `:=` or `<-`.
    /// `Err` means that a resource limit stopped parsing.
    fn binding_type(&mut self, depth: usize) -> Result<Option<Annotation>, ()> {
        let outer = self.bind_arrow_ends.replace(self.frames.len());
        let mut annotation = self.annotation(depth + 1)?;
        if annotation.is_none()
            && matches!(
                self.current().token_type,
                TokenType::ProperIdent { .. }
                    | TokenType::Universe
                    | TokenType::UniverseIdent { .. }
            )
        {
            let location = point(self.current_span());
            self.diagnose(DiagnosticKind::MissingColon, location);
            annotation = Some(Annotation {
                colon: None,
                ty: self.type_expression(depth + 1).ok_or(())?,
            });
        }
        self.bind_arrow_ends = outer;
        Ok(annotation)
    }
    /// Parses a binding or declaration and reports whether it uses `<-`.
    fn binding(&mut self, depth: usize, target: Target, scope: Scope) -> Option<(Binding, bool)> {
        let keyword = self.take().span;
        let pattern = self.target(target, depth + 1)?;
        self.binding_of(keyword, pattern, depth, target, scope)
    }
    /// Parses an instance, which can end after its head.
    fn instance(&mut self, depth: usize) -> Option<Declaration> {
        let keyword = self.take().span;
        let head = self.target(Target::Instance, depth + 1)?;
        if let Some(semicolon) = self.eat_punct(Punct::Semi) {
            return Some(Declaration::Inherited(Inherited {
                keyword,
                head,
                semicolon,
                span: cover(keyword, semicolon),
            }));
        }
        let (binding, _) = self.binding_of(keyword, head, depth, Target::Instance, Scope::File)?;
        Some(Declaration::Instance(binding))
    }
    /// Parses what comes after the name or pattern of a binding.
    fn binding_of(
        &mut self,
        keyword: Span,
        pattern: ExprId,
        depth: usize,
        target: Target,
        scope: Scope,
    ) -> Option<(Binding, bool)> {
        let annotation = self.binding_type(depth).ok()?;
        if target == Target::Instance
            && let Some(annotation) = annotation
        {
            // The head already gives the type.
            let span = annotation.colon.unwrap_or(self.span(annotation.ty));
            self.diagnose(DiagnosticKind::UnexpectedToken, span);
        }
        let arrow = if target == Target::Let {
            self.eat_bind_arrow()
        } else {
            None
        };
        if let Some(arrow) = arrow
            && scope != Scope::Action
        {
            self.diagnose(DiagnosticKind::BindOutsideAction, arrow);
        }
        let assignment = arrow.or_else(|| self.assignment());
        let initializer = self.expression(0, depth + 1)?;
        let semicolon = self.semicolon();
        let span = cover(keyword, semicolon.unwrap_or(self.span(initializer)));
        let binding = Binding {
            keyword,
            pattern,
            annotation,
            assignment,
            initializer,
            semicolon,
            span,
        };
        Some((binding, arrow.is_some()))
    }
    fn return_statement(&mut self, depth: usize, scope: Scope) -> Option<StmtId> {
        let keyword = self.take().span;
        if scope != Scope::Action {
            self.diagnose(DiagnosticKind::ReturnOutsideAction, keyword);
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
    /// Parses `claim condition;` or `trust condition;`.
    fn condition_statement(&mut self, depth: usize) -> Option<StmtId> {
        let token = self.take();
        let keyword = token.span;
        let condition = self.expression(0, depth + 1)?;
        let semicolon = self.semicolon();
        let end = semicolon.unwrap_or(self.span(condition));
        let kind = if token.token_type == TokenType::Keyword(Keyword::Trust) {
            StmtKind::Trust {
                keyword,
                condition,
                semicolon,
            }
        } else {
            StmtKind::Claim {
                keyword,
                condition,
                semicolon,
            }
        };
        self.alloc_statement(kind, cover(keyword, end))
    }
    pub(super) fn at_action_block(&mut self) -> bool {
        self.current().token_type == TokenType::Punct(Punct::At)
            && opens_block(&self.tokens[self.cursor + 1..])
    }
    pub(super) fn action_block(&mut self, unsafety: Option<Span>, depth: usize) -> Option<ExprId> {
        let is_block = self.at_action_block();
        let marker = self.take();
        if is_block {
            return self.block(unsafety, Some(marker.span), depth);
        }
        self.diagnose(DiagnosticKind::ExpectedBlock, marker.span);
        // Keep what follows, such as the call in `@print(text)`.
        if self.at_expression() && !self.at_trailing_if() {
            return self.expression(POSTFIX, depth + 1);
        }
        let span = self.recover_operand(marker);
        self.alloc(ExprKind::Error, span)
    }
    pub(super) fn block(
        &mut self,
        unsafety: Option<Span>,
        marker: Option<Span>,
        depth: usize,
    ) -> Option<ExprId> {
        let scope = if marker.is_some() {
            Scope::Action
        } else {
            Scope::Plain
        };
        let open = self.take().span;
        self.frames.push(Frame {
            close: Delimiter::CurlyRight,
            comma: false,
        });
        let mut statements = Vec::new();
        let mut tail = None;
        let mut has_closer = None;
        let mut returned = false;
        let mut unreachable: Option<Span> = None;
        loop {
            let token = self.current();
            if token.token_type == TokenType::Eof
                || closing(token.token_type).is_some()
                || starts_file_item(token.token_type)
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
            match self.block_item(depth, scope, token)? {
                BlockItem::Statement(statement) => statements.push(statement),
                BlockItem::Tail(expression) => tail = Some(expression),
            }
            if returned && token.token_type != TokenType::Punct(Punct::Semi) {
                let end = self.previous().map_or(token.span, |last| last.span);
                unreachable = Some(cover(unreachable.unwrap_or(token.span), end));
            }
            returned |= token.token_type == TokenType::Keyword(Keyword::Ret);
            if tail.is_some() {
                break;
            }
            if self.cursor == before {
                self.take();
            }
        }
        // A plain block reports its `ret` as an error instead.
        if scope == Scope::Action
            && let Some(span) = unreachable
        {
            self.lint(Lint::StatementAfterReturn, span);
        }
        let (close, end) = self.finish_close(Delimiter::CurlyRight, open);
        self.frames.pop();
        self.alloc(
            ExprKind::Block {
                unsafety,
                marker,
                statements,
                tail,
                open,
                close,
            },
            cover(unsafety.or(marker).unwrap_or(open), end),
        )
    }
    fn block_item(
        &mut self,
        depth: usize,
        scope: Scope,
        token: super::Token<'src>,
    ) -> Option<BlockItem> {
        let statement = match token.token_type {
            TokenType::Keyword(Keyword::Let) => self.let_statement(depth, scope)?,
            TokenType::Keyword(Keyword::Type) => self.type_statement(depth, scope)?,
            TokenType::Keyword(Keyword::Ret) => self.return_statement(depth + 1, scope)?,
            TokenType::Keyword(Keyword::Claim | Keyword::Trust) => {
                self.condition_statement(depth + 1)?
            }
            TokenType::Punct(Punct::Semi) => self.empty_statement()?,
            _ => return self.block_expression(depth),
        };
        Some(BlockItem::Statement(statement))
    }
    fn let_statement(&mut self, depth: usize, scope: Scope) -> Option<StmtId> {
        let (binding, runs_action) = self.binding(depth + 1, Target::Let, scope)?;
        let span = binding.span;
        let kind = if runs_action {
            StmtKind::Bind(binding)
        } else {
            StmtKind::Let(binding)
        };
        self.alloc_statement(kind, span)
    }
    fn type_statement(&mut self, depth: usize, scope: Scope) -> Option<StmtId> {
        let (binding, _) = self.binding(depth + 1, Target::Type, scope)?;
        let span = binding.span;
        self.alloc_statement(StmtKind::Type(binding), span)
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
                || starts_file_item(self.current().token_type))
        {
            return Some(BlockItem::Tail(expression));
        }
        if semi.is_none() && !self.ends_with_block(expression) {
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
            if !matches!(token.token_type, TokenType::Keyword(Keyword::Type))
                && !starts_file_item(token.token_type)
            {
                self.diagnose(DiagnosticKind::ExpectedDeclaration, token.span);
                self.skip_file_junk();
                continue;
            }
            if self.reserve(token.span).is_none() {
                break;
            }
            let Some(declaration) = self.declaration(token.token_type) else {
                break;
            };
            self.report_misplaced();
            self.builder
                .validate_declaration(&declaration)
                .expect("the declaration is valid");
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
    fn declaration(&mut self, keyword: TokenType) -> Option<Declaration> {
        let (target, declare): (_, fn(Binding) -> Declaration) = match keyword {
            TokenType::Keyword(Keyword::Instance) => return self.instance(1),
            TokenType::Keyword(Keyword::Class) => (Target::Class, Declaration::Class),
            TokenType::Keyword(Keyword::Type) => (Target::Type, Declaration::Type),
            _ => (Target::Const, Declaration::Const),
        };
        let (binding, _) = self.binding(1, target, Scope::File)?;
        if target == Target::Class {
            self.accept_defaults(binding.initializer);
        }
        Some(declare(binding))
    }
    fn skip_file_junk(&mut self) {
        let mut nested = Vec::new();
        loop {
            let token = self.current();
            if token.token_type == TokenType::Eof
                || nested.is_empty()
                    && (token.token_type == TokenType::Keyword(Keyword::Type)
                        || starts_file_item(token.token_type))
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
