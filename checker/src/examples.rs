//! Checks fenced documentation examples in the scope of their source file.

use crate::declarations::{Checker, Source};
use crate::{Checked, Problem};
use ast::DocumentationExample;
use parser::{ParseOptions, ParsedExample, ParsedFile, parse_example};
use resolver::{Resolution, prelude, resolve, resolve_example};
use syntax::{LintLevels, Severity};

/// Checks a parsed example against the file containing it and the standard file.
#[must_use]
pub fn check_example(
    example: &ParsedExample<'_>,
    resolution: &Resolution,
    enclosing: &ParsedFile<'_>,
    enclosing_resolution: &Resolution,
    lints: LintLevels,
) -> Checked {
    static STANDARD: std::sync::LazyLock<Resolution> =
        std::sync::LazyLock::new(|| resolve(prelude()));
    let sources = vec![
        Source::example(example, resolution),
        Source::new(prelude(), &STANDARD),
        Source::new(enclosing, enclosing_resolution),
    ];
    stacker::grow(crate::STACK, || {
        let checker = Checker::new(sources, lints);
        match example.root() {
            Some(root) => checker.finish_expression(root),
            None => checker.finish(),
        }
    })
}

/// Checks all examples, retaining their original source positions. An `error` example
/// succeeds only if it has an error; its expected diagnostics aren't reported.
#[must_use]
pub fn example_problems(
    file: &ParsedFile<'_>,
    resolution: &Resolution,
    lints: LintLevels,
) -> Vec<Problem> {
    let options = ParseOptions {
        lints,
        ..ParseOptions::default()
    };
    let mut problems = Vec::new();
    for example in file.ast().examples() {
        let source = example.source(file.source());
        let parsed = parse_example(&source, options);
        let resolved = resolve_example(&parsed, file, lints);
        let checked = check_example(&parsed, &resolved, file, resolution, lints);
        problems.extend(problems_in_example(
            &parsed, &resolved, &checked, file, &example,
        ));
    }
    problems.sort_by_key(|problem| problem.span.byte_start);
    problems
}

/// Reports an already checked example, applying its `error` marker and original columns.
#[must_use]
pub fn problems_in_example(
    parsed: &ParsedExample<'_>,
    resolved: &Resolution,
    checked: &Checked,
    file: &ParsedFile<'_>,
    example: &DocumentationExample,
) -> Vec<Problem> {
    let mut found = crate::problems::collect(parsed.diagnostics(), resolved, checked);
    for problem in &mut found {
        original_columns(file.source(), &mut problem.span);
        if let Some(earlier) = &mut problem.earlier {
            original_columns(file.source(), earlier);
        }
    }
    if example.expects_error {
        if found
            .iter()
            .any(|problem| problem.severity == Severity::Error)
        {
            Vec::new()
        } else {
            vec![expected_error(file, example)]
        }
    } else {
        for problem in &mut found {
            problem.message.insert_str(0, "in documentation example: ");
        }
        found
    }
}

fn expected_error(file: &ParsedFile<'_>, example: &DocumentationExample) -> Problem {
    let span = file
        .tokens()
        .iter()
        .find(|token| token.span.byte_start <= example.start && example.start < token.span.byte_end)
        .expect("example fence inside a documentation token")
        .span;
    Problem {
        span,
        severity: Severity::Error,
        message: "documentation example marked `error` has no error".to_owned(),
        earlier: None,
    }
}

// Blanking a multibyte margin preserves byte offsets, but changes scalar columns.
fn original_columns(source: &str, span: &mut syntax::Span) {
    let column = |offset| {
        source[..offset]
            .rsplit(['\r', '\n'])
            .next()
            .unwrap_or_default()
            .chars()
            .count()
    };
    span.start.column = column(span.byte_start);
    span.end.column = column(span.byte_end);
}
