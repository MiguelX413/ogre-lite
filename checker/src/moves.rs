//! Checks that a value isn't used again after it was given away.
//!
//! Passing, returning or naming a value gives it away, unless its type has `Copy`. Borrowing and
//! comparing only look at it, and so does calling a function with `->`. What only the compiler
//! runs, such as types, claims and proofs, doesn't use anything.
//!
//! A function takes the values that it captures. If it gives one of them away when it is called,
//! it can only be called once.

use crate::classes::Constraint;
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::entailment::Answer;
use crate::members::Target;
use crate::value::{Location, Value, ValueRef};
use ast::{BinaryOp, Calls, ExprId, ExprKind, StmtId, StmtKind, UnaryOp};
use resolver::Definition;
use std::collections::{HashMap, HashSet};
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
    /// This takes a value too. An `@{ }` here runs right away, as part of the one around it.
    Step,
}

/// A local name, or a part of it, such as `line.start.x`.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Place {
    name: Location,
    parts: Vec<usize>,
}

/// A value from outside a function that the function uses.
#[derive(Debug)]
struct Capture {
    place: Place,
    span: Span,
    is_copied: bool,
}

#[derive(Debug, Default)]
struct Function {
    captures: Vec<Capture>,
    /// The first capture that a call gives away.
    gives_away: Option<(Location, Span)>,
}

#[derive(Debug, Default)]
struct Moves {
    /// The functions around an expression, from the outside in.
    functions: Vec<Function>,
    /// How many functions are around each local name.
    depths: HashMap<Location, usize>,
    /// The parts of each name that were given away.
    gone: HashMap<Location, Vec<Vec<usize>>>,
    reported: HashSet<Location>,
}

