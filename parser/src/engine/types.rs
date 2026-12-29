use super::{
    Annotation, Delimiter, DiagnosticKind, Frame, Parser, Punct, Span, Token, TokenType, TypeExpr,
    TypeKind, boundary, cover, name, point,
};

struct TypeList<'src> {
    open: Span,
    parameters: Vec<TypeExpr<'src>>,
    commas: Vec<Span>,
    depth: usize,
}
enum TypeTask<'src> {
    Parse(usize),
    List(TypeList<'src>),
    Parameter(TypeList<'src>),
    Result {
        list: TypeList<'src>,
        close: Option<Span>,
        arrow: Span,
    },
}

impl<'src> Parser<'src> {
    // Explicit continuations keep deeply nested inline types off the call stack.
    pub(super) fn parse_type(&mut self, depth: usize) -> Option<Box<TypeExpr<'src>>> {
        let mut tasks = vec![TypeTask::Parse(depth)];
        let mut values = Vec::new();
        while let Some(task) = tasks.pop() {
            match task {
                TypeTask::Parse(depth) => {
                    self.enter(depth)?;
                    let token = self.current();
                    self.reserve(token.span)?;
                    if token.token_type == TokenType::Delimiter(Delimiter::ParLeft) {
                        self.take();
                        self.frames.push(Frame {
                            close: Delimiter::ParRight,
                            comma: true,
                        });
                        tasks.push(TypeTask::List(TypeList {
                            open: token.span,
                            parameters: Vec::new(),
                            commas: Vec::new(),
                            depth,
                        }));
                    } else {
                        values.push(self.type_leaf(token));
                    }
                }
                TypeTask::List(list) => {
                    let kind = self.current().token_type;
                    if boundary(kind) && kind != TokenType::Punct(Punct::Comma)
                        || matches!(
                            kind,
                            TokenType::Punct(Punct::Or | Punct::Assign | Punct::FatArrow)
                                | TokenType::Delimiter(Delimiter::CurlyLeft)
                        )
                    {
                        self.finish_type_list(list, &mut tasks, &mut values)?;
                    } else {
                        let depth = list.depth + 1;
                        tasks.push(TypeTask::Parameter(list));
                        tasks.push(TypeTask::Parse(depth));
                    }
                }
                TypeTask::Parameter(mut list) => {
                    list.parameters
                        .push(values.pop().expect("parsed type parameter"));
                    if let Some(comma) = self.eat_punct(Punct::Comma) {
                        list.commas.push(comma);
                        tasks.push(TypeTask::List(list));
                    } else if matches!(
                        self.current().token_type,
                        TokenType::Ident { .. }
                            | TokenType::ProperIdent { .. }
                            | TokenType::Delimiter(Delimiter::ParLeft)
                    ) {
                        let location = point(self.current_span());
                        self.diagnose(DiagnosticKind::MissingComma, location);
                        tasks.push(TypeTask::List(list));
                    } else {
                        self.finish_type_list(list, &mut tasks, &mut values)?;
                    }
                }
                TypeTask::Result { list, close, arrow } => {
                    let result = values.pop().expect("parsed result type");
                    let span = cover(list.open, result.span);
                    values.push(TypeExpr {
                        kind: TypeKind::Function {
                            parameters: list.parameters,
                            commas: list.commas,
                            open: list.open,
                            close,
                            arrow: Some(arrow),
                            result: Box::new(result),
                        },
                        span,
                    });
                }
            }
        }
        Some(Box::new(values.pop().expect("parsed root type")))
    }

    fn type_leaf(&mut self, token: Token<'src>) -> TypeExpr<'src> {
        if let Some(name) = name(token) {
            self.take();
            if !matches!(token.token_type, TokenType::ProperIdent { .. }) {
                self.diagnose(DiagnosticKind::ExpectedTypeName, token.span);
            }
            return TypeExpr {
                kind: TypeKind::Name(name),
                span: token.span,
            };
        }
        self.diagnose(DiagnosticKind::ExpectedType, point(token.span));
        let span = if !boundary(token.token_type)
            && !matches!(
                token.token_type,
                TokenType::Punct(Punct::Assign | Punct::Eq | Punct::FatArrow | Punct::Or)
                    | TokenType::Delimiter(Delimiter::CurlyLeft)
            ) {
            self.take().span
        } else {
            point(token.span)
        };
        TypeExpr {
            kind: TypeKind::Error,
            span,
        }
    }

    fn finish_type_list(
        &mut self,
        mut list: TypeList<'src>,
        tasks: &mut Vec<TypeTask<'src>>,
        values: &mut Vec<TypeExpr<'src>>,
    ) -> Option<()> {
        let (close, end) = self.finish_close(Delimiter::ParRight, list.open);
        self.frames.pop();
        if let Some(arrow) = self.eat_punct(Punct::RArrow) {
            let depth = list.depth + 1;
            tasks.push(TypeTask::Result { list, close, arrow });
            tasks.push(TypeTask::Parse(depth));
        } else {
            let kind = if list.parameters.len() > 1 || !list.commas.is_empty() {
                let location = point(self.current_span());
                self.diagnose(DiagnosticKind::MissingArrow, location);
                self.reserve(location)?;
                TypeKind::Function {
                    parameters: list.parameters,
                    commas: list.commas,
                    open: list.open,
                    close,
                    arrow: None,
                    result: Box::new(TypeExpr {
                        kind: TypeKind::Error,
                        span: Span::new(end.end, end.end, end.byte_end, end.byte_end),
                    }),
                }
            } else if let Some(ty) = list.parameters.pop() {
                TypeKind::Group {
                    ty: Box::new(ty),
                    open: list.open,
                    close,
                }
            } else {
                TypeKind::Unit {
                    open: list.open,
                    close,
                }
            };
            values.push(TypeExpr {
                kind,
                span: cover(list.open, end),
            });
        }
        Some(())
    }

    pub(super) fn eat_punct(&mut self, punct: Punct) -> Option<Span> {
        (self.current().token_type == TokenType::Punct(punct)).then(|| self.take().span)
    }
    pub(super) fn current_span(&mut self) -> Span {
        self.current().span
    }
    pub(super) fn annotation(
        &mut self,
        separator: Punct,
        depth: usize,
    ) -> Result<Option<Annotation<'src>>, ()> {
        if let Some(span) = self.eat_punct(separator) {
            Ok(Some(Annotation {
                separator: Some(span),
                ty: *self.parse_type(depth).ok_or(())?,
            }))
        } else {
            Ok(None)
        }
    }
}
