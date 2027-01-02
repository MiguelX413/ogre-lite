//! Parses files and single expressions. Mistakes become diagnostics, next to a tree of the rest.
//!
//! ```
//! use ast::ExprKind;
//! use parser::parse_expression;
//!
//! let parsed = parse_expression("f(a)(b).field[0]");
//! assert!(!parsed.has_errors());
//! let root = parsed.ast().get(parsed.root()).unwrap();
//! assert!(matches!(root.kind, ExprKind::Index { .. }));
//!
//! let incomplete = parse_expression("f(a[b)");
//! assert!(incomplete.has_errors());
//! assert!(matches!(
//!     incomplete.ast().get(incomplete.root()).unwrap().kind,
//!     ExprKind::Call { .. }
//! ));
//! ```
//!
//! ```
//! use parser::{parse_file, Parser};
//!
//! let source = "const Word := U24; const add := (x: Word) => (y: Word) => x + y;";
//! let parsed = parse_file(source);
//! assert!(!parsed.has_errors());
//! assert_eq!(parsed.declarations().len(), 2);
//! assert_eq!(Parser::new(source).parse_file().unwrap(), parsed);
//! let tokens = parsed.tokens().to_vec();
//! assert_eq!(Parser::from_tokens(source, tokens).parse_file().unwrap(), parsed);
//! ```

mod diagnostics;
mod engine;
mod examples;
pub use examples::{ParsedExample, parse_example};
mod input;
mod messages;

use ast::{Ast, Declaration, ExprId};
pub use diagnostics::{DetailKind, Diagnostic, DiagnosticDetail, DiagnosticKind, LimitKind};
pub use input::{TokenInputError, TokenInputErrorKind};
use std::num::NonZeroUsize;
use syntax::{LintLevels, Severity, Token};

fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error)
}

/// The limits of the parser, and the level of each lint. By default that is a depth of 256,
/// 100,000 nodes and 100 diagnostics.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ParseOptions {
    /// How many expressions can be inside each other. The stack grows when needed, so a large
    /// limit can't overflow it.
    pub max_depth: NonZeroUsize,
    pub max_nodes: NonZeroUsize,
    pub max_diagnostics: NonZeroUsize,
    pub lints: LintLevels,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            max_depth: NonZeroUsize::new(256).expect("positive default"),
            max_nodes: NonZeroUsize::new(100_000).expect("positive default"),
            max_diagnostics: NonZeroUsize::new(100).expect("positive default"),
            lints: LintLevels::default(),
        }
    }
}

/// A parsed expression. There is always a root, which can be an `Error` node.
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
    /// Whether any diagnostic is an error rather than a warning.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        has_errors(&self.diagnostics)
    }
}

/// A parsed file, with its declarations in source order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedFile<'src> {
    ast: Ast<'src>,
    declarations: Vec<Declaration>,
    tokens: Vec<Token<'src>>,
    diagnostics: Vec<Diagnostic>,
}

impl<'src> ParsedFile<'src> {
    #[must_use]
    pub fn source(&self) -> &'src str {
        self.ast.source()
    }
    #[must_use]
    pub fn ast(&self) -> &Ast<'src> {
        &self.ast
    }
    #[must_use]
    pub fn declarations(&self) -> &[Declaration] {
        &self.declarations
    }
    /// The documentation before each declaration, as Markdown. It is empty if there is none.
    #[must_use]
    pub fn documentation(&self) -> Vec<String> {
        let mut documentation = self.ast.documentation().into_iter().peekable();
        let mut before = 0;
        let declarations = self.declarations.iter().map(|declaration| {
            let span = declaration.span();
            let mut texts = Vec::new();
            while let Some(found) =
                documentation.next_if(|found| found.span.byte_start < span.byte_end)
            {
                // A comment inside a declaration says nothing about the next one.
                if (before..span.byte_start).contains(&found.span.byte_start) {
                    texts.push(found.markdown());
                }
            }
            before = span.byte_end;
            texts.join("\n\n")
        });
        declarations.collect()
    }
    #[must_use]
    pub fn tokens(&self) -> &[Token<'src>] {
        &self.tokens
    }
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
    /// Whether any diagnostic is an error rather than a warning.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        has_errors(&self.diagnostics)
    }
}

