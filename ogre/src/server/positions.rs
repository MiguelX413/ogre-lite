//! Converts between places in a source and the protocol's positions, which count UTF-16
//! code units from the start of the line.

use lsp_types::{Position, Range};
use syntax::{LineColumn, Span};

pub(super) fn range(source: &str, span: Span) -> Range {
    Range {
        start: position(source, span.start.line, span.byte_start),
        end: position(source, span.end.line, span.byte_end),
    }
}

/// The range of the whole source.
pub(super) fn everything(source: &str) -> Range {
    let mut end = LineColumn::default();
    end.advance(source);
    Range {
        start: Position::default(),
        end: position(source, end.line, source.len()),
    }
}

fn position(source: &str, line: usize, byte: usize) -> Position {
    let before = &source[..byte];
    let line_start = before.rfind(['\n', '\r']).map_or(0, |index| index + 1);
    Position {
        line: number(line),
        character: number(before[line_start..].encode_utf16().count()),
    }
}

fn number(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_are_counted_in_utf_16() {
        let source = "a\r\nb\r😀é x\nend";
        let start = source.find('x').unwrap();
        let span = Span::new(
            LineColumn::new(2, 3),
            LineColumn::new(2, 4),
            start,
            start + 1,
        );
        let expected = Range::new(Position::new(2, 4), Position::new(2, 5));
        assert_eq!(range(source, span), expected);
        let expected = Range::new(Position::new(0, 0), Position::new(3, 3));
        assert_eq!(everything(source), expected);
        assert_eq!(everything(""), Range::default());
        assert_eq!(everything("a\n").end, Position::new(1, 0));
    }
}
