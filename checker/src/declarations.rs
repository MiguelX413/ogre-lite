use crate::Checked;
use crate::choices::Choices;
use crate::classes::{Class, Constraint, DeclarationId, Instance};
use crate::conversions::Converted;
use crate::defaults::Promises;
use crate::dependent::Dependent;
use crate::diagnostics::{Diagnostic, DiagnosticKind, Spelling};
use crate::elision::{Elided, elided};
use crate::endings::Routine;
use crate::erased::Erased;
use crate::evaluate::Stop;
use crate::lifetimes::Flow;
use crate::members::Target;
use crate::moves::{OperatorFunction, Use};
use crate::numbers::Obligation;
use crate::supplied::operator_name;
use crate::value::{Environment, ForAll, Location, Value, ValueRef};
use ast::{Binding, Declaration, ExprId, ExprKind, NameKind};
use parser::{ParsedExample, ParsedFile};
use resolver::{Definition, Resolution};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use syntax::{Lint, LintLevels, Severity, Span};

/// How much work one declaration can cause at compile time.
const MAX_STEPS: usize = 200_000;
/// How much work a whole file can cause.
const MAX_TOTAL_STEPS: usize = 20_000_000;

/// The file being checked and the standard file, by index.
pub(crate) const MAIN: usize = 0;
pub(crate) const PRELUDE: usize = 1;
pub(crate) const ENCLOSING: usize = 2;

#[derive(Copy, Clone)]
pub(crate) struct Source<'a> {
    pub(crate) ast: &'a ast::Ast<'a>,
    pub(crate) declarations: &'a [Declaration],
    pub(crate) resolution: &'a Resolution,
}

/// Something computed once, on demand.
#[derive(Clone, Debug)]
pub(crate) enum Progress<T> {
    New,
    Started,
    Done(T),
}

/// What belongs to the declaration being checked.
#[derive(Default)]
pub(crate) struct Context {
    pub(crate) file: usize,
    /// This is `None` for an expression in an example.
    pub(crate) declaration: Option<DeclarationId>,
    pub(crate) environment: Environment,
    pub(crate) obligations: Vec<Obligation>,
    /// The classes that types are known to have.
    pub(crate) assumptions: Rc<Vec<Constraint>>,
    /// Types to be worked out, with where to state them.
    pub(crate) open: Vec<(usize, Span)>,
    /// The expressions that can run when the program does.
    pub(crate) roots: Vec<ExprId>,
    pub(crate) operator_functions: Vec<OperatorFunction>,
    /// The types of values that patterns take apart, and whether that is `Type::new(...)`.
    pub(crate) taken_apart: Vec<(ValueRef, bool, Span)>,
    /// Arrows to be worked out, which are `->` if nothing needs another one.
    pub(crate) open_calls: Vec<usize>,
    /// Which lifetimes met while comparing types, and the expression whose type was compared last.
    pub(crate) flows: Vec<Flow>,
    pub(crate) compared_at: Option<Span>,
    /// Whether this is inside `unsafe { }`.
    pub(crate) is_unsafe: bool,
    /// Whether this works out the type of a constant that doesn't state it.
    pub(crate) is_unstated: bool,
    /// Names whose spelling depends on their type.
    names: Vec<(Location, ValueRef)>,
    /// The first thing that isn't supported yet.
    pub(crate) later: Option<Span>,
    /// The problems found while this is set, which are reported in another way.
    pub(crate) captured: Option<Vec<DiagnosticKind>>,
    /// Whether an error was found, here or in something this depends on.
    failed: bool,
    pub(crate) steps: usize,
}

impl Context {
    pub(crate) fn new(file: usize, declaration: Option<DeclarationId>) -> Self {
        Self {
            file,
            declaration,
            ..Self::default()
        }
    }
}

