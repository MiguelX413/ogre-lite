//! Checks that patterns cover every value, and finds the ones that can't be reached.
//!
//! The patterns form a table with a row for each closure. Its first column is replaced by
//! columns for what those patterns contain, one kind of value at a time, until no columns
//! are left. A value that no row fits is then an example of what is missing.

use crate::arithmetic::{Formula, Linear};
use crate::constraints::Constrained;
use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::facts::Proof;
use crate::members::Target;
use crate::value::{Environment, Location, Part, Value, ValueRef};
use ast::{ExprId, ExprKind};
use num_bigint::BigInt;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::rc::Rc;
use syntax::{Lint, Span};

/// How many rows can be looked at for one set of patterns.
const MAX_ROWS: usize = 5_000_000;
/// If more cases than this aren't listed, they are looked at together.
const MAX_UNLISTED: usize = 50;
/// How many numbers to try as an example of a missing value.
const MAX_EXAMPLES: usize = 40;
/// How many numbers to try for each part, if all parts having similar ones doesn't work.
const MAX_CHOICES: usize = 5;
/// How many rows a proof counts as.
const PROOF_ROWS: usize = 5_000;
/// Longer examples of missing values are cut off.
const MAX_EXAMPLE: usize = 100;

/// No list of patterns has every number of a wider type.
const MAX_LISTED_WIDTH: u32 = 63;

/// What a pattern fits, without its names. In an example of a missing value, `Any` stands
/// for a part that doesn't matter.
#[derive(Clone, Debug)]
enum Shape {
    Any,
    Number(BigInt),
    Case(usize, Rc<Shape>),
    Parts(Vec<Shape>),
    /// `Type::new(shape)`
    New(Rc<Shape>),
    /// Any number other than these. This is only in examples.
    Except(Rc<BTreeSet<BigInt>>),
    /// One of several cases that no pattern lists. This is only in examples.
    Unlisted(usize),
}

/// The kinds of values in the first column.
enum Column {
    /// Every pattern fits anything.
    Any,
    New,
    Parts(usize),
    Cases(BTreeSet<usize>),
    Numbers(BTreeSet<BigInt>),
}

type Row = Vec<Shape>;

/// Whether a pattern fits every value of any type that it can have.
fn fits_anything(shape: &Shape) -> bool {
    match shape {
        Shape::Any => true,
        Shape::Number(_) | Shape::Case(..) | Shape::Except(_) | Shape::Unlisted(_) => false,
        Shape::Parts(parts) => parts.iter().all(fits_anything),
        Shape::New(contents) => fits_anything(contents),
    }
}

/// The rows that fit one kind of value, with the first column replaced by its contents.
fn narrow(rows: &[Row], kind: &Shape) -> Vec<Row> {
    rows.iter()
        .filter_map(|row| {
            let (first, rest) = row.split_first()?;
            let mut contents = match (first, kind) {
                (Shape::Any, Shape::Parts(parts)) => vec![Shape::Any; parts.len()],
                (Shape::Any, Shape::Number(_) | Shape::Any) => Vec::new(),
                (Shape::Any, Shape::Case(..) | Shape::New(_)) => vec![Shape::Any],
                (Shape::Number(number), Shape::Number(expected)) if number == expected => {
                    Vec::new()
                }
                (Shape::Case(index, contents), Shape::Case(expected, _)) if index == expected => {
                    vec![Shape::clone(contents)]
                }
                (Shape::Parts(parts), Shape::Parts(_)) => parts.clone(),
                (Shape::New(contents), Shape::New(_)) => vec![Shape::clone(contents)],
                _ => return None,
            };
            contents.extend_from_slice(rest);
            Some(contents)
        })
        .collect()
}

/// The rows for each number in the first column, without that column. This avoids looking
/// at every row once for each number. The general rows fit any of them.
fn group_numbers(rows: &[Row], general: &[Row]) -> BTreeMap<BigInt, Vec<Row>> {
    let mut groups: BTreeMap<_, Vec<Row>> = BTreeMap::new();
    for row in rows {
        if let Some((Shape::Number(number), rest)) = row.split_first() {
            groups
                .entry(number.clone())
                .or_default()
                .push(rest.to_vec());
        }
    }
    // The order of rows doesn't matter.
    for group in groups.values_mut() {
        group.extend_from_slice(general);
    }
    groups
}

