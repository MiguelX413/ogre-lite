//! Checks that a function that calls itself does so with something smaller each time.

use crate::arithmetic::{Formula, Linear};
use crate::declarations::{Checker, Context};
use crate::facts::Proof;
use crate::members::Target;
use crate::value::{Environment, Location};
use ast::{ExprId, ExprKind, StmtKind, UnaryOp};
use resolver::Definition;
use std::collections::{HashMap, HashSet};

/// Where something is in the arguments of a function: the position of the argument, and then the
/// positions in the tuples inside it.
type Path = Vec<usize>;

/// What a value has to do with an argument.
#[derive(Clone, Debug)]
struct Relation {
    path: Path,
    /// Whether it is only a part of what is there.
    is_part: bool,
}

/// What the names in a function have to do with its arguments.
type Relations = HashMap<ExprId, Vec<Relation>>;

impl Checker<'_> {
    /// Remembers what is known where a function calls itself.
    pub(crate) fn note_recursion(&mut self, callee: ExprId, argument: ExprId) {
        let mut head = callee;
        while let ExprKind::Call {
            callee: expression, ..
        }
        | ExprKind::Group { expression, .. } = self.kind(self.at(head))
        {
            head = *expression;
        }
        let declaration = self.named_declaration(self.at(head));
        if declaration.is_some() && declaration == self.context.declaration {
            let environment = self.context.environment.clone();
            self.recursion.insert(self.at(argument), environment);
        }
    }
    /// Finds where a function uses itself without making the same argument smaller every time.
    pub(crate) fn endless_call(&mut self, root: Location, uses: &[Location]) -> Option<Location> {
        if uses.is_empty() {
            return None;
        }
        let callers = self.callers(root);
        let bindings = self.local_bindings(root);
        let mut common: Option<HashSet<Path>> = None;
        for used in uses {
            let mut relations = Relations::new();
            for (index, pattern) in self.parameters(root, *used).into_iter().enumerate() {
                let whole = Relation {
                    path: vec![index],
                    is_part: false,
                };
                self.relate(root.sibling(pattern), &[whole], &mut relations);
            }
            for (pattern, value) in &bindings {
                self.relate_to(root.sibling(*pattern), root.sibling(*value), &mut relations);
            }
            let calls = self.own_arguments(*used, &callers);
            if calls.is_empty() {
                return Some(*used);
            }
            for arguments in calls {
                let mut smaller = HashSet::new();
                for (index, argument) in arguments.into_iter().enumerate() {
                    let argument = root.sibling(argument);
                    let known = self.recursion.get(&argument).cloned();
                    self.add_smaller(
                        vec![index],
                        argument,
                        known.as_ref(),
                        &relations,
                        &mut smaller,
                    );
                }
                if let Some(common) = &common {
                    smaller.retain(|path| common.contains(path));
                }
                if smaller.is_empty() {
                    return Some(*used);
                }
                common = Some(smaller);
            }
        }
        None
    }
    /// The call or the parentheses around each expression that is called.
    fn callers(&self, root: Location) -> HashMap<ExprId, ExprId> {
        let ast = self.sources[root.file].ast;
        let mut found = HashMap::new();
        for (id, expression) in ast.within(root.id) {
            if let ExprKind::Call { callee: inner, .. }
            | ExprKind::Group {
                expression: inner, ..
            } = &expression.kind
            {
                found.insert(*inner, id);
            }
        }
        found
    }
    /// The patterns that get a value from a `let` or a `match`, in the order of the source.
    fn local_bindings(&self, root: Location) -> Vec<(ExprId, ExprId)> {
        let ast = self.sources[root.file].ast;
        let mut found = Vec::new();
        for (_, expression) in ast.within(root.id) {
            match &expression.kind {
                ExprKind::Block { statements, .. } => {
                    for statement in statements {
                        if let StmtKind::Let(binding) = self.statement(root.file, *statement) {
                            found.push((binding.pattern, binding.initializer));
                        }
                    }
                }
                ExprKind::Call { callee, argument } => {
                    let callee = self.inside_groups(root.sibling(*callee));
                    if let ExprKind::Match { closures, .. } = self.kind(callee) {
                        for closure in closures {
                            if let ExprKind::Closure { parameter, .. } =
                                self.kind(root.sibling(*closure))
                            {
                                found.push((*parameter, *argument));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        found.sort_by_key(|(pattern, _)| self.start(root.sibling(*pattern)));
        found
    }
    fn start(&self, at: Location) -> usize {
        self.place(at).0
    }
    /// Where an expression starts and ends.
    pub(crate) fn place(&self, at: Location) -> (usize, usize) {
        let ast = self.sources[at.file].ast;
        let span = ast.get(at.id).map(|expression| expression.span);
        span.map_or((0, 0), |span| (span.byte_start, span.byte_end))
    }
    /// The expression in parentheses that only group it.
    fn inside_groups(&self, mut at: Location) -> Location {
        while let ExprKind::Group { expression, .. } = self.kind(at)
            && !self.is_named_in(at.sibling(*expression))
        {
            at = at.sibling(*expression);
        }
        at
    }
    /// The patterns that the arguments of a function have around an expression.
    fn parameters(&self, root: Location, used: Location) -> Vec<ExprId> {
        let (start, end) = self.place(used);
        let mut found = Vec::new();
        let mut at = self.inside_groups(root);
        loop {
            let closures = match self.kind(at) {
                ExprKind::Closure { .. } => vec![at.id],
                ExprKind::Match { closures, .. } => closures.clone(),
                _ => return found,
            };
            let around = closures.into_iter().find_map(|closure| {
                let ExprKind::Closure {
                    parameter, body, ..
                } = self.kind(at.sibling(closure))
                else {
                    return None;
                };
                let body = at.sibling(*body);
                let (body_start, body_end) = self.place(body);
                (body_start <= start && end <= body_end).then_some((*parameter, body))
            });
            let Some((parameter, body)) = around else {
                return found;
            };
            found.push(parameter);
            at = self.inside_groups(body);
        }
    }
    /// Notes what the names in a pattern have to do with the arguments, given that for the value.
    fn relate(&self, pattern: Location, known: &[Relation], relations: &mut Relations) {
        if known.is_empty() {
            return;
        }
        let parts = || {
            let parts = known.iter().cloned();
            parts.map(|relation| Relation {
                is_part: true,
                ..relation
            })
        };
        match self.kind(pattern) {
            ExprKind::Name(_) => {
                relations.insert(pattern.id, known.to_vec());
            }
            ExprKind::Call { argument, .. } => {
                let parts: Vec<_> = parts().collect();
                self.relate(pattern.sibling(*argument), &parts, relations);
            }
            ExprKind::Tuple { elements, .. } => {
                self.relate_elements(pattern, elements, known, relations);
            }
            ExprKind::Group { expression, .. }
                if self.is_named_in(pattern.sibling(*expression)) =>
            {
                self.relate_elements(pattern, &[*expression], known, relations);
            }
            ExprKind::Group { expression, .. } | ExprKind::Typed { expression, .. } => {
                self.relate(pattern.sibling(*expression), known, relations);
            }
            _ => {}
        }
    }
    /// Notes what the names in a pattern have to do with the arguments, given the expression that
    /// it takes apart.
    fn relate_to(&self, pattern: Location, value: Location, relations: &mut Relations) {
        let (pattern, value) = (self.inside_groups(pattern), self.inside_groups(value));
        if let (
            ExprKind::Tuple { elements, .. },
            ExprKind::Tuple {
                elements: values, ..
            },
        ) = (self.kind(pattern), self.kind(value))
        {
            for (element, part) in elements.iter().zip(values) {
                let element = self.element_value(pattern.sibling(*element));
                let part = self.element_value(value.sibling(*part));
                self.relate_to(element, part, relations);
            }
        } else {
            let known = self.relations_of(value, relations);
            self.relate(pattern, &known, relations);
        }
    }
    fn relate_elements(
        &self,
        tuple: Location,
        elements: &[ExprId],
        known: &[Relation],
        relations: &mut Relations,
    ) {
        for (index, element) in elements.iter().enumerate() {
            let element = self.element_value(tuple.sibling(*element));
            self.relate(element, &part_of_each(known, index), relations);
        }
    }
    /// What the value of an expression has to do with the arguments.
    fn relations_of(&self, at: Location, relations: &Relations) -> Vec<Relation> {
        match self.kind(at) {
            ExprKind::Name(_) => match self.definition(at) {
                Some(Definition::Local(name)) => relations.get(&name).cloned().unwrap_or_default(),
                _ => Vec::new(),
            },
            ExprKind::Group { expression, .. }
            | ExprKind::Unary {
                op: UnaryOp::Borrow | UnaryOp::Copy,
                operand: expression,
                ..
            } => self.relations_of(at.sibling(*expression), relations),
            ExprKind::Member { base, .. } => match self.members.get(&at) {
                Some(Target::Part(index)) => {
                    part_of_each(&self.relations_of(at.sibling(*base), relations), *index)
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }
    /// The arguments that a function is given where it uses itself, for each call there.
    fn own_arguments(&self, used: Location, callers: &HashMap<ExprId, ExprId>) -> Vec<Vec<ExprId>> {
        match self.kind(used) {
            ExprKind::Binary { left, right, .. } => vec![vec![*left, *right]],
            ExprKind::CompareChain { first, links } => {
                let mut left = *first;
                let mut found = Vec::new();
                for link in links {
                    let sides = [left, link.next];
                    left = link.next;
                    // `a < b` and `a >= b` come from `b <= a`.
                    found.push(match link.op {
                        ast::ComparisonOp::Lt | ast::ComparisonOp::Ge => vec![sides[1], sides[0]],
                        _ => sides.to_vec(),
                    });
                }
                found
            }
            _ => {
                let mut arguments = Vec::new();
                let mut at = used.id;
                while let Some(outer) = callers.get(&at) {
                    if let ExprKind::Call { argument, .. } = self.kind(used.sibling(*outer)) {
                        arguments.push(*argument);
                    }
                    at = *outer;
                }
                vec![arguments]
            }
        }
    }
    /// Adds the places in the arguments where this one is smaller than what the function got.
    fn add_smaller(
        &mut self,
        path: Path,
        argument: Location,
        known: Option<&Environment>,
        relations: &Relations,
        smaller: &mut HashSet<Path>,
    ) {
        let found = self.relations_of(argument, relations);
        if found
            .iter()
            .any(|other| other.is_part && other.path == path)
        {
            smaller.insert(path);
            return;
        }
        let inner = self.inside_groups(argument);
        if let ExprKind::Tuple { elements, .. } = self.kind(inner) {
            for (index, element) in elements.iter().enumerate() {
                let mut path = path.clone();
                path.push(index);
                let element = self.element_value(inner.sibling(*element));
                self.add_smaller(path, element, known, relations, smaller);
            }
            return;
        }
        let Some(known) = known else {
            return;
        };
        let names = relations.iter().filter(|(_, relations)| {
            let mut relations = relations.iter();
            relations.any(|relation| !relation.is_part && relation.path == path)
        });
        let names: Vec<_> = names.map(|(name, _)| argument.sibling(*name)).collect();
        if names
            .into_iter()
            .any(|name| self.is_smaller_number(argument, name, known))
        {
            smaller.insert(path);
        }
    }
    /// Whether an argument is proven to be a smaller number than a name, and not negative.
    fn is_smaller_number(
        &mut self,
        argument: Location,
        name: Location,
        environment: &Environment,
    ) -> bool {
        let Some(ty) = self.locals.get(&name).cloned() else {
            return false;
        };
        let ty = self.unconstrained(&ty);
        let Some(value) = environment.find(name).map(|value| value.borrow().clone()) else {
            return false;
        };
        if !ty.has_numbers() {
            return false;
        }
        let context = Context::new(argument.file, None);
        let outer = std::mem::replace(&mut self.context, context);
        let proof = self.find_proof(environment, |checker, terms| {
            let mut all = Vec::new();
            let value = checker.compute_lazy(&value);
            let before = checker.number(terms, value, &ty, &mut all);
            let after = checker.number_of(terms, argument.id, &ty, environment, &mut all);
            let zero = Linear::default();
            all.push(Formula::Any(vec![
                Formula::less(after.clone(), &zero),
                Formula::at_most(before, &after),
            ]));
            Formula::All(all)
        });
        self.context = outer;
        proof == Proof::Found
    }
}

/// What a part of a value has to do with the arguments.
fn part_of_each(known: &[Relation], index: usize) -> Vec<Relation> {
    let mut found = Vec::new();
    for Relation { path, is_part } in known {
        if !is_part {
            let mut path = path.clone();
            path.push(index);
            found.push(Relation {
                path,
                is_part: false,
            });
        }
        found.push(Relation {
            path: path.clone(),
            is_part: true,
        });
    }
    found
}
