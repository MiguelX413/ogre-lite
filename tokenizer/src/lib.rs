//! Zero-copy lexical analysis with source spans and token-specific validity offsets.
//!
//! ```
//! use tokenizer::{split_tokens, Base, Literal, TokenType};
//!
//! let tokens: Vec<_> = split_tokens("-1e-3 0B102foo").collect();
//! assert_eq!(tokens[0].token_type, TokenType::Punct(tokenizer::Punct::Minus));
//! assert!(matches!(tokens[1].token_type,
//!     TokenType::Literal(Literal::Float { base: Base::Decimal, .. })));
//! let TokenType::Literal(Literal::Int { issues, .. }) = tokens[2].token_type else {
//!     panic!("expected an integer-form literal");
//! };
//! assert_eq!(issues.invalid_digit, Some(4));
//! assert_eq!(tokens[3].token_type, TokenType::Eof);
//! ```

use std::borrow::Cow;
use std::fmt::{Display, Formatter};
use std::iter::FusedIterator;
pub use syntax::{
    Base, Comment, Delimiter, Keyword, LineColumn, Literal, NumericIssues, Punct, Span, Token,
    TokenType,
};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct SplitTokens<'a> {
    remainder: &'a str,
    original: &'a str,
    line_column: LineColumn,
    eof_emitted: bool,
    /// The end of the last token if it was `.` or `::`, which a position can follow.
    position_start: Option<usize>,
}

impl<'a> SplitTokens<'a> {
    #[must_use]
    fn new(source: &'a str) -> Self {
        Self {
            remainder: source,
            original: source,
            line_column: LineColumn::new(0, 0),
            eof_emitted: false,
            position_start: None,
        }
    }

    #[must_use]
    pub fn remainder(&self) -> &str {
        self.remainder
    }

    #[must_use]
    pub fn original(&self) -> &str {
        self.original
    }

    #[must_use]
    pub fn line_column(&self) -> LineColumn {
        self.line_column
    }
}

macro_rules! sp {
    ($char:pat) => {
        ($char, _)
    };
    ($char1:pat, $char2:pat) => {
        ($char1, Some(($char2, _)))
    };
    ($char1:pat, $char2:pat, $char3:pat) => {
        ($char1, Some(($char2, Some($char3))))
    };
}
macro_rules! st {
    ($char:expr, $token_type:expr) => {
        ($token_type, ($char).len_utf8())
    };
    ($char1:expr, $char2:expr, $token_type:expr) => {
        ($token_type, ($char1).len_utf8() + ($char2).len_utf8())
    };
    ($char1:expr, $char2:expr, $char3:expr, $token_type:expr) => {
        (
            $token_type,
            ($char1).len_utf8() + ($char2).len_utf8() + ($char3).len_utf8(),
        )
    };
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ParseEscapesError(char);

impl Display for ParseEscapesError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invalid escape \\{}", self.0)
    }
}

impl std::error::Error for ParseEscapesError {}

/// Decodes escapes in the content between string or character literal delimiters.
/// Tokenization preserves the raw source and does not call this function.
/// # Errors
/// Returns `Err` if there is an invalid escape in `s`.
pub fn parse_escapes(s: &str) -> Result<Cow<'_, str>, ParseEscapesError> {
    if !s.contains('\\') {
        return Ok(Cow::Borrowed(s));
    }
    let mut escaped = false;
    let parsed = s
        .chars()
        .filter_map(|c| match (c, escaped) {
            ('\\', false) => {
                escaped = true;
                None
            }
            (c, true) => {
                escaped = false;
                match c {
                    '\\' => Some(Ok('\\')),
                    '\n' => None,
                    'n' => Some(Ok('\n')),
                    't' => Some(Ok('\t')),
                    '0' => Some(Ok('\0')),
                    '"' => Some(Ok('"')),
                    '\'' => Some(Ok('\'')),
                    other => Some(Err(ParseEscapesError(other))),
                }
            }
            (c, false) => Some(Ok(c)),
        })
        .collect::<Result<Cow<'_, str>, _>>()?;
    if escaped {
        return Err(ParseEscapesError('\\'));
    }
    Ok(parsed)
}