impl Moves {
    /// Whether any of this place was given away.
    fn is_gone(&self, place: &Place) -> bool {
        self.gone.get(&place.name).is_some_and(|gone| {
            gone.iter()
                .any(|gone| gone.starts_with(&place.parts) || place.parts.starts_with(gone))
        })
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
                    self.report(DiagnosticKind::OperatorGivesAway, span);
                }
            }
            for root in roots {
                self.walk(&mut Moves::default(), root, Mode::Take);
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
        | Value::Borrow(_)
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

    fn walk(&mut self, moves: &mut Moves, id: ExprId, mode: Mode) {
        if self.erased_places.contains(&self.at(id)) {
            return;
        }
        crate::grow(|| self.walk_inner(moves, id, mode));
    }
    fn walk_all(&mut self, moves: &mut Moves, ids: &[ExprId]) {
        for id in ids {
            self.walk(moves, *id, Mode::Take);
        }
    }
    fn walk_inner(&mut self, moves: &mut Moves, id: ExprId, mode: Mode) {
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
                    self.use_place(moves, &place, id, mode);
                } else if let ExprKind::Member { base, .. } = self.kind(self.at(id)) {
                    self.walk(moves, *base, Mode::Take);
                }
            }
            ExprKind::Group { expression, .. } => self.walk(moves, *expression, mode),
            ExprKind::Named { value, .. } => self.walk(moves, *value, Mode::Take),
            ExprKind::Tuple { elements, .. } => self.walk_all(moves, elements),
            ExprKind::Unary { op, operand, .. } => {
                let is_borrowed = *op == UnaryOp::Borrow;
                let mode = if is_borrowed { Mode::Look } else { Mode::Take };
                self.walk(moves, *operand, mode);
            }
            ExprKind::Binary {
                op, left, right, ..
            } => {
                self.walk(moves, *left, Mode::Take);
                if let BinaryOp::AndAnd | BinaryOp::OrOr = op {
                    self.walk_branches(moves, &[Some(*right), None], Mode::Take);
                } else {
                    self.walk(moves, *right, Mode::Take);
                }
            }
            ExprKind::CompareChain { first, links } => {
                self.walk(moves, *first, Mode::Look);
                for link in links {
                    self.walk(moves, link.next, Mode::Look);
                }
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.walk(moves, *condition, Mode::Take);
                let otherwise = else_branch.as_ref().map(|branch| branch.expression);
                self.walk_branches(moves, &[Some(*then_branch), otherwise], mode);
            }
            ExprKind::Call { callee, argument } => self.walk_call(moves, *callee, *argument, mode),
            ExprKind::Closure { .. } | ExprKind::Match { .. } => {
                let used = self.walk_function(moves, |checker, moves| {
                    checker.walk_cases(moves, id, Mode::Take);
                });
                if let Some((name, span)) = used
                    && let Some(calls) = self.closure_calls.get(&self.at(id)).cloned()
                    && !self.can_be_once(&calls)
                {
                    let kind = DiagnosticKind::GivesAway {
                        name: self.name_text(name).to_owned(),
                        function: self.start_of(id),
                    };
                    self.report(kind, span);
                }
            }
            ExprKind::Block {
                marker,
                statements,
                tail,
                ..
            } => {
                if marker.is_some() && mode != Mode::Step {
                    // An action can only run once, so it can give away anything.
                    self.walk_function(moves, |checker, moves| {
                        checker.walk_block(moves, statements, *tail, Mode::Step);
                    });
                } else {
                    self.walk_block(moves, statements, *tail, mode);
                }
            }
            _ => {}
        }
    }
    fn walk_block(
        &mut self,
        moves: &mut Moves,
        statements: &[StmtId],
        tail: Option<ExprId>,
        mode: Mode,
    ) {
        for statement in statements {
            match self.statement(self.context.file, *statement) {
                StmtKind::Let(binding) => {
                    self.walk(moves, binding.initializer, Mode::Take);
                    self.enter_names(moves, binding.pattern);
                }
                StmtKind::Bind(binding) => {
                    self.walk(moves, binding.initializer, Mode::Step);
                    self.enter_names(moves, binding.pattern);
                }
                StmtKind::Expression { expression, .. } => self.walk(moves, *expression, mode),
                StmtKind::Return {
                    value: Some(value), ..
                } => self.walk(moves, *value, Mode::Take),
                _ => {}
            }
        }
        if let Some(tail) = tail {
            self.walk(moves, tail, mode);
        }
    }
    fn walk_call(&mut self, moves: &mut Moves, callee: ExprId, argument: ExprId, mode: Mode) {
        let inner = self.without_parentheses(callee);
        if let ExprKind::Closure { .. } | ExprKind::Match { .. } = self.kind(self.at(inner)) {
            // This is called where it is written, so it doesn't have to capture anything.
            self.walk(moves, argument, Mode::Take);
            return self.walk_cases(moves, inner, mode);
        }
        let used = self.uses.get(&self.at(inner)).cloned();
        let ty = used.map(|used| self.unborrowed(&used.ty));
        let is_once = ty.is_some_and(|ty| {
            let calls = ty.parameter().map(|(calls, _)| self.force(calls));
            calls.is_some_and(|calls| matches!(*calls, Value::Calls(Calls::Once)))
        });
        self.walk(moves, callee, if is_once { Mode::Take } else { Mode::Look });
        self.walk(moves, argument, Mode::Take);
    }
    /// Checks the bodies of a closure or a `match`, of which only one runs.
    fn walk_cases(&mut self, moves: &mut Moves, id: ExprId, mode: Mode) {
        let only = [id];
        let closures = match self.kind(self.at(id)) {
            ExprKind::Match { closures, .. } => &closures[..],
            _ => &only,
        };
        let mut bodies = Vec::with_capacity(closures.len());
        for closure in closures {
            if let ExprKind::Closure {
                parameter, body, ..
            } = self.kind(self.at(*closure))
            {
                self.enter_names(moves, *parameter);
                bodies.push(Some(*body));
            }
        }
        self.walk_branches(moves, &bodies, mode);
    }
    /// Checks expressions of which only one runs. What any of them gives away is gone after that.
    fn walk_branches(&mut self, moves: &mut Moves, branches: &[Option<ExprId>], mode: Mode) {
        let before = moves.gone.clone();
        let mut after = before.clone();
        for branch in branches.iter().flatten() {
            moves.gone.clone_from(&before);
            self.walk(moves, *branch, mode);
            for (name, gone) in moves.gone.drain() {
                let all = after.entry(name).or_default();
                for parts in gone {
                    if !all.contains(&parts) {
                        all.push(parts);
                    }
                }
            }
        }
        moves.gone = after;
    }
    /// Checks the inside of a function, and takes what it captures. Returns the first capture that
    /// a call gives away.
    fn walk_function(
        &mut self,
        moves: &mut Moves,
        walk: impl FnOnce(&mut Self, &mut Moves),
    ) -> Option<(Location, Span)> {
        // The captured values are all there when the function is called.
        let outside = std::mem::take(&mut moves.gone);
        moves.functions.push(Function::default());
        walk(self, moves);
        moves.gone = outside;
        let mut function = moves.functions.pop()?;
        // What is copied comes first. A part isn't taken separately from the whole.
        function
            .captures
            .sort_by_key(|capture| (!capture.is_copied, capture.place.parts.len()));
        let mut taken: Vec<Place> = Vec::new();
        for Capture {
            place,
            span,
            is_copied,
        } in function.captures
        {
            let is_inside = taken
                .iter()
                .any(|whole| whole.name == place.name && place.parts.starts_with(&whole.parts));
            if !is_inside {
                self.use_value(moves, &place, span, is_copied, true);
                if !is_copied {
                    taken.push(place);
                }
            }
        }
        function.gives_away
    }
    fn enter_names(&self, moves: &mut Moves, pattern: ExprId) {
        let ast = self.sources[self.context.file].ast;
        for (name, _) in ast.within(pattern) {
            let name = self.at(name);
            // A value that types need is known when compiling, so there is always another one.
            if self.run_time.contains(&name) {
                moves.depths.insert(name, moves.functions.len());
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
    fn use_place(&mut self, moves: &mut Moves, place: &Place, id: ExprId, mode: Mode) {
        let Some(used) = self.uses.get(&self.at(id)).cloned() else {
            return;
        };
        let is_copied = self.is_copied(&used);
        self.use_value(moves, place, self.span(id), is_copied, mode != Mode::Look);
    }
    fn use_value(
        &mut self,
        moves: &mut Moves,
        place: &Place,
        span: Span,
        is_copied: bool,
        is_taken: bool,
    ) {
        let Some(depth) = moves.depths.get(&place.name).copied() else {
            return;
        };
        if moves.is_gone(place) {
            if moves.reported.insert(place.name) {
                let name = self.name_text(place.name).to_owned();
                self.report(DiagnosticKind::UsedAgain { name }, span);
            }
            return;
        }
        let is_given = is_taken && !is_copied;
        if depth < moves.functions.len()
            && let Some(function) = moves.functions.last_mut()
        {
            let is_known = |capture: &Capture| capture.place == *place;
            if !function.captures.iter().any(is_known) {
                function.captures.push(Capture {
                    place: place.clone(),
                    span,
                    is_copied,
                });
            }
            if is_given {
                function.gives_away.get_or_insert((place.name, span));
            }
        }
        if is_given {
            let gone = moves.gone.entry(place.name).or_default();
            gone.push(place.parts.clone());
        }
    }
}
