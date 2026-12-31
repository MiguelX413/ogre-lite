use crate::scopes::{Mark, Scopes};
use crate::{Builtin, Definition, Diagnostic, DiagnosticKind, LocalKind, Resolution, is_integer};
use ast::{Ast, Binding, CompoundOp, Declaration, ExprId, ExprKind, StmtId, StmtKind};
use parser::{ParsedExample, ParsedFile};
use std::collections::HashMap;
use syntax::{Lint, LintLevels, Severity, Span};

/// Runs a recursive step, moving to a new stack when little is left. Operators of the
/// same precedence nest without counting toward the parser's depth limit.
fn grow<T>(step: impl FnOnce() -> T) -> T {
    stacker::maybe_grow(64 * 1024, 1024 * 1024, step)
}

pub(crate) struct Resolver<'file, 'src> {
    ast: &'file Ast<'src>,
    declarations_in_file: &'file [Declaration],
    root: Option<ExprId>,
    enclosing: Option<&'file ParsedFile<'src>>,
    declarations: HashMap<&'src str, usize>,
    prelude: Option<&'static ParsedFile<'static>>,
    scopes: Scopes<'src>,
    definitions: HashMap<ExprId, Definition>,
    locals: HashMap<ExprId, LocalKind>,
    diagnostics: Vec<Diagnostic>,
    lints: LintLevels,
}

impl<'file, 'src> Resolver<'file, 'src> {
    pub(crate) fn new(
        file: &'file ParsedFile<'src>,
        prelude: Option<&'static ParsedFile<'static>>,
        lints: LintLevels,
    ) -> Self {
        Self {
            ast: file.ast(),
            declarations_in_file: file.declarations(),
            root: None,
            enclosing: None,
            declarations: HashMap::new(),
            prelude,
            scopes: Scopes::default(),
            definitions: HashMap::new(),
            locals: HashMap::new(),
            diagnostics: Vec::new(),
            lints,
        }
    }
    pub(crate) fn example(
        example: &'file ParsedExample<'src>,
        enclosing: &'file ParsedFile<'src>,
        lints: LintLevels,
    ) -> Self {
        let mut resolver = Self::new(enclosing, Some(crate::prelude()), lints);
        resolver.ast = example.ast();
        resolver.declarations_in_file = example.declarations();
        resolver.root = example.root();
        resolver.enclosing = Some(enclosing);
        resolver
    }
    pub(crate) fn finish(mut self) -> Resolution {
        let declarations = self.declarations_in_file;
        for (index, declaration) in declarations.iter().enumerate() {
            if let Declaration::Const(binding)
            | Declaration::Type(binding)
            | Declaration::Class(binding) = declaration
            {
                self.declare(index, binding);
            }
        }
        for declaration in declarations {
            let mark = self.scopes.mark();
            match declaration {
                Declaration::Const(binding)
                | Declaration::Type(binding)
                | Declaration::Class(binding) => self.binding(binding),
                // The head of an instance uses names, while the others introduce one.
                Declaration::Instance(binding) => {
                    self.leading_quantifiers(binding.pattern);
                    self.binding(binding);
                }
                Declaration::Inherited(inherited) => self.leading_quantifiers(inherited.head),
            }
            self.leave(mark);
        }
        if let Some(root) = self.root {
            self.expression(root);
        }
        self.diagnostics
            .sort_by_key(|diagnostic| diagnostic.span.byte_start);
        Resolution {
            definitions: self.definitions,
            locals: self.locals,
            diagnostics: self.diagnostics,
        }
    }

    fn kind(&self, id: ExprId) -> &'file ExprKind<'src> {
        &self.ast.get(id).expect("expression in this file").kind
    }
    fn span(&self, id: ExprId) -> Span {
        self.ast.get(id).expect("expression in this file").span
    }
    fn report(&mut self, kind: DiagnosticKind, name: ExprId, earlier: Option<Span>) {
        self.diagnostics.push(Diagnostic {
            severity: Severity::Error,
            kind,
            span: self.span(name),
            earlier,
        });
    }

