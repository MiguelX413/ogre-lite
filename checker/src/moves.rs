//! Checks that a value isn't used again after it was given away.
//!
//! Passing, returning or naming a value gives it away, unless its type has `Copy`. Borrowing and
//! comparing only look at it, and so does calling a function with `->`. What only the compiler
//! runs, such as types, claims and proofs, doesn't use anything.
//!
//! A function takes the values that it captures. If it gives one of them away when it is called,
//! it can only be called once.
//!
//! A borrowed value can't be used once the value behind it was given away, or outside the block or
//! function that the value belongs to. Its type says what it borrows, as `lifetimes.rs` describes.
//! The types of functions and actions don't, so anything that went into one counts.

use crate::classes::Constraint;
use crate::declarations::Checker;
use crate::entailment::Answer;
use crate::lifetimes::{Flows, Region};
use crate::members::Target;
use crate::ownership::Ownership;
use crate::value::{Location, Value, ValueRef};
use ast::{BinaryOp, Calls, ExprId, ExprKind, StmtId, StmtKind, UnaryOp};
use resolver::Definition;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use syntax::Span;

/// The type of a name or a part where it is used, and the classes that types have there.
#[derive(Clone, Debug)]
pub(crate) struct Use {
    ty: ValueRef,
    assumptions: Rc<Vec<Constraint>>,
}

/// An operator in parentheses, which is a function that gives its first argument away when it gets
/// the second one.
#[derive(Debug)]
pub(crate) struct OperatorFunction {
    calls: ValueRef,
    operand: Use,
    span: Span,
}

/// What an expression does with a value that it names.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum Mode {
    Take,
    Look,
    /// Like `Take`, for a step of an `@{ }`. If that is another `@{ }`, it runs as part of the outer
    /// one.
    Step,
}

/// A local name, or a part of it, such as `line.start.x`.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Place {
    name: Location,
    parts: Vec<usize>,
}

/// The `&`s whose values something can borrow, and whether a `drop` can look at those values when it
/// is freed.
type Held = BTreeMap<ExprId, bool>;

fn add(held: &mut Held, others: &Held) {
    for (id, is_freed) in others {
        *held.entry(*id).or_default() |= is_freed;
    }
}

/// A value that an `&` borrows.
#[derive(Debug)]
struct Loan {
    /// This is `None` for a value without a name.
    place: Option<Place>,
    /// The block or function that the value belongs to.
    scope: usize,
}

#[derive(Debug)]
struct Local {
    /// How many functions are around it.
    depth: usize,
    scope: usize,
    /// What the functions and actions in its value borrow.
    held: Held,
}

/// Something that is freed at the end of a block or function, if it is still there.
#[derive(Debug)]
enum Freed {
    Name(Location),
    /// A value without a name that an `&` borrows, and what it borrows itself.
    Value(Span, Held),
}

/// A value from outside a function that the function uses.
#[derive(Debug)]
struct Capture {
    place: Place,
    span: Span,
    is_copied: bool,
    held: Held,
}

/// A function or an action around an expression.
#[derive(Debug, Default)]
struct Function {
    scope: usize,
    captures: Vec<Capture>,
    /// The first capture that a call gives away.
    gives_away: Option<(Location, Span)>,
}

#[derive(Debug, Default)]
struct Moves {
    flows: Flows,
    /// The functions around an expression, from the outside in.
    functions: Vec<Function>,
    locals: HashMap<Location, Local>,
    /// The parts of each name that were given away.
    gone: HashMap<Location, Vec<Vec<usize>>>,
    loans: HashMap<ExprId, Loan>,
    /// The innermost block or function here. Those inside it have higher numbers.
    scope: usize,
    /// How many blocks and functions there were so far.
    scopes: usize,
    /// The names and the values without one that are freed at the end of a block or function.
    freed: Vec<Freed>,
    /// The block that `ret` leaves here, and what its results borrow.
    returned: (usize, Held),
    /// The names and `&`s that have a problem already.
    reported: HashSet<Location>,
    reported_loans: HashSet<ExprId>,
}

