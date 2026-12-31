//! Chooses line breaks for a sequence of text and possible breaks.
//!
//! Regions nest. A region that fits on the rest of the line stays there, and otherwise its
//! own breaks become new lines, while the regions inside it are still decided separately.
//!
//! ```
//! use formatter::layout::{Layout, Region};
//!
//! let mut layout = Layout::default();
//! layout.open(Region::Chain);
//! layout.text("first");
//! layout.line();
//! layout.text("+ second");
//! layout.close();
//! assert_eq!(layout.clone().render(20), "first + second\n");
//! assert_eq!(layout.render(10), "first\n    + second\n");
//! ```

const INDENT: usize = 4;
/// Spaces between code and a comment that ends its line.
const COMMENT_GAP: usize = 4;

/// Text and breaks that are laid out together.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Region {
    /// Stays on one line if it fits.
    Group,
    /// Like `Group`, but its new lines are indented unless it starts a body's line.
    Chain,
    /// Indents its new lines, which are decided by the region around it.
    Indent,
    /// What follows `:=` or `=>`, including the space before it.
    Body(Body),
}

/// Where a body goes when it doesn't fit on the rest of the line.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Body {
    /// The next line.
    Below,
    /// The next line if it fits there whole. Otherwise it starts on the current line.
    BelowIfWhole,
    /// The current line, for a body such as a block.
    Beside,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum Op<'src> {
    Text(&'src str),
    Space(usize),
    /// A space, or nothing, that can become a new line.
    Line {
        space: bool,
        starts_body: bool,
        blanks: usize,
    },
    /// Always a new line.
    HardLine {
        blanks: usize,
    },
    /// A new line unless one was just started.
    FreshLine {
        blanks: usize,
    },
    /// A comment that code can't follow on the same line.
    Comment {
        text: &'src str,
        gap: usize,
        /// Blank lines after the new line, or `None` if another comment follows on this one.
        blanks: Option<usize>,
    },
    /// A comment before a closing delimiter, which ends its line when the region is split.
    CommentBeforeClose {
        text: &'src str,
        first: bool,
    },
    /// A comma that is only present when the region around it is split.
    TrailingComma,
    /// Holds the index of the matching `Close`.
    Open(Region, usize),
    Close,
}

/// Whitespace that is written once more text follows.
#[derive(Copy, Clone)]
enum Pending {
    None,
    Space(usize),
    NewLine { indent: usize, blanks: usize },
}

#[derive(Copy, Clone)]
struct Frame {
    indent: usize,
    split: bool,
}

/// Widths of the text from the start of the layout up to one operation.
#[derive(Copy, Clone, Default)]
struct Total {
    width: usize,
    /// How many operations must start a new line.
    forced: usize,
}

/// A document under construction. Every opened region must be closed before rendering.
#[derive(Clone, Debug, Default)]
pub struct Layout<'src> {
    ops: Vec<Op<'src>>,
    open: Vec<usize>,
}

impl<'src> Layout<'src> {
    pub fn text(&mut self, text: &'src str) {
        self.ops.push(Op::Text(text));
    }
    pub fn space(&mut self) {
        self.ops.push(Op::Space(1));
    }
    /// A space that becomes a new line when its region is split.
    pub fn line(&mut self) {
        self.line_with_blanks(0);
    }
    /// Like `line`, with blank lines before the new line.
    pub fn line_with_blanks(&mut self, blanks: usize) {
        self.ops.push(Op::Line {
            space: true,
            starts_body: false,
            blanks,
        });
    }
    /// Nothing, or a new line when its region is split.
    pub fn soft_line(&mut self) {
        self.ops.push(Op::Line {
            space: false,
            starts_body: false,
            blanks: 0,
        });
    }
    /// Like `soft_line`, before something that fills the new line by itself.
    pub fn soft_line_before_body(&mut self) {
        self.ops.push(Op::Line {
            space: false,
            starts_body: true,
            blanks: 0,
        });
    }
    /// A new line that splits every region around it.
    pub fn hard_line(&mut self, blanks: usize) {
        self.ops.push(Op::HardLine { blanks });
    }
    /// A comma that is only written when its region is split.
    pub fn trailing_comma(&mut self) {
        self.ops.push(Op::TrailingComma);
    }
    /// A comment after code. `ends_line` is false if another comment follows it.
    pub fn comment_after(&mut self, text: &'src str, first: bool, ends_line: bool) {
        self.ops.push(Op::Comment {
            text,
            gap: if first { COMMENT_GAP } else { 1 },
            blanks: ends_line.then_some(0),
        });
    }
    /// Starts a line for a comment, unless the current line is still empty.
    pub fn fresh_line(&mut self, blanks: usize) {
        self.ops.push(Op::FreshLine { blanks });
    }
    /// A comment on its own line, with blank lines after it.
    pub fn comment_line(&mut self, text: &'src str, blanks: usize) {
        self.ops.push(Op::Comment {
            text,
            gap: 0,
            blanks: Some(blanks),
        });
    }
    /// A comment on the same line as the code or comment before it, followed by a closing
    /// delimiter that has its own line when the region is split.
    pub fn comment_before_close(&mut self, text: &'src str, first: bool) {
        self.ops.push(Op::CommentBeforeClose { text, first });
    }
    pub fn open(&mut self, region: Region) {
        self.open.push(self.ops.len());
        self.ops.push(Op::Open(region, 0));
    }
    /// Closes the region opened last.
    /// # Panics
    /// Panics if no region is open.
    pub fn close(&mut self) {
        let start = self.open.pop().expect("open region");
        let end = self.ops.len();
        if let Op::Open(_, close) = &mut self.ops[start] {
            *close = end;
        }
        self.ops.push(Op::Close);
    }

