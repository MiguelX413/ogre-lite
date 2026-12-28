pub use crate::types::{
    Comment, Delimiter, Keyword, LineColumn, Literal, Punct, Span, Token, TokenType,
};
use std::borrow::Cow;
use std::fmt::{Display, Formatter};
use std::iter::FusedIterator;

mod types;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum ParseTokenError<'a> {
    InvalidChar(char, &'a str),
    CapsInImproperIdent(&'a str, usize),
    UnderscoreInProper(&'a str, usize),
    UnterminatedStrLit,
    UnterminatedChrLit,
    InvalidEscape(char),
}

impl Display for ParseTokenError<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidChar(c, _) => write!(f, "Invalid char: {c}"),
            Self::CapsInImproperIdent(s, i) => {
                write!(f, "Caps in improper identifier, {s:?}, at pos {i}")
            }
            Self::UnderscoreInProper(s, i) => {
                write!(f, "Underscore in proper identifier, {s:?}, at pos {i}")
            }
            Self::UnterminatedStrLit => write!(f, "No string terminator found!"),
            Self::UnterminatedChrLit => write!(f, "No char terminator found!"),
            Self::InvalidEscape(c) => write!(f, "Invalid escape \\{c}"),
        }
    }
}

impl std::error::Error for ParseTokenError<'_> {}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct SplitTokens<'a> {
    remainder: &'a str,
    original: &'a str,
    line_column: LineColumn,
}