pub(crate) struct Checker<'a> {
    pub(crate) sources: Vec<Source<'a>>,
    lints: LintLevels,
    diagnostics: Vec<Diagnostic>,
    pub(crate) metas: Vec<Option<ValueRef>>,
    /// For each open type, how many there were when the newest variable that it can depend
    /// on was made.
    pub(crate) ranks: Vec<usize>,
    /// How many variables have been made.
    pub(crate) variables: usize,
    /// The open types that must become an integer type, since a number has them.
    pub(crate) numeric: HashSet<usize>,
    /// The open types that stand for lifetimes.
    pub(crate) open_lifetimes: HashSet<usize>,
    /// The lifetimes that the types in each file leave out.
    pub(crate) elided: Vec<HashMap<ExprId, Elided>>,
    /// The open types that the body of a closure decided, with the parameter they belong to.
    pub(crate) decided_by_body: HashMap<usize, Span>,
    /// The types of local names.
    pub(crate) locals: HashMap<Location, ValueRef>,
    /// The local names whose values are only known at run time, as far as is clear yet.
    pub(crate) run_time: HashSet<Location>,
    /// The types of the names in the main file.
    pub(crate) name_types: HashMap<ExprId, ValueRef>,
    /// The names of parts, cases and types that other names refer to.
    pub(crate) referents: HashMap<Location, Location>,
    /// What the names after `.` and `::` refer to, by the whole expression.
    pub(crate) members: HashMap<Location, Target>,
    /// The types that operators work on, by the expression with the operator.
    pub(crate) operands: HashMap<Location, ValueRef>,
    /// The classes that supply the operators and members of types, by the whole expression.
    pub(crate) suppliers: HashMap<Location, Rc<Constraint>>,
    /// The types that are passed as ordinary arguments to functions that run.
    pub(crate) type_arguments: HashMap<Location, ValueRef>,
    /// What was decided about `∀`, by expression.
    pub(crate) choices: HashMap<Location, Rc<Choices>>,
    /// The constrained types of expressions, which are otherwise treated as the type under
    /// the conditions.
    pub(crate) promised: HashMap<Location, ValueRef>,
    /// The types that conversions convert from, by the function.
    pub(crate) converted: HashMap<Location, Converted>,
    /// The instances that an expression with `∀` in its type needs.
    pub(crate) needed: HashMap<Location, Vec<Constraint>>,
    /// The expressions that only the compiler runs.
    pub(crate) erased: Vec<Erased>,
    /// The places of proofs, conditions and types, which don't use anything.
    pub(crate) erased_places: HashSet<Location>,
    /// The types of expressions.
    pub(crate) types: HashMap<Location, ValueRef>,
    /// The types of names and parts where they are used.
    pub(crate) uses: HashMap<Location, Use>,
    /// How often closures can be called.
    pub(crate) closure_calls: HashMap<Location, ValueRef>,
    /// What each name in the pattern of a `let` gets a value from.
    pub(crate) let_values: HashMap<Location, Location>,
    /// Whether those have a function that might not end, for the expression being checked.
    pub(crate) endless_values: HashMap<Location, bool>,
    /// What has to be proven about the defaults of classes, by their value.
    pub(crate) promises_of_defaults: HashMap<Location, Promises>,
    /// What is known where a function calls itself, by the argument.
    pub(crate) recursion: HashMap<Location, Environment>,
    /// Whether routines are sure to end.
    pub(crate) endings: HashMap<Routine, Progress<bool>>,
    /// Whether no function in a type takes the type itself.
    pub(crate) positive: HashMap<DeclarationId, bool>,
    /// The declarations with an error.
    pub(crate) failed: HashSet<Option<DeclarationId>>,
    /// What the functions after `::` are called with, by the function.
    pub(crate) arguments: HashMap<Location, ExprId>,
    signatures: Vec<Vec<Progress<ValueRef>>>,
    bodies: Vec<Vec<Progress<()>>>,
    pub(crate) values: Vec<Vec<Progress<ValueRef>>>,
    pub(crate) context: Context,
    /// The classes whose kind is known, and the instances without errors in their head.
    pub(crate) classes: HashMap<DeclarationId, Rc<Class>>,
    pub(crate) instances: HashMap<DeclarationId, Rc<Instance>>,
    /// The instances of each class, found the first time any is needed.
    pub(crate) instances_by_class: Option<HashMap<DeclarationId, Vec<DeclarationId>>>,
    /// Whether there are instances that can't be used, so that others may only seem missing.
    pub(crate) has_unclear_instances: bool,
    /// The constants whose value depends on itself.
    pub(crate) circular: HashSet<DeclarationId>,
    /// While this is set, open types before this index can't be decided.
    pub(crate) frozen: Option<usize>,
    /// Whether that kept something from being decided.
    pub(crate) saw_open: bool,
    /// How many calls the evaluator is inside.
    pub(crate) calls: usize,
    /// Whether the last comparison involved something that isn't supported yet.
    pub(crate) saw_later: bool,
    total_steps: usize,
}

