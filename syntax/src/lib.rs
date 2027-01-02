//! Tokens, their positions in the source, and lint levels.

mod impls;
mod lints;

pub use lints::{Lint, LintLevel, LintLevels, Severity};

#[derive(Copy, Clone, Default, Debug, Eq, Hash, PartialEq)]
pub struct Span {
    pub start: LineColumn,
    pub end: LineColumn,
    /// The offset of the first byte.
    pub byte_start: usize,
    /// The offset after the last byte.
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

    /// Moves past some text, where CRLF is one line break. The text can't start or end inside one.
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
    Let,
    Type,
    Class,
    Ret,
    Where,
    Is,
    Claim,
    Trust,
    Unsafe,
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
        Self::Let,
        Self::Type,
        Self::Class,
        Self::Ret,
        Self::Where,
        Self::Is,
        Self::Claim,
        Self::Trust,
        Self::Unsafe,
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

/// What is wrong with a number, with the byte offset in it of the first place for each. `None`
/// means that there is no such problem.
#[derive(Copy, Clone, Default, Debug, Eq, Hash, PartialEq)]
pub struct NumericIssues {
    /// Where the digits end, if none of them is valid.
    pub empty_digits: Option<usize>,
    /// Where the exponent ends, if it has no valid digit.
    pub empty_exponent: Option<usize>,
    /// A digit or letter that doesn't belong there.
    pub invalid_digit: Option<usize>,
    /// An underscore that isn't between two valid digits.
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
    TildeArrow,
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