impl<'a> SplitTokens<'a> {
    #[must_use]
    pub(crate) fn new(remainder: &'a str, original: &'a str, line_column: LineColumn) -> Self {
        Self {
            remainder,
            original,
            line_column,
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
    ($char:expr, $token_type:expr, $self:expr) => {{
        let char: char = $char;
        let len: usize = char.len_utf8();
        let token_type: crate::types::TokenType = $token_type;
        let (token, remainder): (&str, &str) = $self.remainder.split_at(len);
        Ok((
            Token::new(
                token_type,
                token,
                Span::new(
                    $self.line_column,
                    LineColumn::new($self.line_column.line, $self.line_column.column + 1),
                ),
            ),
            remainder,
        ))
    }};
    ($char1:expr, $char2:expr, $token_type:expr, $self:expr) => {{
        let (char1, char2): (char, char) = ($char1, $char2);
        let len: usize = char1.len_utf8() + char2.len_utf8();
        let token_type: crate::types::TokenType = $token_type;
        let (token, remainder): (&str, &str) = $self.remainder.split_at(len);
        Ok((
            Token::new(
                token_type,
                token,
                Span::new(
                    $self.line_column,
                    LineColumn::new($self.line_column.line, $self.line_column.column + 2),
                ),
            ),
            remainder,
        ))
    }};
    ($char1:expr, $char2:expr, $char3:expr, $token_type:expr, $self:expr) => {{
        let (char1, char2, char3): (char, char, char) = ($char1, $char2, $char3);
        let len: usize = char1.len_utf8() + char2.len_utf8() + char3.len_utf8();
        let token_type: crate::types::TokenType = $token_type;
        let (token, remainder): (&str, &str) = $self.remainder.split_at(len);
        Ok((
            Token::new(
                token_type,
                token,
                Span::new(
                    $self.line_column,
                    LineColumn::new($self.line_column.line, $self.line_column.column + 3),
                ),
            ),
            remainder,
        ))
    }};
}

macro_rules! find_unescaped {
    ($pat:pat, $str:expr) => {{
        let mut escaped = false;
        let mut char_indices: core::str::CharIndices = $str.char_indices();
        let _ = char_indices.next(); // Skip 1
        char_indices
            .find(|(_, c)| match (c, escaped) {
                ('\\', false) => {
                    escaped = true;
                    false
                }
                ($pat, false) => true,
                (_, true) => {
                    escaped = false;
                    false
                }
                (_, false) => false,
            })
            .map(|(i, _)| i)
    }};
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ParseEscapesError(char);

impl From<ParseEscapesError> for ParseTokenError<'_> {
    fn from(parse_escapes_error: ParseEscapesError) -> Self {
        Self::InvalidEscape(parse_escapes_error.0)
    }
}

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

impl<'a> SplitTokens<'a> {
    #[allow(clippy::too_many_lines)]
    fn next_token(&mut self) -> Option<Result<Token<'a>, ParseTokenError<'a>>> {
        self.remainder = self.remainder.trim_start_matches(|c: char| {
            if c == '\n' {
                self.line_column.column = 0;
                self.line_column.line += 1;
            } else {
                self.line_column.column += usize::from(c.is_whitespace());
            }
            c.is_whitespace()
        });

        let mut chars = self.remainder.chars();
        Some(
            match (chars.next()?, chars.next().map(|c| (c, chars.next()))) {
                // Decimal literals
                sp!('0'..='9') => {
                    let mut char_indices = self.remainder.char_indices();
                    let (i, lit) =
                        match char_indices.find(|&(_, c)| !(c.is_ascii_digit() || c == '_')) {
                            Some((i, '.'))
                                if self.remainder[i + 1..]
                                    .starts_with(|c: char| c.is_ascii_digit()) =>
                            {
                                (
                                    char_indices
                                        .find(|&(_, c)| !(c.is_ascii_digit() || c == '_'))
                                        .map_or(self.remainder.len(), |(i, _)| i),
                                    Literal::NonInt,
                                )
                            }
                            Some((i, _)) => (i, Literal::DecInt),
                            None => (self.remainder.len(), Literal::DecInt),
                        };
                    let (token, remainder) = self.remainder.split_at(i);
                    Ok((
                        Token::new_auto_span(TokenType::Literal(lit), token, self.line_column),
                        remainder,
                    ))
                }
                // Comments
                sp!('/', '/', '/') => {
                    let (token, remainder) = self
                        .remainder
                        .split_at(self.remainder.find('\n').unwrap_or(self.remainder.len()));
                    Ok((
                        Token::new_auto_span(
                            TokenType::Comment(Comment::DocComment),
                            token,
                            self.line_column,
                        ),
                        remainder,
                    ))
                }
                sp!('/', '/') => {
                    let (token, remainder) = self
                        .remainder
                        .split_at(self.remainder.find('\n').unwrap_or(self.remainder.len()));
                    Ok((
                        Token::new_auto_span(
                            TokenType::Comment(Comment::Comment),
                            token,
                            self.line_column,
                        ),
                        remainder,
                    ))
                }
                // Puncts
                sp!('不') => st!('不', TokenType::Punct(Punct::Not), self),
                sp!('≥') => st!('≥', TokenType::Punct(Punct::Ge), self),
                sp!('≤') => st!('≤', TokenType::Punct(Punct::Le), self),
                sp!('≔') => st!('≔', TokenType::Punct(Punct::Assign), self),
                sp!('∨') => st!('∨', TokenType::Punct(Punct::Or), self),
                sp!('∧') => st!('∧', TokenType::Punct(Punct::And), self),
                sp!('∃') => st!('∃', TokenType::Punct(Punct::Exists), self),
                sp!('∀') => st!('∀', TokenType::Punct(Punct::ForAll), self),
                sp!('¬') => st!('¬', TokenType::Punct(Punct::Not), self),
                sp!('~') => st!('~', TokenType::Punct(Punct::Tilde), self),
                sp!('|') => st!('|', TokenType::Punct(Punct::Or), self),
                sp!('^') => st!('^', TokenType::Punct(Punct::Caret), self),
                sp!('@') => st!('@', TokenType::Punct(Punct::At), self),
                sp!('>', '>') => st!('>', '>', TokenType::Punct(Punct::Shr), self),
                sp!('>', '=') => st!('>', '=', TokenType::Punct(Punct::Ge), self),
                sp!('>') => st!('>', TokenType::Punct(Punct::Gt), self),
                sp!('=', '>') => st!('=', '>', TokenType::Punct(Punct::FatArrow), &self),
                sp!('=', '=') => st!('=', '=', TokenType::Punct(Punct::EqEq), self),
                sp!('=') => st!('=', TokenType::Punct(Punct::Eq), self),
                sp!('<', '=') => st!('<', '=', TokenType::Punct(Punct::Le), self),
                sp!('<', '<', '|') => st!('<', '<', '|', TokenType::Punct(Punct::ShlPipe), self),
                sp!('<', '<') => st!('<', '<', TokenType::Punct(Punct::Shl), self),
                sp!('<') => st!('<', TokenType::Punct(Punct::Lt), self),
                sp!(';') => st!(';', TokenType::Punct(Punct::Semi), self),
                sp!(':', '=') => st!(':', '=', TokenType::Punct(Punct::Assign), self),
                sp!(':', ':') => st!(':', ':', TokenType::Punct(Punct::ColonColon), self),
                sp!(':') => st!(':', TokenType::Punct(Punct::Colon), self),
                sp!('/') => st!('/', TokenType::Punct(Punct::Slash), self),
                sp!('.') => st!('.', TokenType::Punct(Punct::Dot), self),
                sp!('-', '|') => st!('-', '|', TokenType::Punct(Punct::MinusPipe), self),
                sp!('-', '>') => st!('-', '>', TokenType::Punct(Punct::RArrow), self),
                sp!('-', '-') => st!('-', '-', TokenType::Punct(Punct::MinusMinus), self),
                sp!('-', '%') => st!('-', '%', TokenType::Punct(Punct::MinusPercent), self),
                sp!('-') => st!('-', TokenType::Punct(Punct::Minus), self),
                sp!(',') => st!(',', TokenType::Punct(Punct::Comma), self),
                sp!('+', '|') => st!('+', '|', TokenType::Punct(Punct::PlusPipe), self),
                sp!('+', '+') => st!('+', '+', TokenType::Punct(Punct::PlusPlus), self),
                sp!('+', '%') => st!('+', '%', TokenType::Punct(Punct::PlusPercent), self),
                sp!('+') => st!('+', TokenType::Punct(Punct::Plus), self),
                sp!('*', '|') => st!('*', '|', TokenType::Punct(Punct::StarPipe), self),
                sp!('*', '*') => st!('*', '*', TokenType::Punct(Punct::StarStar), self),
                sp!('*', '%') => st!('*', '%', TokenType::Punct(Punct::StarPercent), self),
                sp!('*') => st!('*', TokenType::Punct(Punct::Star), self),
                sp!('&') => st!('&', TokenType::Punct(Punct::And), self),
                sp!('%') => st!('%', TokenType::Punct(Punct::Percent), self),
                sp!('!') => st!('!', TokenType::Punct(Punct::Not), self),
                // Delimiters
                sp!('{') => st!('{', TokenType::Delimiter(Delimiter::CurlyLeft), self),
                sp!('}') => st!('}', TokenType::Delimiter(Delimiter::CurlyRight), self),
                sp!('[') => st!('[', TokenType::Delimiter(Delimiter::SquareLeft), self),
                sp!(']') => st!(']', TokenType::Delimiter(Delimiter::SquareRight), self),
                sp!('(') => st!('(', TokenType::Delimiter(Delimiter::ParLeft), self),
                sp!(')') => st!(')', TokenType::Delimiter(Delimiter::ParRight), self),
                // String Literals
                sp!('"') => {
                    let Some(index) = find_unescaped!('"', self.remainder) else {
                        return Some(Err(ParseTokenError::UnterminatedStrLit));
                    };
                    Ok((
                        Token::new_auto_span(
                            TokenType::Literal(Literal::String),
                            &self.remainder[..=index],
                            self.line_column,
                        ),
                        &self.remainder[index + 1..],
                    ))
                }
                // Char Literals
                sp!('\'') => {
                    let Some(index) = find_unescaped!('\'', self.remainder) else {
                        return Some(Err(ParseTokenError::UnterminatedChrLit));
                    };
                    Ok((
                        Token::new_auto_span(
                            TokenType::Literal(Literal::Character),
                            &self.remainder[..=index],
                            self.line_column,
                        ),
                        &self.remainder[index + 1..],
                    ))
                }
                // Proper Ident
                (c, _) if c.is_alphabetic() && c.is_uppercase() => {
                    let (token, remainder) = self.remainder.split_at(
                        self.remainder
                            .find(|c: char| !(c.is_alphanumeric() || (c == '_')))
                            .unwrap_or(self.remainder.len()),
                    );
                    if let Some(i) = token.find('_') {
                        return Some(Err(ParseTokenError::UnderscoreInProper(token, i)));
                    }
                    Ok((
                        Token::new_auto_span(TokenType::ProperIdent, token, self.line_column),
                        remainder,
                    ))
                }
                // Ident
                (c, _) if c.is_alphabetic() || (c == '_') => {
                    let (token, remainder) = self.remainder.split_at(
                        self.remainder
                            .find(|c: char| !(c.is_alphanumeric() || (c == '_')))
                            .unwrap_or(self.remainder.len()),
                    );
                    if let Some(i) = token.find(char::is_uppercase) {
                        return Some(Err(ParseTokenError::CapsInImproperIdent(token, i)));
                    }
                    Ok((
                        Token::new_auto_span(
                            match token {
                                "if" => TokenType::Keyword(Keyword::If),
                                "else" => TokenType::Keyword(Keyword::Else),
                                "match" => TokenType::Keyword(Keyword::Match),
                                "loop" => TokenType::Keyword(Keyword::Loop),
                                "let" => TokenType::Keyword(Keyword::Let),
                                "type" => TokenType::Keyword(Keyword::Type),
                                "class" => TokenType::Keyword(Keyword::Class),
                                "ret" => TokenType::Keyword(Keyword::Ret),
                                "where" => TokenType::Keyword(Keyword::Where),
                                "miguel" => TokenType::Keyword(Keyword::Miguel),
                                "kyasig" => TokenType::Keyword(Keyword::Kyasig),
                                "claim" => TokenType::Keyword(Keyword::Claim),
                                "cardinality" => TokenType::Keyword(Keyword::Cardinality),
                                "bytes" => TokenType::Keyword(Keyword::Bytes),
                                "bits" => TokenType::Keyword(Keyword::Bits),
                                "fn" => TokenType::Keyword(Keyword::Fn),
                                // Underscore Punct
                                "_" => TokenType::Punct(Punct::Underscore),
                                _ => TokenType::Ident,
                            },
                            token,
                            self.line_column,
                        ),
                        remainder,
                    ))
                }
                (c, _) => Err(ParseTokenError::InvalidChar(
                    c,
                    &self.remainder[..c.len_utf8()],
                )),
            }
            .map(|(token, remainder)| {
                (self.line_column, self.remainder) = (token.span.end, remainder);
                token
            }),
        )
    }
}

impl<'a> Iterator for SplitTokens<'a> {
    type Item = Result<Token<'a>, ParseTokenError<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        let result = self.next_token()?;
        if let Err(error) = &result {
            let len = match error {
                ParseTokenError::InvalidChar(c, _) => c.len_utf8(),
                ParseTokenError::CapsInImproperIdent(token, _)
                | ParseTokenError::UnderscoreInProper(token, _) => token.len(),
                _ => self.remainder.len(),
            };
            let (invalid, remainder) = self.remainder.split_at(len);
            self.line_column = Token::new_auto_span(TokenType::Ident, invalid, self.line_column)
                .span
                .end;
            self.remainder = remainder;
        }
        Some(result)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some(self.remainder.len()))
    }
}

