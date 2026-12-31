//! Lists the declarations of a file.

use crate::analysis::{declared, is_type, part_name};
use ast::{Ast, CompoundOp, Declaration, ExprId, ExprKind};
use checker::Checked;
use lsp_types::SymbolKind;
use parser::ParsedFile;
use syntax::Span;

pub(crate) struct Symbol {
    pub(crate) name: String,
    /// Its type.
    pub(crate) detail: Option<String>,
    pub(crate) kind: SymbolKind,
    pub(crate) span: Span,
    /// The part to select, within the span.
    pub(crate) name_span: Span,
    pub(crate) children: Vec<Symbol>,
}

pub(crate) fn outline(file: &ParsedFile<'_>, checked: &Checked) -> Vec<Symbol> {
    let declarations = file.declarations().iter();
    declarations
        .filter_map(|declaration| symbol(file, checked, declaration))
        .collect()
}

fn symbol(file: &ParsedFile<'_>, checked: &Checked, declaration: &Declaration) -> Option<Symbol> {
    let ast = file.ast();
    let (kind, at, children) = match declaration {
        Declaration::Const(binding) => {
            let ExprKind::Name(name) = ast.get(binding.pattern)?.kind else {
                return None;
            };
            let is_function = checked
                .name(binding.pattern)
                .is_some_and(|info| info.is_function);
            let kind = if is_type(name.kind) {
                SymbolKind::CLASS
            } else if is_function {
                SymbolKind::FUNCTION
            } else {
                SymbolKind::CONSTANT
            };
            (kind, binding.pattern, Vec::new())
        }
        Declaration::Type(binding) => {
            let (op, children) = parts(ast, checked, binding.initializer);
            let kind = if op == Some(CompoundOp::Coproduct) {
                SymbolKind::ENUM
            } else {
                SymbolKind::STRUCT
            };
            (kind, binding.pattern, children)
        }
        Declaration::Class(binding) => {
            let (_, mut children) = parts(ast, checked, binding.initializer);
            for child in &mut children {
                child.kind = SymbolKind::METHOD;
            }
            (SymbolKind::INTERFACE, binding.pattern, children)
        }
        Declaration::Instance(binding) => (SymbolKind::OBJECT, binding.pattern, Vec::new()),
        Declaration::Inherited(inherited) => (SymbolKind::OBJECT, inherited.head, Vec::new()),
    };
    let node = ast.get(at)?;
    if matches!(node.kind, ExprKind::Error) {
        return None;
    }
    let detail = declared(declaration)
        .and_then(|(_, name)| checked.name(name))
        .and_then(|info| info.ty.clone());
    Some(Symbol {
        name: text(ast, node.span),
        detail,
        kind,
        span: declaration.span(),
        name_span: node.span,
        children,
    })
}

/// The named parts of a type, after any arguments.
fn parts(ast: &Ast<'_>, checked: &Checked, mut ty: ExprId) -> (Option<CompoundOp>, Vec<Symbol>) {
    let single = loop {
        match ast.get(ty).map(|node| &node.kind) {
            Some(ExprKind::Closure { body, .. }) => ty = *body,
            Some(ExprKind::Where { base, .. }) => ty = *base,
            Some(ExprKind::Group { expression, .. }) if part_name(ast, ty).is_none() => {
                ty = *expression;
            }
            Some(ExprKind::Compound { op, parts, .. }) => {
                let kind = match op {
                    CompoundOp::Product => SymbolKind::FIELD,
                    CompoundOp::Coproduct => SymbolKind::ENUM_MEMBER,
                };
                let symbols = parts
                    .iter()
                    .filter_map(|at| part(ast, checked, *at, kind))
                    .collect();
                return (Some(*op), symbols);
            }
            _ => break ty,
        }
    };
    let symbols = part(ast, checked, single, SymbolKind::FIELD);
    (None, symbols.into_iter().collect())
}

fn part(ast: &Ast<'_>, checked: &Checked, at: ExprId, kind: SymbolKind) -> Option<Symbol> {
    let name = part_name(ast, at)?;
    let name_span = ast.get(name)?.span;
    Some(Symbol {
        name: text(ast, name_span),
        detail: checked.name(name).and_then(|info| info.ty.clone()),
        kind,
        span: ast.get(at)?.span,
        name_span,
        children: Vec::new(),
    })
}

/// Source text on one line.
fn text(ast: &Ast<'_>, span: Span) -> String {
    let text = &ast.source()[span.byte_start..span.byte_end];
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
