//! `ogre fmt`

use crate::files::{self, Input, Paths};
use formatter::{FormatError, format};
use std::fs;
use std::io::{self, Write};
use syntax::Severity;

#[derive(clap::Args)]
pub(crate) struct Fmt {
    /// Change nothing, list the files that aren't formatted, and fail if there are any
    #[arg(long)]
    check: bool,
    #[command(flatten)]
    paths: Paths,
}

impl Fmt {
    /// Formats every path and reports whether all of them succeeded.
    /// # Errors
    /// Returns an error if the output can't be written.
    pub(crate) fn run(&self, output: &mut impl Write, errors: &mut impl Write) -> io::Result<bool> {
        self.paths.each(errors, |input, errors| {
            format_input(input, self.check, output, errors)
        })
    }
}

fn format_input(
    input: &Input,
    check: bool,
    output: &mut impl Write,
    errors: &mut impl Write,
) -> io::Result<bool> {
    let Input { name, path, source } = input;
    let formatted = match format(source) {
        Ok(formatted) => formatted,
        Err(error) => return report(name, &error, errors).map(|()| false),
    };
    if check {
        if formatted == *source {
            return Ok(true);
        }
        return writeln!(output, "{name}").map(|()| false);
    }
    let Some(path) = path else {
        return output.write_all(formatted.as_bytes()).map(|()| true);
    };
    if formatted != *source
        && let Err(error) = fs::write(path, formatted)
    {
        return writeln!(errors, "{name}: error: {error}").map(|()| false);
    }
    Ok(true)
}

fn report(name: &str, error: &FormatError, errors: &mut impl Write) -> io::Result<()> {
    let FormatError::Syntax(diagnostics) = error else {
        return writeln!(errors, "{name}: error: {error}");
    };
    for diagnostic in diagnostics {
        if diagnostic.severity == Severity::Error {
            let message = diagnostic.to_string();
            files::report(name, diagnostic.span, Severity::Error, &message, errors)?;
        }
    }
    Ok(())
}
