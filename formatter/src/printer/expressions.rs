use super::Printer;
use crate::layout::{Body, Region};
use ast::{BinaryOp, ComparisonLink, ExprId, ExprKind, IfForm, MemberKind, StmtId};
use syntax::{Base, Literal, TokenType};

/// Operators that share a tier are split together, as in `a + b - c`.
#[derive(Copy, Clone, Eq, PartialEq)]
enum Tier {
    Where,
    Relation,
    Equality,
    Multiply,
    Add,
    Shift,
    Other(BinaryOp),
}

impl Printer<'_, '_> {
    pub(super) fn expression(&mut self, id: ExprId) {
        stacker::maybe_grow(64 * 1024, 1024 * 1024, || self.expression_inner(id));
    }
    fn expression_inner(&mut self, id: ExprId) {
        // Comments that come first don't belong to the regions that the expression opens.
        self.comments();
        let ast = self.ast;
        match &ast.get(id).expect("expression in this file").kind {
            ExprKind::Error => unreachable!("the file has no errors"),
            ExprKind::Discard | ExprKind::Universe { .. } | ExprKind::Name(_) => self.token(),
            ExprKind::Literal { text, .. } => {
                if text.starts_with('-') {
                    self.token();
                }
                self.token();
            }
            ExprKind::Operator { .. } => {
                self.token();
                self.token();
                self.token();
            }
            ExprKind::Unit { .. } => self.empty_delimiters(),
            ExprKind::Block {
                unsafety,
                marker,
                statements,
                tail,
                ..
            } => {
                self.markers(unsafety.is_some(), marker.is_some());
                self.block(statements, *tail);
            }
            ExprKind::Match { closures, .. } => self.match_function(closures),
            ExprKind::Closure { .. } => self.closure(id),
            ExprKind::Typed {
                expression,
                ty,
                default,
                ..
            } => {
                self.expression(*expression);
                self.token();
                self.space();
                self.expression(*ty);
                if let Some(default) = default {
                    self.space();
                    self.token();
                    self.body(default.value);
                }
            }
            ExprKind::Named { name, value, .. } => {
                self.expression(*name);
                self.space();
                self.token();
                self.body(*value);
            }
            ExprKind::Compound { parts, .. } => self.chain(parts[0], &parts[1..]),
            ExprKind::Arrow { .. } => self.arrows(id),
            ExprKind::ForAll { binder, body, .. } => {
                if self.next_code().lexeme.is_ascii() {
                    self.token();
                    self.space();
                } else {
                    self.token();
                }
                self.expression(*binder);
                self.token();
                self.space();
                self.expression(*body);
            }
            ExprKind::Is { .. }
            | ExprKind::Where { .. }
            | ExprKind::Binary { .. }
            | ExprKind::CompareChain { .. } => self.operators(id),
            ExprKind::If { form, .. } => match form {
                IfForm::Leading { .. } => self.conditional(id),
                IfForm::Trailing => self.trailing_conditional(id),
            },
            ExprKind::Group { expression, .. } => self.group(*expression),
            ExprKind::Tuple { elements, .. } => self.list(elements, false),
            ExprKind::Unary { operand, .. } => {
                let sign = self.next_code().lexeme;
                self.token();
                let next = self.next_code();
                // `- -a` isn't `--a`, `& &a` isn't `&&a`, and `- 1` isn't `-1`.
                let is_number = matches!(
                    next.token_type,
                    TokenType::Literal(Literal::Int { .. } | Literal::Float { .. })
                );
                if matches!(sign, "+" | "-" | "&" | "*") && next.lexeme == sign
                    || sign == "-" && is_number
                {
                    self.space();
                }
                self.expression(*operand);
            }
            ExprKind::Call { .. }
            | ExprKind::Member { .. }
            | ExprKind::Associated { .. }
            | ExprKind::Index { .. } => self.postfix(id),
        }
    }
    /// Where an expression goes if it is a body that doesn't fit on the line.
    pub(super) fn body_style(&self, id: ExprId) -> Body {
        match self.kind(id) {
            ExprKind::Block { .. } | ExprKind::Match { .. } => Body::Beside,
            ExprKind::Closure { .. } | ExprKind::Tuple { .. } => Body::BelowIfWhole,
            ExprKind::If { .. } if self.has_block_branch(id) && self.is_trailing(id) => {
                Body::Beside
            }
            ExprKind::Binary { right, .. } if self.is_hugged_operand(*right) => Body::BelowIfWhole,
            ExprKind::Call { argument, .. } => {
                let mut base = id;
                while let ExprKind::Call { callee, .. } = *self.kind(base) {
                    base = callee;
                }
                match (self.kind(base), self.kind(*argument)) {
                    (ExprKind::Block { .. } | ExprKind::Match { .. }, _) => Body::Beside,
                    (_, ExprKind::Tuple { .. }) => Body::BelowIfWhole,
                    (_, ExprKind::Group { expression, .. }) if self.is_hugged(*expression) => {
                        Body::BelowIfWhole
                    }
                    _ => Body::Below,
                }
            }
            _ => Body::Below,
        }
    }
    /// Whether an expression starts right after `(`, even when it is split.
    fn is_hugged(&self, id: ExprId) -> bool {
        matches!(
            self.kind(id),
            ExprKind::Block { .. }
                | ExprKind::Match { .. }
                | ExprKind::Closure { .. }
                | ExprKind::Tuple { .. }
                | ExprKind::Group { .. }
        )
    }
    /// Whether an operand starts right after its operator, even when it is split.
    fn is_hugged_operand(&self, id: ExprId) -> bool {
        self.is_hugged(id) && !matches!(self.kind(id), ExprKind::Group { .. })
    }
    fn is_block(&self, id: ExprId) -> bool {
        matches!(self.kind(id), ExprKind::Block { .. })
    }
    /// Prints `()` or `{}`, which can contain comments.
    fn empty_delimiters(&mut self) {
        self.layout.open(Region::Group);
        self.token();
        if self.at_comment() {
            self.layout.open(Region::Indent);
            self.line();
            self.closing_comments();
            self.layout.close();
            self.line();
        }
        self.token();
        self.layout.close();
    }
    fn block(&mut self, statements: &[StmtId], tail: Option<ExprId>) {
        if statements.is_empty() && tail.is_none() {
            self.empty_delimiters();
            return;
        }
        self.layout.open(Region::Group);
        self.token();
        self.layout.open(Region::Indent);
        self.trailing_comments();
        if statements.is_empty() {
            self.layout.line();
        } else {
            self.layout.hard_line(0);
        }
        for (index, statement) in statements.iter().enumerate() {
            if index > 0 {
                self.separate_lines();
            }
            self.statement(*statement);
        }
        if let Some(tail) = tail {
            if !statements.is_empty() {
                self.separate_lines();
            }
            self.expression(tail);
        }
        self.closing_comments();
        self.layout.close();
        self.layout.line();
        self.token();
        self.layout.close();
    }
    fn match_function(&mut self, closures: &[ExprId]) {
        self.token();
        self.space();
        if closures.is_empty() {
            self.empty_delimiters();
            return;
        }
        self.list(closures, true);
    }
    /// Prints several elements with commas and the delimiters around them.
    fn list(&mut self, elements: &[ExprId], always_split: bool) {
        self.layout.open(Region::Group);
        self.token();
        self.layout.open(Region::Indent);
        self.trailing_comments();
        if always_split {
            self.layout.hard_line(0);
        } else {
            self.layout.soft_line();
        }
        for (index, element) in elements.iter().enumerate() {
            if index > 0 {
                self.token();
                self.trailing_comments();
                let blanks = self.blanks_before_next();
                self.layout.line_with_blanks(blanks);
            }
            self.expression(*element);
        }
        self.layout.trailing_comma();
        self.closing_comments();
        self.layout.close();
        self.layout.soft_line();
        self.token();
        self.layout.close();
    }
    /// Prints the operations of an instance, which have a line each.
    pub(super) fn instance_body(&mut self, id: ExprId) {
        let one;
        let ast = self.ast;
        let operations = match &ast.get(id).expect("expression in this file").kind {
            ExprKind::Tuple { elements, .. } => elements.as_slice(),
            ExprKind::Group { expression, .. }
                if matches!(self.kind(*expression), ExprKind::Named { .. }) =>
            {
                one = [*expression];
                &one
            }
            _ => return self.body(id),
        };
        self.trailing_comments();
        self.layout.open(Region::Body(Body::Beside));
        self.comments();
        if let [operation] = operations {
            self.delimited(*operation, true);
        } else {
            self.list(operations, true);
        }
        self.layout.close();
    }
    /// Prints a single expression with the delimiters around it.
    fn group(&mut self, expression: ExprId) {
        if self.is_hugged(expression) {
            self.token();
            self.expression(expression);
            self.token();
            return;
        }
        self.delimited(expression, false);
    }
    fn delimited(&mut self, expression: ExprId, always_split: bool) {
        self.layout.open(Region::Group);
        self.token();
        self.layout.open(Region::Indent);
        self.trailing_comments();
        if always_split {
            self.layout.hard_line(0);
        } else {
            self.layout.soft_line_before_body();
        }
        self.expression(expression);
        self.closing_comments();
        self.layout.close();
        self.layout.soft_line();
        self.token();
        self.layout.close();
    }
    /// Prints `a => b => body` with a single body.
    fn closure(&mut self, id: ExprId) {
        let mut body = id;
        while let ExprKind::Closure {
            parameter,
            body: inner,
            ..
        } = *self.kind(body)
        {
            if body != id {
                self.space();
            }
            self.expression(parameter);
            self.space();
            self.token();
            body = inner;
        }
        self.body(body);
    }
    fn arrows(&mut self, id: ExprId) {
        let mut parts = Vec::new();
        let mut last = id;
        while let ExprKind::Arrow {
            parameter, result, ..
        } = *self.kind(last)
        {
            parts.push(parameter);
            last = result;
        }
        parts.push(last);
        self.chain(parts[0], &parts[1..]);
    }
    /// Prints operands with one operator token before each of the others.
    fn chain(&mut self, first: ExprId, others: &[ExprId]) {
        if let [only] = others
            && self.is_hugged_operand(*only)
        {
            self.chained(first);
            self.space();
            self.token();
            self.space();
            self.chained(*only);
            return;
        }
        self.layout.open(Region::Chain);
        self.chained(first);
        for operand in others {
            self.line();
            self.token();
            self.space();
            self.chained(*operand);
        }
        self.layout.close();
    }
    /// Prints the `unsafe` and the `@` before a block.
    fn markers(&mut self, is_unsafe: bool, is_action: bool) {
        if is_unsafe {
            self.token();
            self.space();
        }
        if is_action {
            self.token();
        }
    }
    /// Prints an operand with the `unsafe` before it, which belongs to the arrow after it.
    fn chained(&mut self, operand: ExprId) {
        let start = self.ast.get(operand).expect("expression in this file").span;
        if self.next_code().span.byte_start < start.byte_start {
            self.token();
            self.space();
        }
        self.expression(operand);
    }
    fn tier(&self, id: ExprId) -> Option<Tier> {
        Some(match self.kind(id) {
            ExprKind::Where { .. } => Tier::Where,
            ExprKind::Is { .. } => Tier::Relation,
            ExprKind::CompareChain { links, .. } => {
                if links[0].op.is_equality() {
                    Tier::Equality
                } else {
                    Tier::Relation
                }
            }
            ExprKind::Binary { op, .. } => match op {
                BinaryOp::Star | BinaryOp::Slash | BinaryOp::Percent => Tier::Multiply,
                BinaryOp::Plus | BinaryOp::Minus => Tier::Add,
                BinaryOp::Shl | BinaryOp::Shr => Tier::Shift,
                _ => Tier::Other(*op),
            },
            _ => return None,
        })
    }
    /// Prints operators that group to the left, without recursion on the left side.
    fn operators(&mut self, id: ExprId) {
        let tier = self.tier(id);
        let mut first = id;
        let mut others = Vec::new();
        while self.tier(first) == tier {
            first = match self.kind(first) {
                ExprKind::Where {
                    base, condition, ..
                } => {
                    others.push(*condition);
                    *base
                }
                ExprKind::Is { ty, class, .. } => {
                    others.push(*class);
                    *ty
                }
                ExprKind::Binary { left, right, .. } => {
                    others.push(*right);
                    *left
                }
                ExprKind::CompareChain { first, links } => {
                    others.extend(links.iter().rev().map(|link: &ComparisonLink| link.next));
                    *first
                }
                _ => break,
            };
        }
        others.reverse();
        self.chain(first, &others);
    }
    fn is_leading(&self, id: ExprId) -> bool {
        matches!(
            self.kind(id),
            ExprKind::If {
                form: IfForm::Leading { .. },
                ..
            }
        )
    }
    /// Prints `if a then b else if c then d else e`. A chain like this is always split.
    fn conditional(&mut self, id: ExprId) {
        let is_chain = matches!(
            *self.kind(id),
            ExprKind::If { else_branch: Some(branch), .. } if self.is_leading(branch.expression)
        );
        self.layout.open(Region::Group);
        let mut next = id;
        while let ExprKind::If {
            form: IfForm::Leading { .. },
            condition,
            then_branch,
            else_branch,
            ..
        } = *self.kind(next)
        {
            self.token();
            self.space();
            self.expression(condition);
            self.space();
            self.token();
            self.body(then_branch);
            let Some(branch) = else_branch else {
                break;
            };
            let after_brace = match self.kind(then_branch) {
                // Without statements, a block in a chain can still be on one line.
                ExprKind::Block { statements, .. } => !is_chain || !statements.is_empty(),
                _ => false,
            };
            if after_brace {
                self.space();
            } else if is_chain {
                self.trailing_comments();
                self.layout.hard_line(0);
            } else {
                self.line();
            }
            self.token();
            next = branch.expression;
            if self.is_leading(next) {
                self.space();
            } else {
                self.body(next);
            }
        }
        self.layout.close();
    }
    fn is_trailing(&self, id: ExprId) -> bool {
        matches!(
            self.kind(id),
            ExprKind::If {
                form: IfForm::Trailing,
                ..
            }
        )
    }
    /// Whether a trailing conditional, or one in its `else`, chooses between blocks.
    fn has_block_branch(&self, id: ExprId) -> bool {
        let mut next = id;
        while self.is_trailing(next) {
            let ExprKind::If {
                then_branch,
                else_branch,
                ..
            } = *self.kind(next)
            else {
                break;
            };
            if self.is_block(then_branch) {
                return true;
            }
            let Some(branch) = else_branch else {
                return false;
            };
            next = branch.expression;
        }
        self.is_block(next)
    }
    /// Prints `a if b else c if d else e`, splitting before every keyword together.
    fn trailing_conditional(&mut self, id: ExprId) {
        // Braces already show where the branches are.
        let has_block = self.has_block_branch(id);
        self.layout.open(if has_block {
            Region::Group
        } else {
            Region::Chain
        });
        let mut next = id;
        while self.is_trailing(next) {
            let ExprKind::If {
                condition,
                then_branch,
                else_branch,
                ..
            } = *self.kind(next)
            else {
                break;
            };
            self.expression(then_branch);
            self.separate_branch(has_block);
            self.token();
            self.space();
            self.expression(condition);
            let Some(branch) = else_branch else {
                self.layout.close();
                return;
            };
            self.separate_branch(has_block);
            self.token();
            self.space();
            next = branch.expression;
        }
        self.expression(next);
        self.layout.close();
    }
    fn separate_branch(&mut self, has_block: bool) {
        if has_block {
            self.space();
        } else {
            self.line();
        }
    }
    /// Prints calls, members and indexing without recursion on the base.
    fn postfix(&mut self, id: ExprId) {
        let mut links = Vec::new();
        let mut base = id;
        loop {
            let inner = match *self.kind(base) {
                ExprKind::Call { callee, .. } => callee,
                ExprKind::Member { base, .. }
                | ExprKind::Associated { base, .. }
                | ExprKind::Index { base, .. } => base,
                _ => break,
            };
            links.push(base);
            base = inner;
        }
        self.expression(base);
        for link in links.into_iter().rev() {
            match *self.kind(link) {
                ExprKind::Call { argument, .. } => self.expression(argument),
                ExprKind::Index { index, .. } => self.group(index),
                ExprKind::Member { base, member, .. } => {
                    // `1 .0` isn't the number `1.0`.
                    if self.is_decimal(base)
                        && member.is_some_and(|member| member.kind == MemberKind::Position)
                    {
                        self.space();
                    }
                    self.token();
                    self.token();
                }
                _ => {
                    self.token();
                    self.token();
                }
            }
        }
    }
    fn is_decimal(&self, id: ExprId) -> bool {
        matches!(
            self.kind(id),
            ExprKind::Literal {
                kind: Literal::Int {
                    base: Base::Decimal,
                    ..
                },
                ..
            }
        )
    }
}
