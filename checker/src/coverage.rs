//! Checks that patterns cover every value, and finds the ones that can't be reached.
//!
//! The patterns form a table with a row for each closure. Its first column is replaced by
//! columns for what those patterns contain, one kind of value at a time, until no columns
//! are left. A value that no row fits is then an example of what is missing.

use crate::declarations::Checker;
use crate::diagnostics::DiagnosticKind;
use crate::members::Target;
use crate::value::{Location, Part, Value, ValueRef};
use ast::{ExprId, ExprKind};
use num_bigint::BigInt;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::rc::Rc;
use syntax::{Lint, Span};

/// How many rows can be looked at for one set of patterns.
const MAX_ROWS: usize = 5_000_000;
/// Longer examples of missing values are cut off.
const MAX_EXAMPLE: usize = 100;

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
        Shape::Number(_) | Shape::Case(..) => false,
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
            Shape::Any => {}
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

impl Checker<'_> {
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
                self.write_shape(&example[0], ty, true, &mut text);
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
                        let mut sum = self.unconstrained(ty);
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
        let product = self.unconstrained(ty);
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
        let ty = self.unconstrained(ty);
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
        *budget = budget.saturating_sub(rows.len() + 1);
        if *budget == 0 {
            return Err(TooMany);
        }
        crate::grow(|| self.find_missing_inner(rows, wanted, types, budget))
    }
    fn find_missing_inner(
        &mut self,
        rows: &[Row],
        wanted: &[Shape],
        types: &[ValueRef],
        budget: &mut usize,
    ) -> Result<Option<Row>, TooMany> {
        if rows.iter().any(|row| row.iter().all(fits_anything)) {
            return Ok(None);
        }
        let Some(((first, _), (ty, rest_types))) = wanted.split_first().zip(types.split_first())
        else {
            return Ok(rows.is_empty().then(Vec::new));
        };
        let ty = self.unconstrained(ty);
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
                return Ok(None);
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
            if let Some(mut found) = self.find_missing(&narrowed, &wanted, &types, budget)? {
                let rest = found.split_off(count);
                let first = match kind {
                    Shape::Case(index, _) => Shape::Case(index, Rc::new(single(found))),
                    Shape::New(_) => Shape::New(Rc::new(single(found))),
                    Shape::Parts(_) => Shape::Parts(found),
                    Shape::Any => self.unlisted(rows, first, &ty),
                    Shape::Number(_) => kind,
                };
                return Ok(Some(std::iter::once(first).chain(rest).collect()));
            }
        }
        Ok(None)
    }
    /// The kinds of values to look at separately. `Any` stands for those in no row.
    fn kinds(&self, rows: &[Row], wanted: &Shape, ty: &Value) -> Vec<Shape> {
        let any = || Rc::new(Shape::Any);
        match wanted {
            Shape::Any => {}
            Shape::Number(_) => return vec![wanted.clone()],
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
                let mut kinds: Vec<_> = (0..count)
                    .filter(|index| listed.contains(index))
                    .map(|index| Shape::Case(index, any()))
                    .collect();
                if listed.len() < count {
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
            (Shape::Any | Shape::Number(_), _) => Some(Vec::new()),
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
    /// How many numbers an integer type has, if patterns could list them all.
    fn count(&self, ty: &Value) -> Option<BigInt> {
        let Value::Integer { width, .. } = ty else {
            return None;
        };
        let Value::Number(width) = &*self.force(width) else {
            return None;
        };
        let width = u32::try_from(width).ok().filter(|width| *width < 64)?;
        Some(BigInt::from(1_u64 << width))
    }
    /// A value of the first column that no row lists.
    fn unlisted(&self, rows: &[Row], wanted: &Shape, ty: &Value) -> Shape {
        if !matches!(wanted, Shape::Any) {
            return wanted.clone();
        }
        match column(rows) {
            Column::Cases(listed) => (0..=listed.len())
                .find(|index| !listed.contains(index))
                .map_or(Shape::Any, |index| Shape::Case(index, Rc::new(Shape::Any))),
            Column::Numbers(listed) => {
                let mut number = BigInt::from(0_u32);
                while listed.contains(&number) {
                    number += 1_u32;
                }
                // An `I8` with every number from 0 up can still be negative.
                if let Value::Integer { signed: true, .. } = ty
                    && let Some(count) = self.count(ty)
                    && &number * 2_u32 >= count
                {
                    number = BigInt::from(-1_i32);
                    while listed.contains(&number) {
                        number -= 1_u32;
                    }
                }
                Shape::Number(number)
            }
            Column::Any | Column::New | Column::Parts(_) => Shape::Any,
        }
    }

    /// Writes a missing value as it would look in a pattern.
    fn write_shape(&mut self, shape: &Shape, ty: &ValueRef, alone: bool, text: &mut String) {
        if text.len() > MAX_EXAMPLE {
            text.push('…');
            return;
        }
        let ty = self.unconstrained(ty);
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
