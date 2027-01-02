//! Parses documentation examples as declarations or a single expression.

use crate::{
    Diagnostic, ParseOptions, ParsedExpression, ParsedFile, parse_expression_with_options,
    parse_file_with_options,
};
use ast::{Ast, Declaration, ExprId};
use syntax::{Keyword, Token, TokenType};

/// A documentation example is a file when its first token starts a declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ParsedExample<'src> {
    File(ParsedFile<'src>),
    Expression(ParsedExpression<'src>),
}

impl<'src> ParsedExample<'src> {
    #[must_use]
    pub fn ast(&self) -> &Ast<'src> {
        match self {
            Self::File(file) => file.ast(),
            Self::Expression(expression) => expression.ast(),
        }
    }
    #[must_use]
    pub fn declarations(&self) -> &[Declaration] {
        match self {
            Self::File(file) => file.declarations(),
            Self::Expression(_) => &[],
        }
    }
    #[must_use]
    pub fn root(&self) -> Option<ExprId> {
        match self {
            Self::File(_) => None,
            Self::Expression(expression) => Some(expression.root()),
        }
    }
    #[must_use]
    pub fn tokens(&self) -> &[Token<'src>] {
        match self {
            Self::File(file) => file.tokens(),
            Self::Expression(expression) => expression.tokens(),
        }
    }
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        match self {
            Self::File(file) => file.diagnostics(),
            Self::Expression(expression) => expression.diagnostics(),
        }
    }
}

/// Parses a fenced example. Comments before its first token don't affect the choice of grammar.
#[must_use]
pub fn parse_example(source: &str, options: ParseOptions) -> ParsedExample<'_> {
    let first = tokenizer::split_tokens(source)
        .find(|token| !matches!(token.token_type, TokenType::Comment(_)));
    if first.is_some_and(|token| {
        matches!(
            token.token_type,
            TokenType::Keyword(Keyword::Const | Keyword::Type | Keyword::Class | Keyword::Instance)
        )
    }) {
        ParsedExample::File(parse_file_with_options(source, options))
    } else {
        ParsedExample::Expression(parse_expression_with_options(source, options))
    }
}