impl<'a> Checker<'a> {
    pub(crate) fn new(sources: Vec<Source<'a>>, lints: LintLevels) -> Self {
        let counts: Vec<_> = sources
            .iter()
            .map(|source| source.declarations.len())
            .collect();
        Self {
            lints,
            diagnostics: Vec::new(),
            metas: Vec::new(),
            ranks: Vec::new(),
            variables: 0,
            numeric: HashSet::new(),
            open_lifetimes: HashSet::new(),
            elided: sources.iter().map(elided).collect(),
            decided_by_body: HashMap::new(),
            locals: HashMap::new(),
            run_time: HashSet::new(),
            name_types: HashMap::new(),
            referents: HashMap::new(),
            members: HashMap::new(),
            operands: HashMap::new(),
            suppliers: HashMap::new(),
            type_arguments: HashMap::new(),
            choices: HashMap::new(),
            promised: HashMap::new(),
            converted: HashMap::new(),
            needed: HashMap::new(),
            erased: Vec::new(),
            erased_places: HashSet::new(),
            types: HashMap::new(),
            uses: HashMap::new(),
            closure_calls: HashMap::new(),
            let_values: HashMap::new(),
            endless_values: HashMap::new(),
            promises_of_defaults: HashMap::new(),
            recursion: HashMap::new(),
            endings: HashMap::new(),
            positive: HashMap::new(),
            failed: HashSet::new(),
            arguments: HashMap::new(),
            signatures: counts
                .iter()
                .map(|count| vec![Progress::New; *count])
                .collect(),
            bodies: counts
                .iter()
                .map(|count| vec![Progress::New; *count])
                .collect(),
            values: counts
                .iter()
                .map(|count| vec![Progress::New; *count])
                .collect(),
            context: Context::default(),
            classes: HashMap::new(),
            instances: HashMap::new(),
            instances_by_class: None,
            has_unclear_instances: false,
            circular: HashSet::new(),
            frozen: None,
            saw_open: false,
            calls: 0,
            saw_later: false,
            total_steps: 0,
            sources,
        }
    }
    pub(crate) fn finish_expression(mut self, root: ExprId) -> Checked {
        self.isolated(MAIN, None, root, |checker| {
            checker.context.roots.push(root);
            checker.infer(root);
        });
        self.finish()
    }
    pub(crate) fn finish(mut self) -> Checked {
        let declarations = self.sources[MAIN].declarations;
        let types = (0..declarations.len())
            .map(|index| {
                let ty = self.signature(MAIN, index);
                self.check_body(MAIN, index);
                let known = !matches!(*ty, Value::Unknown | Value::Later);
                known.then(|| self.show(&ty))
            })
            .collect();
        self.check_circles();
        self.check_erased();
        self.check_growth();
        self.diagnostics
            .sort_by_key(|diagnostic| diagnostic.span.byte_start);
        Checked {
            types,
            names: self.describe_names(),
            diagnostics: self.diagnostics,
        }
    }