impl FusedIterator for SplitTokens<'_> {}

/// Splits source into borrowed tokens, preserving literal text and source spans.
/// Leading numeric signs are separate operators; quoted literals include their delimiters.
#[must_use]
pub fn split_tokens(string: &str) -> SplitTokens<'_> {
    SplitTokens::new(string, string, LineColumn::new(0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_preserves_token_positions_and_contents() {
        let tokens = split_tokens("  α \n  beta \n")
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(tokens[0].span, Span::new((0, 2).into(), (0, 3).into()));
        assert_eq!(tokens[1].span, Span::new((1, 2).into(), (1, 6).into()));
        let comment = split_tokens("// text  \n  ").next().unwrap().unwrap();
        assert_eq!(comment.lexeme, "// text  ");
        assert_eq!(
            split_tokens("\"unfinished \n  ").next(),
            Some(Err(ParseTokenError::UnterminatedStrLit))
        );
    }

    #[test]
    fn errors_consume_invalid_input_and_allow_recovery() {
        let mut tokens = split_tokens("? éBad Bad_name ok");
        assert_eq!(
            tokens.next(),
            Some(Err(ParseTokenError::InvalidChar('?', "?")))
        );
        assert_eq!(
            tokens.next(),
            Some(Err(ParseTokenError::CapsInImproperIdent("éBad", 2)))
        );
        assert_eq!(
            tokens.next(),
            Some(Err(ParseTokenError::UnderscoreInProper("Bad_name", 3)))
        );
        let token = tokens.next().unwrap().unwrap();
        assert_eq!(token.lexeme, "ok");
        assert_eq!(token.span.start, LineColumn::new(0, 16));
        assert_eq!(tokens.next(), None);
        assert_eq!(tokens.next(), None);
    }

    #[test]
    fn unterminated_literals_error_once() {
        for (input, error) in [
            ("\"unfinished", ParseTokenError::UnterminatedStrLit),
            ("'unfinished", ParseTokenError::UnterminatedChrLit),
            (r#""escaped\""#, ParseTokenError::UnterminatedStrLit),
            (r"'escaped\'", ParseTokenError::UnterminatedChrLit),
            ("\"trailing\\", ParseTokenError::UnterminatedStrLit),
            ("'trailing\\", ParseTokenError::UnterminatedChrLit),
        ] {
            let mut tokens = split_tokens(input);
            assert_eq!(tokens.next(), Some(Err(error)));
            assert_eq!(
                tokens.line_column(),
                LineColumn::new(0, input.chars().count())
            );
            assert_eq!(tokens.remainder(), "");
            assert_eq!(tokens.size_hint(), (0, Some(0)));
            assert_eq!(tokens.next(), None);
            assert_eq!(tokens.next(), None);
        }
    }

    #[test]
    fn escapes_are_decoded_or_rejected() {
        assert_eq!(parse_escapes("plain"), Ok(Cow::Borrowed("plain")));
        assert_eq!(parse_escapes(r#"\n\t\0\\\"\'"#).unwrap(), "\n\t\0\\\"'");
        assert_eq!(parse_escapes("a\\\nb").unwrap(), "ab");
        assert_eq!(parse_escapes("trailing\\"), Err(ParseEscapesError('\\')));
        assert_eq!(parse_escapes(r"\x"), Err(ParseEscapesError('x')));
    }

    #[test]
    fn signs_are_separate_from_numbers() {
        let int = TokenType::Literal(Literal::DecInt);
        let non_int = TokenType::Literal(Literal::NonInt);
        let plus = TokenType::Punct(Punct::Plus);
        let minus = TokenType::Punct(Punct::Minus);
        for (input, expected) in [
            ("-42", vec![(minus, "-"), (int, "42")]),
            ("+0_01.20", vec![(plus, "+"), (non_int, "0_01.20")]),
            (
                "a-1+2",
                vec![
                    (TokenType::Ident, "a"),
                    (minus, "-"),
                    (int, "1"),
                    (plus, "+"),
                    (int, "2"),
                ],
            ),
            (
                "1+-2",
                vec![(int, "1"), (plus, "+"), (minus, "-"), (int, "2")],
            ),
            (
                "--3 ++4",
                vec![
                    (TokenType::Punct(Punct::MinusMinus), "--"),
                    (int, "3"),
                    (TokenType::Punct(Punct::PlusPlus), "++"),
                    (int, "4"),
                ],
            ),
        ] {
            let tokens = split_tokens(input).collect::<Result<Vec<_>, _>>().unwrap();
            assert_eq!(
                tokens
                    .iter()
                    .map(|t| (t.token_type, t.lexeme))
                    .collect::<Vec<_>>(),
                expected,
                "{input:?}"
            );
        }
    }

    #[test]
    fn numbers_keep_their_source_lexemes() {
        for (input, literal) in [
            ("0", Literal::DecInt),
            ("000_123", Literal::DecInt),
            (
                "99999999999999999999999999999999999999999999999999",
                Literal::DecInt,
            ),
            ("1__2_", Literal::DecInt),
            ("001_2.030_0", Literal::NonInt),
            (
                "9.99999999999999999999999999999999999999999999999999",
                Literal::NonInt,
            ),
        ] {
            let mut tokens = split_tokens(input);
            let token = tokens.next().unwrap().unwrap();
            assert_eq!(token.token_type, TokenType::Literal(literal));
            assert_eq!(token.lexeme, input);
            assert_eq!(token.lexeme.as_ptr(), input.as_ptr());
            assert_eq!(
                token.span,
                Span::new((0, 0).into(), (0, input.len()).into())
            );
            assert_eq!(tokens.next(), None);
        }
    }

    #[test]
    fn decimal_points_leave_punctuation_and_identifiers_intact() {
        let int = TokenType::Literal(Literal::DecInt);
        let dot = TokenType::Punct(Punct::Dot);
        for (input, expected) in [
            (
                "123.count_ones",
                vec![(int, "123"), (dot, "."), (TokenType::Ident, "count_ones")],
            ),
            ("1.", vec![(int, "1"), (dot, ".")]),
            (".5", vec![(dot, "."), (int, "5")]),
            ("1..2", vec![(int, "1"), (dot, "."), (dot, "."), (int, "2")]),
            (
                "1._2",
                vec![(int, "1"), (dot, "."), (TokenType::Ident, "_2")],
            ),
            ("12é", vec![(int, "12"), (TokenType::Ident, "é")]),
            (
                "1.25.3",
                vec![
                    (TokenType::Literal(Literal::NonInt), "1.25"),
                    (dot, "."),
                    (int, "3"),
                ],
            ),
        ] {
            let tokens = split_tokens(input).collect::<Result<Vec<_>, _>>().unwrap();
            assert_eq!(
                tokens
                    .iter()
                    .map(|t| (t.token_type, t.lexeme))
                    .collect::<Vec<_>>(),
                expected,
                "{input:?}"
            );
        }
    }

    #[test]
    fn signed_expressions_have_separate_source_spans() {
        let input = "-12 +3.0\n-004";
        let tokens = split_tokens(input).collect::<Result<Vec<_>, _>>().unwrap();
        let expected = [
            ("-", (0, 0), (0, 1), 0),
            ("12", (0, 1), (0, 3), 1),
            ("+", (0, 4), (0, 5), 4),
            ("3.0", (0, 5), (0, 8), 5),
            ("-", (1, 0), (1, 1), 9),
            ("004", (1, 1), (1, 4), 10),
        ];
        assert_eq!(tokens.len(), expected.len());
        for (token, (lexeme, start, end, offset)) in tokens.iter().zip(expected) {
            assert_eq!(token.lexeme, lexeme);
            assert_eq!(token.span, Span::new(start.into(), end.into()));
            assert_eq!(token.lexeme.as_ptr(), input[offset..].as_ptr());
        }
    }

    #[test]
    fn quoted_literals_remain_raw_even_with_invalid_escapes() {
        let input = r#""a\n\"b\\c\q" '\n' '\'' '\\' '\q' '' 'ab' "é""#;
        let expected = [
            r#""a\n\"b\\c\q""#,
            r"'\n'",
            r"'\''",
            r"'\\'",
            r"'\q'",
            "''",
            "'ab'",
            "\"é\"",
        ];
        let tokens = split_tokens(input).collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(tokens.len(), expected.len());
        let mut offset = 0;
        for (token, lexeme) in tokens.iter().zip(expected) {
            let literal = if lexeme.starts_with('"') {
                Literal::String
            } else {
                Literal::Character
            };
            assert_eq!(token.token_type, TokenType::Literal(literal));
            assert_eq!(token.lexeme, lexeme);
            offset += input[offset..].find(lexeme).unwrap();
            assert_eq!(token.lexeme.as_ptr(), input[offset..].as_ptr());
            offset += lexeme.len();
        }
    }

    #[test]
    fn escaped_delimiters_and_backslashes_preserve_boundaries() {
        for (input, lexeme) in [
            (r#""a\\" tail"#, r#""a\\""#),
            (r#""a\"b" tail"#, r#""a\"b""#),
            (r"'\\' tail", r"'\\'"),
            (r"'\'' tail", r"'\''"),
        ] {
            let tokens = split_tokens(input).collect::<Result<Vec<_>, _>>().unwrap();
            assert_eq!(tokens.len(), 2);
            assert_eq!(tokens[0].lexeme, lexeme);
            assert_eq!(tokens[1].lexeme, "tail");
        }
    }

    #[test]
    fn multiline_literals_count_source_characters() {
        let input = "\"é\\\nβ\" '\\\n字' end";
        let tokens = split_tokens(input).collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(tokens.len(), 3);
        assert_eq!(tokens[0].lexeme, "\"é\\\nβ\"");
        assert_eq!(tokens[0].span, Span::new((0, 0).into(), (1, 2).into()));
        assert_eq!(tokens[1].lexeme, "'\\\n字'");
        assert_eq!(tokens[1].span, Span::new((1, 3).into(), (2, 2).into()));
        assert_eq!(tokens[2].span, Span::new((2, 3).into(), (2, 6).into()));
    }

    #[test]
    fn errors_recover_before_operators_and_raw_literals() {
        let mut tokens = split_tokens("😀-12\n+\"\\q\"");
        assert_eq!(
            tokens.next(),
            Some(Err(ParseTokenError::InvalidChar('😀', "😀")))
        );
        assert_eq!(tokens.remainder(), "-12\n+\"\\q\"");
        let tokens = tokens.collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(
            tokens.iter().map(|t| t.lexeme).collect::<Vec<_>>(),
            ["-", "12", "+", "\"\\q\""]
        );
        assert_eq!(tokens[0].span, Span::new((0, 1).into(), (0, 2).into()));
        assert_eq!(tokens[1].span, Span::new((0, 2).into(), (0, 4).into()));
        assert_eq!(tokens[2].span, Span::new((1, 0).into(), (1, 1).into()));
        assert_eq!(tokens[3].span, Span::new((1, 1).into(), (1, 5).into()));
    }
}
