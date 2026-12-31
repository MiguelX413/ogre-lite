//! Joins the problems that every stage finds in a file.

use crate::Checked;
use parser::ParsedFile;
use resolver::Resolution;
use syntax::{Severity, Span};

/// A problem with syntax, names or types.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Problem {
    pub span: Span,
    pub severity: Severity,
    pub message: String,
    /// The earlier definition of a repeated name.
    pub earlier: Option<Span>,
}

impl Problem {
    /// The message, with where the earlier definition is.
    #[must_use]
    pub fn full_message(&self) -> String {
        if let Some(earlier) = self.earlier {
            let (line, column) = (earlier.start.line + 1, earlier.start.column + 1);
            format!("{} (the other one is at {line}:{column})", self.message)
        } else {
            self.message.clone()
        }
    }
}

/// The problems with syntax, names and types, in source order.
#[must_use]
pub fn problems(file: &ParsedFile<'_>, resolution: &Resolution, checked: &Checked) -> Vec<Problem> {
    collect(file.diagnostics(), resolution, checked)
}

pub(crate) fn collect(
    diagnostics: &[parser::Diagnostic],
    resolution: &Resolution,
    checked: &Checked,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    for diagnostic in diagnostics {
        problems.push(Problem {
            span: diagnostic.span,
            severity: diagnostic.severity,
            message: diagnostic.to_string(),
            earlier: None,
        });
    }
    for diagnostic in resolution.diagnostics() {
        problems.push(Problem {
            span: diagnostic.span,
            severity: diagnostic.severity,
            message: diagnostic.kind.to_string(),
            earlier: diagnostic.earlier,
        });
    }
    for diagnostic in checked.diagnostics() {
        problems.push(Problem {
            span: diagnostic.span,
            severity: diagnostic.severity,
            message: diagnostic.kind.to_string(),
            earlier: None,
        });
    }
    problems.sort_by_key(|problem| problem.span.byte_start);
    problems
}
