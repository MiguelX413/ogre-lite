//! Changes a name everywhere, as long as every name keeps its meaning.

use crate::analysis::{Analysis, Name, Origin};
use ast::ExprKind;
use parser::{ParseOptions, parse_example, parse_expression, parse_file};
use resolver::{Resolution, resolve, resolve_example};
use syntax::{LintLevels, Severity, Span};

/// Why a name can't change, or `None` if it can.
pub(crate) fn obstacle(name: &Name) -> Option<&'static str> {
    match name.origin {
        Origin::File => None,
        // Two types with equal parts are the same type, so a part isn't only one type's.
        Origin::Part => Some("the names of parts can't be renamed yet"),
        Origin::Language => Some("this name comes with the language"),
    }
}

/// The places to put the new name.
pub(crate) fn rename(
    source: &str,
    analysis: &Analysis,
    name: &Name,
    new: &str,
) -> Result<Vec<Span>, String> {
    if let Some(obstacle) = obstacle(name) {
        return Err(obstacle.to_owned());
    }
    if !is_name(new) {
        return Err(format!("`{new}` isn't a name"));
    }
    let spans: Vec<_> = analysis.uses(name).map(|name| name.span).collect();
    let mut changed = String::with_capacity(source.len());
    let mut end = 0;
    for span in &spans {
        changed.push_str(&source[end..span.byte_start]);
        changed.push_str(new);
        end = span.byte_end;
    }
    changed.push_str(&source[end..]);
    if has_same_meaning(source, &changed) {
        Ok(spans)
    } else {
        Err(format!("`{new}` already has another meaning here"))
    }
}

fn is_name(text: &str) -> bool {
    let parsed = parse_expression(text);
    let root = parsed.ast().get(parsed.root());
    !parsed.has_errors()
        && root.is_some_and(|root| matches!(root.kind, ExprKind::Name(name) if name.text == text))
}

/// Whether every name still refers to the same thing. Both sources have the same structure.
fn has_same_meaning(old: &str, new: &str) -> bool {
    let (old, new) = (parse_file(old), parse_file(new));
    let (before, after) = (resolve(&old), resolve(&new));
    let same = old.ast().len() == new.ast().len()
        && errors(old.diagnostics(), &before) == errors(new.diagnostics(), &after)
        && old
            .ast()
            .iter()
            .all(|(id, _)| before.definition(id) == after.definition(id));
    if !same {
        return false;
    }
    let old_examples = old.ast().examples();
    let new_examples = new.ast().examples();
    old_examples.len() == new_examples.len()
        && old_examples
            .iter()
            .zip(&new_examples)
            .all(|(before, after)| {
                let old_source = before.source(old.source());
                let new_source = after.source(new.source());
                let before = parse_example(&old_source, ParseOptions::default());
                let after = parse_example(&new_source, ParseOptions::default());
                let old_resolution = resolve_example(&before, &old, LintLevels::default());
                let new_resolution = resolve_example(&after, &new, LintLevels::default());
                before.ast().len() == after.ast().len()
                    && errors(before.diagnostics(), &old_resolution)
                        == errors(after.diagnostics(), &new_resolution)
                    && before.ast().iter().all(|(id, _)| {
                        old_resolution.definition(id) == new_resolution.definition(id)
                    })
            })
}

fn errors(diagnostics: &[parser::Diagnostic], resolution: &Resolution) -> usize {
    let syntax = diagnostics.iter().map(|error| error.severity);
    let names = resolution.diagnostics().iter().map(|error| error.severity);
    syntax
        .chain(names)
        .filter(|severity| *severity == Severity::Error)
        .count()
}
