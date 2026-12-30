use super::{
    Delimiter, DiagnosticKind, ElseBranch, ExprId, ExprKind, IfForm, Keyword, Parser, Punct, Span,
    Token, TokenType, boundary, closing, cover, opening, opens_block, point,
};
use std::collections::{HashMap, HashSet};

struct PendingIf {
    index: usize,
    has_then: bool,
    /// Position in the stack of the nearest `if` that must have a `then`.
    needs_then: Option<usize>,
    /// Position of the nearest `if` after `}`, which may lead or trail.
    may_lead: Option<usize>,
}

#[derive(Default)]
struct PendingIfs(Vec<PendingIf>);

impl PendingIfs {
    fn push(&mut self, index: usize, previous: Option<TokenType>) {
        let position = self.0.len();
        let (mut needs_then, mut may_lead) = self
            .0
            .last()
            .map_or((None, None), |item| (item.needs_then, item.may_lead));
        if previous.and_then(closing) == Some(Delimiter::CurlyRight) {
            may_lead = Some(position);
        } else if !previous.is_some_and(ends_operand) {
            needs_then = Some(position);
        }
        self.0.push(PendingIf {
            index,
            has_then: false,
            needs_then,
            may_lead,
        });
    }
    /// Drops every `if` above `position` and stops that one from claiming a `then`.
    fn settle(&mut self, position: usize) -> Option<&mut PendingIf> {
        self.0.truncate(position + 1);
        let (needs_then, may_lead) = position
            .checked_sub(1)
            .and_then(|below| self.0.get(below))
            .map_or((None, None), |item| (item.needs_then, item.may_lead));
        let item = self.0.last_mut()?;
        item.needs_then = needs_then;
        item.may_lead = may_lead;
        Some(item)
    }
    /// In `if a { b }`, the brace shows that `then` was left out.
    fn missing_then(&mut self) {
        if let Some(position) = self.0.last().and_then(|item| item.needs_then) {
            self.settle(position);
        }
    }
    /// Returns the index of the `if` that a `then` belongs to.
    fn take_then(&mut self) -> Option<usize> {
        let last = self.0.last()?;
        let position = last.needs_then.or(last.may_lead).or_else(|| {
            // Only a trailing `if` is left, so a separator is probably missing.
            while self.0.pop_if(|item| item.has_then).is_some() {}
            self.0.len().checked_sub(1)
        })?;
        let item = self.settle(position)?;
        item.has_then = true;
        Some(item.index)
    }
}

fn ends_operand(kind: TokenType) -> bool {
    closing(kind).is_some()
        || matches!(
            kind,
            TokenType::Ident { .. } | TokenType::ProperIdent { .. } | TokenType::Literal(_)
        )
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
        let mut pending = PendingIfs::default();
        let mut previous = None;
        for (index, token) in tokens.iter().enumerate() {
            let kind = token.token_type;
            if matches!(kind, TokenType::Comment(_)) {
                continue;
            }
            // In `if a @{ b }`, the marker belongs to the block.
            if kind == TokenType::Punct(Punct::At) && opens_block(&tokens[index + 1..]) {
                continue;
            }
            if let Some(expected) = opening(kind) {
                if expected == Delimiter::CurlyRight && previous.is_some_and(ends_operand) {
                    pending.missing_then();
                }
                outer.push((close.replace(expected), std::mem::take(&mut pending)));
            } else if closing(kind).is_some() {
                (close, pending) = outer.pop().unwrap_or_default();
            } else {
                match kind {
                    TokenType::Keyword(Keyword::If) => pending.push(index, previous),
                    TokenType::Keyword(Keyword::Then) => {
                        if let Some(owner) = pending.take_then() {
                            result.thens.insert(owner, index);
                            result.paired.insert(index);
                        }
                    }
                    TokenType::Keyword(Keyword::Else) => {
                        if pending.0.pop().is_some() {
                            result.paired.insert(index);
                        }
                    }
                    TokenType::Keyword(Keyword::Const) => {
                        outer.clear();
                        close = None;
                        pending.0.clear();
                    }
                    // Outside calls, commas only separate lambda parameters.
                    TokenType::Punct(Punct::Comma) if close != Some(Delimiter::ParRight) => {}
                    _ if boundary(kind) => pending.0.clear(),
                    _ => {}
                }
            }
            previous = Some(kind);
        }
        result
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
        let then_branch = if then.is_some() || self.at_expression() {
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
        if self.at_expression() {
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
