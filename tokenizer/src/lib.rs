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
    /// Raw literal, radix, and byte offset of the invalid digit.
    InvalidRadixDigit(&'a str, u32, usize),
    /// Raw literal and radix when the prefix is followed by no digits.
    MissingRadixDigits(&'a str, u32),
    /// Raw literal and byte offset of a misplaced underscore.
    InvalidNumericUnderscore(&'a str, usize),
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
            Self::InvalidRadixDigit(token, radix, i) => {
                write!(f, "Invalid base-{radix} digit in {token:?} at pos {i}")
            }
            Self::MissingRadixDigits(token, radix) => {
                write!(f, "Missing base-{radix} digits in {token:?}")
            }
            Self::InvalidNumericUnderscore(token, i) => {
                write!(f, "Misplaced underscore in {token:?} at pos {i}")
            }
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
        let (token, remainder) = $self.remainder.split_at(($char).len_utf8());
        Ok((
            Token::new_auto_span(
                $token_type,
                token,
                $self.line_column,
                $self.original.len() - $self.remainder.len(),
            ),
            remainder,
        ))
    }};
    ($char1:expr, $char2:expr, $token_type:expr, $self:expr) => {{
        let (token, remainder) = $self
            .remainder
            .split_at(($char1).len_utf8() + ($char2).len_utf8());
        Ok((
            Token::new_auto_span(
                $token_type,
                token,
                $self.line_column,
                $self.original.len() - $self.remainder.len(),
            ),
            remainder,
        ))
    }};
    ($char1:expr, $char2:expr, $char3:expr, $token_type:expr, $self:expr) => {{
        let (token, remainder) = $self
            .remainder
            .split_at(($char1).len_utf8() + ($char2).len_utf8() + ($char3).len_utf8());
        Ok((
            Token::new_auto_span(
                $token_type,
                token,
                $self.line_column,
                $self.original.len() - $self.remainder.len(),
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
        let remainder = self.remainder.trim_start_matches(char::is_whitespace);
        let skipped = self.remainder.len() - remainder.len();
        self.line_column.advance(&self.remainder[..skipped]);
        self.remainder = remainder;

        let mut chars = self.remainder.chars();
        Some(
            match (chars.next()?, chars.next().map(|c| (c, chars.next()))) {
                // Radix-prefixed integer literals
                sp!('0', prefix @ ('x' | 'X' | 'b' | 'B' | 'o' | 'O')) => {
                    let (radix, lit) = match prefix {
                        'x' | 'X' => (16, Literal::HexInt),
                        'b' | 'B' => (2, Literal::BinInt),
                        _ => (8, Literal::OctInt),
                    };
                    let end = self.remainder[2..]
                        .find(|c: char| c == '不' || !(c.is_alphanumeric() || c == '_'))
                        .map_or(self.remainder.len(), |i| i + 2);
                    let (token, remainder) = self.remainder.split_at(end);
                    let digits = &token[2..];
                    if let Some(i) = digits.find(|c: char| c != '_' && !c.is_digit(radix)) {
                        return Some(Err(ParseTokenError::InvalidRadixDigit(token, radix, i + 2)));
                    }
                    if digits.chars().all(|c| c == '_') {
                        return Some(Err(ParseTokenError::MissingRadixDigits(token, radix)));
                    }
                    if digits.starts_with('_') {
                        return Some(Err(ParseTokenError::InvalidNumericUnderscore(token, 2)));
                    }
                    if let Some(i) = digits.find("__") {
                        return Some(Err(ParseTokenError::InvalidNumericUnderscore(token, i + 2)));
                    }
                    if digits.ends_with('_') {
                        return Some(Err(ParseTokenError::InvalidNumericUnderscore(
                            token,
                            token.len() - 1,
                        )));
                    }
                    Ok((
                        Token::new_auto_span(
                            TokenType::Literal(lit),
                            token,
                            self.line_column,
                            self.original.len() - self.remainder.len(),
                        ),
                        remainder,
                    ))
                }
                // Decimal literals
                sp!('0'..='9') => {
                    let mut char_indices = self.remainder.char_indices();
                    let (i, lit) =
                        match char_indices.find(|&(_, c)| !(c.is_ascii_digit() || c == '_')) {
                            Some((i, '.'))
                                if self.remainder[i + 1..]
                                    .trim_start_matches('_')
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
                    if let Some((i, _)) = token.char_indices().find(|&(i, c)| {
                        c == '_'
                            && (i + 1 == token.len()
                                || token[..i].ends_with('.')
                                || token[i + 1..].starts_with('.')
                                || token[i + 1..].starts_with('_'))
                    }) {
                        return Some(Err(ParseTokenError::InvalidNumericUnderscore(token, i)));
                    }
                    Ok((
                        Token::new_auto_span(
                            TokenType::Literal(lit),
                            token,
                            self.line_column,
                            self.original.len() - self.remainder.len(),
                        ),
                        remainder,
                    ))
                }
                // Comments
                sp!('/', '/', '/') => {
                    let (token, remainder) = self.remainder.split_at(
                        self.remainder
                            .find(['\r', '\n'])
                            .unwrap_or(self.remainder.len()),
                    );
                    Ok((
                        Token::new_auto_span(
                            TokenType::Comment(Comment::DocComment),
                            token,
                            self.line_column,
                            self.original.len() - self.remainder.len(),
                        ),
                        remainder,
                    ))
                }
                sp!('/', '/') => {
                    let (token, remainder) = self.remainder.split_at(
                        self.remainder
                            .find(['\r', '\n'])
                            .unwrap_or(self.remainder.len()),
                    );
                    Ok((
                        Token::new_auto_span(
                            TokenType::Comment(Comment::Comment),
                            token,
                            self.line_column,
                            self.original.len() - self.remainder.len(),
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
                            self.original.len() - self.remainder.len(),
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
                            self.original.len() - self.remainder.len(),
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
                        Token::new_auto_span(
                            TokenType::ProperIdent,
                            token,
                            self.line_column,
                            self.original.len() - self.remainder.len(),
                        ),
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
                            self.original.len() - self.remainder.len(),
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
                | ParseTokenError::UnderscoreInProper(token, _)
                | ParseTokenError::InvalidRadixDigit(token, _, _)
                | ParseTokenError::MissingRadixDigits(token, _)
                | ParseTokenError::InvalidNumericUnderscore(token, _) => token.len(),
                _ => self.remainder.len(),
            };
            let (invalid, remainder) = self.remainder.split_at(len);
            self.line_column = Token::new_auto_span(
                TokenType::Ident,
                invalid,
                self.line_column,
                self.original.len() - self.remainder.len(),
            )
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
/// Integer prefixes `0x`, `0b`, and `0o` are case-insensitive.
/// A single underscore may separate digits; it cannot border a prefix or decimal point.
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
        assert_eq!(
            tokens[0].span,
            Span::new((0, 2).into(), (0, 3).into(), 2, 4)
        );
        assert_eq!(
            tokens[1].span,
            Span::new((1, 2).into(), (1, 6).into(), 8, 12)
        );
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
            ("1_2", Literal::DecInt),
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
                Span::new((0, 0).into(), (0, input.len()).into(), 0, input.len())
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
                "1._field",
                vec![(int, "1"), (dot, "."), (TokenType::Ident, "_field")],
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
            assert_eq!(
                token.span,
                Span::new(start.into(), end.into(), offset, offset + lexeme.len())
            );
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
        assert_eq!(
            tokens[0].span,
            Span::new((0, 0).into(), (1, 2).into(), 0, 8)
        );
        assert_eq!(tokens[1].lexeme, "'\\\n字'");
        assert_eq!(
            tokens[1].span,
            Span::new((1, 3).into(), (2, 2).into(), 9, 16)
        );
        assert_eq!(
            tokens[2].span,
            Span::new((2, 3).into(), (2, 6).into(), 17, 20)
        );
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
        assert_eq!(
            tokens[0].span,
            Span::new((0, 1).into(), (0, 2).into(), 4, 5)
        );
        assert_eq!(
            tokens[1].span,
            Span::new((0, 2).into(), (0, 4).into(), 5, 7)
        );
        assert_eq!(
            tokens[2].span,
            Span::new((1, 0).into(), (1, 1).into(), 8, 9)
        );
        assert_eq!(
            tokens[3].span,
            Span::new((1, 1).into(), (1, 5).into(), 9, 13)
        );
    }

    #[test]
    fn radix_literals_keep_raw_lexemes() {
        for (input, literal) in [
            ("0x0", Literal::HexInt),
            ("0XDEad_beEF", Literal::HexInt),
            ("0xDEad_beEF", Literal::HexInt),
            ("0xF_f", Literal::HexInt),
            (
                "0xffffffffffffffffffffffffffffffffffffffffffffffff",
                Literal::HexInt,
            ),
            ("0b0", Literal::BinInt),
            ("0B10_01", Literal::BinInt),
            ("0b0010_1101", Literal::BinInt),
            ("0b1_0", Literal::BinInt),
            ("0o0", Literal::OctInt),
            ("0O007_654", Literal::OctInt),
            ("0o007_654_321", Literal::OctInt),
            ("0o7_0", Literal::OctInt),
        ] {
            let mut tokens = split_tokens(input);
            let token = tokens.next().unwrap().unwrap();
            assert_eq!(token.token_type, TokenType::Literal(literal));
            assert_eq!(token.lexeme, input);
            assert_eq!(token.lexeme.as_ptr(), input.as_ptr());
            assert_eq!(
                token.span,
                Span::new((0, 0).into(), (0, input.len()).into(), 0, input.len())
            );
            assert_eq!(tokens.next(), None);
        }
    }

    #[test]
    fn radix_literals_reject_invalid_digits() {
        for (input, radix, offset) in [
            ("0b2", 2, 2),
            ("0b102foo", 2, 4),
            ("0B102foo", 2, 4),
            ("0O89", 8, 2),
            ("0Xg", 16, 2),
            ("0b10_2", 2, 5),
            ("0b١", 2, 2),
            ("0o8", 8, 2),
            ("0o79", 8, 3),
            ("0o7A", 8, 3),
            ("0xG", 16, 2),
            ("0x1g", 16, 3),
            ("0x_é", 16, 3),
            ("0x0x1", 16, 3),
        ] {
            let mut tokens = split_tokens(input);
            assert_eq!(
                tokens.next(),
                Some(Err(ParseTokenError::InvalidRadixDigit(
                    input, radix, offset
                )))
            );
            assert_eq!(tokens.remainder(), "");
            assert_eq!(
                tokens.line_column(),
                LineColumn::new(0, input.chars().count())
            );
            assert_eq!(tokens.next(), None);
            assert_eq!(tokens.next(), None);
        }
    }

    #[test]
    fn radix_literals_require_a_digit() {
        for (input, radix) in [
            ("0x", 16),
            ("0X", 16),
            ("0B", 2),
            ("0O", 8),
            ("0x___", 16),
            ("0b", 2),
            ("0b___", 2),
            ("0o", 8),
            ("0o___", 8),
        ] {
            let mut tokens = split_tokens(input);
            assert_eq!(
                tokens.next(),
                Some(Err(ParseTokenError::MissingRadixDigits(input, radix)))
            );
            assert_eq!(tokens.line_column(), LineColumn::new(0, input.len()));
            assert_eq!(tokens.remainder(), "");
            assert_eq!(tokens.next(), None);
        }
    }

    #[test]
    fn radix_literals_leave_operators_and_delimiters_intact() {
        let hex = TokenType::Literal(Literal::HexInt);
        let bin = TokenType::Literal(Literal::BinInt);
        let oct = TokenType::Literal(Literal::OctInt);
        for (input, expected) in [
            (
                "0xFF.foo",
                vec![
                    (hex, "0xFF"),
                    (TokenType::Punct(Punct::Dot), "."),
                    (TokenType::Ident, "foo"),
                ],
            ),
            (
                "0b1.0",
                vec![
                    (bin, "0b1"),
                    (TokenType::Punct(Punct::Dot), "."),
                    (TokenType::Literal(Literal::DecInt), "0"),
                ],
            ),
            (
                "0o7+0x1",
                vec![
                    (oct, "0o7"),
                    (TokenType::Punct(Punct::Plus), "+"),
                    (hex, "0x1"),
                ],
            ),
            (
                "(0xA)[0b1]",
                vec![
                    (TokenType::Delimiter(Delimiter::ParLeft), "("),
                    (hex, "0xA"),
                    (TokenType::Delimiter(Delimiter::ParRight), ")"),
                    (TokenType::Delimiter(Delimiter::SquareLeft), "["),
                    (bin, "0b1"),
                    (TokenType::Delimiter(Delimiter::SquareRight), "]"),
                ],
            ),
            (
                "0b1不0o7",
                vec![
                    (bin, "0b1"),
                    (TokenType::Punct(Punct::Not), "不"),
                    (oct, "0o7"),
                ],
            ),
            (
                "0xF// hi",
                vec![
                    (hex, "0xF"),
                    (TokenType::Comment(Comment::Comment), "// hi"),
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
    fn radix_literal_signs_and_spans_are_separate() {
        let input = "-0xFF+0b10\n0o7-3";
        let tokens = split_tokens(input).collect::<Result<Vec<_>, _>>().unwrap();
        let expected = [
            (TokenType::Punct(Punct::Minus), "-", (0, 0), (0, 1)),
            (TokenType::Literal(Literal::HexInt), "0xFF", (0, 1), (0, 5)),
            (TokenType::Punct(Punct::Plus), "+", (0, 5), (0, 6)),
            (TokenType::Literal(Literal::BinInt), "0b10", (0, 6), (0, 10)),
            (TokenType::Literal(Literal::OctInt), "0o7", (1, 0), (1, 3)),
            (TokenType::Punct(Punct::Minus), "-", (1, 3), (1, 4)),
            (TokenType::Literal(Literal::DecInt), "3", (1, 4), (1, 5)),
        ];
        assert_eq!(tokens.len(), expected.len());
        for (token, (kind, lexeme, start, end)) in tokens.iter().zip(expected) {
            assert_eq!(token.token_type, kind);
            assert_eq!(token.lexeme, lexeme);
            assert_eq!(
                token.span,
                Span::new(
                    start.into(),
                    end.into(),
                    if start.0 == 0 { start.1 } else { 11 + start.1 },
                    if end.0 == 0 { end.1 } else { 11 + end.1 }
                )
            );
        }
    }

    #[test]
    fn radix_errors_recover_at_the_end_of_the_literal() {
        let mut tokens = split_tokens("-0b102+0x2A\n0o_ -5");
        assert_eq!(tokens.next().unwrap().unwrap().lexeme, "-");
        assert_eq!(
            tokens.next(),
            Some(Err(ParseTokenError::InvalidRadixDigit("0b102", 2, 4)))
        );
        assert_eq!(tokens.remainder(), "+0x2A\n0o_ -5");
        assert_eq!(tokens.line_column(), LineColumn::new(0, 6));
        let plus = tokens.next().unwrap().unwrap();
        assert_eq!(plus.token_type, TokenType::Punct(Punct::Plus));
        assert_eq!(plus.span, Span::new((0, 6).into(), (0, 7).into(), 6, 7));
        let hex = tokens.next().unwrap().unwrap();
        assert_eq!(hex.lexeme, "0x2A");
        assert_eq!(hex.span, Span::new((0, 7).into(), (0, 11).into(), 7, 11));
        assert_eq!(
            tokens.next(),
            Some(Err(ParseTokenError::MissingRadixDigits("0o_", 8)))
        );
        assert_eq!(tokens.line_column(), LineColumn::new(1, 3));
        let minus = tokens.next().unwrap().unwrap();
        assert_eq!(minus.token_type, TokenType::Punct(Punct::Minus));
        assert_eq!(minus.span, Span::new((1, 4).into(), (1, 5).into(), 16, 17));
        assert_eq!(tokens.next().unwrap().unwrap().lexeme, "5");
        assert_eq!(tokens.next(), None);
    }

    #[test]
    fn empty_radix_prefix_does_not_consume_punctuation() {
        let mut tokens = split_tokens("0x.5;0b+1;0o)");
        for (prefix, radix, suffix) in [
            ("0x", 16, vec![".", "5", ";"]),
            ("0b", 2, vec!["+", "1", ";"]),
            ("0o", 8, vec![")"]),
        ] {
            assert_eq!(
                tokens.next(),
                Some(Err(ParseTokenError::MissingRadixDigits(prefix, radix)))
            );
            for lexeme in suffix {
                assert_eq!(tokens.next().unwrap().unwrap().lexeme, lexeme);
            }
        }
        assert_eq!(tokens.next(), None);
    }

    #[test]
    fn numeric_underscores_cannot_border_prefixes_points_or_ends() {
        for (input, offset) in [
            ("1_", 1),
            ("1__", 1),
            ("1_.2", 1),
            ("1._2", 2),
            ("1.__2", 2),
            ("1.2_", 3),
            ("1_2.3__", 5),
            ("0x_FF", 2),
            ("0XFF_", 4),
            ("0b_10", 2),
            ("0B10_", 4),
            ("0o_70", 2),
            ("0O70_", 4),
        ] {
            let mut tokens = split_tokens(input);
            assert_eq!(
                tokens.next(),
                Some(Err(ParseTokenError::InvalidNumericUnderscore(
                    input, offset
                ))),
                "{input:?}"
            );
            assert_eq!(tokens.remainder(), "");
            assert_eq!(tokens.line_column(), LineColumn::new(0, input.len()));
            assert_eq!(tokens.next(), None);
        }
    }

    #[test]
    fn single_internal_underscores_are_preserved() {
        for (input, literal) in [
            ("1_000", Literal::DecInt),
            ("1_000.25_0", Literal::NonInt),
            ("0XF_f", Literal::HexInt),
            ("0B1_0", Literal::BinInt),
            ("0O7_0", Literal::OctInt),
        ] {
            let mut tokens = split_tokens(input);
            let token = tokens.next().unwrap().unwrap();
            assert_eq!(token.token_type, TokenType::Literal(literal));
            assert_eq!(token.lexeme, input);
            assert_eq!(token.lexeme.as_ptr(), input.as_ptr());
            assert_eq!(tokens.next(), None);
        }
    }

    #[test]
    fn numeric_underscore_errors_preserve_following_tokens_and_spans() {
        let mut tokens = split_tokens("-1._2+0XFF_\n0B10");
        assert_eq!(tokens.next().unwrap().unwrap().lexeme, "-");
        assert_eq!(
            tokens.next(),
            Some(Err(ParseTokenError::InvalidNumericUnderscore("1._2", 2)))
        );
        assert_eq!(tokens.line_column(), LineColumn::new(0, 5));
        assert_eq!(tokens.next().unwrap().unwrap().lexeme, "+");
        assert_eq!(
            tokens.next(),
            Some(Err(ParseTokenError::InvalidNumericUnderscore("0XFF_", 4)))
        );
        assert_eq!(tokens.line_column(), LineColumn::new(0, 11));
        let token = tokens.next().unwrap().unwrap();
        assert_eq!(token.token_type, TokenType::Literal(Literal::BinInt));
        assert_eq!(token.lexeme, "0B10");
        assert_eq!(token.span, Span::new((1, 0).into(), (1, 4).into(), 12, 16));
        assert_eq!(tokens.next(), None);
    }

    #[test]
    fn consecutive_numeric_underscores_are_errors_and_allow_recovery() {
        for (input, offset) in [
            ("1__000", 1),
            ("1___000", 1),
            ("1__000.25", 1),
            ("1.25__0", 4),
            ("0xF__f", 3),
            ("0XF___f", 3),
            ("0b1__0", 3),
            ("0B1___0", 3),
            ("0o7__0", 3),
            ("0O7___0", 3),
        ] {
            let source = format!("{input}+2");
            let mut tokens = split_tokens(&source);
            assert_eq!(
                tokens.next(),
                Some(Err(ParseTokenError::InvalidNumericUnderscore(
                    input, offset
                ))),
                "{input:?}"
            );
            assert_eq!(tokens.remainder(), "+2");
            assert_eq!(tokens.line_column(), LineColumn::new(0, input.len()));
            let plus = tokens.next().unwrap().unwrap();
            assert_eq!(plus.token_type, TokenType::Punct(Punct::Plus));
            let number = tokens.next().unwrap().unwrap();
            assert_eq!(number.token_type, TokenType::Literal(Literal::DecInt));
            assert_eq!(number.lexeme, "2");
            assert_eq!(tokens.next(), None);
        }
    }

    #[test]
    fn spans_track_byte_ranges_and_all_line_endings() {
        let input = " \tα\r\nbeta\rgamma\n+0";
        let tokens = split_tokens(input).collect::<Result<Vec<_>, _>>().unwrap();
        let expected = [
            ("α", (0, 2), (0, 3), 2, 4),
            ("beta", (1, 0), (1, 4), 6, 10),
            ("gamma", (2, 0), (2, 5), 11, 16),
            ("+", (3, 0), (3, 1), 17, 18),
            ("0", (3, 1), (3, 2), 18, 19),
        ];
        assert_eq!(tokens.len(), expected.len());
        for (token, (lexeme, start, end, byte_start, byte_end)) in tokens.iter().zip(expected) {
            assert_eq!(token.lexeme, lexeme);
            assert_eq!(
                token.span,
                Span::new(start.into(), end.into(), byte_start, byte_end)
            );
            assert_eq!(token.lexeme.as_ptr(), input[byte_start..byte_end].as_ptr());
        }
    }

    #[test]
    fn multiline_spans_count_crlf_once() {
        let input = "\"é\r\nβ\ré\n字\"";
        let token = split_tokens(input).next().unwrap().unwrap();
        assert_eq!(token.span, Span::new((0, 0).into(), (3, 2).into(), 0, 15));
        assert_eq!(token.lexeme, input);
    }

    #[test]
    fn line_comments_stop_before_each_line_ending() {
        for ending in ["\n", "\r\n", "\r"] {
            let source = format!("// text  {ending}next");
            let tokens = split_tokens(&source)
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(tokens[0].lexeme, "// text  ");
            assert_eq!(tokens[0].span.byte_end, 9);
            assert_eq!(tokens[1].lexeme, "next");
            assert_eq!(
                tokens[1].span,
                Span::new((1, 0).into(), (1, 4).into(), 9 + ending.len(), source.len())
            );
        }
    }
}
