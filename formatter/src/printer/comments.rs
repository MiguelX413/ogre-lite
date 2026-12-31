use super::{Printer, opens};
use crate::verify::text;
use syntax::{Comment, Delimiter, Punct, Token, TokenType};

// Comments that end a line of code, or have their own line, still do so in the output.
impl<'src> Printer<'_, 'src> {
    fn previous(&self) -> Option<Token<'src>> {
        self.next.checked_sub(1).map(|index| self.tokens[index])
    }
    /// How many new lines the source has before the next token or comment.
    fn new_lines_before_next(&self) -> usize {
        self.previous().map_or(0, |previous| {
            self.tokens[self.next].span.start.line - previous.span.end.line
        })
    }
    pub(super) fn blanks_before_next(&self) -> usize {
        self.new_lines_before_next()
            .saturating_sub(1)
            .min(self.max_blanks)
    }
    /// Whether the next token or comment is on the same line as the one before it.
    fn continues_line(&self) -> bool {
        self.next > 0 && self.new_lines_before_next() == 0
    }
    /// Whether nothing but comments follows the comment at `index` on its line.
    fn ends_line(&self, index: usize) -> bool {
        let comments = self.tokens[index..]
            .iter()
            .zip(&self.tokens[index + 1..])
            .take_while(|(token, _)| matches!(token.token_type, TokenType::Comment(_)));
        for (comment, next) in comments {
            if matches!(comment.token_type, TokenType::Comment(Comment::Line { .. }))
                || next.token_type == TokenType::Eof
                || next.span.start.line > comment.span.end.line
            {
                return true;
            }
        }
        false
    }
    /// Prints the comments that end the current line, if any.
    pub(super) fn trailing_comments(&mut self) {
        if !self.at_comment() || !self.continues_line() || !self.ends_line(self.next) {
            return;
        }
        let mut first = true;
        while self.at_comment() && (first || self.continues_line()) {
            let comment = self.tokens[self.next];
            self.next += 1;
            let continues = self.at_comment() && self.continues_line();
            self.layout.comment_after(text(&comment), first, !continues);
            first = false;
        }
    }
    /// Prints the comments before the next token.
    pub(super) fn comments(&mut self) {
        self.trailing_comments();
        while self.at_comment() {
            let comment = self.tokens[self.next];
            let continues = self.continues_line();
            if !continues {
                let blanks = match self.previous() {
                    Some(previous) if matches!(previous.token_type, TokenType::Comment(_)) => {
                        self.blanks_before_next()
                    }
                    _ => 0,
                };
                self.layout.fresh_line(blanks);
            } else if self.previous().is_some_and(|previous| !opens(&previous)) {
                self.space();
            }
            let alone = !continues && self.ends_line(self.next);
            self.next += 1;
            if alone && !(self.at_comment() && self.continues_line()) {
                self.layout
                    .comment_line(text(&comment), self.blanks_before_next());
                continue;
            }
            if alone {
                // The rest of the comments on this line end it.
                self.layout.text(text(&comment));
                self.trailing_comments();
                continue;
            }
            self.layout.text(text(&comment));
            if !touches_comment(&self.tokens[self.next]) {
                self.space();
            }
        }
    }
    /// Prints the comments before a closing delimiter, inside the region it closes.
    pub(super) fn closing_comments(&mut self) {
        self.trailing_comments();
        let mut first = true;
        while self.at_comment() {
            let comment = self.tokens[self.next];
            if self.continues_line() {
                self.layout.comment_before_close(text(&comment), first);
                self.next += 1;
                first = false;
                continue;
            }
            let blanks = if self.previous().is_some_and(|previous| opens(&previous)) {
                0
            } else {
                self.blanks_before_next()
            };
            self.layout.fresh_line(blanks);
            self.next += 1;
            if self.at_comment() && self.continues_line() {
                self.layout.text(text(&comment));
                first = false;
            } else {
                self.layout.comment_line(text(&comment), 0);
                first = true;
            }
        }
    }
}

/// Whether a token follows a comment without a space.
fn touches_comment(token: &Token<'_>) -> bool {
    matches!(
        token.token_type,
        TokenType::Delimiter(Delimiter::ParRight | Delimiter::SquareRight)
            | TokenType::Punct(Punct::Comma | Punct::Semi)
    )
}