    /// Writes the text with at most `width` columns where possible. Comments don't count,
    /// because they can't be split.
    /// # Panics
    /// Panics if a region is still open.
    #[must_use]
    pub fn render(self, width: usize) -> String {
        assert!(self.open.is_empty(), "every region must be closed");
        let totals = self.totals();
        let tails = self.tails();
        let mut writer = Writer::new(width);
        for (index, op) in self.ops.iter().enumerate() {
            match *op {
                Op::Text(text) => writer.text(text),
                Op::Space(width) => writer.space(width),
                Op::Line {
                    space,
                    starts_body,
                    blanks,
                } => {
                    if writer.frame().split {
                        writer.new_line(writer.frame().indent, blanks);
                        writer.at_body = starts_body;
                    } else if space {
                        writer.space(1);
                    }
                }
                Op::HardLine { blanks } => {
                    writer.new_line(writer.frame().indent, blanks);
                    writer.at_body = false;
                }
                Op::FreshLine { blanks } => writer.fresh_line(blanks),
                Op::Comment { text, gap, blanks } => writer.comment(text, gap, blanks),
                Op::CommentBeforeClose { text, first } => {
                    let split = first && writer.frame().split;
                    writer.comment(text, if split { COMMENT_GAP } else { 1 }, None);
                }
                Op::TrailingComma => {
                    if writer.frame().split {
                        writer.text(",");
                    }
                }
                Op::Open(region, end) => {
                    let content = Content {
                        width: totals[end].width - totals[index].width,
                        forced: totals[end].forced > totals[index].forced,
                        head: tails[index + 1],
                        tail: tails[end],
                        starts_with_comment: matches!(self.ops[index + 1], Op::FreshLine { .. }),
                    };
                    writer.open(region, &content);
                }
                Op::Close => {
                    writer.frames.pop();
                }
            }
        }
        writer.finish()
    }
    fn totals(&self) -> Vec<Total> {
        let mut total = Total::default();
        self.ops
            .iter()
            .map(|op| {
                let before = total;
                match *op {
                    Op::Text(text) => total.width += first_line_width(text),
                    Op::Space(width) => total.width += width,
                    Op::CommentBeforeClose { text, .. } => {
                        total.width += 1 + first_line_width(text);
                    }
                    Op::Line { space, .. } => total.width += usize::from(space),
                    Op::Open(Region::Body(_), _) => total.width += 1,
                    Op::HardLine { .. } | Op::FreshLine { .. } | Op::Comment { .. } => {
                        total.forced += 1;
                    }
                    Op::TrailingComma | Op::Open(..) | Op::Close => {}
                }
                before
            })
            .collect()
    }
    /// The width from each operation to the next place where a line can end.
    fn tails(&self) -> Vec<usize> {
        let mut tail = 0;
        let mut tails: Vec<_> = self
            .ops
            .iter()
            .rev()
            .map(|op| {
                tail = match *op {
                    Op::Text(text) if text.contains(['\r', '\n']) => first_line_width(text),
                    Op::Text(text) => tail + first_line_width(text),
                    Op::Space(width) => tail + width,
                    Op::TrailingComma | Op::Open(Region::Body(Body::Beside), _) => tail + 1,
                    Op::CommentBeforeClose { .. }
                    | Op::Line { .. }
                    | Op::HardLine { .. }
                    | Op::FreshLine { .. }
                    | Op::Comment { .. }
                    | Op::Open(Region::Body(_), _) => 0,
                    Op::Open(..) | Op::Close => tail,
                };
                tail
            })
            .collect();
        tails.reverse();
        tails
    }
}

