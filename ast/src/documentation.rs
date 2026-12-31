//! Reads the text of `///` and `/** */` comments.

use crate::{Ast, AstComment};
use syntax::{Comment, Span};

/// What starts or ends a code block, which can have more of them.
const FENCE: &str = "```";

/// Some documentation: either `///` comments on lines after each other, or one `/** */`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Documentation<'src> {
    pub span: Span,
    lines: Vec<Line<'src>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Line<'src> {
    text: &'src str,
    start: usize,
}

/// What a line has to do with code blocks.
#[derive(Copy, Clone, Eq, PartialEq)]
enum Role {
    Text,
    /// The start of a block, and whether that is Ogre code.
    Start {
        is_ogre: bool,
    },
    Code,
    End,
}

impl Ast<'_> {
    /// All the documentation, in source order.
    #[must_use]
    pub fn documentation(&self) -> Vec<Documentation<'_>> {
        let mut found: Vec<Documentation<'_>> = Vec::new();
        let mut last_line = None;
        for comment in &self.comments {
            match comment.kind {
                Comment::Line { doc: true } => {
                    let text = &comment.text[3..];
                    let text = text.strip_prefix(' ').unwrap_or(text);
                    let start = comment.span.byte_end - text.len();
                    let line = comment.span.start.line;
                    match found.last_mut() {
                        Some(last)
                            if last_line.is_some_and(|last| last + 1 == line)
                                && self.is_blank(last.span.byte_end, comment.span.byte_start) =>
                        {
                            last.lines.push(Line { text, start });
                            last.span.end = comment.span.end;
                            last.span.byte_end = comment.span.byte_end;
                        }
                        _ => found.push(Documentation {
                            span: comment.span,
                            lines: vec![Line { text, start }],
                        }),
                    }
                    last_line = Some(line);
                }
                Comment::Block { doc: true, .. } => {
                    found.push(Documentation {
                        span: comment.span,
                        lines: block_lines(comment),
                    });
                    last_line = None;
                }
                _ => last_line = None,
            }
        }
        found
    }
    /// All fenced Ogre examples, including examples not attached to a declaration.
    #[must_use]
    pub fn examples(&self) -> Vec<DocumentationExample> {
        self.documentation()
            .iter()
            .flat_map(Documentation::examples)
            .collect()
    }
    /// Whether there is no code or comment between two places.
    fn is_blank(&self, start: usize, end: usize) -> bool {
        let between = self.source.get(start..end);
        between.is_some_and(|text| text.trim().is_empty())
    }
}

/// The lines of a `/** */`. If all of them start with a `*`, that is not part of the text.
fn block_lines<'src>(comment: &AstComment<'src>) -> Vec<Line<'src>> {
    // In `/**/`, the second `*` belongs to the end.
    if comment.text == "/**/" {
        return Vec::new();
    }
    let text = &comment.text[3..];
    let mut lines = split_lines(
        text.strip_suffix("*/").unwrap_or(text),
        comment.span.byte_start + 3,
    );
    let first = &mut lines[0];
    let trimmed = first.text.trim_start();
    first.start += first.text.len() - trimmed.len();
    first.text = trimmed.trim_end();
    let is_starred = lines[1..]
        .iter()
        .map(|line| line.text.trim_start())
        .all(|line| line.is_empty() || line.starts_with('*'));
    if is_starred {
        for line in &mut lines[1..] {
            let text = line.text.trim_start();
            let text = text.strip_prefix('*').unwrap_or(text);
            let text = text.strip_prefix(' ').unwrap_or(text);
            line.start += line.text.len() - text.len();
            line.text = text;
        }
    }
    // The indent of the comment itself isn't part of the text.
    let indent =
        |line: &Line<'_>| line.text.len() - line.text.trim_start_matches([' ', '\t']).len();
    let shared = lines[1..]
        .iter()
        .filter(|line| !line.text.trim().is_empty());
    let shared = shared.map(indent).min().unwrap_or(0);
    for line in &mut lines[1..] {
        let text = line.text.get(shared..).unwrap_or_default();
        line.start += line.text.len() - text.len();
        line.text = text;
    }
    lines
}

