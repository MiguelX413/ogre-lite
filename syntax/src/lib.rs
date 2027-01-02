//! Shared source positions, lexical token types, and lint levels.

mod impls;
mod lints;

pub use lints::{Lint, LintLevel, LintLevels, Severity};

#[derive(Copy, Clone, Default, Debug, Eq, Hash, PartialEq)]
pub struct Span {
    pub start: LineColumn,
    pub end: LineColumn,
    /// Inclusive UTF-8 byte offset into the original source.
    pub byte_start: usize,
    /// Exclusive UTF-8 byte offset into the original source.
    pub byte_end: usize,
}

impl Span {
    #[must_use]
    pub fn new(start: LineColumn, end: LineColumn, byte_start: usize, byte_end: usize) -> Self {
        Self {
            start,
            end,
            byte_start,
            byte_end,
        }
    }
}

#[derive(Copy, Clone, Default, Debug, Eq, Hash, PartialEq)]
pub struct LineColumn {
    pub line: usize,
    pub column: usize,
}

impl LineColumn {
    #[must_use]
    pub fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }

    /// Advances over a source segment, counting CRLF as one line break.
    /// Segment boundaries must not split a CRLF pair.
    pub fn advance(&mut self, text: &str) {
        let mut previous_cr = false;
        for c in text.chars() {
            match c {
                '\r' => {
                    self.line += 1;
                    self.column = 0;
                }
                '\n' => {
                    self.line += usize::from(!previous_cr);
                    self.column = 0;
                }
                _ => self.column += 1,
            }
            previous_cr = c == '\r';
        }
    }
}

impl From<(usize, usize)> for LineColumn {
    fn from((line, column): (usize, usize)) -> Self {
        Self { line, column }
    }
}

impl From<LineColumn> for (usize, usize) {
    fn from(line_column: LineColumn) -> Self {
        (line_column.line, line_column.column)
    }
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub struct Token<'a> {
    pub token_type: TokenType,
    pub lexeme: &'a str,
    pub span: Span,
}

impl<'a> Token<'a> {
    #[must_use]
    pub fn new(token_type: TokenType, lexeme: &'a str, span: Span) -> Self {
        Self {
            token_type,
            lexeme,
            span,
        }
    }

    #[must_use]
    pub fn new_auto_span(
        token_type: TokenType,
        lexeme: &'a str,
        mut line_column: LineColumn,
        byte_start: usize,
    ) -> Self {
        let start = line_column;
        line_column.advance(lexeme);
        Self {
            token_type,
            lexeme,
            span: Span::new(start, line_column, byte_start, byte_start + lexeme.len()),
        }
    }
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum TokenType {
    Keyword(Keyword),
    Ident {
        uppercase: Option<usize>,
    },
    ProperIdent {
        underscore: Option<usize>,
    },
    /// `$`, or more of them for higher universes.
    Universe,
    /// A name in a universe above types, such as `$Wrapper`.
    UniverseIdent {
        lowercase: Option<usize>,
        underscore: Option<usize>,
    },
    Literal(Literal),
    Punct(Punct),
    Delimiter(Delimiter),
    Comment(Comment),
    Unknown,
    Eof,
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum Keyword {
    If,
    Then,
    Else,
    Match,
    Loop,
    Let,
    Type,
    Class,
    Ret,
    Where,
    Is,
    Claim,
    Trust,
    Cardinality,
    Bytes,
    Bits,
    Const,
    Instance,
}

impl Keyword {
    pub const ALL: [Self; 18] = [
        Self::If,
        Self::Then,
        Self::Else,
        Self::Match,
        Self::Loop,
        Self::Let,
        Self::Type,
        Self::Class,
        Self::Ret,
        Self::Where,
        Self::Is,
        Self::Claim,
        Self::Trust,
        Self::Cardinality,
        Self::Bytes,
        Self::Bits,
        Self::Const,
        Self::Instance,
    ];
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum Base {
    Binary,
    Octal,
    Decimal,
    Hexadecimal,
}

impl Base {
    #[must_use]
    pub const fn radix(self) -> u32 {
        match self {
            Self::Binary => 2,
            Self::Octal => 8,
            Self::Decimal => 10,
            Self::Hexadecimal => 16,
        }
    }
}

/// First issue offsets in bytes relative to the literal. None means no issue.
/// Missing digits are reported at the end of their digit body.
#[derive(Copy, Clone, Default, Debug, Eq, Hash, PartialEq)]
pub struct NumericIssues {
    /// End of the integer digit body when it contains no valid digit.
    pub empty_digits: Option<usize>,
    /// End of an exponent body that contains no valid decimal digit.
    pub empty_exponent: Option<usize>,
    /// First invalid digit or attached ASCII identifier character.
    pub invalid_digit: Option<usize>,
    /// First underscore that does not separate two valid digits.
    pub invalid_underscore: Option<usize>,
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum Literal {
    Character {
        unterminated: Option<usize>,
        line_break: Option<usize>,
    },
    String {
        unterminated: Option<usize>,
    },
    Int {
        base: Base,
        issues: NumericIssues,
    },
    Float {
        base: Base,
        issues: NumericIssues,
    },
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum Punct {
    Assign,
    PlusPlus,
    MinusMinus,
    Plus,
    Minus,
    Star,
    Slash,
    StarStar,
    Percent,
    Caret,
    Not,
    And,
    Or,
    AndAnd,
    OrOr,
    Shl,
    Shr,
    Eq,
    EqEq,
    NotEq,
    Gt,
    Lt,
    Ge,
    Le,
    At,
    Underscore,
    Dot,
    Comma,
    Semi,
    Colon,
    ColonColon,
    RArrow,
    FatArrow,
    Tilde,
    ForAll,
    Exists,
    PlusPercent,
    PlusPipe,
    MinusPipe,
    MinusPercent,
    StarPercent,
    StarPipe,
    ShlPipe,
    Product,
    Coproduct,
    Bind,
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum Delimiter {
    CurlyLeft,
    CurlyRight,
    SquareLeft,
    SquareRight,
    ParLeft,
    ParRight,
}

#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
pub enum Comment {
    Line {
        doc: bool,
    },
    Block {
        doc: bool,
        unterminated: Option<usize>,
    },
}
