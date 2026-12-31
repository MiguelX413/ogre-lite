//! `ogre check`

use crate::files::{self, Input};
use checker::Checked;
use parser::{ParsedFile, parse_file};
use resolver::{Resolution, resolve};
use std::io::{self, Write};
use std::path::PathBuf;
use syntax::{Severity, Span};

pub(crate) struct Problem {
    pub(crate) span: Span,
    pub(crate) severity: Severity,
    pub(crate) message: String,
    /// The earlier definition of a repeated name.
    pub(crate) earlier: Option<Span>,
}

impl Problem {
    /// The message, with where the earlier definition is.
    pub(crate) fn full_message(&self) -> String {
        if let Some(earlier) = self.earlier {
            let (line, column) = (earlier.start.line + 1, earlier.start.column + 1);
            format!("{} (the other one is at {line}:{column})", self.message)
        } else {
            self.message.clone()
        }
    }
}

/// Checks every path and reports whether none of them has an error.
/// # Errors
/// Returns an error if the output can't be written.
pub(crate) fn run(paths: &[PathBuf], errors: &mut impl Write) -> io::Result<bool> {
    files::each(paths, errors, check_input)
}

fn check_input(input: &Input, errors: &mut impl Write) -> io::Result<bool> {
    let file = parse_file(&input.source);
    let resolution = resolve(&file);
    let problems = problems(&file, &resolution, &checker::check(&file, &resolution));
    for problem in &problems {
        files::report(
            &input.name,
            problem.span,
            problem.severity,
            &problem.full_message(),
            errors,
        )?;
    }
    Ok(problems
        .iter()
        .all(|problem| problem.severity != Severity::Error))
}

/// The problems with syntax, names and types, in source order.
pub(crate) fn problems(
    file: &ParsedFile<'_>,
    resolution: &Resolution,
    checked: &Checked,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    for diagnostic in file.diagnostics() {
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