    /// Reports constants whose value depends on itself.
    fn check_circles(&mut self) {
        for index in 0..self.sources[MAIN].declarations.len() {
            if let Declaration::Const(binding) = self.declaration(MAIN, index) {
                // Anything else that stops this only matters where the value is needed.
                self.attempt(|checker| checker.declaration_value(MAIN, index));
                let id = DeclarationId { file: MAIN, index };
                if self.circular.contains(&id) {
                    let span = self.sources[MAIN].span(binding.pattern);
                    self.report(DiagnosticKind::CircularConstant, span);
                }
            }
        }
    }
    pub(crate) fn kind(&self, at: Location) -> &'a ExprKind<'a> {
        let ast = self.sources[at.file].ast;
        &ast.get(at.id).expect("expression in this file").kind
    }
    /// An expression in the file of the current declaration.
    pub(crate) fn at(&self, id: ExprId) -> Location {
        Location {
            file: self.context.file,
            id,
        }
    }
    pub(crate) fn span(&self, id: ExprId) -> Span {
        let ast = self.sources[self.context.file].ast;
        ast.get(id).expect("expression in this file").span
    }
    pub(crate) fn definition(&self, name: Location) -> Option<Definition> {
        self.sources[name.file].resolution.definition(name.id)
    }
    /// The name and type in `(name: Type)`.
    pub(crate) fn named_type(&self, at: Location) -> Option<(Location, Location)> {
        let ExprKind::Group { expression, .. } = self.kind(at) else {
            return None;
        };
        let inner = |id| at.sibling(id);
        match self.kind(inner(*expression)) {
            ExprKind::Typed { expression, ty, .. } => Some((inner(*expression), inner(*ty))),
            _ => None,
        }
    }
    /// The text of the name of a part, which can be an operator.
    pub(crate) fn part_name(&self, name: Location) -> Rc<str> {
        match self.kind(name) {
            ExprKind::Name(name) => name.text.into(),
            ExprKind::Operator { op, .. } => operator_name(*op).into(),
            _ => "_".into(),
        }
    }

