use crate::{
    Annotation, Ast, AstBuilder, Binding, BindingName, BuildError, Declaration, ExprKind, IfForm,
    Stmt, StmtId, StmtKind, TypeAlias, TypeExpr, TypeKind,
};
use syntax::Span;

impl<'src> Ast<'src> {
    #[must_use]
    pub fn statement(&self, id: StmtId) -> Option<&Stmt<'src>> {
        self.statements.get(id.0)
    }
    pub fn statements(&self) -> impl ExactSizeIterator<Item = (StmtId, &Stmt<'src>)> {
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
    pub fn alloc_statement(
        &mut self,
        kind: StmtKind<'src>,
        span: Span,
    ) -> Result<StmtId, BuildError> {
        self.check_span(span, span)?;
        match &kind {
            StmtKind::Let(binding) | StmtKind::Bind(binding) => {
                self.check_span(span, binding.span)?;
                self.validate_binding(binding)?;
            }
            StmtKind::Type(alias) => {
                self.check_span(span, alias.span)?;
                self.validate_alias(alias)?;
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
    pub fn validate_declaration(&self, declaration: &Declaration<'src>) -> Result<(), BuildError> {
        match declaration {
            Declaration::Const(b) => self.validate_binding(b),
            Declaration::Type(a) => self.validate_alias(a),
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
    fn check_name(&self, parent: Span, name: BindingName<'src>) -> Result<(), BuildError> {
        let span = match name {
            BindingName::Named { span, .. }
            | BindingName::Discard(span)
            | BindingName::Missing(span) => span,
        };
        self.check_span(parent, span)?;
        if let BindingName::Named { name, .. } = name
            && self.ast.source[span.byte_start..span.byte_end] != *name.text
        {
            return Err(BuildError::InvalidText);
        }
        Ok(())
    }
    fn check_annotation(
        &self,
        parent: Span,
        annotation: &Annotation<'src>,
    ) -> Result<(), BuildError> {
        self.check_optional(parent, annotation.separator)?;
        self.check_type(parent, &annotation.ty)
    }
    fn check_type(&self, parent: Span, ty: &TypeExpr<'src>) -> Result<(), BuildError> {
        let mut pending = vec![(parent, ty)];
        while let Some((parent, ty)) = pending.pop() {
            self.check_span(parent, ty.span)?;
            match &ty.kind {
                TypeKind::Error => {}
                TypeKind::Name(name) => {
                    if self.ast.source[ty.span.byte_start..ty.span.byte_end] != *name.text {
                        return Err(BuildError::InvalidText);
                    }
                }
                TypeKind::Apply {
                    name,
                    name_span,
                    arguments,
                    commas,
                    open,
                    close,
                } => {
                    self.check_span(ty.span, *name_span)?;
                    if self.ast.source[name_span.byte_start..name_span.byte_end] != *name.text {
                        return Err(BuildError::InvalidText);
                    }
                    self.check_span(ty.span, *open)?;
                    self.check_optional(ty.span, *close)?;
                    for comma in commas {
                        self.check_span(ty.span, *comma)?;
                    }
                    pending.extend(arguments.iter().map(|argument| (ty.span, argument)));
                }
                TypeKind::Unit { open, close } => {
                    self.check_span(ty.span, *open)?;
                    self.check_optional(ty.span, *close)?;
                }
                TypeKind::Group {
                    ty: inner,
                    open,
                    close,
                } => {
                    self.check_span(ty.span, *open)?;
                    self.check_optional(ty.span, *close)?;
                    pending.push((ty.span, inner));
                }
                TypeKind::Function {
                    parameters,
                    commas,
                    open,
                    close,
                    arrow,
                    result,
                } => {
                    self.check_span(ty.span, *open)?;
                    self.check_optional(ty.span, *close)?;
                    self.check_optional(ty.span, *arrow)?;
                    for comma in commas {
                        self.check_span(ty.span, *comma)?;
                    }
                    pending.push((ty.span, result));
                    pending.extend(parameters.iter().map(|p| (ty.span, p)));
                }
            }
        }
        Ok(())
    }
    fn validate_binding(&self, binding: &Binding<'src>) -> Result<(), BuildError> {
        self.check_span(binding.span, binding.span)?;
        self.check_name(binding.span, binding.name)?;
        self.check_span(binding.span, binding.keyword)?;
        self.check_optional(binding.span, binding.assignment)?;
        self.check_optional(binding.span, binding.semicolon)?;
        self.check_expression(binding.span, binding.initializer)?;
        if let Some(a) = &binding.annotation {
            self.check_annotation(binding.span, a)?;
        }
        Ok(())
    }
    fn validate_alias(&self, alias: &TypeAlias<'src>) -> Result<(), BuildError> {
        self.check_span(alias.span, alias.span)?;
        self.check_name(alias.span, alias.name)?;
        self.check_span(alias.span, alias.keyword)?;
        self.check_optional(alias.span, alias.assignment)?;
        self.check_optional(alias.span, alias.semicolon)?;
        self.check_type(alias.span, &alias.target)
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
            ExprKind::Lambda {
                parameters,
                commas,
                open,
                close,
                result,
                body,
            } => {
                self.check_span(span, *open)?;
                self.check_optional(span, *close)?;
                self.check_expression(span, *body)?;
                for comma in commas {
                    self.check_span(span, *comma)?;
                }
                for parameter in parameters {
                    self.check_span(span, parameter.span)?;
                    self.check_name(parameter.span, parameter.name)?;
                    if let Some(a) = &parameter.annotation {
                        self.check_annotation(parameter.span, a)?;
                    }
                }
                if let Some(a) = result {
                    self.check_annotation(span, a)?;
                }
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
            _ => {}
        }
        Ok(())
    }
}