fn column(rows: &[Row]) -> Column {
    let mut column = Column::Any;
    for first in rows.iter().filter_map(|row| row.first()) {
        match first {
            Shape::Any | Shape::Except(_) | Shape::Unlisted(_) => {}
            Shape::New(_) => return Column::New,
            Shape::Parts(parts) => return Column::Parts(parts.len()),
            Shape::Case(index, _) => {
                if let Column::Cases(cases) = &mut column {
                    cases.insert(*index);
                } else {
                    column = Column::Cases(BTreeSet::from([*index]));
                }
            }
            Shape::Number(number) => {
                if let Column::Numbers(numbers) = &mut column {
                    numbers.insert(number.clone());
                } else {
                    column = Column::Numbers(BTreeSet::from([number.clone()]));
                }
            }
        }
    }
    column
}

/// The limit on rows was reached.
struct TooMany;

/// Looks at a missing value, and returns whether to stop searching for others.
type Visit<'v, 'a> = dyn FnMut(&mut Checker<'a>, Row, &mut usize) -> Result<bool, TooMany> + 'v;

impl<'a> Checker<'a> {
    /// Checks the patterns of a `match`, or the single one of a closure or `let`.
    pub(crate) fn check_coverage(&mut self, ty: &ValueRef, patterns: &[ExprId], span: Span) {
        // An error already leaves the types or the patterns unclear.
        if self.has_failed() {
            return;
        }
        let mut rows = Vec::with_capacity(patterns.len());
        for pattern in patterns {
            let Some(shape) = self.shape(self.at(*pattern), ty) else {
                return;
            };
            rows.push(vec![shape]);
        }
        let mut budget = MAX_ROWS;
        let types = [Rc::clone(ty)];
        match self.find_missing(&rows, &[Shape::Any], &types, &mut budget) {
            Ok(None) => {}
            Ok(Some(example)) => {
                let mut text = String::new();
                let example = self.example(&example[0], ty);
                self.write_shape(&example, ty, true, &mut text);
                self.report(DiagnosticKind::NotCovered { example: text }, span);
            }
            Err(TooMany) => return self.report(DiagnosticKind::TooManySteps, span),
        }
        if let [_] = patterns {
            return;
        }
        // Rows with a single number are common in long tables, and need no search.
        let mut numbers = BTreeMap::new();
        let mut others: Vec<Row> = Vec::new();
        for (pattern, row) in patterns.iter().zip(rows) {
            if budget == 0 {
                return;
            }
            let is_new = if let [Shape::Number(number)] = &row[..] {
                let is_new = numbers.insert(number.clone(), row.clone()).is_none();
                is_new
                    && !matches!(
                        self.find_missing(&others, &row, &types, &mut budget),
                        Ok(None)
                    )
            } else {
                let mut earlier: Vec<_> = numbers.values().cloned().collect();
                earlier.extend(others.iter().cloned());
                let found = self.find_missing(&earlier, &row, &types, &mut budget);
                others.push(row);
                !matches!(found, Ok(None))
            };
            if !is_new {
                self.lint(Lint::UnreachableClosure, self.span(*pattern));
            }
        }
    }
    /// Reads a pattern. Returns `None` if something about it isn't known.
    fn shape(&mut self, at: Location, ty: &ValueRef) -> Option<Shape> {
        crate::grow(|| self.shape_inner(at, ty))
    }
    fn shape_inner(&mut self, at: Location, ty: &ValueRef) -> Option<Shape> {
        if let Some(number) = self.number_in(at) {
            return Some(Shape::Number(number));
        }
        match self.kind(at) {
            ExprKind::Name(_) | ExprKind::Discard | ExprKind::Unit { .. } => Some(Shape::Any),
            ExprKind::Group { expression, .. } if self.is_named_in(at.sibling(*expression)) => {
                self.shape_of_parts(at, &[*expression], ty)
            }
            ExprKind::Group { expression, .. } | ExprKind::Typed { expression, .. } => {
                self.shape(at.sibling(*expression), ty)
            }
            ExprKind::Tuple { elements, .. } => self.shape_of_parts(at, elements, ty),
            ExprKind::Call { callee, argument } => {
                let target = *self.members.get(&at.sibling(*callee))?;
                let argument = at.sibling(*argument);
                match target {
                    Target::New => {
                        let contents = self.opened(ty)?;
                        Some(Shape::New(Rc::new(self.shape(argument, &contents)?)))
                    }
                    Target::Case(index) => {
                        // `Option::none()` is short for `Option::new` around the case.
                        let mut sum = self.unborrowed(ty);
                        let mut wrappers = 0_usize;
                        while matches!(*sum, Value::New { .. }) && wrappers < 100 {
                            sum = self.opened(&sum)?;
                            wrappers += 1;
                        }
                        let Value::Sum(parts) = &*sum else {
                            return None;
                        };
                        let contents = self.shape(argument, &parts.get(index)?.ty)?;
                        let case = Shape::Case(index, Rc::new(contents));
                        Some((0..wrappers).fold(case, |shape, _| Shape::New(Rc::new(shape))))
                    }
                    Target::Part(_) | Target::Convert(_) => None,
                }
            }
            _ => None,
        }
    }
    fn shape_of_parts(
        &mut self,
        at: Location,
        elements: &[ExprId],
        ty: &ValueRef,
    ) -> Option<Shape> {
        let product = self.unborrowed(ty);
        let Value::Product(parts) = &*product else {
            return None;
        };
        let mut shapes = Vec::with_capacity(elements.len());
        for (element, part) in elements.iter().zip(parts) {
            let pattern = match self.kind(at.sibling(*element)) {
                ExprKind::Named { value, .. } => *value,
                _ => *element,
            };
            shapes.push(self.shape(at.sibling(pattern), &part.ty)?);
        }
        Some(Shape::Parts(shapes))
    }
    /// What a `type` contains.
    fn opened(&mut self, ty: &ValueRef) -> Option<ValueRef> {
        let ty = self.unborrowed(ty);
        let Value::New {
            definition,
            arguments,
        } = &*ty
        else {
            return None;
        };
        // The number of rows already limits how often this happens.
        let steps = self.context.steps;
        let contents = self.contents(definition, arguments).ok();
        self.context.steps = steps;
        contents.filter(|contents| !matches!(**contents, Value::Unknown) && !contents.is_later())
    }

    /// Finds a value that fits the wanted patterns and none of the rows.
    fn find_missing(
        &mut self,
        rows: &[Row],
        wanted: &[Shape],
        types: &[ValueRef],
        budget: &mut usize,
    ) -> Result<Option<Row>, TooMany> {
        let mut example = None;
        self.visit_missing(rows, wanted, types, budget, &mut |_, row, _| {
            example = Some(row);
            Ok(true)
        })?;
        Ok(example)
    }
    /// Visits the values that fit the wanted patterns and none of the rows.
    fn visit_missing(
        &mut self,
        rows: &[Row],
        wanted: &[Shape],
        types: &[ValueRef],
        budget: &mut usize,
        visit: &mut Visit<'_, 'a>,
    ) -> Result<bool, TooMany> {
        *budget = budget.saturating_sub(rows.len() + 1);
        if *budget == 0 {
            return Err(TooMany);
        }
        crate::grow(|| self.visit_missing_inner(rows, wanted, types, budget, visit))
    }
    fn visit_missing_inner(
        &mut self,
        rows: &[Row],
        wanted: &[Shape],
        types: &[ValueRef],
        budget: &mut usize,
        visit: &mut Visit<'_, 'a>,
    ) -> Result<bool, TooMany> {
        if rows.iter().any(|row| row.iter().all(fits_anything)) {
            return Ok(false);
        }
        let Some(((first, _), (whole, rest_types))) = wanted.split_first().zip(types.split_first())
        else {
            return if rows.is_empty() {
                visit(self, Vec::new(), budget)
            } else {
                Ok(false)
            };
        };
        // The width only matters for whether all of the numbers are listed.
        let ty = if let Shape::Any = first {
            self.numbers_of(whole)
        } else {
            self.unborrowed(whole)
        };
        let kinds = self.kinds(rows, first, &ty);
        // The rows for values that aren't listed.
        let general: Vec<Row> = rows
            .iter()
            .filter(|row| matches!(row[0], Shape::Any))
            .map(|row| row[1..].to_vec())
            .collect();
        // Each number gets a copy of those rows.
        *budget = budget.saturating_sub(kinds.len().saturating_mul(general.len()));
        if *budget == 0 {
            return Err(TooMany);
        }
        let by_number = group_numbers(rows, &general);
        for kind in kinds {
            let Some(contents) = self.contents_of(&kind, &ty) else {
                // Without its type, nothing can be said about it.
                return Ok(false);
            };
            let count = contents.len();
            let mut types = contents;
            types.extend_from_slice(rest_types);
            let Some(wanted) = narrow(&[wanted.to_vec()], &kind).pop() else {
                continue;
            };
            let narrowed = if let Shape::Any = kind {
                general.clone()
            } else if let Shape::Number(number) = &kind {
                by_number.get(number).unwrap_or(&general).clone()
            } else {
                *budget = budget.saturating_sub(rows.len());
                narrow(rows, &kind)
            };
            let is_found = self.visit_missing(
                &narrowed,
                &wanted,
                &types,
                budget,
                &mut |checker, mut row, budget| {
                    let rest = row.split_off(count);
                    let first = match kind {
                        Shape::Case(index, _) => Shape::Case(index, Rc::new(single(row))),
                        Shape::New(_) => Shape::New(Rc::new(single(row))),
                        Shape::Parts(_) => Shape::Parts(row),
                        Shape::Any => unlisted(rows, first),
                        _ => kind.clone(),
                    };
                    if checker.is_ruled_out(&first, whole, budget) {
                        return Ok(false);
                    }
                    let row = std::iter::once(first).chain(rest).collect();
                    visit(checker, row, budget)
                },
            )?;
            if is_found {
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// The kinds of values to look at separately. `Any` stands for those in no row.
    fn kinds(&self, rows: &[Row], wanted: &Shape, ty: &Value) -> Vec<Shape> {
        let any = || Rc::new(Shape::Any);
        match wanted {
            Shape::Any => {}
            Shape::Number(_) | Shape::Except(_) | Shape::Unlisted(_) => {
                return vec![wanted.clone()];
            }
            Shape::Case(index, _) => return vec![Shape::Case(*index, any())],
            Shape::Parts(parts) => return vec![Shape::Parts(vec![Shape::Any; parts.len()])],
            Shape::New(_) => return vec![Shape::New(any())],
        }
        match column(rows) {
            Column::Any => vec![Shape::Any],
            Column::New => vec![Shape::New(any())],
            Column::Parts(count) => vec![Shape::Parts(vec![Shape::Any; count])],
            Column::Cases(listed) => {
                let count = if let Value::Sum(parts) = ty {
                    parts.len()
                } else {
                    0
                };
                let (mut kinds, others): (Vec<_>, Vec<_>) =
                    (0..count).map(|index| Shape::Case(index, any())).partition(
                        |kind| matches!(kind, Shape::Case(index, _) if listed.contains(index)),
                    );
                if others.len() <= MAX_UNLISTED {
                    kinds.extend(others);
                } else {
                    kinds.push(Shape::Any);
                }
                kinds
            }
            Column::Numbers(listed) => {
                let is_complete = self.count(ty) == Some(BigInt::from(listed.len()));
                let mut kinds: Vec<_> = listed.into_iter().map(Shape::Number).collect();
                if !is_complete {
                    kinds.push(Shape::Any);
                }
                kinds
            }
        }
    }
    /// The types of what a kind of value contains.
    fn contents_of(&mut self, kind: &Shape, ty: &ValueRef) -> Option<Vec<ValueRef>> {
        match (kind, &**ty) {
            (Shape::Any | Shape::Number(_) | Shape::Except(_) | Shape::Unlisted(_), _) => {
                Some(Vec::new())
            }
            (Shape::Case(index, _), Value::Sum(parts)) => {
                Some(vec![Rc::clone(&parts.get(*index)?.ty)])
            }
            (Shape::Parts(_), Value::Product(parts)) => {
                Some(parts.iter().map(|part| Rc::clone(&part.ty)).collect())
            }
            (Shape::New(_), _) => Some(vec![self.opened(ty)?]),
            _ => None,
        }
    }
    /// What a type is under any conditions. If its width isn't known, this has the largest one that
    /// is possible here, so that the patterns can list all of its numbers.
    fn numbers_of(&mut self, ty: &ValueRef) -> ValueRef {
        let ty = self.unborrowed(ty);
        self.widest(&ty, MAX_LISTED_WIDTH).unwrap_or(ty)
    }
    /// How many numbers an integer type has, if patterns could list them all.
    fn count(&self, ty: &Value) -> Option<BigInt> {
        let Value::Integer { width, .. } = ty else {
            return None;
        };
        let Value::Number(width) = &*self.force(width) else {
            return None;
        };
        let width = u32::try_from(width)
            .ok()
            .filter(|width| *width <= MAX_LISTED_WIDTH)?;
        Some(BigInt::from(1_u64 << width))
    }
    /// Whether the conditions of a type can't be true for the values of this shape.
    fn is_ruled_out(&mut self, shape: &Shape, ty: &ValueRef, budget: &mut usize) -> bool {
        let ty = &self.behind(ty);
        let at = match &*self.normal(ty) {
            Value::Where(Constrained { condition, .. }) => Some(*condition),
            // The type of a part can have a condition about earlier ones.
            Value::Product(parts) => {
                let mut bodies = parts.iter().filter_map(|part| part.body.as_ref());
                bodies.next().map(|body| body.at)
            }
            _ => None,
        };
        if at.is_none() {
            return false;
        }
        let mut known = Known {
            at,
            ..Known::default()
        };
        self.value_of(shape, ty, &mut known);
        if let Some(result) = self.meets_known(&known) {
            return !result;
        }
        *budget = budget.saturating_sub(PROOF_ROWS);
        let proof = self.find_proof(&Environment::default(), |checker, terms| {
            let mut all = Vec::new();
            for (value, ty) in &known.types {
                all.push(checker.meets(terms, ty, value, true));
            }
            for (value, ty, listed) in &known.numbers {
                let number = checker.number(terms, Ok(Rc::clone(value)), ty, &mut all);
                all.push(outside_all(&number, listed));
            }
            Formula::All(all)
        });
        proof == Proof::Found
    }
    /// Whether the conditions are true, if they can be computed without looking at which
    /// numbers are listed.
    fn meets_known(&mut self, known: &Known) -> Option<bool> {
        let mut result = known.numbers.is_empty().then_some(true);
        for (value, ty) in &known.types {
            match self.meets_directly(ty, value) {
                Some(true) => {}
                Some(false) => return Some(false),
                None => result = None,
            }
        }
        result
    }
    /// A value of this shape, with an unknown one for each part that can be anything.
    fn value_of(&mut self, shape: &Shape, whole: &ValueRef, known: &mut Known) -> ValueRef {
        let whole = &self.behind(whole);
        let ty = self.numbers_of(whole);
        let value = match (shape, &*ty) {
            (Shape::Number(number), _) => Rc::new(Value::Number(number.clone())),
            (Shape::Parts(shapes), Value::Product(parts)) => {
                let mut values = Vec::with_capacity(parts.len());
                for (index, shape) in shapes.iter().enumerate().take(parts.len()) {
                    let earlier = Rc::new(Value::Tuple(values.clone()));
                    let ty = self.part_type(parts, index, &earlier);
                    values.push(self.value_of(shape, &ty, known));
                }
                Rc::new(Value::Tuple(values))
            }
            (Shape::Case(index, contents), Value::Sum(parts)) => Rc::new(Value::Case {
                index: *index,
                contents: self.value_of(contents, &parts[*index].ty, known),
            }),
            (Shape::New(contents), _) => match self.opened(&ty) {
                Some(inner) => self.value_of(contents, &inner, known),
                None => Rc::new(Value::Later),
            },
            _ => match known.at {
                Some(at) => self.fixed(at),
                None => Rc::new(Value::Later),
            },
        };
        if let Shape::Except(listed) = shape {
            let listed = Rc::clone(listed);
            known.numbers.push((Rc::clone(&value), ty, listed));
        }
        if let Value::Where(_) = &*self.normal(whole) {
            known.types.push((Rc::clone(&value), Rc::clone(whole)));
        }
        value
    }
    /// Picks numbers for an example of a missing value.
    fn example(&mut self, shape: &Shape, ty: &ValueRef) -> Shape {
        let mut budget = MAX_ROWS;
        for index in 0..MAX_EXAMPLES {
            let example = self.with_numbers(shape, ty, &mut || index);
            if let Some(example) = example
                && !self.is_impossible(&example, ty, &mut budget)
            {
                return example;
            }
        }
        for index in 0..MAX_CHOICES.pow(3) {
            let mut rest = index;
            let example = self.with_numbers(shape, ty, &mut || {
                let choice = rest % MAX_CHOICES;
                rest /= MAX_CHOICES;
                choice
            });
            if let Some(example) = example
                && !self.is_impossible(&example, ty, &mut budget)
            {
                return example;
            }
        }
        shape.clone()
    }
    /// Whether a condition anywhere in a value of this shape can't be true.
    fn is_impossible(&mut self, shape: &Shape, ty: &ValueRef, budget: &mut usize) -> bool {
        if self.is_ruled_out(shape, ty, budget) {
            return true;
        }
        let ty = self.unborrowed(ty);
        match (shape, &*ty) {
            (Shape::Parts(shapes), Value::Product(parts)) => shapes
                .iter()
                .zip(parts)
                .any(|(shape, part)| self.is_impossible(shape, &part.ty, budget)),
            (Shape::Case(case, contents), Value::Sum(parts)) => {
                self.is_impossible(contents, &parts[*case].ty, budget)
            }
            (Shape::New(contents), _) => self
                .opened(&ty)
                .is_some_and(|inner| self.is_impossible(contents, &inner, budget)),
            _ => false,
        }
    }
    /// Uses the chosen ones of the numbers that aren't listed, or `None` if there are too few.
    fn with_numbers(
        &mut self,
        shape: &Shape,
        ty: &ValueRef,
        choose: &mut dyn FnMut() -> usize,
    ) -> Option<Shape> {
        let ty = self.numbers_of(ty);
        Some(match (shape, &*ty) {
            (Shape::Except(listed), _) => {
                // Some of the first ones may not meet a condition.
                let last = i64::try_from(listed.len()).ok()? + 9;
                let near = listed
                    .iter()
                    .flat_map(|number| [number + 1_u32, number - 1_u32]);
                let numbers = (0..=last).chain((-last..0).rev()).map(BigInt::from);
                let mut numbers = numbers.chain(near).filter(|number| {
                    !listed.contains(number) && self.holds(&ty, number) != Some(false)
                });
                Shape::Number(numbers.nth(choose())?)
            }
            (Shape::Parts(shapes), Value::Product(parts)) => {
                let parts = shapes.iter().zip(parts);
                let shapes = parts.map(|(shape, part)| self.with_numbers(shape, &part.ty, choose));
                Shape::Parts(shapes.collect::<Option<_>>()?)
            }
            (Shape::Case(case, contents), Value::Sum(parts)) => {
                let contents = self.with_numbers(contents, &parts[*case].ty, choose)?;
                Shape::Case(*case, Rc::new(contents))
            }
            (Shape::New(contents), _) => {
                let inner = self.opened(&ty)?;
                Shape::New(Rc::new(self.with_numbers(contents, &inner, choose)?))
            }
            _ => shape.clone(),
        })
    }

    /// Writes a missing value as it would look in a pattern.
    fn write_shape(&mut self, shape: &Shape, ty: &ValueRef, alone: bool, text: &mut String) {
        if text.len() > MAX_EXAMPLE {
            text.push('…');
            return;
        }
        let ty = self.unborrowed(ty);
        match (shape, &*ty) {
            (Shape::Any, Value::Product(parts)) if parts.is_empty() => {
                text.push_str(if alone { "()" } else { "" });
            }
            (Shape::Number(number), _) => {
                let _ = write!(text, "{number}");
            }
            (Shape::Parts(shapes), Value::Product(parts)) => {
                text.push_str(if alone { "(" } else { "" });
                self.write_shapes(shapes, parts, text);
                text.push_str(if alone { ")" } else { "" });
            }
            (Shape::New(contents), Value::New { .. }) => {
                let mut contents = Rc::clone(contents);
                let mut inner = self.opened(&ty).unwrap_or_else(|| Rc::clone(&ty));
                while let Shape::New(next) = &*contents
                    && let Some(next_type) = self.opened(&inner)
                {
                    contents = Rc::clone(next);
                    inner = next_type;
                }
                let name = self.show(&ty);
                // `Maybe(U8)::none()` is clear without the argument.
                let name = name.split('(').next().unwrap_or_default();
                if let (Shape::Case(index, case), Value::Sum(parts)) = (&*contents, &*inner) {
                    self.write_case(name, *index, case, parts, text);
                } else {
                    let _ = write!(text, "{name}::new(");
                    self.write_shape(&contents, &inner, false, text);
                    text.push(')');
                }
            }
            (Shape::Unlisted(index), _) => {
                let case = Shape::Case(*index, Rc::new(Shape::Any));
                self.write_shape(&case, &ty, alone, text);
            }
            (Shape::Case(index, contents), Value::Sum(parts)) => {
                let name = format!("({})", self.show(&ty));
                self.write_case(&name, *index, contents, parts, text);
            }
            _ => text.push('_'),
        }
    }
    fn write_shapes(&mut self, shapes: &[Shape], parts: &[Part], text: &mut String) {
        for (index, (shape, part)) in shapes.iter().zip(parts).enumerate() {
            if index > 0 {
                text.push_str(", ");
            }
            if let Some(name) = &part.name {
                let _ = write!(text, "{name} := ");
            }
            self.write_shape(shape, &part.ty, true, text);
        }
    }
    fn write_case(
        &mut self,
        ty: &str,
        index: usize,
        contents: &Shape,
        parts: &[Part],
        text: &mut String,
    ) {
        let part = &parts[index];
        match &part.name {
            Some(name) => {
                let _ = write!(text, "{ty}::{name}(");
            }
            None => {
                let _ = write!(text, "{ty}::{index}(");
            }
        }
        self.write_shape(contents, &part.ty, false, text);
        text.push(')');
    }
}

/// The contents of a value that contains exactly one other.
fn single(mut row: Row) -> Shape {
    row.pop().unwrap_or(Shape::Any)
}

/// A value of the first column that no row lists.
fn unlisted(rows: &[Row], wanted: &Shape) -> Shape {
    if !matches!(wanted, Shape::Any) {
        return wanted.clone();
    }
    match column(rows) {
        Column::Cases(listed) => (0..=listed.len())
            .find(|index| !listed.contains(index))
            .map_or(Shape::Any, Shape::Unlisted),
        Column::Numbers(listed) => Shape::Except(Rc::new(listed)),
        Column::Any | Column::New | Column::Parts(_) => Shape::Any,
    }
}

/// What is known about the parts of a value.
#[derive(Default)]
struct Known {
    /// An expression without a type of its own, to tell unknown parts apart.
    at: Option<Location>,
    /// Parts whose type has conditions.
    types: Vec<(ValueRef, ValueRef)>,
    /// Numbers that aren't any of those listed, with their type.
    numbers: Vec<(ValueRef, ValueRef, Rc<BTreeSet<BigInt>>)>,
}

/// The statement that a number is none of those listed.
fn outside_all(number: &Linear, listed: &BTreeSet<BigInt>) -> Formula {
    let mut gaps = Vec::new();
    let mut after: Option<&BigInt> = None;
    for next in listed {
        if after.is_none_or(|after| after + 1_u32 != *next) {
            let below = Formula::less(number.clone(), &next.clone().into());
            gaps.push(Formula::All(vec![above(number, after), below]));
        }
        after = Some(next);
    }
    gaps.push(above(number, after));
    Formula::Any(gaps)
}
fn above(number: &Linear, limit: Option<&BigInt>) -> Formula {
    limit.map_or(Formula::constant(true), |limit| {
        Formula::less(limit.clone().into(), number)
    })
}
