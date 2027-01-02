use crate::{
    Ast, AstBuilder, Binding, BuildError, Declaration, ExprKind, IfForm, Stmt, StmtId, StmtKind,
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
    /// Adds a statement, after the expressions in it.
    /// # Errors
    /// Returns an error if a span, text or child isn't valid.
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
            StmtKind::Claim {
                keyword,
                condition,
                semicolon,
            }
            | StmtKind::Trust {
                keyword,
                condition,
                semicolon,
            } => {
                self.check_span(span, *keyword)?;
                self.check_expression(span, *condition)?;
                self.check_optional(span, *semicolon)?;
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

    /// Checks a declaration, which isn't part of the `Ast`.
    /// # Errors
    /// Returns an error if a span, text or child isn't valid.
    pub fn validate_declaration(&self, declaration: &Declaration) -> Result<(), BuildError> {
        match declaration {
            Declaration::Const(binding)
            | Declaration::Type(binding)
            | Declaration::Class(binding)
            | Declaration::Instance(binding) => self.validate_binding(binding),
            Declaration::Inherited(inherited) => {
                let span = inherited.span;
                self.check_span(span, span)?;
                self.check_span(span, inherited.keyword)?;
                self.check_expression(span, inherited.head)?;
                self.check_span(span, inherited.semicolon)
            }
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
    fn check_list(
        &self,
        parent: Span,
        items: &[crate::ExprId],
        commas: &[Span],
    ) -> Result<(), BuildError> {
        for item in items {
            self.check_expression(parent, *item)?;
        }
        for comma in commas {
            self.check_span(parent, *comma)?;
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
                self.check_list(span, elements, commas)?;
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
                unsafety,
                marker,
                statements,
                tail,
                open,
                close,
            } => {
                self.check_optional(span, *unsafety)?;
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
            ExprKind::Match {
                keyword,
                closures,
                commas,
                open,
                close,
            } => {
                self.check_span(span, *keyword)?;
                self.check_span(span, *open)?;
                self.check_optional(span, *close)?;
                self.check_list(span, closures, commas)?;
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
                default,
            } => {
                self.check_expression(span, *expression)?;
                self.check_span(span, *colon)?;
                self.check_expression(span, *ty)?;
                if let Some(default) = default {
                    self.check_span(span, default.assignment)?;
                    self.check_expression(span, default.value)?;
                }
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
                unsafety,
                parameter,
                arrow,
                result,
                ..
            } => {
                self.check_optional(span, *unsafety)?;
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
