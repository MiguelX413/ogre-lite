//! Turns a parsed file into a layout.
//!
//! Tokens are always taken in source order, so that none can be lost or moved. The syntax
//! tree only decides the whitespace between them.

mod comments;
mod expressions;

use crate::layout::{Layout, Region};
use crate::verify::{significant, text};
use ast::{Ast, Binding, Declaration, ExprId, ExprKind, StmtId, StmtKind};
use parser::ParsedFile;
use syntax::{Delimiter, Punct, Token, TokenType};

/// Most blank lines kept in a row, between declarations and elsewhere.
const FILE_BLANKS: usize = 2;
const INNER_BLANKS: usize = 1;

struct Printer<'file, 'src> {
    ast: &'file Ast<'src>,
    tokens: Vec<Token<'src>>,
    /// The index of the next token or comment to print.
    next: usize,
    layout: Layout<'src>,
    max_blanks: usize,
}

pub(crate) fn print<'src>(file: &ParsedFile<'src>) -> Layout<'src> {
    let mut printer = Printer {
        ast: file.ast(),
        tokens: significant(file.tokens()),
        next: 0,
        layout: Layout::default(),
        max_blanks: FILE_BLANKS,
    };
    for (index, declaration) in file.declarations().iter().enumerate() {
        if index > 0 {
            printer.separate_lines();
        }
        printer.comments();
        printer.max_blanks = INNER_BLANKS;
        match declaration {
            Declaration::Const(binding)
            | Declaration::Type(binding)
            | Declaration::Class(binding) => printer.binding(binding, false),
            Declaration::Instance(binding) => printer.binding(binding, true),
            Declaration::Inherited(inherited) => {
                printer.token();
                printer.space();
                printer.expression(inherited.head);
                printer.token();
            }
        }
        printer.max_blanks = FILE_BLANKS;
    }
    if !file.declarations().is_empty() {
        printer.separate_lines();
    }
    printer.comments();
    printer.layout
}

impl<'src> Printer<'_, 'src> {
    fn kind(&self, id: ExprId) -> &ExprKind<'src> {
        &self.ast.get(id).expect("expression in this file").kind
    }
    /// Prints the next token, after any comments before it.
    fn token(&mut self) {
        self.comments();
        let token = self.tokens[self.next];
        self.layout.text(text(&token));
        self.next += 1;
    }
    fn space(&mut self) {
        self.layout.space();
    }
    fn line(&mut self) {
        self.trailing_comments();
        self.layout.line();
    }
    /// Starts a new line for the next declaration or statement.
    fn separate_lines(&mut self) {
        self.trailing_comments();
        let blanks = self.blanks_before_next();
        self.layout.hard_line(blanks);
    }
    /// Prints an expression after `:=`, `<-`, `=>`, `then` or `else`.
    fn body(&mut self, id: ExprId) {
        self.trailing_comments();
        self.layout.open(Region::Body(self.body_style(id)));
        self.expression(id);
        self.layout.close();
    }
    fn binding(&mut self, binding: &Binding, is_instance: bool) {
        self.token();
        self.space();
        self.expression(binding.pattern);
        if let Some(annotation) = binding.annotation {
            self.token();
            self.space();
            self.expression(annotation.ty);
        }
        self.space();
        // `<-` is two tokens.
        let is_arrow = self.next_code().token_type == TokenType::Punct(Punct::Lt);
        self.token();
        if is_arrow {
            self.token();
        }
        if is_instance {
            self.instance_body(binding.initializer);
        } else {
            self.body(binding.initializer);
        }
        self.token();
    }
    fn statement(&mut self, id: StmtId) {
        let ast = self.ast;
        match &ast.statement(id).expect("statement in this file").kind {
            StmtKind::Let(binding) | StmtKind::Bind(binding) | StmtKind::Type(binding) => {
                self.binding(binding, false);
            }
            StmtKind::Return { value, .. } => {
                self.token();
                if let Some(value) = *value {
                    self.space();
                    self.expression(value);
                }
                self.token();
            }
            StmtKind::Claim { condition, .. } | StmtKind::Trust { condition, .. } => {
                self.token();
                self.space();
                self.expression(*condition);
                self.token();
            }
            StmtKind::Expression {
                expression,
                semicolon,
            } => {
                self.expression(*expression);
                if semicolon.is_some() {
                    self.token();
                }
            }
            StmtKind::Empty { .. } => self.token(),
            StmtKind::Error => unreachable!("the file has no errors"),
        }
    }
    /// The next token that isn't a comment.
    fn next_code(&self) -> Token<'src> {
        *self.tokens[self.next..]
            .iter()
            .find(|token| !matches!(token.token_type, TokenType::Comment(_)))
            .expect("end of file token")
    }
    fn at_comment(&self) -> bool {
        matches!(self.tokens[self.next].token_type, TokenType::Comment(_))
    }
}

fn opens(token: &Token<'_>) -> bool {
    matches!(
        token.token_type,
        TokenType::Delimiter(Delimiter::ParLeft | Delimiter::SquareLeft | Delimiter::CurlyLeft)
    )
}
