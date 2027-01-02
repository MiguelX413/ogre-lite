use std::fmt::{Display, Formatter};

use crate::{Delimiter, Keyword, Lint, Punct};

impl Display for Punct {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Assign => write!(f, ":="),
            Self::PlusPlus => write!(f, "++"),
            Self::MinusMinus => write!(f, "--"),
            Self::Plus => write!(f, "+"),
            Self::Minus => write!(f, "-"),
            Self::Star => write!(f, "*"),
            Self::StarStar => write!(f, "**"),
            Self::Slash => write!(f, "/"),
            Self::Percent => write!(f, "%"),
            Self::Caret => write!(f, "^"),
            Self::Not => write!(f, "!"),
            Self::And => write!(f, "&"),
            Self::Or => write!(f, "|"),
            Self::AndAnd => write!(f, "&&"),
            Self::OrOr => write!(f, "||"),
            Self::Shl => write!(f, "<<"),
            Self::Shr => write!(f, ">>"),
            Self::Eq => write!(f, "="),
            Self::EqEq => write!(f, "=="),
            Self::NotEq => write!(f, "!="),
            Self::Gt => write!(f, ">"),
            Self::Lt => write!(f, "<"),
            Self::Ge => write!(f, ">="),
            Self::Le => write!(f, "<="),
            Self::At => write!(f, "@"),
            Self::Underscore => write!(f, "_"),
            Self::Dot => write!(f, "."),
            Self::Comma => write!(f, ","),
            Self::Semi => write!(f, ";"),
            Self::Colon => write!(f, ":"),
            Self::ColonColon => write!(f, "::"),
            Self::RArrow => write!(f, "->"),
            Self::TildeArrow => write!(f, "~>"),
            Self::FatArrow => write!(f, "=>"),
            Self::Tilde => write!(f, "~"),
            Self::ForAll => write!(f, "∀"),
            Self::Exists => write!(f, "∃"),
            Self::PlusPercent => write!(f, "+%"),
            Self::PlusPipe => write!(f, "+|"),
            Self::MinusPercent => write!(f, "-%"),
            Self::MinusPipe => write!(f, "-|"),
            Self::StarPercent => write!(f, "*%"),
            Self::StarPipe => write!(f, "*|"),
            Self::ShlPipe => write!(f, "<<|"),
            Self::Product => write!(f, "×"),
            Self::Coproduct => write!(f, "⨿"),
            Self::Bind => write!(f, ">>="),
        }
    }
}

impl Display for Delimiter {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CurlyLeft => write!(f, "{{"),
            Self::CurlyRight => write!(f, "}}"),
            Self::SquareLeft => write!(f, "["),
            Self::SquareRight => write!(f, "]"),
            Self::ParLeft => write!(f, "("),
            Self::ParRight => write!(f, ")"),
        }
    }
}

impl Display for Keyword {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::If => write!(f, "if"),
            Self::Then => write!(f, "then"),
            Self::Else => write!(f, "else"),
            Self::Match => write!(f, "match"),
            Self::Let => write!(f, "let"),
            Self::Type => write!(f, "type"),
            Self::Class => write!(f, "class"),
            Self::Ret => write!(f, "ret"),
            Self::Where => write!(f, "where"),
            Self::Is => write!(f, "is"),
            Self::Claim => write!(f, "claim"),
            Self::Trust => write!(f, "trust"),
            Self::Unsafe => write!(f, "unsafe"),
            Self::Cardinality => write!(f, "cardinality"),
            Self::Bytes => write!(f, "bytes"),
            Self::Bits => write!(f, "bits"),
            Self::Const => write!(f, "const"),
            Self::Instance => write!(f, "instance"),
        }
    }
}

impl Display for Lint {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::StatementAfterReturn => "nothing after `ret` runs",
            Self::UnusedName => "this name is never used",
            Self::NotChecked => "the types here aren't checked yet",
            Self::DiscardedValue => "nothing uses this value",
            Self::DroppedResult => "nothing uses the result of this step",
            Self::UnreachableClosure => "earlier patterns already cover this one",
            Self::TrustedCondition => "nothing proves this",
        })
    }
}