fn digit_issues(digits: &str, base: Base, offset: usize) -> NumericIssues {
    let radix = base.radix();
    let bytes = digits.as_bytes();
    NumericIssues {
        empty_digits: (!digits.chars().any(|c| c.is_digit(radix))).then_some(offset + digits.len()),
        invalid_digit: digits
            .find(|c: char| c != '_' && !c.is_digit(radix))
            .map(|i| offset + i),
        invalid_underscore: bytes
            .iter()
            .enumerate()
            .find(|&(i, &c)| {
                c == b'_'
                    && (i == 0
                        || i + 1 == bytes.len()
                        || !char::from(bytes[i - 1]).is_digit(radix)
                        || !char::from(bytes[i + 1]).is_digit(radix))
            })
            .map(|(i, _)| offset + i),
        ..NumericIssues::default()
    }
}

fn is_token_start(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || c.is_ascii_whitespace()
        || matches!(
            c,
            '\u{b}'
                | '#'
                | '_'
                | '"'
                | '\''
                | '不'
                | '≥'
                | '≤'
                | '≔'
                | '≠'
                | '×'
                | '⨿'
                | '$'
                | '∨'
                | '∧'
                | '∃'
                | '∀'
                | '¬'
                | '~'
                | '|'
                | '^'
                | '@'
                | '>'
                | '='
                | '<'
                | ';'
                | ':'
                | '/'
                | '.'
                | '-'
                | ','
                | '+'
                | '*'
                | '&'
                | '%'
                | '!'
                | '{'
                | '}'
                | '['
                | ']'
                | '('
                | ')'
        )
}

impl<'a> Iterator for SplitTokens<'a> {
    type Item = Token<'a>;