fn first_line_width(text: &str) -> usize {
    text.split(['\r', '\n'])
        .next()
        .map_or(0, |line| line.chars().count())
}

/// Measurements of a region.
struct Content {
    /// The width on a single line.
    width: usize,
    /// Whether it can't be on a single line.
    forced: bool,
    /// The width up to the first place where a line can end.
    head: usize,
    /// The width of what follows on the last line.
    tail: usize,
    /// Whether a comment on its own line comes first.
    starts_with_comment: bool,
}

struct Writer {
    output: String,
    width: usize,
    column: usize,
    pending: Pending,
    frames: Vec<Frame>,
    /// Whether the current line was started for a body and is still empty.
    at_body: bool,
}

impl Writer {
    fn new(width: usize) -> Self {
        Self {
            output: String::new(),
            width,
            column: 0,
            pending: Pending::None,
            frames: vec![Frame {
                indent: 0,
                split: true,
            }],
            at_body: false,
        }
    }
    fn frame(&self) -> Frame {
        *self.frames.last().expect("outermost frame")
    }
    fn space(&mut self, width: usize) {
        if matches!(self.pending, Pending::None) {
            self.pending = Pending::Space(width);
        }
    }
    fn new_line(&mut self, indent: usize, blanks: usize) {
        self.pending = Pending::NewLine { indent, blanks };
    }
    fn fresh_line(&mut self, blanks: usize) {
        if let Pending::NewLine { blanks: before, .. } = &mut self.pending {
            *before = blanks.max(*before);
        } else {
            self.new_line(self.frame().indent, blanks);
        }
    }
    /// Writes the pending whitespace, except at the start of the output.
    fn flush(&mut self) {
        let pending = std::mem::replace(&mut self.pending, Pending::None);
        if self.output.is_empty() {
            return;
        }
        let spaces = match pending {
            Pending::None => 0,
            Pending::Space(width) => width,
            Pending::NewLine { indent, blanks } => {
                self.output.extend(std::iter::repeat_n('\n', blanks + 1));
                self.column = 0;
                indent
            }
        };
        self.output.extend(std::iter::repeat_n(' ', spaces));
        self.column += spaces;
    }
    fn push(&mut self, text: &str) {
        self.flush();
        self.output.push_str(text);
        self.column = match text.rfind(['\r', '\n']) {
            Some(end) => text[end + 1..].chars().count(),
            None => self.column + text.chars().count(),
        };
    }
    fn text(&mut self, text: &str) {
        self.push(text);
        self.at_body = false;
    }
    fn comment(&mut self, text: &str, gap: usize, blanks: Option<usize>) {
        if gap > 0 && !matches!(self.pending, Pending::NewLine { .. }) {
            self.pending = Pending::Space(gap);
        }
        self.push(text);
        if let Some(blanks) = blanks {
            self.new_line(self.frame().indent, blanks);
        }
    }
    /// The column where the next text goes.
    fn next_column(&self) -> usize {
        match self.pending {
            Pending::None => self.column,
            Pending::Space(width) => self.column + width,
            Pending::NewLine { indent, .. } => indent,
        }
    }
    fn open(&mut self, region: Region, content: &Content) {
        let Frame { mut indent, split } = self.frame();
        let fits =
            |column: usize| !content.forced && column + content.width + content.tail <= self.width;
        let split = match region {
            Region::Indent => {
                indent += INDENT;
                split
            }
            Region::Group => split && !fits(self.next_column()),
            Region::Chain => {
                let split = split && !fits(self.next_column());
                if split && !std::mem::take(&mut self.at_body) {
                    indent += INDENT;
                }
                split
            }
            Region::Body(body) => {
                let after_comment = matches!(self.pending, Pending::NewLine { .. });
                // The width already includes the space.
                let whole = !after_comment && fits(self.next_column());
                if !split || whole {
                    self.space(1);
                    self.frames.push(Frame {
                        indent,
                        split: false,
                    });
                    return;
                }
                let beside = !after_comment
                    && !content.starts_with_comment
                    && match body {
                        Body::Below => false,
                        Body::BelowIfWhole => {
                            !fits(indent + INDENT - 1)
                                && self.next_column() + 1 + content.head <= self.width
                        }
                        Body::Beside => true,
                    };
                if beside {
                    self.space(1);
                } else {
                    indent += INDENT;
                    self.new_line(indent, 0);
                    self.at_body = true;
                }
                true
            }
        };
        self.frames.push(Frame { indent, split });
    }
    fn finish(mut self) -> String {
        if !self.output.is_empty() {
            self.output.push('\n');
        }
        self.output
    }
}

#[cfg(test)]
mod tests;