/// Parses a source with options. Nothing happens until a parse method is called.
#[derive(Debug)]
pub struct Parser<'src> {
    source: &'src str,
    tokens: Option<Vec<Token<'src>>>,
    options: ParseOptions,
}

impl<'src> Parser<'src> {
    #[must_use]
    pub fn new(source: &'src str) -> Self {
        Self {
            source,
            tokens: None,
            options: ParseOptions::default(),
        }
    }

    /// Uses tokens that were split before, including comments and the `Eof`.
    #[must_use]
    pub fn from_tokens(source: &'src str, tokens: Vec<Token<'src>>) -> Self {
        Self {
            source,
            tokens: Some(tokens),
            options: ParseOptions::default(),
        }
    }

    #[must_use]
    pub fn with_options(mut self, options: ParseOptions) -> Self {
        self.options = options;
        self
    }

    fn into_tokens(self) -> Result<(&'src str, Vec<Token<'src>>, ParseOptions), TokenInputError> {
        let tokens = if let Some(mut tokens) = self.tokens {
            input::validate(self.source, &mut tokens)?;
            tokens
        } else {
            tokenizer::split_tokens(self.source).collect()
        };
        Ok((self.source, tokens, self.options))
    }

    /// Parses a file.
    /// # Errors
    /// Returns an error if the given tokens don't fit the source.
    pub fn parse_file(self) -> Result<ParsedFile<'src>, TokenInputError> {
        let (source, tokens, options) = self.into_tokens()?;
        Ok(engine::parse_file(source, tokens, options))
    }

    /// Parses a single expression.
    /// # Errors
    /// Returns an error if the given tokens don't fit the source.
    pub fn parse_expression(self) -> Result<ParsedExpression<'src>, TokenInputError> {
        let (source, tokens, options) = self.into_tokens()?;
        Ok(engine::parse(source, tokens, options))
    }
}

/// Parses a single expression. Anything but comments after it is an error.
#[must_use]
pub fn parse_expression(source: &str) -> ParsedExpression<'_> {
    parse_expression_with_options(source, ParseOptions::default())
}

/// Parses a single expression with other limits or lint levels.
#[must_use]
pub fn parse_expression_with_options(source: &str, options: ParseOptions) -> ParsedExpression<'_> {
    engine::parse(source, tokenizer::split_tokens(source).collect(), options)
}

/// Parses an expression from its tokens, including comments and the `Eof`. Their kinds aren't
/// checked.
/// # Errors
/// Returns an error if the tokens don't fit the source.
pub fn parse_tokens<'src>(
    source: &'src str,
    tokens: Vec<Token<'src>>,
) -> Result<ParsedExpression<'src>, TokenInputError> {
    parse_tokens_with_options(source, tokens, ParseOptions::default())
}

/// Like [`parse_tokens`], with other limits or lint levels.
/// # Errors
/// Returns an error if the tokens don't fit the source.
pub fn parse_tokens_with_options<'src>(
    source: &'src str,
    tokens: Vec<Token<'src>>,
    options: ParseOptions,
) -> Result<ParsedExpression<'src>, TokenInputError> {
    Parser::from_tokens(source, tokens)
        .with_options(options)
        .parse_expression()
}

/// Parses a file.
#[must_use]
pub fn parse_file(source: &str) -> ParsedFile<'_> {
    parse_file_with_options(source, ParseOptions::default())
}

#[must_use]
pub fn parse_file_with_options(source: &str, options: ParseOptions) -> ParsedFile<'_> {
    engine::parse_file(source, tokenizer::split_tokens(source).collect(), options)
}

/// Parses a file from its tokens, like [`parse_tokens`].
/// # Errors
/// Returns an error if the tokens don't fit the source.
pub fn parse_file_tokens<'src>(
    source: &'src str,
    tokens: Vec<Token<'src>>,
) -> Result<ParsedFile<'src>, TokenInputError> {
    parse_file_tokens_with_options(source, tokens, ParseOptions::default())
}

/// Like [`parse_file_tokens`], with other limits or lint levels.
/// # Errors
/// Returns an error if the tokens don't fit the source.
pub fn parse_file_tokens_with_options<'src>(
    source: &'src str,
    tokens: Vec<Token<'src>>,
    options: ParseOptions,
) -> Result<ParsedFile<'src>, TokenInputError> {
    Parser::from_tokens(source, tokens)
        .with_options(options)
        .parse_file()
}

#[cfg(test)]
mod tests;
