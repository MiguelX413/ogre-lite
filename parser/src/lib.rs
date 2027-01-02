//! File and expression parsing with partial ASTs and structured diagnostics.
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

/// Positive parsing budgets and lint levels. Defaults: depth 256, nodes 100,000,
/// diagnostics 100, and the default level of every lint.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ParseOptions {
    /// Maximum expression nesting. Recursive parsing grows the stack on
    /// demand; reaching this budget still produces a structured limit diagnostic.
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

/// One source version, its tokens, and a partial AST with a guaranteed root.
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

/// A parsed file retains source-ordered declarations without a synthetic root.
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

/// Configures one parse. Tokenization and supplied-buffer validation are lazy.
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

    /// Takes an unfiltered buffer, checked only when a parse method is called.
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

    /// Parses all declarations in a file with recovery.
    /// # Errors
    /// Returns an input error if a supplied token buffer is inconsistent.
    pub fn parse_file(self) -> Result<ParsedFile<'src>, TokenInputError> {
        let (source, tokens, options) = self.into_tokens()?;
        Ok(engine::parse_file(source, tokens, options))
    }

    /// Parses one complete expression with recovery.
    /// # Errors
    /// Returns an input error if a supplied token buffer is inconsistent.
    pub fn parse_expression(self) -> Result<ParsedExpression<'src>, TokenInputError> {
        let (source, tokens, options) = self.into_tokens()?;
        Ok(engine::parse(source, tokens, options))
    }
}

/// Parses exactly one expression, diagnosing any trailing non-comment tokens.
#[must_use]
pub fn parse_expression(source: &str) -> ParsedExpression<'_> {
    parse_expression_with_options(source, ParseOptions::default())
}

/// Limits bound parser nesting, syntax nodes, and reported diagnostics,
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
    tokens: Vec<Token<'src>>,
    options: ParseOptions,
) -> Result<ParsedExpression<'src>, TokenInputError> {
    Parser::from_tokens(source, tokens)
        .with_options(options)
        .parse_expression()
}

/// Parses all declarations in a source file with default limits.
#[must_use]
pub fn parse_file(source: &str) -> ParsedFile<'_> {
    parse_file_with_options(source, ParseOptions::default())
}

#[must_use]
pub fn parse_file_with_options(source: &str, options: ParseOptions) -> ParsedFile<'_> {
    engine::parse_file(source, tokenizer::split_tokens(source).collect(), options)
}

/// Parses an existing complete token buffer as a file.
/// # Errors
/// Returns an input error for a structurally inconsistent buffer.
pub fn parse_file_tokens<'src>(
    source: &'src str,
    tokens: Vec<Token<'src>>,
) -> Result<ParsedFile<'src>, TokenInputError> {
    parse_file_tokens_with_options(source, tokens, ParseOptions::default())
}

/// Parses a file token buffer with explicit shared resource budgets.
/// # Errors
/// Returns an input error for a structurally inconsistent buffer.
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