    pub(crate) fn report(&mut self, kind: impl Into<DiagnosticKind>, span: Span) {
        let kind = kind.into();
        if let Some(captured) = &mut self.context.captured {
            captured.push(kind);
            return;
        }
        self.context.failed = true;
        // The standard file is checked by the tests.
        if self.context.file == MAIN {
            self.diagnostics.push(Diagnostic {
                severity: Severity::Error,
                kind,
                span,
            });
        }
    }
    pub(crate) fn lint(&mut self, lint: Lint, span: Span) {
        if self.context.file == MAIN
            && let Some(severity) = self.lints.level(lint).severity()
        {
            self.diagnostics.push(Diagnostic {
                severity,
                kind: DiagnosticKind::Lint(lint),
                span,
            });
        }
    }
    /// Records that the declaration uses something that isn't supported yet.
    pub(crate) fn note_later(&mut self, span: Span) {
        self.context.later.get_or_insert(span);
    }
    /// Whether the declaration has an error so far.
    pub(crate) fn has_failed(&self) -> bool {
        self.context.failed
    }
    /// Records that an earlier error leaves something unknown.
    pub(crate) fn note_unknown(&mut self) {
        self.context.failed = true;
    }
    /// Counts some work. Returns false once a declaration has caused too much.
    pub(crate) fn step(&mut self) -> bool {
        self.steps(1)
    }
    pub(crate) fn steps(&mut self, count: usize) -> bool {
        let before = self.total_steps;
        self.context.steps += count;
        self.total_steps += count;
        if before < MAX_TOTAL_STEPS && self.total_steps >= MAX_TOTAL_STEPS {
            // Reported once. Everything after this is cut short.
            self.context.steps = MAX_STEPS + 1;
        }
        self.context.steps <= MAX_STEPS && self.total_steps < MAX_TOTAL_STEPS
    }
    /// What a type is under any conditions, or `Unknown` if it isn't supported yet.
    pub(crate) fn look(&mut self, value: &ValueRef, span: Span) -> ValueRef {
        let value = self.look_whole(value, span);
        if matches!(*value, Value::Where(_)) {
            self.unconstrained(&value)
        } else {
            value
        }
    }
    /// What a type is with its conditions, or `Unknown` if it isn't supported yet.
    pub(crate) fn look_whole(&mut self, value: &ValueRef, span: Span) -> ValueRef {
        let value = self.normal(value);
        match *value {
            Value::Later | Value::Stuck(_) => {
                self.note_later(span);
                Rc::new(Value::Unknown)
            }
            Value::Unknown => {
                self.note_unknown();
                value
            }
            _ => value,
        }
    }
    /// Evaluates an expression where it is, and reports what stops it.
    pub(crate) fn value(&mut self, id: ExprId) -> ValueRef {
        let environment = self.context.environment.clone();
        let value = self.evaluate(self.at(id), &environment);
        self.or_report(value, self.span(id))
    }
    /// Evaluates an expression where it is, if that is possible.
    pub(crate) fn value_or_later(&mut self, id: ExprId) -> ValueRef {
        let environment = self.context.environment.clone();
        let at = self.at(id);
        self.attempt(|checker| checker.evaluate(at, &environment))
            .unwrap_or_else(|| Rc::new(Value::Later))
    }
    /// Computes something that doesn't have to be known. It has its own limit on steps.
    pub(crate) fn attempt(
        &mut self,
        compute: impl FnOnce(&mut Self) -> Result<ValueRef, Stop>,
    ) -> Option<ValueRef> {
        self.with_own_steps(|checker| compute(checker).ok())
    }
    /// Does something with its own limit on steps.
    pub(crate) fn with_own_steps<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        let steps = std::mem::take(&mut self.context.steps);
        let result = work(self);
        if self.total_steps < MAX_TOTAL_STEPS {
            self.context.steps = steps;
        }
        result
    }
    /// Reports what stopped a computation.
    pub(crate) fn or_report(&mut self, value: Result<ValueRef, Stop>, span: Span) -> ValueRef {
        match value {
            Ok(value) => value,
            Err(stop) => {
                let kind = match stop {
                    // Reported once, when the declaration is finished.
                    Stop::TooManySteps
                        if self.context.steps > MAX_STEPS
                            || self.total_steps >= MAX_TOTAL_STEPS =>
                    {
                        return Rc::new(Value::Unknown);
                    }
                    Stop::TooManySteps => DiagnosticKind::TooManySteps,
                    Stop::Circular => {
                        self.note_unknown();
                        return Rc::new(Value::Unknown);
                    }
                    Stop::DependsOnItself => DiagnosticKind::DependsOnItself,
                };
                self.report(kind, span);
                Rc::new(Value::Unknown)
            }
        }
    }

    pub(crate) fn declaration(&self, file: usize, index: usize) -> &'a Declaration {
        &self.sources[file].declarations[index]
    }
    /// Runs a check in a new context, and returns whether it used anything that isn't
    /// supported yet.
    fn isolated<T>(
        &mut self,
        file: usize,
        declaration: Option<DeclarationId>,
        name: ExprId,
        check: impl FnOnce(&mut Self) -> T,
    ) -> (T, bool) {
        let context = Context::new(file, declaration);
        let outer = std::mem::replace(&mut self.context, context);
        let result = check(self);
        self.settle();
        self.check_moves();
        self.close_types();
        self.check_spelling();
        if self.context.steps > MAX_STEPS {
            self.report(DiagnosticKind::TooManySteps, self.span(name));
        }
        let later = self.context.later;
        if let Some(span) = later {
            self.lint(Lint::NotChecked, span);
        }
        if self.context.failed {
            self.failed.insert(declaration);
        }
        self.context = outer;
        (result, later.is_some())
    }
    /// Reports the first type that nothing decided.
    fn close_types(&mut self) {
        for (meta, span) in std::mem::take(&mut self.context.open) {
            if self.metas[meta].is_none() {
                // Without everything around it, nobody can say whether it was decided.
                if !self.context.failed && self.context.later.is_none() {
                    self.report(DiagnosticKind::TypeNeeded, span);
                }
                self.solve(meta, Rc::new(Value::Unknown));
            }
        }
    }
    /// Remembers to check how a name is written once its type is known.
    pub(crate) fn name(&mut self, name: Location, ty: &ValueRef) {
        self.note_type(name, ty);
        self.context.names.push((name, Rc::clone(ty)));
    }
    fn check_spelling(&mut self) {
        for (at, ty) in std::mem::take(&mut self.context.names) {
            let ExprKind::Name(name) = self.kind(at) else {
                continue;
            };
            let Some(expected) = self.spelling(&ty) else {
                continue;
            };
            let found = match name.kind {
                NameKind::Ordinary { .. } => Spelling::Value,
                NameKind::Proper { .. } => Spelling::Type,
                NameKind::Universe { .. } => Spelling::Kind,
            };
            if found != expected {
                self.report(DiagnosticKind::WrongSpelling(expected), self.span(at.id));
            }
        }
    }
    /// How to write a name of this type. A function is written like what it finally returns.
    fn spelling(&self, ty: &ValueRef) -> Option<Spelling> {
        let mut ty = self.force(ty);
        while let Value::Function { result, .. }
        | Value::Dependent(Dependent { shown: result, .. })
        | Value::ForAll(ForAll { shown: result, .. }) = &*ty
        {
            ty = self.force(result);
        }
        match *ty {
            Value::Unknown | Value::Later | Value::Stuck(_) | Value::Meta(_) => None,
            Value::Universe(1) => Some(Spelling::Type),
            Value::Universe(_) => Some(Spelling::Kind),
            _ => Some(Spelling::Value),
        }
    }

    /// The type of a declaration.
    pub(crate) fn signature(&mut self, file: usize, index: usize) -> ValueRef {
        match &self.signatures[file][index] {
            Progress::Done(ty) => return Rc::clone(ty),
            Progress::Started => {
                // Whatever uses it reports the problem.
                return Rc::new(Value::Unknown);
            }
            Progress::New => {}
        }
        self.signatures[file][index] = Progress::Started;
        let declaration = self.declaration(file, index);
        let name = head(declaration);
        let id = DeclarationId { file, index };
        let problems = self.diagnostics.len();
        let (ty, later) = crate::grow(|| {
            self.isolated(file, Some(id), name, |checker| {
                let ty = match declaration {
                    Declaration::Const(binding) => checker.constant_type(binding),
                    Declaration::Type(binding) => {
                        checker.check_size(id, name);
                        checker.kind_of_type(binding)
                    }
                    Declaration::Class(binding) => checker.class_kind(id, binding),
                    Declaration::Instance(_) | Declaration::Inherited(_) => {
                        checker.instance_head(id, name);
                        return Rc::new(Value::Unknown);
                    }
                };
                checker.name(checker.at(name), &ty);
                ty
            })
        });
        let ty = if later {
            self.instances.remove(&id);
            Rc::new(Value::Later)
        } else if self.depends_on_argument(&ty) {
            // Without a stated type, nothing says that the result depends on an argument.
            if self.diagnostics.len() == problems {
                self.lint(Lint::NotChecked, self.sources[file].span(name));
            }
            Rc::new(Value::Later)
        } else {
            self.force(&ty)
        };
        if matches!(declaration, Declaration::Const(binding) if binding.annotation.is_none()) {
            self.bodies[file][index] = Progress::Done(());
        }
        self.signatures[file][index] = Progress::Done(Rc::clone(&ty));
        ty
    }
    fn constant_type(&mut self, binding: &Binding) -> ValueRef {
        if let Some(annotation) = &binding.annotation {
            return self.type_value(annotation.ty).1;
        }
        self.context.is_unstated = true;
        self.context.roots.push(binding.initializer);
        let ty = self.infer(binding.initializer);
        self.require_clear(&ty);
        self.check_named(binding.initializer, &ty);
        self.check_results(binding.initializer, &ty);
        ty
    }
    /// The stated kind of a new type, or `$`.
    pub(crate) fn kind_of_type(&mut self, binding: &Binding) -> ValueRef {
        let Some(annotation) = &binding.annotation else {
            return Rc::new(Value::Universe(1));
        };
        let (_, kind) = self.type_value(annotation.ty);
        self.require_kind(&kind, annotation.ty);
        kind
    }
    /// Requires the type of a new type to be `$`, after any arguments.
    pub(crate) fn require_kind(&mut self, ty: &ValueRef, at: ExprId) {
        let mut result = self.force(ty);
        while let Value::Function { result: inner, .. }
        | Value::Dependent(Dependent { shown: inner, .. }) = &*result
        {
            result = self.force(inner);
        }
        if !matches!(*result, Value::Universe(1) | Value::Unknown) && !result.is_later() {
            let kind = DiagnosticKind::Mismatch {
                expected: "$".to_owned(),
                found: self.show(&result),
            };
            self.report(kind, self.span(at));
        }
    }
    /// Checks the value of a declaration against its type. Returns false if that is still
    /// going on.
    pub(crate) fn check_body(&mut self, file: usize, index: usize) -> bool {
        let ty = self.signature(file, index);
        match self.bodies[file][index] {
            Progress::Done(()) => return true,
            Progress::Started => return false,
            Progress::New => {}
        }
        // Nothing in it could be checked against an unsupported type.
        if !matches!(*ty, Value::Later) {
            self.bodies[file][index] = Progress::Started;
            let declaration = self.declaration(file, index);
            let id = DeclarationId { file, index };
            crate::grow(|| {
                self.isolated(
                    file,
                    Some(id),
                    head(declaration),
                    |checker| match declaration {
                        Declaration::Const(binding) | Declaration::Type(binding) => {
                            checker.context.roots.push(binding.initializer);
                            checker.check(binding.initializer, &ty);
                            if let Declaration::Const(_) = declaration {
                                checker.check_named(binding.initializer, &ty);
                            }
                        }
                        Declaration::Class(binding) => {
                            checker.check_class(id, binding.initializer, &ty);
                        }
                        Declaration::Instance(binding) => {
                            checker.context.roots.push(binding.initializer);
                            checker.check_instance(id, binding.pattern, Some(binding.initializer));
                        }
                        Declaration::Inherited(inherited) => {
                            checker.check_instance(id, inherited.head, None);
                        }
                    },
                )
            });
        }
        self.bodies[file][index] = Progress::Done(());
        true
    }
    /// Lets the compiler compute the operations of the instance being checked, now that the types
    /// in it are known.
    pub(crate) fn finish_operations(&mut self) {
        if let Some(DeclarationId { file, index }) = self.context.declaration
            && matches!(self.declaration(file, index), Declaration::Instance(_))
            && matches!(self.bodies[file][index], Progress::Started)
            && !self.has_failed()
        {
            self.bodies[file][index] = Progress::Done(());
        }
    }
    /// Whether the type of a declaration is still being worked out.
    pub(crate) fn is_inferring(&self, file: usize, index: usize) -> bool {
        matches!(self.signatures[file][index], Progress::Started)
    }
}

/// The name of a declaration, or the class and type of an instance.
fn head(declaration: &Declaration) -> ExprId {
    match declaration {
        Declaration::Const(binding)
        | Declaration::Type(binding)
        | Declaration::Class(binding)
        | Declaration::Instance(binding) => binding.pattern,
        Declaration::Inherited(inherited) => inherited.head,
    }
}

impl<'a> Source<'a> {
    pub(crate) fn new(file: &'a ParsedFile<'a>, resolution: &'a Resolution) -> Self {
        Self {
            ast: file.ast(),
            declarations: file.declarations(),
            resolution,
        }
    }
    pub(crate) fn example(example: &'a ParsedExample<'a>, resolution: &'a Resolution) -> Self {
        Self {
            ast: example.ast(),
            declarations: example.declarations(),
            resolution,
        }
    }
    fn span(&self, id: ExprId) -> Span {
        self.ast.get(id).expect("expression in this file").span
    }
}

impl Location {
    pub(crate) fn sibling(self, id: ExprId) -> Self {
        Self {
            file: self.file,
            id,
        }
    }
}