    fn declare(&mut self, index: usize, binding: &Binding) {
        let ExprKind::Name(name) = self.kind(binding.pattern) else {
            return;
        };
        if is_integer(name.text) {
            self.report(DiagnosticKind::ReservedInteger, binding.pattern, None);
        } else if let Some(first) = self.declarations.get(name.text) {
            let earlier = match &self.declarations_in_file[*first] {
                Declaration::Const(first)
                | Declaration::Type(first)
                | Declaration::Class(first) => Some(self.span(first.pattern)),
                // These have no name.
                Declaration::Instance(_) | Declaration::Inherited(_) => None,
            };
            self.report(DiagnosticKind::AlreadyDeclared, binding.pattern, earlier);
        } else {
            self.declarations.insert(name.text, index);
        }
    }
    /// Resolves the type and the value of a binding, but not what it introduces.
    fn binding(&mut self, binding: &Binding) {
        let mark = self.scopes.mark();
        if let Some(annotation) = &binding.annotation {
            self.leading_quantifiers(annotation.ty);
        }
        self.expression(binding.initializer);
        self.leave(mark);
    }
    /// Resolves the type of a binding or the head of an instance. The names in a leading `∀T.`
    /// stay in scope, since the value can use them too.
    fn leading_quantifiers(&mut self, mut ty: ExprId) {
        while let ExprKind::ForAll { binder, body, .. } = self.kind(ty) {
            self.quantified(*binder);
            ty = *body;
        }
        self.expression(ty);
    }
    fn statement(&mut self, id: StmtId) {
        match &self.ast.statement(id).expect("statement in this file").kind {
            StmtKind::Let(binding) | StmtKind::Bind(binding) => {
                self.binding(binding);
                let start = self.scopes.mark();
                self.pattern(binding.pattern, start, LocalKind::Variable);
            }
            StmtKind::Type(binding) => {
                self.binding(binding);
                self.introduce(binding.pattern, LocalKind::Type);
            }
            StmtKind::Return {
                value: Some(expression),
                ..
            }
            | StmtKind::Claim {
                condition: expression,
                ..
            }
            | StmtKind::Expression { expression, .. } => self.expression(*expression),
            StmtKind::Return { value: None, .. } | StmtKind::Empty { .. } | StmtKind::Error => {}
        }
    }

    fn leave(&mut self, mark: Mark) {
        for name in self.scopes.leave(mark) {
            self.lint(Lint::UnusedName, name);
        }
    }
    fn lint(&mut self, lint: Lint, at: ExprId) {
        if let Some(severity) = self.lints.level(lint).severity() {
            self.diagnostics.push(Diagnostic {
                severity,
                kind: DiagnosticKind::Lint(lint),
                span: self.span(at),
                earlier: None,
            });
        }
    }
    /// Reports a statement in a plain block that only computes a value. In `@{ }` it runs
    /// an action.
    fn discarded_value(&mut self, statement: StmtId) {
        let statement = self
            .ast
            .statement(statement)
            .expect("statement in this file");
        if let StmtKind::Expression { expression, .. } = &statement.kind {
            let value = self.ast.get(*expression).expect("expression in this file");
            if !matches!(value.kind, ExprKind::Error) {
                self.lint(Lint::DiscardedValue, *expression);
            }
        }
    }
    /// Adds a local name.
    fn introduce(&mut self, name: ExprId, kind: LocalKind) {
        let ExprKind::Name(text) = self.kind(name) else {
            return;
        };
        if is_integer(text.text) {
            self.report(DiagnosticKind::ReservedInteger, name, None);
        } else {
            let is_in_pattern = matches!(kind, LocalKind::Parameter | LocalKind::Variable);
            let report_unused = is_in_pattern && !text.text.starts_with('_');
            self.locals.insert(name, kind);
            self.scopes.add(text.text, name, report_unused);
        }
    }
    /// Adds the names in a pattern that began at the mark.
    fn pattern(&mut self, id: ExprId, start: Mark, kind: LocalKind) {
        grow(|| match self.kind(id) {
            ExprKind::Name(name) => {
                if let Some(first) = self.scopes.find_since(start, name.text) {
                    let earlier = self.span(first);
                    self.report(DiagnosticKind::RepeatedInPattern, id, Some(earlier));
                } else {
                    self.introduce(id, kind);
                }
            }
            ExprKind::Group { expression, .. } => self.pattern(*expression, start, kind),
            ExprKind::Typed { expression, ty, .. } => {
                self.expression(*ty);
                self.pattern(*expression, start, kind);
            }
            ExprKind::Named { value, .. } => self.pattern(*value, start, kind),
            ExprKind::Tuple { elements, .. } => {
                for element in elements {
                    self.pattern(*element, start, kind);
                }
            }
            ExprKind::Call { callee, argument } => {
                self.expression(*callee);
                self.pattern(*argument, start, kind);
            }
            // Literals, and expressions that the parser has already reported.
            _ => self.expression(id),
        });
    }
    /// Resolves the binder of a `∀`, and leaves its names in scope.
    fn quantified(&mut self, binder: ExprId) {
        grow(|| match self.kind(binder) {
            ExprKind::Name(_) => self.introduce(binder, LocalKind::Quantified),
            ExprKind::Where {
                base, condition, ..
            } => {
                self.quantified(*base);
                self.expression(*condition);
            }
            _ => self.named_values(binder, LocalKind::Quantified),
        });
    }
    /// Resolves a type, and leaves the values that it names in scope. These are the `n` in
    /// `(n: Nat)` and the names of a product's parts, which later parts, a `where`, and the
    /// result of a function type can use. The kind is that of a name for the whole value.
    fn named_values(&mut self, ty: ExprId, kind: LocalKind) {
        grow(|| match self.kind(ty) {
            ExprKind::Group { expression, .. } => {
                if let ExprKind::Typed { expression, ty, .. } = self.kind(*expression) {
                    self.expression(*ty);
                    self.introduce(*expression, kind);
                } else {
                    self.expression(*expression);
                }
            }
            ExprKind::Compound {
                op: CompoundOp::Product,
                parts,
                ..
            } => {
                for part in parts {
                    self.named_values(*part, LocalKind::Part);
                }
            }
            ExprKind::Where {
                base, condition, ..
            } => {
                self.named_values(*base, kind);
                self.expression(*condition);
            }
            _ => self.expression(ty),
        });
    }