impl Moves {
    /// Whether any of this place was given away.
    fn is_gone(&self, place: &Place) -> bool {
        self.gone.get(&place.name).is_some_and(|gone| {
            gone.iter()
                .any(|gone| gone.starts_with(&place.parts) || place.parts.starts_with(gone))
        })
    }
    fn borrows(&mut self, region: Region) -> Vec<ExprId> {
        let borrows = self.flows.borrows(region);
        let borrows = borrows.iter().copied();
        borrows.filter(|id| self.loans.contains_key(id)).collect()
    }
    /// Whether all of a name was given away.
    fn is_name_gone(&self, name: Location) -> bool {
        let gone = self.gone.get(&name);
        gone.is_some_and(|gone| gone.iter().any(Vec::is_empty))
    }
    /// Enters a block or function. Returns what `leave` needs to go back.
    fn enter(&mut self) -> (usize, usize) {
        self.scopes += 1;
        let outer = std::mem::replace(&mut self.scope, self.scopes);
        (outer, self.freed.len())
    }
}

impl Checker<'_> {
    /// Remembers the type of a name or a part, to see later whether it can be copied.
    pub(crate) fn note_use(&mut self, id: ExprId, ty: &ValueRef) {
        if let ExprKind::Name(_) | ExprKind::Member { .. } = self.kind(self.at(id)) {
            let used = self.use_of(ty);
            self.uses.insert(self.at(id), used);
        }
    }
    fn use_of(&self, ty: &ValueRef) -> Use {
        Use {
            ty: Rc::clone(ty),
            assumptions: Rc::clone(&self.context.assumptions),
        }
    }
    /// The type of an operator in parentheses, such as `U8 -> U8 -> U8` or `Int -> Int ~> Int`.
    pub(crate) fn operator_type(
        &mut self,
        operand: ValueRef,
        result: ValueRef,
        span: Span,
    ) -> ValueRef {
        let used = self.use_of(&operand);
        let inner = self.open_function(Rc::clone(&operand), result);
        if let Some((calls, _)) = inner.parameter() {
            self.context.operator_functions.push(OperatorFunction {
                calls: Rc::clone(calls),
                operand: used,
                span,
            });
        }
        crate::infer::function(operand, inner)
    }

    /// Checks the expressions of a declaration that can run, and decides which arrow their
    /// functions have.
    pub(crate) fn check_moves(&mut self) {
        let roots = std::mem::take(&mut self.context.roots);
        let operators = std::mem::take(&mut self.context.operator_functions);
        // Without all the types, some of this would be wrong.
        if !self.has_failed() {
            for OperatorFunction {
                calls,
                operand,
                span,
            } in operators
            {
                if !self.is_copied(&operand) && !self.can_be_once(&calls) {
                    self.report(Ownership::OperatorGivesAway, span);
                }
            }
            let mut moves = Moves {
                flows: Flows::new(&self.context.flows),
                ..Moves::default()
            };
            self.check_taken_apart();
            for root in &roots {
                self.walk(&mut moves, *root, Mode::Take);
            }
            if let Some(root) = roots.first().filter(|_| !self.has_failed()) {
                let borrows = moves.loans.keys().copied().collect();
                self.check_lifetimes(&moves.flows, &borrows, self.span(*root));
            }
        }
        for calls in std::mem::take(&mut self.context.open_calls) {
            if self.metas[calls].is_none() {
                self.solve(calls, Rc::new(Value::Calls(Calls::Many)));
            }
        }
    }
    /// Makes a function one that can be called once. Returns false if it has to be another one.
    fn can_be_once(&mut self, calls: &ValueRef) -> bool {
        let once = Rc::new(Value::Calls(Calls::Once));
        self.unify(calls, &once)
    }
    /// Whether using a value leaves it where it is. A type that isn't clear has its own problem.
    fn is_copied(&mut self, used: &Use) -> bool {
        let ty = self.unconstrained(&used.ty);
        if let Value::Integer { .. }
        | Value::Borrow { .. }
        | Value::Meta(_)
        | Value::Unknown
        | Value::Later
        | Value::Stuck(_) = &*ty
        {
            return true;
        }
        if self.is_type_level(&ty) {
            return true;
        }
        let constraint = Constraint {
            class: self.standard_class_id("Copy"),
            arguments: vec![ty],
        };
        let assumptions = Rc::clone(&used.assumptions);
        let outer = std::mem::replace(&mut self.context.assumptions, assumptions);
        let answer = self.with_own_steps(|checker| checker.has_instance(&constraint));
        self.context.assumptions = outer;
        answer != Answer::No
    }

    /// What the functions and actions in the value of an expression borrow. The rest is in its type.
    fn walk(&mut self, moves: &mut Moves, id: ExprId, mode: Mode) -> Held {
        if self.erased_places.contains(&self.at(id)) {
            return Held::new();
        }
        let held = crate::grow(|| self.walk_inner(moves, id, mode));
        let hides = held.is_empty() || self.can_hide(id);
        if hides { held } else { Held::new() }
    }
    fn can_hide(&mut self, id: ExprId) -> bool {
        let ty = self.types.get(&self.at(id)).cloned();
        ty.is_none_or(|ty| self.can_hide_borrows(&ty))
    }
    /// Everything that the value of an expression borrows.
    fn all_held(&mut self, moves: &mut Moves, id: ExprId, mut held: Held) -> Held {
        if let Some(ty) = self.types.get(&self.at(id)).cloned() {
            self.add_borrowed(moves, &ty, &mut held);
        }
        held
    }
    /// What a call gets can end up in its result, which a `drop` may look at when it is freed. The
    /// type of a function or an action wouldn't say so, so this assumes it for everything.
    fn given_to_call(mut held: Held) -> Held {
        for is_freed in held.values_mut() {
            *is_freed = true;
        }
        held
    }
    fn add_borrowed(&mut self, moves: &mut Moves, ty: &ValueRef, held: &mut Held) {
        if moves.loans.is_empty() {
            return;
        }
        for region in self.regions(ty) {
            for id in moves.borrows(region) {
                held.entry(id).or_default();
            }
        }
        for region in self.freed_regions(ty) {
            for id in moves.borrows(region) {
                held.insert(id, true);
            }
        }
    }
    /// Checks expressions whose values are used together, after the last one is there. Returns
    /// what each of them borrows, and the same without what their types say.
    fn walk_all(&mut self, moves: &mut Moves, ids: &[(ExprId, Mode)]) -> (Held, Held) {
        let (mut all, mut hidden) = (Held::new(), Held::new());
        let mut each = Vec::with_capacity(ids.len());
        for (id, mode) in ids {
            let held = self.walk(moves, *id, *mode);
            add(&mut hidden, &held);
            each.push((*id, self.all_held(moves, *id, held)));
        }
        for (id, held) in each {
            self.check_gone(moves, &held, self.span(id));
            add(&mut all, &held);
        }
        (all, hidden)
    }
    /// Reports a borrowed value that is used after the value behind it was given away.
    fn check_gone(&mut self, moves: &mut Moves, held: &Held, span: Span) {
        for id in held.keys() {
            if let Some(Loan {
                place: Some(place), ..
            }) = moves.loans.get(id)
                && moves.is_gone(place)
            {
                let name = self.name_text(place.name).to_owned();
                if moves.reported_loans.insert(*id) {
                    self.report(Ownership::BorrowedGone { name }, span);
                }
            }
        }
    }
    /// Reports a borrowed value that leaves the block or function that the value behind it is in.
    fn check_leaving(&mut self, moves: &mut Moves, held: &Held, scope: usize, span: Span) {
        for id in held.keys() {
            if let Some(loan) = moves.loans.get(id)
                && loan.scope >= scope
                && moves.reported_loans.insert(*id)
            {
                let place = loan.place.as_ref();
                let name = place.map(|place| self.name_text(place.name).to_owned());
                self.report(Ownership::BorrowedTooLong { name }, span);
            }
        }
    }
    fn walk_inner(&mut self, moves: &mut Moves, id: ExprId, mode: Mode) -> Held {
        let kind = self.kind(self.at(id));
        // Anything but a name or a part makes a new value, even if that is only looked at.
        let is_place = matches!(
            kind,
            ExprKind::Name(_) | ExprKind::Member { .. } | ExprKind::Group { .. }
        );
        let mode = if mode == Mode::Look && !is_place {
            Mode::Take
        } else {
            mode
        };
        match kind {
            ExprKind::Name(_) | ExprKind::Member { .. } => {
                if let Some(place) = self.place_of(id) {
                    self.use_place(moves, &place, id, mode)
                } else if let ExprKind::Member { base, .. } = self.kind(self.at(id)) {
                    let used = self.uses.get(&self.at(id)).cloned();
                    if mode != Mode::Look && used.is_some_and(|used| !self.is_copied(&used)) {
                        self.check_part(id);
                    }
                    self.walk(moves, *base, Mode::Take)
                } else {
                    Held::new()
                }
            }
            ExprKind::Group { expression, .. } => self.walk(moves, *expression, mode),
            ExprKind::Named { value, .. } => self.walk(moves, *value, Mode::Take),
            ExprKind::Tuple { elements, .. } => {
                let elements: Vec<_> = elements.iter().map(|id| (*id, Mode::Take)).collect();
                self.walk_all(moves, &elements).1
            }
            ExprKind::Unary {
                op: UnaryOp::Borrow,
                operand,
                ..
            } => {
                let held = self.walk(moves, *operand, Mode::Look);
                self.add_loan(moves, id, *operand, &held);
                held
            }
            ExprKind::Unary { operand, .. } => self.walk(moves, *operand, Mode::Take),
            ExprKind::Binary {
                op: BinaryOp::AndAnd | BinaryOp::OrOr,
                left,
                right,
                ..
            } => {
                self.walk(moves, *left, Mode::Take);
                self.walk_branches(moves, &[Some(*right), None], |checker, moves, right| {
                    checker.walk(moves, right, Mode::Take)
                })
            }
            ExprKind::Binary { left, right, .. } => {
                let sides = [(*left, Mode::Take), (*right, Mode::Take)];
                Self::given_to_call(self.walk_all(moves, &sides).0)
            }
            ExprKind::CompareChain { first, links } => {
                let links = links.iter().map(|link| link.next);
                let sides: Vec<_> = std::iter::once(*first)
                    .chain(links)
                    .map(|side| (side, Mode::Look))
                    .collect();
                self.walk_all(moves, &sides).0
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.walk(moves, *condition, Mode::Take);
                let otherwise = else_branch.as_ref().map(|branch| branch.expression);
                let branches = [Some(*then_branch), otherwise];
                self.walk_branches(moves, &branches, |checker, moves, branch| {
                    checker.walk(moves, branch, mode)
                })
            }
            ExprKind::Call { callee, argument } => self.walk_call(moves, *callee, *argument, mode),
            ExprKind::Closure { .. } | ExprKind::Match { .. } => self.walk_closure(moves, id),
            ExprKind::Block {
                marker: None,
                statements,
                tail,
                ..
            } => self.walk_block(moves, statements, *tail, mode),
            ExprKind::Block {
                statements, tail, ..
            } => {
                if mode == Mode::Step {
                    return self.walk_steps(moves, id, statements, *tail);
                }
                // An action can only run once, so it can give away anything.
                let (held, _) = self.walk_function(moves, |checker, moves| {
                    checker.walk_steps(moves, id, statements, *tail);
                });
                held
            }
            _ => Held::new(),
        }
    }
    fn walk_closure(&mut self, moves: &mut Moves, id: ExprId) -> Held {
        let (held, used) = self.walk_function(moves, |checker, moves| {
            let scope = moves.scope;
            checker.walk_cases(moves, id, Mode::Take, &Held::new(), Some(scope));
        });
        if let Some((name, span)) = used
            && let Some(calls) = self.closure_calls.get(&self.at(id)).cloned()
            && !self.can_be_once(&calls)
        {
            let kind = Ownership::GivesAway {
                name: self.name_text(name).to_owned(),
                function: self.start_of(id),
            };
            self.report(kind, span);
        }
        held
    }
    /// Checks what is freed at the end of a block or function, and leaves it.
    fn leave(&mut self, moves: &mut Moves, outer: (usize, usize)) {
        let (scope, count) = outer;
        for freed in moves.freed.split_off(count).into_iter().rev() {
            match freed {
                Freed::Name(name) => self.check_freed(moves, name),
                Freed::Value(span, held) => self.check_freed_value(moves, &held, None, span),
            }
        }
        moves.scope = scope;
    }
    /// Checks that what a name borrows is still there when its value is freed.
    fn check_freed(&mut self, moves: &mut Moves, name: Location) {
        if moves.loans.is_empty() || moves.is_name_gone(name) {
            return;
        }
        let (Some(local), Some(ty)) = (moves.locals.get(&name), self.locals.get(&name).cloned())
        else {
            return;
        };
        let mut held = local.held.clone();
        if !held.is_empty() && !self.can_hide_borrows(&ty) {
            held.clear();
        }
        self.add_borrowed(moves, &ty, &mut held);
        self.check_freed_value(moves, &held, Some(name), self.span(name.id));
    }
    fn check_freed_value(
        &mut self,
        moves: &mut Moves,
        held: &Held,
        name: Option<Location>,
        span: Span,
    ) {
        for (id, is_freed) in held {
            if *is_freed
                && let Some(Loan {
                    place: Some(place), ..
                }) = moves.loans.get(id)
                && moves.is_gone(place)
            {
                let kind = Ownership::FreedLate {
                    name: name.map(|name| self.name_text(name).to_owned()),
                    borrowed: self.name_text(place.name).to_owned(),
                };
                if moves.reported_loans.insert(*id) {
                    self.report(kind, span);
                }
            }
        }
    }
    /// Remembers what an `&` borrows. Constants last forever, and so does what only the compiler
    /// knows.
    fn add_loan(&mut self, moves: &mut Moves, id: ExprId, operand: ExprId, held: &Held) {
        let mut origin = self.without_parentheses(operand);
        while let ExprKind::Member { base, .. } = self.kind(self.at(origin)) {
            origin = self.without_parentheses(*base);
        }
        let is_name = matches!(
            self.kind(self.at(origin)),
            ExprKind::Name(_) | ExprKind::Associated { .. }
        );
        let place = self.place_of(operand);
        let local = place
            .as_ref()
            .and_then(|place| moves.locals.get(&place.name));
        if local.is_none() && !is_name {
            let held = self.all_held(moves, operand, held.clone());
            moves.freed.push(Freed::Value(self.span(operand), held));
        }
        let place = self.place_of(operand);
        let local = place
            .as_ref()
            .and_then(|place| moves.locals.get(&place.name));
        let scope = match (local, moves.functions.last()) {
            (None, _) if is_name => return,
            (None, _) => moves.scope,
            // The function has the value now.
            (Some(local), Some(function)) if local.depth < moves.functions.len() => function.scope,
            (Some(local), _) => local.scope,
        };
        // Something that was given away has its own problem.
        if !place.as_ref().is_some_and(|place| moves.is_gone(place)) {
            moves.loans.insert(id, Loan { place, scope });
        }
    }
    fn walk_block(
        &mut self,
        moves: &mut Moves,
        statements: &[StmtId],
        tail: Option<ExprId>,
        mode: Mode,
    ) -> Held {
        let outer = moves.enter();
        for statement in statements {
            self.walk_statement(moves, *statement);
        }
        let mut held = Held::new();
        if let Some(tail) = tail {
            held = self.walk(moves, tail, mode);
            let all = self.all_held(moves, tail, held.clone());
            self.check_leaving(moves, &all, moves.scope, self.span(tail));
        }
        self.leave(moves, outer);
        held
    }
    fn walk_statement(&mut self, moves: &mut Moves, statement: StmtId) {
        match self.statement(self.context.file, statement) {
            StmtKind::Let(binding) => {
                let held = self.walk(moves, binding.initializer, Mode::Take);
                self.enter_names(moves, binding.pattern, &held);
            }
            StmtKind::Expression { expression, .. } => {
                self.walk(moves, *expression, Mode::Take);
            }
            _ => {}
        }
    }
    /// Checks the inside of an `@{ }`. The steps of an `IO` run one after the other. Any other
    /// action can keep a step and run it after the block, together with the ones that follow.
    fn walk_steps(
        &mut self,
        moves: &mut Moves,
        id: ExprId,
        statements: &[StmtId],
        tail: Option<ExprId>,
    ) -> Held {
        let outer = moves.enter();
        let outer_returned = std::mem::replace(&mut moves.returned, (moves.scope, Held::new()));
        let mut steps = Vec::new();
        for statement in statements {
            match self.statement(self.context.file, *statement) {
                StmtKind::Bind(binding) => {
                    let held = self.walk(moves, binding.initializer, Mode::Step);
                    self.enter_names(moves, binding.pattern, &held);
                    steps.push((binding.initializer, held));
                }
                StmtKind::Expression { expression, .. } => {
                    let held = self.walk(moves, *expression, Mode::Step);
                    steps.push((*expression, held));
                }
                StmtKind::Return {
                    value: Some(value), ..
                } => {
                    let held = self.walk(moves, *value, Mode::Take);
                    let all = self.all_held(moves, *value, held.clone());
                    self.check_leaving(moves, &all, moves.returned.0, self.span(*value));
                    add(&mut moves.returned.1, &held);
                }
                _ => self.walk_statement(moves, *statement),
            }
        }
        if let Some(tail) = tail {
            let held = self.walk(moves, tail, Mode::Step);
            steps.push((tail, held));
        }
        let ty = self.types.get(&self.at(id)).cloned();
        let result = ty.and_then(|ty| match &*self.unconstrained(&ty) {
            Value::Io(result) => Some(Rc::clone(result)),
            _ => None,
        });
        let (_, mut held) = std::mem::replace(&mut moves.returned, outer_returned);
        let last = tail.and_then(|_| steps.pop());
        if let Some(result) = &result {
            // The steps are over, so only the result of the last one matters.
            if let Some((tail, step)) = last {
                if self.can_hide_borrows(result) {
                    add(&mut held, &step);
                }
                let mut all = held.clone();
                self.add_borrowed(moves, result, &mut all);
                self.check_leaving(moves, &all, moves.scope, self.span(tail));
            }
        } else {
            for (step, hidden) in steps.into_iter().chain(last) {
                let all = self.all_held(moves, step, hidden);
                self.check_gone(moves, &all, self.span(step));
                self.check_leaving(moves, &all, moves.scope, self.span(step));
                add(&mut held, &all);
            }
        }
        self.leave(moves, outer);
        held
    }
    fn walk_call(
        &mut self,
        moves: &mut Moves,
        callee: ExprId,
        argument: ExprId,
        mode: Mode,
    ) -> Held {
        let inner = self.without_parentheses(callee);
        if let ExprKind::Closure { .. } | ExprKind::Match { .. } = self.kind(self.at(inner)) {
            // This is called where it is written, so it doesn't have to capture anything.
            let held = self.walk(moves, argument, Mode::Take);
            return self.walk_cases(moves, inner, mode, &held, None);
        }
        let used = self.uses.get(&self.at(inner)).cloned();
        let ty = used.map(|used| self.unborrowed(&used.ty));
        let is_once = ty.is_some_and(|ty| {
            let calls = ty.parameter().map(|(calls, _)| self.force(calls));
            calls.is_some_and(|calls| matches!(*calls, Value::Calls(Calls::Once)))
        });
        let callee_mode = if is_once { Mode::Take } else { Mode::Look };
        let all = [(callee, callee_mode), (argument, Mode::Take)];
        Self::given_to_call(self.walk_all(moves, &all).0)
    }
    /// Checks the bodies of a closure or a `match`, of which only one runs. What the argument
    /// borrows is known if this is called right away. Otherwise there is the scope of the function.
    fn walk_cases(
        &mut self,
        moves: &mut Moves,
        id: ExprId,
        mode: Mode,
        argument: &Held,
        function: Option<usize>,
    ) -> Held {
        let only = [id];
        let closures = match self.kind(self.at(id)) {
            ExprKind::Match { closures, .. } => &closures[..],
            _ => &only,
        };
        let closures: Vec<_> = closures.iter().copied().map(Some).collect();
        self.walk_branches(moves, &closures, |checker, moves, closure| {
            let ExprKind::Closure {
                parameter, body, ..
            } = checker.kind(checker.at(closure))
            else {
                return Held::new();
            };
            let outer = moves.enter();
            checker.enter_names(moves, *parameter, argument);
            let held = checker.walk(moves, *body, mode);
            let all = checker.all_held(moves, *body, held.clone());
            let scope = function.unwrap_or(moves.scope);
            checker.check_leaving(moves, &all, scope, checker.span(*body));
            checker.leave(moves, outer);
            held
        })
    }
    /// Checks expressions of which only one runs. What any of them gives away is gone after that.
    fn walk_branches(
        &mut self,
        moves: &mut Moves,
        branches: &[Option<ExprId>],
        mut walk: impl FnMut(&mut Self, &mut Moves, ExprId) -> Held,
    ) -> Held {
        let before = moves.gone.clone();
        let mut after = before.clone();
        let mut held = Held::new();
        let mut states = Vec::with_capacity(branches.len());
        if branches.iter().any(Option::is_none) {
            states.push(before.clone());
        }
        for branch in branches.iter().flatten() {
            moves.gone.clone_from(&before);
            add(&mut held, &walk(self, moves, *branch));
            for (name, gone) in &moves.gone {
                let all = after.entry(*name).or_default();
                for parts in gone {
                    if !all.contains(parts) {
                        all.push(parts.clone());
                    }
                }
            }
            states.push(std::mem::take(&mut moves.gone));
        }
        // A branch frees what only another one gives away.
        for state in states {
            moves.gone = state;
            let names = after.keys().filter(|name| !before.contains_key(name));
            for name in names.copied().collect::<Vec<_>>() {
                if after[&name].iter().any(Vec::is_empty) {
                    self.check_freed(moves, name);
                }
            }
        }
        moves.gone = after;
        held
    }
    /// Checks the inside of a function, and takes what it captures. Returns what those values
    /// borrow, and the first one that a call gives away.
    fn walk_function(
        &mut self,
        moves: &mut Moves,
        walk: impl FnOnce(&mut Self, &mut Moves),
    ) -> (Held, Option<(Location, Span)>) {
        // The captured values are all there when the function is called.
        let outside = std::mem::take(&mut moves.gone);
        let outer = moves.enter();
        moves.functions.push(Function {
            scope: moves.scope,
            ..Function::default()
        });
        walk(self, moves);
        self.leave(moves, outer);
        moves.gone = outside;
        let mut function = moves.functions.pop().unwrap_or_default();
        // What is copied comes first. A part isn't taken separately from the whole.
        function
            .captures
            .sort_by_key(|capture| (!capture.is_copied, capture.place.parts.len()));
        let mut taken: Vec<Place> = Vec::new();
        let mut held = Held::new();
        for capture in function.captures {
            let place = &capture.place;
            let is_inside = taken
                .iter()
                .any(|whole| whole.name == place.name && place.parts.starts_with(&whole.parts));
            add(&mut held, &capture.held);
            if !is_inside {
                if !capture.is_copied {
                    taken.push(place.clone());
                }
                self.use_value(moves, capture, true);
            }
        }
        (held, function.gives_away)
    }
    fn enter_names(&self, moves: &mut Moves, pattern: ExprId, held: &Held) {
        let ast = self.sources[self.context.file].ast;
        for (name, _) in ast.within(pattern) {
            let name = self.at(name);
            // A value that types need is known when compiling, so there is always another one.
            if self.run_time.contains(&name) {
                let local = Local {
                    depth: moves.functions.len(),
                    scope: moves.scope,
                    held: held.clone(),
                };
                moves.locals.insert(name, local);
                moves.freed.push(Freed::Name(name));
            }
        }
    }

    /// How a closure or a `match` starts.
    fn start_of(&self, id: ExprId) -> String {
        let at = self.at(id);
        let ExprKind::Closure { parameter, .. } = self.kind(at) else {
            return "match { … }".to_owned();
        };
        let Span {
            byte_start,
            byte_end,
            ..
        } = self.span(*parameter);
        let source = self.sources[at.file].ast.source();
        format!("{} => …", &source[byte_start..byte_end])
    }

    /// The local name that an expression refers to, or a part of it.
    fn place_of(&self, id: ExprId) -> Option<Place> {
        let at = self.at(self.without_parentheses(id));
        match self.kind(at) {
            ExprKind::Name(_) => match self.definition(at)? {
                Definition::Local(name) => Some(Place {
                    name: at.sibling(name),
                    parts: Vec::new(),
                }),
                _ => None,
            },
            ExprKind::Member { base, .. } => {
                let mut place = self.place_of(*base)?;
                let Some(Target::Part(index)) = self.members.get(&at) else {
                    return None;
                };
                place.parts.push(*index);
                Some(place)
            }
            _ => None,
        }
    }
    /// Reports a part that is taken out of a value whose type has `Drop`.
    fn check_part(&mut self, id: ExprId) {
        let mut inner = self.without_parentheses(id);
        while let ExprKind::Member { base, .. } = self.kind(self.at(inner)) {
            if let Some(ty) = self.types.get(&self.at(*base)).cloned()
                && let Some(ty) = self.drop_around(&ty)
            {
                return self.report_taken_apart(&ty, self.span(id));
            }
            inner = self.without_parentheses(*base);
        }
    }
    fn use_place(&mut self, moves: &mut Moves, place: &Place, id: ExprId, mode: Mode) -> Held {
        let Some(used) = self.uses.get(&self.at(id)).cloned() else {
            return Held::new();
        };
        let is_copied = self.is_copied(&used);
        if mode != Mode::Look && !is_copied {
            self.check_part(id);
        }
        let local = moves.locals.get(&place.name);
        let hidden = local.map_or_default(|local| local.held.clone());
        let hides = !hidden.is_empty() && self.can_hide_borrows(&used.ty);
        let hidden = if hides { hidden } else { Held::new() };
        let mut held = hidden.clone();
        self.add_borrowed(moves, &used.ty, &mut held);
        let capture = Capture {
            place: place.clone(),
            span: self.span(id),
            is_copied,
            held,
        };
        self.use_value(moves, capture, mode != Mode::Look);
        hidden
    }
    fn use_value(&mut self, moves: &mut Moves, used: Capture, is_taken: bool) {
        let Some(depth) = moves.locals.get(&used.place.name).map(|local| local.depth) else {
            return;
        };
        let (name, span) = (used.place.name, used.span);
        if moves.is_gone(&used.place) {
            if moves.reported.insert(name) {
                let name = self.name_text(name).to_owned();
                self.report(Ownership::UsedAgain { name }, span);
            }
            return;
        }
        self.check_gone(moves, &used.held, span);
        let is_given = is_taken && !used.is_copied;
        if is_given {
            let gone = moves.gone.entry(name).or_default();
            gone.push(used.place.parts.clone());
        }
        if depth < moves.functions.len()
            && let Some(function) = moves.functions.last_mut()
        {
            if is_given {
                function.gives_away.get_or_insert((name, span));
            }
            let mut captures = function.captures.iter_mut();
            if let Some(known) = captures.find(|known| known.place == used.place) {
                add(&mut known.held, &used.held);
            } else {
                function.captures.push(used);
            }
        }
    }
}
