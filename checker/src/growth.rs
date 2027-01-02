//! Finds functions that need endlessly many types.
//!
//! The compiler makes a copy of a generic function for each type that it is used with. A function
//! that calls itself with a larger type, such as `T × T` for its own `T`, would need one copy after
//! another. To find these, every name that stands for a type gets a node, with an edge to each name
//! that is decided by a type with the first one in it. If such a type is larger than the name
//! itself and the edge is part of a circle, the types grow forever.

use crate::classes::DeclarationId;
use crate::declarations::{Checker, MAIN};
use crate::diagnostics::DiagnosticKind;
use crate::value::{Location, Value, ValueRef, Variable};
use ast::{Declaration, ExprId, ExprKind};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A name that stands for a type. Each instance has its own copy of the names in the types of a
/// class, since the code for those is different in each of them.
type Node = (Location, Option<DeclarationId>);

#[derive(Debug)]
struct Edge {
    from: usize,
    to: usize,
    /// Whether the type is larger than what the first name stands for.
    grows: bool,
    /// The expression that decides the type.
    at: ExprId,
}

#[derive(Default)]
struct Graph {
    nodes: HashMap<Node, usize>,
    edges: Vec<Edge>,
}

/// A part of the main file that runs.
#[derive(Copy, Clone)]
struct Home {
    declaration: DeclarationId,
    root: ExprId,
    is_instance: bool,
}

impl Graph {
    fn node(&mut self, node: Node) -> usize {
        let next = self.nodes.len();
        *self.nodes.entry(node).or_insert(next)
    }
    /// A number for each node, which nodes share if each of them leads to the other.
    fn circles(&self) -> Vec<usize> {
        let count = self.nodes.len();
        let mut next = vec![Vec::new(); count];
        let mut previous = vec![Vec::new(); count];
        for edge in &self.edges {
            next[edge.from].push(edge.to);
            previous[edge.to].push(edge.from);
        }
        // Each node comes after everything that it leads to, unless that leads back.
        let mut order = Vec::with_capacity(count);
        let mut is_seen = vec![false; count];
        for start in 0..count {
            let mut path = vec![(start, 0)];
            if std::mem::replace(&mut is_seen[start], true) {
                continue;
            }
            while let Some((node, used)) = path.last_mut() {
                if let Some(other) = next[*node].get(*used).copied() {
                    *used += 1;
                    if !std::mem::replace(&mut is_seen[other], true) {
                        path.push((other, 0));
                    }
                } else {
                    order.push(*node);
                    path.pop();
                }
            }
        }
        let mut circles = vec![usize::MAX; count];
        for start in order.into_iter().rev() {
            let mut pending = vec![start];
            while let Some(node) = pending.pop() {
                if circles[node] == usize::MAX {
                    circles[node] = start;
                    pending.extend(&previous[node]);
                }
            }
        }
        circles
    }
}

