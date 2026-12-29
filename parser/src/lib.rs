//! Expression parsing with a partial arena AST and structured diagnostics.

mod diagnostics;
mod engine;
mod input;

use ast::{Ast, ExprId};
pub use diagnostics::{DetailKind, Diagnostic, DiagnosticDetail, DiagnosticKind, LimitKind};
pub use input::{TokenInputError, TokenInputErrorKind};
use std::num::NonZeroUsize;
use syntax::Token;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ParseOptions {
    pub max_depth: NonZeroUsize,
    pub max_nodes: NonZeroUsize,
    pub max_diagnostics: NonZeroUsize,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            max_depth: NonZeroUsize::new(256).expect("positive default"),
            max_nodes: NonZeroUsize::new(100_000).expect("positive default"),
            max_diagnostics: NonZeroUsize::new(100).expect("positive default"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedExpression<'src> {
    ast: Ast<'src>,
    root: ExprId,
    tokens: Vec<Token<'src>>,
    diagnostics: Vec<Diagnostic>,
}

impl<'src> ParsedExpression<'src> {
    #[must_use]
    pub fn source(&self) -> &'src str {
        self.ast.source()
    }
    #[must_use]
    pub fn ast(&self) -> &Ast<'src> {
        &self.ast
    }
    #[must_use]
    pub fn root(&self) -> ExprId {
        self.root
    }
    #[must_use]
    pub fn tokens(&self) -> &[Token<'src>] {
        &self.tokens
    }
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
    #[must_use]
    pub fn has_errors(&self) -> bool {
        !self.diagnostics.is_empty()
    }
}

#[must_use]
pub fn parse_expression(source: &str) -> ParsedExpression<'_> {
    parse_expression_with_options(source, ParseOptions::default())
}

/// Limits bound parser recursion, expression nodes, and reported diagnostics,
/// not the size of the retained source or token buffer.
#[must_use]
pub fn parse_expression_with_options(source: &str, options: ParseOptions) -> ParsedExpression<'_> {
    engine::parse(source, tokenizer::split_tokens(source).collect(), options)
}

/// Parses a complete, unfiltered token buffer for the given source.
/// Token classifications are trusted; structural consistency is checked.
/// # Errors
/// Returns an input error for inconsistent spans, text, offsets, gaps, or EOF.
pub fn parse_tokens<'src>(
    source: &'src str,
    tokens: Vec<Token<'src>>,
) -> Result<ParsedExpression<'src>, TokenInputError> {
    parse_tokens_with_options(source, tokens, ParseOptions::default())
}

/// Parses a token buffer with explicit resource limits.
/// # Errors
/// Returns an input error if the buffer is structurally inconsistent with source.
pub fn parse_tokens_with_options<'src>(
    source: &'src str,
    mut tokens: Vec<Token<'src>>,
    options: ParseOptions,
) -> Result<ParsedExpression<'src>, TokenInputError> {
    input::validate(source, &mut tokens)?;
    Ok(engine::parse(source, tokens, options))
}

#[cfg(test)]
mod tests;