/// Splits at every line break of the language.
fn split_lines(text: &str, mut start: usize) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(end) = rest.find(['\n', '\r']) {
        lines.push(Line {
            text: &rest[..end],
            start,
        });
        let length = if rest[end..].starts_with("\r\n") {
            2
        } else {
            1
        };
        rest = &rest[end + length..];
        start += end + length;
    }
    lines.push(Line { text: rest, start });
    lines
}

impl Documentation<'_> {
    fn roles(&self) -> Vec<Role> {
        let mut open = None;
        let roles = self.lines.iter().map(|line| {
            let line = line.text.trim();
            let words = line.trim_start_matches('`');
            let fence = line.len() - words.len();
            match open {
                Some(length) if words.is_empty() && fence >= length => {
                    open = None;
                    Role::End
                }
                Some(_) => Role::Code,
                None if fence >= FENCE.len() && !words.contains('`') => {
                    open = Some(fence);
                    let mut words = words
                        .split([' ', '\t', ','])
                        .filter(|word| !word.is_empty());
                    Role::Start {
                        is_ogre: words.all(|word| matches!(word, "ogre" | "error")),
                    }
                }
                None => Role::Text,
            }
        });
        roles.collect()
    }
    /// Ogre examples, with source byte ranges for each line after its comment marker.
    fn examples(&self) -> Vec<DocumentationExample> {
        let mut examples = Vec::new();
        let mut current = None;
        for (line, role) in self.lines.iter().zip(self.roles()) {
            match role {
                Role::Start { is_ogre: true } => {
                    current = Some(DocumentationExample {
                        lines: Vec::new(),
                        expects_error: line
                            .text
                            .split([' ', '\t', ','])
                            .any(|word| word.trim_start_matches('`') == "error"),
                        start: line.start,
                    });
                }
                Role::Code => {
                    if let Some(example) = &mut current {
                        example.lines.push(line.start..line.start + line.text.len());
                    }
                }
                Role::End => {
                    if let Some(example) = current.take() {
                        examples.push(example);
                    }
                }
                Role::Start { is_ogre: false } | Role::Text => {}
            }
        }
        if let Some(example) = current {
            examples.push(example);
        }
        examples
    }
    /// The text as Markdown, where every example says that it is in Ogre and every code block ends.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut text = String::new();
        let mut open = None;
        for (line, role) in self.lines.iter().zip(self.roles()) {
            let line = line.text.trim_end();
            let words = line.trim_start().trim_start_matches('`');
            let indent = line.len() - line.trim_start().len();
            let length = line.trim_start().len() - words.len();
            let fence = &line[..indent + length];
            match role {
                Role::Start { .. } => open = Some(fence),
                Role::End => open = None,
                Role::Text | Role::Code => {}
            }
            if role == (Role::Start { is_ogre: true }) {
                text.push_str(fence);
                text.push_str("ogre");
            } else {
                text.push_str(line);
            }
            text.push('\n');
        }
        text.push_str(open.unwrap_or_default());
        text.trim_matches('\n').to_owned()
    }
}

/// A fenced Ogre example. Its byte ranges refer to the source containing the comment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentationExample {
    pub lines: Vec<std::ops::Range<usize>>,
    pub expects_error: bool,
    pub start: usize,
}

impl DocumentationExample {
    /// Copies the example into its original positions, blanking everything else.
    /// Line breaks stay in place, so parser spans also refer to the original source.
    #[must_use]
    pub fn source(&self, original: &str) -> String {
        let end = self
            .lines
            .last()
            .map_or(self.start, |line| line.end)
            .min(original.len());
        let original = original.get(..end).unwrap_or_default();
        let mut masked: String = original
            .bytes()
            .map(|byte| {
                if matches!(byte, b'\n' | b'\r') {
                    char::from(byte)
                } else {
                    ' '
                }
            })
            .collect();
        for line in &self.lines {
            if let Some(text) = original.get(line.clone()) {
                masked.replace_range(line.clone(), text);
            }
        }
        masked
    }
}
