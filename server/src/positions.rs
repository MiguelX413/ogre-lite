//! Converts between places in a source and the protocol's positions, which count UTF-16
//! code units from the start of the line.

use lsp_types::{Position, Range};
use syntax::{LineColumn, Span};

pub(crate) fn range(source: &str, span: Span) -> Range {
    Range {
        start: position(source, span.start.line, span.byte_start),
        end: position(source, span.end.line, span.byte_end),
    }
}

/// The range of the whole source.
pub(crate) fn everything(source: &str) -> Range {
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

/// The byte offset of a position. One past the end of a line stands for the end.
pub(crate) fn offset(source: &str, position: Position) -> usize {
    let mut start = 0;
    for _ in 0..position.line {
        let Some(length) = source[start..].find(['\n', '\r']) else {
            return source.len();
        };
        start += length;
        start += if source[start..].starts_with("\r\n") {
            2
        } else {
            1
        };
    }
    let mut character = 0;
    for (index, char) in source[start..].char_indices() {
        if character >= position.character || matches!(char, '\n' | '\r') {
            return start + index;
        }
        character += number(char.len_utf16());
    }
    source.len()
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

    #[test]
    fn positions_have_offsets() {
        let source = "a\r\nb\r😀é x\nend";
        for (line, character, rest) in [
            (0, 0, "a\r"),
            (0, 9, "\r\nb"),
            (1, 0, "b\r"),
            (2, 0, "😀"),
            (2, 2, "é"),
            (2, 4, "x"),
            (3, 0, "end"),
        ] {
            let offset = offset(source, Position::new(line, character));
            assert!(source[offset..].starts_with(rest), "{line}:{character}");
        }
        for (line, character) in [(3, 3), (3, 9), (9, 0)] {
            assert_eq!(offset(source, Position::new(line, character)), source.len());
        }
        assert_eq!(offset("", Position::new(0, 0)), 0);
    }
}
