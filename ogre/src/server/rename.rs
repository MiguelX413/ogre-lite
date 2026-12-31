//! Changes a name everywhere, as long as every name keeps its meaning.

use super::analysis::{Analysis, Name, Origin};
use ast::ExprKind;
use parser::{ParsedFile, parse_expression, parse_file};
use resolver::{Resolution, resolve};
use syntax::{Severity, Span};

/// Why a name can't change, or `None` if it can.
pub(super) fn obstacle(name: &Name) -> Option<&'static str> {
    match name.origin {
        Origin::File => None,
        // Two types with equal parts are the same type, so a part isn't only one type's.
        Origin::Part => Some("the names of parts can't be renamed yet"),
        Origin::Language => Some("this name comes with the language"),
    }
}

/// The places to put the new name.
pub(super) fn rename(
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
    old.ast().len() == new.ast().len()
        && errors(&old, &before) == errors(&new, &after)
        && old
            .ast()
            .iter()
            .all(|(id, _)| before.definition(id) == after.definition(id))
}

fn errors(file: &ParsedFile<'_>, resolution: &Resolution) -> usize {
    let syntax = file.diagnostics().iter().map(|error| error.severity);
    let names = resolution.diagnostics().iter().map(|error| error.severity);
    syntax
        .chain(names)
        .filter(|severity| *severity == Severity::Error)
        .count()
}
