//! Descriptions of diagnostics, without their positions.

use crate::{DetailKind, Diagnostic, DiagnosticKind, LimitKind};
use std::fmt::{Display, Formatter};

impl Display for LimitKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Depth => "the code is nested too deeply",
            Self::Nodes => "the file is too large",
            Self::Diagnostics => "there are more problems, which aren't shown",
        })
    }
}

impl Display for DetailKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::EmptyDigits => "this number has no digits",
            Self::EmptyExponent => "this exponent has no digits",
            Self::InvalidDigit => "this isn't a digit of the number",
            Self::InvalidUnderscore => "an underscore in a number must be between two digits",
            Self::UppercaseInName => "names of values can't have uppercase letters",
            Self::UnderscoreInProperName => "names of types and kinds can't have underscores",
            Self::LowercaseUniverseName => "an uppercase letter must follow `$` in a name",
            Self::UnterminatedLiteral => "the closing quote is missing",
            Self::CharacterLineBreak => "a character can't span lines",
            Self::UnterminatedComment => "the end of the comment, `*/`, is missing",
            Self::UnknownText => "this text isn't part of the language",
            Self::OpeningDelimiter => "the opening delimiter is here",
        })
    }
}

impl Display for DiagnosticKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::Lexical => "this isn't valid",
            Self::ExpectedExpression => "expected an expression",
            Self::ExpectedMember => "expected a name or position",
            Self::ExpectedPattern => "expected a pattern",
            Self::ExpectedClosure => "expected `pattern => body`",
            Self::ExpectedMatchBody => "expected `{` right after `match`",
            Self::ExpectedClassHead => "expected a class applied to a type, such as `Num(U24)`",
            Self::ExpectedName => "expected a name",
            Self::ExpectedTypeName => "expected the name of a type",
            Self::ExpectedType => "expected a type",
            Self::ExpectedDeclaration => "expected `const`, `type`, `class` or `instance`",
            Self::MissingAssignment => "expected `:=`",
            Self::MissingSemicolon => "expected `;`",
            Self::MissingColon => "expected `:`",
            Self::MissingDot => "expected `.` after the names",
            Self::MissingThen => "expected `then`",
            Self::ExpectedBlock => "expected a block after `@`",
            Self::MisplacedUnsafe => "expected a block or the type of a function after `unsafe`",
            Self::ReturnOutsideAction => "`ret` can only be used directly in `@{ }`",
            Self::BindOutsideAction => "`<-` can only be used directly in `@{ }`",
            Self::MissingComma => "expected `,`",
            Self::SpaceBeforeArgument => "there can't be a space before this delimiter",
            Self::MissingClosing(expected) => return write!(f, "expected `{expected}`"),
            Self::MismatchedClosing { expected, found } => {
                return write!(f, "expected `{expected}`, found `{found}`");
            }
            Self::UnsupportedOperator(operator) => {
                return write!(f, "`{operator}` can't be used here");
            }
            Self::UnexpectedToken => "this can't be used here",
            Self::MisplacedDefault => "only the parts of a class can have a default",
            Self::TrailingInput => "expected nothing after the expression",
            Self::Limit(limit) => return limit.fmt(f),
            Self::Lint(lint) => return lint.fmt(f),
        };
        f.write_str(message)
    }
}

impl Display for Diagnostic {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        if self.kind == DiagnosticKind::Lexical && !self.details.is_empty() {
            for (index, detail) in self.details.iter().enumerate() {
                if index > 0 {
                    f.write_str(", and ")?;
                }
                detail.kind.fmt(f)?;
            }
            return Ok(());
        }
        self.kind.fmt(f)?;
        for detail in &self.details {
            if detail.kind == DetailKind::OpeningDelimiter {
                let start = detail.span.start;
                write!(f, " to match {}:{}", start.line + 1, start.column + 1)?;
            }
        }
        Ok(())
    }
}