    fn expression(&mut self, id: ExprId) {
        grow(|| {
            let mark = self.scopes.mark();
            match self.kind(id) {
                ExprKind::Name(name) => self.name(id, name.text),
                ExprKind::Closure {
                    parameter, body, ..
                } => {
                    self.pattern(*parameter, mark, LocalKind::Parameter);
                    self.expression(*body);
                }
                ExprKind::ForAll { binder, body, .. } => {
                    self.quantified(*binder);
                    self.expression(*body);
                }
                ExprKind::Arrow {
                    parameter, result, ..
                } => {
                    self.named_values(*parameter, LocalKind::Argument);
                    self.expression(*result);
                }
                ExprKind::Where { .. }
                | ExprKind::Compound {
                    op: CompoundOp::Product,
                    ..
                } => self.named_values(id, LocalKind::Part),
                ExprKind::Block {
                    marker,
                    statements,
                    tail,
                    ..
                } => {
                    for statement in statements {
                        if marker.is_none() {
                            self.discarded_value(*statement);
                        }
                        self.statement(*statement);
                    }
                    if let Some(tail) = tail {
                        self.expression(*tail);
                    }
                }
                kind => self.operands(kind),
            }
            self.leave(mark);
        });
    }
    fn name(&mut self, id: ExprId, text: &'src str) {
        let definition = self
            .scopes
            .find(text)
            .map(Definition::Local)
            .or_else(|| {
                let index = self.declarations.get(text)?;
                Some(Definition::Declaration(*index))
            })
            .or_else(|| Some(Definition::Enclosing(Self::in_file(self.enclosing?, text)?)))
            .or_else(|| Some(Definition::Prelude(Self::in_file(self.prelude?, text)?)))
            .or_else(|| Builtin::named(text).map(Definition::Builtin));
        if let Some(definition) = definition {
            self.definitions.insert(id, definition);
        } else {
            self.report(DiagnosticKind::UnknownName, id, None);
        }
    }
    fn in_file(prelude: &ParsedFile<'_>, text: &str) -> Option<usize> {
        prelude
            .declarations()
            .iter()
            .position(|declaration| match declaration {
                Declaration::Const(binding)
                | Declaration::Type(binding)
                | Declaration::Class(binding) => prelude.ast().get(binding.pattern).is_some_and(
                    |node| matches!(node.kind, ExprKind::Name(name) if name.text == text),
                ),
                Declaration::Instance(_) | Declaration::Inherited(_) => false,
            })
    }
    /// Resolves the parts of an expression that introduces no names.
    fn operands(&mut self, kind: &'file ExprKind<'src>) {
        match kind {
            ExprKind::Match {
                closures: items, ..
            }
            | ExprKind::Tuple {
                elements: items, ..
            }
            | ExprKind::Compound { parts: items, .. } => {
                for item in items {
                    self.expression(*item);
                }
            }
            // The name of a part belongs to its product.
            ExprKind::Typed { ty: operand, .. }
            | ExprKind::Named { value: operand, .. }
            | ExprKind::Group {
                expression: operand,
                ..
            }
            | ExprKind::Unary { operand, .. }
            | ExprKind::Member { base: operand, .. }
            | ExprKind::Associated { base: operand, .. } => self.expression(*operand),
            ExprKind::Is {
                ty: first,
                class: second,
                ..
            }
            | ExprKind::Binary {
                left: first,
                right: second,
                ..
            }
            | ExprKind::Call {
                callee: first,
                argument: second,
            }
            | ExprKind::Index {
                base: first,
                index: second,
                ..
            } => {
                self.expression(*first);
                self.expression(*second);
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.expression(*condition);
                self.expression(*then_branch);
                if let Some(branch) = else_branch {
                    self.expression(branch.expression);
                }
            }
            ExprKind::CompareChain { first, links } => {
                self.expression(*first);
                for link in links {
                    self.expression(link.next);
                }
            }
            ExprKind::Closure { .. }
            | ExprKind::ForAll { .. }
            | ExprKind::Arrow { .. }
            | ExprKind::Where { .. }
            | ExprKind::Block { .. }
            | ExprKind::Name(_)
            | ExprKind::Error
            | ExprKind::Unit { .. }
            | ExprKind::Discard
            | ExprKind::Universe { .. }
            | ExprKind::Operator { .. }
            | ExprKind::Literal { .. } => {}
        }
    }
}
