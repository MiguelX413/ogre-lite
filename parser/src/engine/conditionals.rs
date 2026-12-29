use super::{
    Delimiter, DiagnosticKind, ElseBranch, ExprId, ExprKind, IfForm, Keyword, Parser, Punct, Span,
    Token, TokenType, boundary, closing, cover, opening, point, starts_expression,
};
use std::collections::{HashMap, HashSet};

struct PendingIf {
    index: usize,
    has_then: bool,
}

/// Pairs `if` tokens with their `then` and `else` tokens before parsing.
/// One pass avoids scanning ahead from every `if`.
#[derive(Default)]
pub(super) struct Conditionals {
    thens: HashMap<usize, usize>,
    paired: HashSet<usize>,
}

impl Conditionals {
    pub(super) fn new(tokens: &[Token<'_>]) -> Self {
        let mut result = Self::default();
        let mut outer = Vec::new();
        let mut close = None;
        let mut pending = Vec::new();
        for (index, token) in tokens.iter().enumerate() {
            let kind = token.token_type;
            if let Some(expected) = opening(kind) {
                outer.push((close.replace(expected), std::mem::take(&mut pending)));
            } else if closing(kind).is_some() {
                (close, pending) = outer.pop().unwrap_or_default();
            } else {
                match kind {
                    TokenType::Keyword(Keyword::If) => pending.push(PendingIf {
                        index,
                        has_then: false,
                    }),
                    TokenType::Keyword(Keyword::Then) => result.pair_then(&mut pending, index),
                    TokenType::Keyword(Keyword::Else) => {
                        if pending.pop().is_some() {
                            result.paired.insert(index);
                        }
                    }
                    TokenType::Keyword(Keyword::Const) => {
                        outer.clear();
                        close = None;
                        pending.clear();
                    }
                    // Outside calls, commas only separate lambda parameters.
                    TokenType::Punct(Punct::Comma) if close != Some(Delimiter::ParRight) => {}
                    _ if boundary(kind) => pending.clear(),
                    _ => {}
                }
            }
        }
        result
    }
    fn pair_then(&mut self, pending: &mut Vec<PendingIf>, index: usize) {
        while pending.pop_if(|item| item.has_then).is_some() {}
        if let Some(item) = pending.last_mut() {
            item.has_then = true;
            self.thens.insert(item.index, index);
            self.paired.insert(index);
        }
    }
    /// Finds the `then` belonging to an `if`, by token index.
    fn then(&self, index: usize) -> Option<usize> {
        self.thens.get(&index).copied()
    }
    /// Whether an `if` claims this `then` or `else` token.
    pub(super) fn is_paired(&self, index: usize) -> bool {
        self.paired.contains(&index)
    }
}

impl Parser<'_> {
    pub(super) fn conditional(&mut self, depth: usize) -> Option<ExprId> {
        let expected_then = self.conditionals.then(self.cursor);
        let keyword = self.take().span;
        let condition = self.expression(0, depth + 1)?;
        let then = self.then_keyword(expected_then);
        let next = self.current();
        let then_branch = if then.is_some() || starts_expression(next.token_type) {
            self.expression(0, depth + 1)?
        } else {
            // The missing `then` was already reported.
            self.alloc(ExprKind::Error, point(next.span))?
        };
        let else_branch = self.else_branch(depth).ok()?;
        let end = else_branch.map_or(then_branch, |branch| branch.expression);
        self.alloc(
            ExprKind::If {
                form: IfForm::Leading { then },
                keyword,
                condition,
                then_branch,
                else_branch,
            },
            cover(keyword, self.span(end)),
        )
    }
    /// An `if` with a `then` begins another expression instead.
    pub(super) fn at_trailing_if(&mut self) -> bool {
        self.current().token_type == TokenType::Keyword(Keyword::If)
            && self.conditionals.then(self.cursor).is_none()
    }
    pub(super) fn trailing_conditional(
        &mut self,
        then_branch: ExprId,
        depth: usize,
    ) -> Option<ExprId> {
        let keyword = self.take().span;
        let condition = self.expression(0, depth + 1)?;
        let else_branch = self.else_branch(depth).ok()?;
        let end = else_branch.map_or(condition, |branch| branch.expression);
        self.alloc(
            ExprKind::If {
                form: IfForm::Trailing,
                keyword,
                condition,
                then_branch,
                else_branch,
            },
            cover(self.span(then_branch), self.span(end)),
        )
    }
    fn then_keyword(&mut self, expected: Option<usize>) -> Option<Span> {
        let token = self.current();
        if token.token_type != TokenType::Keyword(Keyword::Then) {
            let Some(index) = expected.filter(|index| *index > self.cursor) else {
                self.diagnose(DiagnosticKind::MissingThen, point(token.span));
                return None;
            };
            self.diagnose(DiagnosticKind::UnexpectedToken, token.span);
            self.cursor = index;
        }
        Some(self.take().span)
    }
    /// `Err` means that a resource limit stopped parsing.
    fn else_branch(&mut self, depth: usize) -> Result<Option<ElseBranch>, ()> {
        let token = self.current();
        if token.token_type != TokenType::Keyword(Keyword::Else) {
            return Ok(None);
        }
        self.take();
        let expression = self.expression(0, depth + 1).ok_or(())?;
        Ok(Some(ElseBranch {
            keyword: token.span,
            expression,
        }))
    }
    /// Handles `then` or `else` where an operand was expected.
    pub(super) fn branch_keyword(&mut self, depth: usize) -> Option<ExprId> {
        let token = self.current();
        if self.conditionals.is_paired(self.cursor) {
            self.diagnose(DiagnosticKind::ExpectedExpression, point(token.span));
            return self.alloc(ExprKind::Error, point(token.span));
        }
        self.diagnose(DiagnosticKind::UnexpectedToken, token.span);
        self.take();
        if starts_expression(self.current().token_type) {
            self.expression(0, depth + 1)
        } else {
            self.alloc(ExprKind::Error, token.span)
        }
    }
    /// Whether an expression ends with a block that permits omitting a semicolon.
    pub(super) fn ends_with_block(&self, mut id: ExprId) -> bool {
        loop {
            match &self.builder.get(id).expect("allocated expression").kind {
                ExprKind::Block { .. } => return true,
                ExprKind::If {
                    form,
                    condition,
                    then_branch,
                    else_branch,
                    ..
                } => {
                    id = match (else_branch, form) {
                        (Some(branch), _) => branch.expression,
                        (None, IfForm::Leading { .. }) => *then_branch,
                        (None, IfForm::Trailing) => *condition,
                    };
                }
                _ => return false,
            }
        }
    }
}
