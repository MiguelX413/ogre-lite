//! `ogre check`

use crate::files::{self, Input, Paths};
use crate::lints::Lints;
use checker::{check_with_lints, problems};
use parser::{ParseOptions, parse_file_with_options};
use resolver::resolve_with_lints;
use std::io::{self, Write};
use syntax::{LintLevels, Severity};

#[derive(clap::Args)]
pub(crate) struct Check {
    #[command(flatten)]
    lints: Lints,
    #[command(flatten)]
    paths: Paths,
}

impl Check {
    /// Checks every path and reports whether none of them has an error.
    /// # Errors
    /// Returns an error if the output can't be written.
    pub(crate) fn run(&self, errors: &mut impl Write) -> io::Result<bool> {
        let lints = self.lints.levels();
        self.paths
            .each(errors, |input, errors| check_input(input, lints, errors))
    }
}

fn check_input(input: &Input, lints: LintLevels, errors: &mut impl Write) -> io::Result<bool> {
    let options = ParseOptions {
        lints,
        ..ParseOptions::default()
    };
    let file = parse_file_with_options(&input.source, options);
    let resolution = resolve_with_lints(&file, lints);
    let checked = check_with_lints(&file, &resolution, lints);
    let mut problems = problems(&file, &resolution, &checked);
    problems.extend(checker::example_problems(&file, &resolution, lints));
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
