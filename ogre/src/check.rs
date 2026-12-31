//! `ogre check`

use crate::files::{self, Input};
use checker::{check, problems};
use parser::parse_file;
use resolver::resolve;
use std::io::{self, Write};
use std::path::PathBuf;
use syntax::Severity;

/// Checks every path and reports whether none of them has an error.
/// # Errors
/// Returns an error if the output can't be written.
pub(crate) fn run(paths: &[PathBuf], errors: &mut impl Write) -> io::Result<bool> {
    files::each(paths, errors, check_input)
}

fn check_input(input: &Input, errors: &mut impl Write) -> io::Result<bool> {
    let file = parse_file(&input.source);
    let resolution = resolve(&file);
    let mut problems = problems(&file, &resolution, &check(&file, &resolution));
    problems.extend(checker::example_problems(&file, &resolution));
    problems.sort_by_key(|problem| problem.span.byte_start);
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
