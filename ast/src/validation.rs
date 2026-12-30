use crate::{
    Ast, AstBuilder, Binding, BuildError, ClassItem, Declaration, ExprKind, IfForm, Stmt, StmtId,
    StmtKind,
};
use syntax::Span;

impl Ast<'_> {
    #[must_use]
    pub fn statement(&self, id: StmtId) -> Option<&Stmt> {
        self.statements.get(id.0)
    }
    pub fn statements(&self) -> impl ExactSizeIterator<Item = (StmtId, &Stmt)> {
        self.statements
            .iter()
            .enumerate()
            .map(|(i, stmt)| (StmtId(i), stmt))
    }
}

impl<'src> AstBuilder<'src> {
    /// Adds a statement whose expression children already exist.
    /// # Errors
    /// Rejects invalid spans, text, and child references.
    pub fn alloc_statement(&mut self, kind: StmtKind, span: Span) -> Result<StmtId, BuildError> {
        self.check_span(span, span)?;
        match &kind {
            StmtKind::Let(binding) | StmtKind::Bind(binding) | StmtKind::Type(binding) => {
                self.check_span(span, binding.span)?;
                self.validate_binding(binding)?;
            }
            StmtKind::Return {
                keyword,
                value,
                semicolon,
            } => {
                self.check_span(span, *keyword)?;
                self.check_optional(span, *semicolon)?;
                if let Some(id) = value {
                    self.check_expression(span, *id)?;
                }
            }
            StmtKind::Expression {
                expression,
                semicolon,
            } => {
                self.check_expression(span, *expression)?;
                self.check_optional(span, *semicolon)?;
            }
            StmtKind::Empty { semicolon } => self.check_span(span, *semicolon)?,
            StmtKind::Error => {}
        }
        let id = StmtId(self.ast.statements.len());
        self.ast.statements.push(Stmt { kind, span });
        Ok(id)
    }

    /// Validates an inline file declaration without allocating it.
    /// # Errors
    /// Rejects invalid source data and unallocated initializer references.
    pub fn validate_declaration(&self, declaration: &Declaration) -> Result<(), BuildError> {
        match declaration {
            Declaration::Const(binding) | Declaration::Type(binding) => {
                self.validate_binding(binding)
            }
            Declaration::Class(item) | Declaration::Instance(item) => self.validate_class(item),
        }
    }