    #[allow(clippy::too_many_lines)]
    fn next(&mut self) -> Option<Self::Item> {
        if self.eof_emitted {
            return None;
        }
        let remainder = self
            .remainder
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '\u{b}');
        let skipped = self.remainder.len() - remainder.len();
        self.line_column.advance(&self.remainder[..skipped]);
        self.remainder = remainder;
        let byte_start = self.original.len() - self.remainder.len();
        let mut chars = self.remainder.chars();
        let Some(first) = chars.next() else {
            self.eof_emitted = true;
            return Some(Token::new_auto_span(
                TokenType::Eof,
                self.remainder,
                self.line_column,
                byte_start,
            ));
        };
        let (kind, len) = match (first, chars.next().map(|c| (c, chars.next()))) {
            // Radix-prefixed integer literals
            sp!('0', prefix @ ('x' | 'X' | 'b' | 'B' | 'o' | 'O')) => {
                let base = match prefix {
                    'x' | 'X' => Base::Hexadecimal,
                    'b' | 'B' => Base::Binary,
                    _ => Base::Octal,
                };
                let end = self.remainder[2..]
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .map_or(self.remainder.len(), |i| i + 2);
                let issues = digit_issues(&self.remainder[2..end], base, 2);
                (TokenType::Literal(Literal::Int { base, issues }), end)
            }
            // Decimal literals
            sp!('0'..='9') => {
                let integer_end = self
                    .remainder
                    .find(|c: char| !(c.is_ascii_digit() || c == '_'))
                    .unwrap_or(self.remainder.len());
                let mut end = integer_end;
                let mut fraction_start = None;
                // `pair.0.1` reads two positions, not the number 0.1.
                let is_position = self.position_start == Some(byte_start);
                if !is_position
                    && self.remainder[end..].starts_with('.')
                    && self.remainder[end + 1..]
                        .trim_start_matches('_')
                        .starts_with(|c: char| c.is_ascii_digit())
                {
                    end += 1;
                    fraction_start = Some(end);
                    end += self.remainder[end..]
                        .find(|c: char| !(c.is_ascii_digit() || c == '_'))
                        .unwrap_or(self.remainder.len() - end);
                }
                let mantissa_end = end;
                let mut exponent_start = None;
                if !is_position && self.remainder[end..].starts_with(['e', 'E']) {
                    end += 1;
                    if self.remainder[end..].starts_with(['+', '-']) {
                        end += 1;
                    }
                    exponent_start = Some(end);
                }
                end += self.remainder[end..]
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(self.remainder.len() - end);
                let literal = if fraction_start.is_some() || exponent_start.is_some() {
                    let mut issues = digit_issues(&self.remainder[..integer_end], Base::Decimal, 0);
                    if let Some(start) = fraction_start {
                        let fraction_end = if exponent_start.is_some() {
                            mantissa_end
                        } else {
                            end
                        };
                        let fraction = digit_issues(
                            &self.remainder[start..fraction_end],
                            Base::Decimal,
                            start,
                        );
                        issues.invalid_digit = issues.invalid_digit.or(fraction.invalid_digit);
                        issues.invalid_underscore =
                            issues.invalid_underscore.or(fraction.invalid_underscore);
                    }
                    if let Some(start) = exponent_start {
                        let exponent =
                            digit_issues(&self.remainder[start..end], Base::Decimal, start);
                        issues.empty_exponent = exponent.empty_digits;
                        issues.invalid_digit = issues.invalid_digit.or(exponent.invalid_digit);
                        issues.invalid_underscore =
                            issues.invalid_underscore.or(exponent.invalid_underscore);
                    }
                    Literal::Float {
                        base: Base::Decimal,
                        issues,
                    }
                } else {
                    Literal::Int {
                        base: Base::Decimal,
                        issues: digit_issues(&self.remainder[..end], Base::Decimal, 0),
                    }
                };
                (TokenType::Literal(literal), end)
            }
            // Block comments nest; quotes and escapes do not shield delimiters.
            sp!('/', '*') => {
                let mut chars = self.remainder.char_indices().skip(2).peekable();
                let mut depth: usize = 1;
                let mut end = self.remainder.len();
                let mut unterminated = Some(end);
                while let Some((i, c)) = chars.next() {
                    match (c, chars.peek().copied()) {
                        ('/', Some((_, '*'))) => {
                            depth += 1;
                            let _ = chars.next();
                        }
                        ('*', Some((_, '/'))) => {
                            depth -= 1;
                            let _ = chars.next();
                            if depth == 0 {
                                end = i + 2;
                                unterminated = None;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                (
                    TokenType::Comment(Comment::Block {
                        doc: self.remainder.starts_with("/**"),
                        unterminated,
                    }),
                    end,
                )
            }
            // Line comments
            sp!('/', '/') | sp!('#') => (
                TokenType::Comment(Comment::Line {
                    doc: self.remainder.starts_with("///"),
                }),
                self.remainder
                    .find(['\r', '\n'])
                    .unwrap_or(self.remainder.len()),
            ),
            // Puncts
            sp!('不') => st!('不', TokenType::Punct(Punct::Not)),
            sp!('≥') => st!('≥', TokenType::Punct(Punct::Ge)),
            sp!('≤') => st!('≤', TokenType::Punct(Punct::Le)),
            sp!('≠') => st!('≠', TokenType::Punct(Punct::NotEq)),
            sp!('×') => st!('×', TokenType::Punct(Punct::Product)),
            sp!('⨿') => st!('⨿', TokenType::Punct(Punct::Coproduct)),
            sp!('≔') => st!('≔', TokenType::Punct(Punct::Assign)),
            sp!('∨') => st!('∨', TokenType::Punct(Punct::OrOr)),
            sp!('∧') => st!('∧', TokenType::Punct(Punct::AndAnd)),
            sp!('∃') => st!('∃', TokenType::Punct(Punct::Exists)),
            sp!('∀') => st!('∀', TokenType::Punct(Punct::ForAll)),
            sp!('¬') => st!('¬', TokenType::Punct(Punct::Not)),
            sp!('~') => st!('~', TokenType::Punct(Punct::Tilde)),
            sp!('|', '|') => st!('|', '|', TokenType::Punct(Punct::OrOr)),
            sp!('|') => st!('|', TokenType::Punct(Punct::Or)),
            sp!('^') => st!('^', TokenType::Punct(Punct::Caret)),
            sp!('@') => st!('@', TokenType::Punct(Punct::At)),
            sp!('>', '>', '=') => st!('>', '>', '=', TokenType::Punct(Punct::Bind)),
            sp!('>', '>') => st!('>', '>', TokenType::Punct(Punct::Shr)),
            sp!('>', '=') => st!('>', '=', TokenType::Punct(Punct::Ge)),
            sp!('>', '<') => st!('>', '<', TokenType::Punct(Punct::Product)),
            sp!('>') => st!('>', TokenType::Punct(Punct::Gt)),
            sp!('=', '>') => st!('=', '>', TokenType::Punct(Punct::FatArrow)),
            sp!('=', '=') => st!('=', '=', TokenType::Punct(Punct::EqEq)),
            sp!('=') => st!('=', TokenType::Punct(Punct::Eq)),
            sp!('<', '=') => st!('<', '=', TokenType::Punct(Punct::Le)),
            sp!('<', '<', '|') => st!('<', '<', '|', TokenType::Punct(Punct::ShlPipe)),
            sp!('<', '<') => st!('<', '<', TokenType::Punct(Punct::Shl)),
            sp!('<', '+', '>') => st!('<', '+', '>', TokenType::Punct(Punct::Coproduct)),
            sp!('<') => st!('<', TokenType::Punct(Punct::Lt)),
            sp!(';') => st!(';', TokenType::Punct(Punct::Semi)),
            sp!(':', '=') => st!(':', '=', TokenType::Punct(Punct::Assign)),
            sp!(':', ':') => st!(':', ':', TokenType::Punct(Punct::ColonColon)),
            sp!(':') => st!(':', TokenType::Punct(Punct::Colon)),
            sp!('/') => st!('/', TokenType::Punct(Punct::Slash)),
            sp!('.') => st!('.', TokenType::Punct(Punct::Dot)),
            sp!('-', '|') => st!('-', '|', TokenType::Punct(Punct::MinusPipe)),
            sp!('-', '>') => st!('-', '>', TokenType::Punct(Punct::RArrow)),
            sp!('-', '-') => st!('-', '-', TokenType::Punct(Punct::MinusMinus)),
            sp!('-', '%') => st!('-', '%', TokenType::Punct(Punct::MinusPercent)),
            sp!('-') => st!('-', TokenType::Punct(Punct::Minus)),
            sp!(',') => st!(',', TokenType::Punct(Punct::Comma)),
            sp!('+', '|') => st!('+', '|', TokenType::Punct(Punct::PlusPipe)),
            sp!('+', '+') => st!('+', '+', TokenType::Punct(Punct::PlusPlus)),
            sp!('+', '%') => st!('+', '%', TokenType::Punct(Punct::PlusPercent)),
            sp!('+') => st!('+', TokenType::Punct(Punct::Plus)),
            sp!('*', '|') => st!('*', '|', TokenType::Punct(Punct::StarPipe)),
            sp!('*', '*') => st!('*', '*', TokenType::Punct(Punct::StarStar)),
            sp!('*', '%') => st!('*', '%', TokenType::Punct(Punct::StarPercent)),
            sp!('*') => st!('*', TokenType::Punct(Punct::Star)),
            sp!('&', '&') => st!('&', '&', TokenType::Punct(Punct::AndAnd)),
            sp!('&') => st!('&', TokenType::Punct(Punct::And)),
            sp!('%') => st!('%', TokenType::Punct(Punct::Percent)),
            sp!('!', '=') => st!('!', '=', TokenType::Punct(Punct::NotEq)),
            sp!('!') => st!('!', TokenType::Punct(Punct::Not)),
            // Delimiters
            sp!('{') => st!('{', TokenType::Delimiter(Delimiter::CurlyLeft)),
            sp!('}') => st!('}', TokenType::Delimiter(Delimiter::CurlyRight)),
            sp!('[') => st!('[', TokenType::Delimiter(Delimiter::SquareLeft)),
            sp!(']') => st!(']', TokenType::Delimiter(Delimiter::SquareRight)),
            sp!('(') => st!('(', TokenType::Delimiter(Delimiter::ParLeft)),
            sp!(')') => st!(')', TokenType::Delimiter(Delimiter::ParRight)),

            // Quoted literals retain their delimiters and escapes.
            sp!(quote @ ('"' | '\'')) => {
                let mut escaped = false;
                let mut end = self.remainder.len();
                let mut unterminated = Some(end);
                let mut line_break = None;
                for (i, c) in self.remainder.char_indices().skip(1) {
                    if quote == '\'' && matches!(c, '\r' | '\n') {
                        end = i;
                        unterminated = Some(i);
                        line_break = Some(i);
                        break;
                    }
                    match (c, escaped) {
                        ('\\', false) => escaped = true,
                        (_, true) => escaped = false,
                        (c, false) if c == quote => {
                            end = i + c.len_utf8();
                            unterminated = None;
                            break;
                        }
                        _ => {}
                    }
                }
                let literal = if quote == '"' {
                    Literal::String { unterminated }
                } else {
                    Literal::Character {
                        unterminated,
                        line_break,
                    }
                };
                (TokenType::Literal(literal), end)
            }
            // Universes and the names in them
            sp!('$') => {
                let name = self
                    .remainder
                    .find(|c| c != '$')
                    .unwrap_or(self.remainder.len());
                let end = name
                    + self.remainder[name..]
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .unwrap_or(self.remainder.len() - name);
                let kind = if end == name {
                    TokenType::Universe
                } else {
                    TokenType::UniverseIdent {
                        lowercase: self.remainder[name..]
                            .starts_with(|c: char| !(c.is_ascii_uppercase() || c == '_'))
                            .then_some(name),
                        underscore: self.remainder[name..end].find('_').map(|i| name + i),
                    }
                };
                (kind, end)
            }
            // Proper identifiers
            (c, _) if c.is_ascii_uppercase() => {
                let end = self
                    .remainder
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(self.remainder.len());
                (
                    TokenType::ProperIdent {
                        underscore: self.remainder[..end].find('_'),
                    },
                    end,
                )
            }
            // Identifiers and keywords
            (c, _) if c.is_ascii_alphabetic() || c == '_' => {
                let end = self
                    .remainder
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(self.remainder.len());
                let token = &self.remainder[..end];
                (
                    match token {
                        "if" => TokenType::Keyword(Keyword::If),
                        "then" => TokenType::Keyword(Keyword::Then),
                        "else" => TokenType::Keyword(Keyword::Else),
                        "match" => TokenType::Keyword(Keyword::Match),
                        "loop" => TokenType::Keyword(Keyword::Loop),
                        "let" => TokenType::Keyword(Keyword::Let),
                        "type" => TokenType::Keyword(Keyword::Type),
                        "class" => TokenType::Keyword(Keyword::Class),
                        "ret" => TokenType::Keyword(Keyword::Ret),
                        "where" => TokenType::Keyword(Keyword::Where),
                        "is" => TokenType::Keyword(Keyword::Is),
                        "claim" => TokenType::Keyword(Keyword::Claim),
                        "trust" => TokenType::Keyword(Keyword::Trust),
                        "cardinality" => TokenType::Keyword(Keyword::Cardinality),
                        "bytes" => TokenType::Keyword(Keyword::Bytes),
                        "bits" => TokenType::Keyword(Keyword::Bits),
                        "const" => TokenType::Keyword(Keyword::Const),
                        "instance" => TokenType::Keyword(Keyword::Instance),
                        "forall" => TokenType::Punct(Punct::ForAll),
                        // Underscore Punct
                        "_" => TokenType::Punct(Punct::Underscore),
                        _ => TokenType::Ident {
                            uppercase: token.find(|c: char| c.is_ascii_uppercase()),
                        },
                    },
                    end,
                )
            }
            _ => (
                TokenType::Unknown,
                self.remainder
                    .char_indices()
                    .skip(1)
                    .find(|&(_, c)| is_token_start(c))
                    .map_or(self.remainder.len(), |(i, _)| i),
            ),
        };
        let (lexeme, remainder) = self.remainder.split_at(len);
        let token = Token::new_auto_span(kind, lexeme, self.line_column, byte_start);
        self.line_column = token.span.end;
        self.remainder = remainder;
        self.position_start = matches!(kind, TokenType::Punct(Punct::Dot | Punct::ColonColon))
            .then_some(token.span.byte_end);
        Some(token)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.eof_emitted {
            (0, Some(0))
        } else {
            (1, Some(self.remainder.len() + 1))
        }
    }
}

impl FusedIterator for SplitTokens<'_> {}

/// Splits source into borrowed tokens with byte ranges and line/column spans.
/// Malformed source is represented by token-specific validity offsets.
/// Emits one Eof token at the physical source end, followed by None forever.
#[must_use]
pub fn split_tokens(string: &str) -> SplitTokens<'_> {
    SplitTokens::new(string)
}

#[cfg(test)]
mod tests;