impl Checker<'_> {
    /// Reports calls in the main file whose types would grow forever.
    pub(crate) fn check_growth(&mut self) {
        let mut graph = Graph::default();
        for (declaration, found) in self.main_declarations().collect::<Vec<_>>() {
            let (Declaration::Const(binding) | Declaration::Instance(binding)) = found else {
                continue;
            };
            let home = Home {
                declaration,
                root: binding.initializer,
                is_instance: matches!(found, Declaration::Instance(_)),
            };
            if !self.failed.contains(&Some(declaration)) {
                self.with_own_steps(|checker| checker.add_growth(home, &mut graph));
            }
        }
        let circles = graph.circles();
        let mut reported = HashSet::new();
        for edge in &graph.edges {
            if edge.grows && circles[edge.from] == circles[edge.to] && reported.insert(edge.at) {
                self.report(DiagnosticKind::EndlessTypes, self.span(edge.at));
            }
        }
    }
    fn add_growth(&mut self, home: Home, graph: &mut Graph) {
        let ast = self.sources[MAIN].ast;
        let mut erased = HashSet::new();
        for (id, _) in ast.within(home.root) {
            let at = Location { file: MAIN, id };
            // An expression comes before those inside it, so they are all skipped.
            if self.erased_places.contains(&at) && !erased.contains(&id) {
                erased.extend(ast.within(id).map(|(id, _)| id));
            }
            if erased.contains(&id) {
                continue;
            }
            self.add_chosen(home, at, graph);
            self.add_type_argument(home, at, graph);
        }
    }
    /// Adds what the names after `∀` stand for in something that an expression uses.
    fn add_chosen(&mut self, home: Home, at: Location, graph: &mut Graph) {
        let mut instance = None;
        if let Some(constraint) = self.suppliers.get(&at).cloned() {
            let mut constraint = (*constraint).clone();
            while self.step()
                && let Some(contents) = self.inherits_from(&constraint)
            {
                constraint = contents;
            }
            // Otherwise, whoever uses this function decides which code it is.
            let Some((id, environment)) = self.instance_for(&constraint) else {
                return;
            };
            instance = Some(id);
            let names = self.instances.get(&id).map(|known| known.names.clone());
            for (name, _) in names.unwrap_or_default() {
                let choice = environment.find(name).map(|choice| choice.borrow().clone());
                let choice =
                    choice.and_then(|choice| self.attempt(|checker| checker.compute_lazy(&choice)));
                if let Some(choice) = choice {
                    self.add_choice(home, at.id, (name, None), &choice, graph);
                }
            }
        }
        if let Some(choices) = self.choices.get(&at).cloned() {
            for (name, choice) in choices.decided.iter().zip(&choices.chosen) {
                self.add_choice(home, at.id, (*name, instance), choice, graph);
            }
        }
    }
    /// Adds a type that is passed as an ordinary argument, as in `f(U8)(3)`.
    fn add_type_argument(&mut self, home: Home, at: Location, graph: &mut Graph) {
        let ExprKind::Call { callee, argument } = self.kind(at) else {
            return;
        };
        let Some(choice) = self.type_arguments.get(&at.sibling(*argument)).cloned() else {
            return;
        };
        let mut position = 0;
        let mut head = at.sibling(*callee);
        loop {
            head = match self.kind(head) {
                ExprKind::Call { callee, .. } => {
                    position += 1;
                    head.sibling(*callee)
                }
                ExprKind::Group { expression, .. } => head.sibling(*expression),
                _ => break,
            };
        }
        if let Some(name) = self.type_parameter(head, position) {
            self.add_choice(home, head.id, (name, None), &choice, graph);
        }
    }
    /// What a constant calls one of its arguments, if it is written as a function.
    fn type_parameter(&self, constant: Location, position: usize) -> Option<Location> {
        let id = self.named_declaration(constant)?;
        let Declaration::Const(binding) = &self.sources[id.file].declarations[id.index] else {
            return None;
        };
        let initializer = Location {
            file: id.file,
            id: binding.initializer,
        };
        let name = *self
            .argument_names(initializer, position + 1)
            .get(position)?;
        Some(self.named_type(name).map_or(name, |(name, _)| name))
    }
    fn add_choice(
        &mut self,
        home: Home,
        at: ExprId,
        name: Node,
        choice: &ValueRef,
        graph: &mut Graph,
    ) {
        let (choice, opened) = self.open_functions(choice);
        let Some(grows) = self.grows(&choice, &opened) else {
            return;
        };
        let used = if grows {
            self.type_names(choice)
        } else {
            self.head(&choice).0.into_iter().collect()
        };
        for used in used {
            let is_from_class = home.is_instance && !self.belongs_to(used, home);
            let from = graph.node((used, is_from_class.then_some(home.declaration)));
            let to = graph.node(name);
            graph.edges.push(Edge {
                from,
                to,
                grows,
                at,
            });
        }
    }
    /// What a type-level function such as `A => Option(A)` gives, and what was used as its arguments.
    fn open_functions(&mut self, choice: &ValueRef) -> (ValueRef, Vec<Variable>) {
        let mut choice = self.unconstrained(choice);
        let mut opened = Vec::new();
        while let Value::Closure { closure, .. } = &*choice
            && self.step()
        {
            let argument = self.fixed(*closure);
            let Ok(result) = self.apply(&choice, &argument) else {
                break;
            };
            if let Value::Variable(variable) = &*argument {
                opened.push(*variable);
            }
            choice = self.unconstrained(&result);
        }
        (choice, opened)
    }
    /// Whether a type is larger than the names in it, or nothing if it can't be part of a circle
    /// that grows.
    fn grows(&mut self, choice: &ValueRef, opened: &[Variable]) -> Option<bool> {
        match &**choice {
            Value::Variable(_) => opened.is_empty().then_some(false),
            // `A => M(A)` is the same as `M`, and `A => B => M(B)(A)` isn't larger either. Something
            // like `A => M(U8)` stays the same when it is done again.
            Value::Apply { .. } if !opened.is_empty() => {
                let (_, arguments) = self.head(choice);
                let is_opened = |value: &Value| match value {
                    Value::Variable(variable) => opened.contains(variable),
                    _ => false,
                };
                if arguments.iter().all(|argument| is_opened(argument)) {
                    return Some(false);
                }
                self.any(choice, &is_opened).then_some(true)
            }
            // Numbers can have a limit, so they are left to the compiler.
            Value::New { .. } | Value::Apply { .. } | Value::Class { .. } | Value::Ref(_) => {
                Some(true)
            }
            other => other.is_type().then_some(true),
        }
    }
    /// The name of the function in a type such as `M(A)(B)`, and its arguments.
    fn head(&mut self, choice: &ValueRef) -> (Option<Location>, Vec<ValueRef>) {
        let mut head = Rc::clone(choice);
        let mut arguments = Vec::new();
        while let Value::Apply { function, argument } = &*head {
            arguments.push(self.normal(argument));
            head = self.normal(function);
        }
        let name = match &*head {
            Value::Variable(variable) => Some(variable.name),
            _ => None,
        };
        (name, arguments)
    }
    /// The names in a type, including those inside type-level functions.
    fn type_names(&mut self, choice: ValueRef) -> Vec<Location> {
        let found = RefCell::new(Vec::new());
        let functions = RefCell::new(vec![choice]);
        while let Some(function) = { functions.borrow_mut().pop() }
            && self.step()
        {
            let (contents, _) = self.open_functions(&function);
            self.any(&contents, &|value| {
                match value {
                    Value::Variable(variable) => found.borrow_mut().push(variable.name),
                    Value::Closure {
                        closure,
                        environment,
                    } => functions.borrow_mut().push(Rc::new(Value::Closure {
                        closure: *closure,
                        environment: environment.clone(),
                    })),
                    _ => {}
                }
                false
            });
        }
        found.into_inner()
    }
    /// Whether a name comes from a declaration itself and not from the class that it is for.
    fn belongs_to(&self, name: Location, home: Home) -> bool {
        let names = self.instances.get(&home.declaration);
        let mut names = names.iter().flat_map(|instance| &instance.names);
        let ast = self.sources[MAIN].ast;
        let span = |id| ast.get(id).map(|expression| expression.span);
        names.any(|(known, _)| *known == name)
            || name.file == MAIN
                && span(name.id)
                    .zip(span(home.root))
                    .is_some_and(|(name, root)| {
                        name.byte_start >= root.byte_start && name.byte_end <= root.byte_end
                    })
    }
}