    fn check_span(&self, parent: Span, span: Span) -> Result<(), BuildError> {
        if self.valid_span(span)
            && span.byte_start >= parent.byte_start
            && span.byte_end <= parent.byte_end
        {
            Ok(())
        } else {
            Err(BuildError::InvalidSpan)
        }
    }
    fn check_optional(&self, parent: Span, span: Option<Span>) -> Result<(), BuildError> {
        span.map_or(Ok(()), |s| self.check_span(parent, s))
    }
    fn check_expression(&self, parent: Span, id: crate::ExprId) -> Result<(), BuildError> {
        let node = self.get(id).ok_or(BuildError::InvalidChild)?;
        self.check_span(parent, node.span)
    }
    fn validate_class(&self, item: &ClassItem) -> Result<(), BuildError> {
        self.check_span(item.span, item.span)?;
        self.check_span(item.span, item.keyword)?;
        self.check_expression(item.span, item.head)?;
        self.check_optional(item.span, item.open)?;
        self.check_optional(item.span, item.close)?;
        for entry in &item.entries {
            self.check_span(item.span, entry.span)?;
            self.check_expression(entry.span, entry.name)?;
            self.check_optional(entry.span, entry.separator)?;
            self.check_expression(entry.span, entry.value)?;
            self.check_optional(entry.span, entry.semicolon)?;
        }
        Ok(())
    }
    fn validate_binding(&self, binding: &Binding) -> Result<(), BuildError> {
        self.check_span(binding.span, binding.span)?;
        self.check_expression(binding.span, binding.pattern)?;
        self.check_span(binding.span, binding.keyword)?;
        self.check_optional(binding.span, binding.assignment)?;
        self.check_optional(binding.span, binding.semicolon)?;
        self.check_expression(binding.span, binding.initializer)?;
        if let Some(a) = &binding.annotation {
            self.check_optional(binding.span, a.colon)?;
            self.check_expression(binding.span, a.ty)?;
        }
        Ok(())
    }
    pub(crate) fn validate_extended(
        &self,
        kind: &ExprKind<'src>,
        span: Span,
    ) -> Result<(), BuildError> {
        match kind {
            ExprKind::Call { callee, argument } => {
                self.check_expression(span, *callee)?;
                self.check_expression(span, *argument)?;
            }
            ExprKind::Tuple {
                elements,
                commas,
                open,
                close,
            } => {
                self.check_span(span, *open)?;
                self.check_optional(span, *close)?;
                for element in elements {
                    self.check_expression(span, *element)?;
                }
                for comma in commas {
                    self.check_span(span, *comma)?;
                }
            }
            ExprKind::Operator {
                open,
                op_span,
                close,
                ..
            } => {
                self.check_span(span, *open)?;
                self.check_span(span, *op_span)?;
                self.check_span(span, *close)?;
            }
            ExprKind::Unit { open, close } => {
                self.check_span(span, *open)?;
                self.check_optional(span, *close)?;
            }
            ExprKind::Block {
                marker,
                statements,
                tail,
                open,
                close,
            } => {
                self.check_optional(span, *marker)?;
                self.check_span(span, *open)?;
                self.check_optional(span, *close)?;
                for id in statements {
                    self.check_span(
                        span,
                        self.ast
                            .statement(*id)
                            .ok_or(BuildError::InvalidChild)?
                            .span,
                    )?;
                }
                if let Some(id) = tail {
                    self.check_expression(span, *id)?;
                }
            }
            ExprKind::Closure {
                parameter,
                arrow,
                body,
            } => {
                self.check_expression(span, *parameter)?;
                self.check_span(span, *arrow)?;
                self.check_expression(span, *body)?;
            }
            ExprKind::If {
                form,
                keyword,
                condition,
                then_branch,
                else_branch,
            } => {
                self.check_span(span, *keyword)?;
                if let IfForm::Leading { then } = form {
                    self.check_optional(span, *then)?;
                }
                self.check_expression(span, *condition)?;
                self.check_expression(span, *then_branch)?;
                if let Some(branch) = else_branch {
                    self.check_span(span, branch.keyword)?;
                    self.check_expression(span, branch.expression)?;
                }
            }
            _ => self.validate_type(kind, span)?,
        }
        Ok(())
    }
    fn validate_type(&self, kind: &ExprKind<'src>, span: Span) -> Result<(), BuildError> {
        match kind {
            ExprKind::Typed {
                expression,
                colon,
                ty,
            } => {
                self.check_expression(span, *expression)?;
                self.check_span(span, *colon)?;
                self.check_expression(span, *ty)?;
            }
            ExprKind::Named {
                name,
                assignment,
                value,
            } => {
                self.check_expression(span, *name)?;
                self.check_span(span, *assignment)?;
                self.check_expression(span, *value)?;
            }
            ExprKind::Compound {
                parts, op_spans, ..
            } => {
                for part in parts {
                    self.check_expression(span, *part)?;
                }
                for op_span in op_spans {
                    self.check_span(span, *op_span)?;
                }
            }
            ExprKind::Arrow {
                parameter,
                arrow,
                result,
            } => {
                self.check_expression(span, *parameter)?;
                self.check_span(span, *arrow)?;
                self.check_expression(span, *result)?;
            }
            ExprKind::ForAll {
                keyword,
                binder,
                dot,
                body,
            } => {
                self.check_span(span, *keyword)?;
                self.check_expression(span, *binder)?;
                self.check_optional(span, *dot)?;
                self.check_expression(span, *body)?;
            }
            ExprKind::Is { ty, keyword, class } => {
                self.check_expression(span, *ty)?;
                self.check_span(span, *keyword)?;
                self.check_expression(span, *class)?;
            }
            ExprKind::Where {
                base,
                keyword,
                condition,
            } => {
                self.check_expression(span, *base)?;
                self.check_span(span, *keyword)?;
                self.check_expression(span, *condition)?;
            }
            _ => {}
        }
        Ok(())
    }
}
