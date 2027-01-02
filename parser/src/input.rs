use std::fmt::{Display, Formatter};
use syntax::{Comment, LineColumn, Literal, Token, TokenType};

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum TokenInputErrorKind {
    MissingEof,
    UnexpectedEof,
    InvalidEof,
    EmptyToken,
    InvalidSpan,
    PositionMismatch,
    TextMismatch,
    SkippedText,
    InvalidIssueOffset,
    SplitCrLf,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TokenInputError {
    pub token: Option<usize>,
    pub kind: TokenInputErrorKind,
}

impl Display for TokenInputError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let reason = match self.kind {
            TokenInputErrorKind::MissingEof => "the EOF token is missing",
            TokenInputErrorKind::UnexpectedEof => "EOF must be the last token",
            TokenInputErrorKind::InvalidEof => "EOF must be empty and at the end of the source",
            TokenInputErrorKind::EmptyToken => "only EOF can be empty",
            TokenInputErrorKind::InvalidSpan => "the span isn't valid in the source",
            TokenInputErrorKind::PositionMismatch => "the line or column is wrong",
            TokenInputErrorKind::TextMismatch => "the text isn't the same as in the source",
            TokenInputErrorKind::SkippedText => "there is text before this that no token has",
            TokenInputErrorKind::InvalidIssueOffset => {
                "the offset of a problem isn't valid in the token"
            }
            TokenInputErrorKind::SplitCrLf => "a token can't start or end inside a CRLF",
        };
        if let Some(i) = self.token {
            write!(f, "token {i} doesn't fit the source: {reason}")
        } else {
            write!(f, "the tokens don't fit the source: {reason}")
        }
    }
}
impl std::error::Error for TokenInputError {}

fn offsets(kind: TokenType) -> [Option<usize>; 4] {
    match kind {
        TokenType::Ident { uppercase } => [uppercase, None, None, None],
        TokenType::ProperIdent { underscore } => [underscore, None, None, None],
        TokenType::UniverseIdent {
            lowercase,
            underscore,
        } => [lowercase, underscore, None, None],
        TokenType::Literal(Literal::Int { issues, .. } | Literal::Float { issues, .. }) => [
            issues.empty_digits,
            issues.empty_exponent,
            issues.invalid_digit,
            issues.invalid_underscore,
        ],
        TokenType::Literal(Literal::String { unterminated })
        | TokenType::Comment(Comment::Block { unterminated, .. }) => {
            [unterminated, None, None, None]
        }
        TokenType::Literal(Literal::Character {
            unterminated,
            line_break,
        }) => [unterminated, line_break, None, None],
        _ => [None; 4],
    }
}

struct Position {
    byte: usize,
    line_column: LineColumn,
    previous_cr: bool,
}
impl Position {
    fn advance_to(&mut self, source: &str, target: usize) {
        for c in source[self.byte..target].chars() {
            match c {
                '\r' => {
                    self.line_column.line += 1;
                    self.line_column.column = 0;
                }
                '\n' => {
                    self.line_column.line += usize::from(!self.previous_cr);
                    self.line_column.column = 0;
                }
                _ => self.line_column.column += 1,
            }
            self.previous_cr = c == '\r';
        }
        self.byte = target;
    }
}

pub(crate) fn validate<'src>(
    source: &'src str,
    tokens: &mut [Token<'src>],
) -> Result<(), TokenInputError> {
    if tokens.last().is_none_or(|t| t.token_type != TokenType::Eof) {
        return Err(TokenInputError {
            token: None,
            kind: TokenInputErrorKind::MissingEof,
        });
    }
    let last = tokens.len() - 1;
    let mut pos = Position {
        byte: 0,
        line_column: LineColumn::new(0, 0),
        previous_cr: false,
    };
    for (i, token) in tokens.iter_mut().enumerate() {
        let error = |kind| TokenInputError {
            token: Some(i),
            kind,
        };
        let span = token.span;
        if span.byte_start < pos.byte
            || span.byte_start > span.byte_end
            || span.byte_end > source.len()
            || !source.is_char_boundary(span.byte_start)
            || !source.is_char_boundary(span.byte_end)
        {
            return Err(error(TokenInputErrorKind::InvalidSpan));
        }
        for boundary in [span.byte_start, span.byte_end] {
            if boundary > 0
                && boundary < source.len()
                && source.as_bytes()[boundary - 1] == b'\r'
                && source.as_bytes()[boundary] == b'\n'
            {
                return Err(error(TokenInputErrorKind::SplitCrLf));
            }
        }
        if !source[pos.byte..span.byte_start]
            .chars()
            .all(|c| c.is_ascii_whitespace() || c == '\u{b}')
        {
            return Err(error(TokenInputErrorKind::SkippedText));
        }
        pos.advance_to(source, span.byte_start);
        if pos.line_column != span.start {
            return Err(error(TokenInputErrorKind::PositionMismatch));
        }
        pos.advance_to(source, span.byte_end);
        if pos.line_column != span.end {
            return Err(error(TokenInputErrorKind::PositionMismatch));
        }
        let raw = &source[span.byte_start..span.byte_end];
        if token.lexeme != raw {
            return Err(error(TokenInputErrorKind::TextMismatch));
        }
        if token.token_type == TokenType::Eof {
            if i != last {
                return Err(error(TokenInputErrorKind::UnexpectedEof));
            }
            if !raw.is_empty() || span.byte_end != source.len() {
                return Err(error(TokenInputErrorKind::InvalidEof));
            }
        } else if raw.is_empty() {
            return Err(error(TokenInputErrorKind::EmptyToken));
        }
        for offset in offsets(token.token_type).into_iter().flatten() {
            if offset > raw.len() || !raw.is_char_boundary(offset) {
                return Err(error(TokenInputErrorKind::InvalidIssueOffset));
            }
        }
        token.lexeme = raw;
    }
    Ok(())
}
