//! `ogre fmt`

use crate::files;
use formatter::{FormatError, format};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use syntax::Severity;

#[derive(Default)]
pub(crate) struct Options {
    pub(crate) check: bool,
    /// Files, folders, or `-` for standard input. Empty for the current folder.
    pub(crate) paths: Vec<PathBuf>,
}

/// Formats every path and reports whether all of them succeeded. A problem with one file
/// doesn't stop the others.
/// # Errors
/// Returns an error if the output can't be written.
pub(crate) fn run(
    options: &Options,
    output: &mut impl Write,
    errors: &mut impl Write,
) -> io::Result<bool> {
    let here = [PathBuf::from(".")];
    let paths = if options.paths.is_empty() {
        &here
    } else {
        options.paths.as_slice()
    };
    let mut succeeded = true;
    for path in paths {
        if path.as_os_str() == "-" {
            succeeded &= format_input(options.check, output, errors)?;
        } else if path.is_dir() {
            match files::in_folder(path) {
                Ok(found) if found.is_empty() => {
                    writeln!(errors, "{}: error: no .ogre files here", path.display())?;
                    succeeded = false;
                }
                Ok(found) => {
                    for file in found {
                        succeeded &= format_file(&file, options.check, output, errors)?;
                    }
                }
                Err(error) => {
                    writeln!(errors, "{}: error: {error}", path.display())?;
                    succeeded = false;
                }
            }
        } else {
            succeeded &= format_file(path, options.check, output, errors)?;
        }
    }
    Ok(succeeded)
}

fn format_input(check: bool, output: &mut impl Write, errors: &mut impl Write) -> io::Result<bool> {
    const NAME: &str = "<stdin>";
    let mut source = String::new();
    if let Err(error) = io::stdin().read_to_string(&mut source) {
        writeln!(errors, "{NAME}: error: {error}")?;
        return Ok(false);
    }
    match format(&source) {
        Ok(formatted) if !check => output.write_all(formatted.as_bytes()).map(|()| true),
        Ok(formatted) if formatted == source => Ok(true),
        Ok(_) => writeln!(output, "{NAME}").map(|()| false),
        Err(error) => report(NAME, &error, errors).map(|()| false),
    }
}

fn format_file(
    path: &Path,
    check: bool,
    output: &mut impl Write,
    errors: &mut impl Write,
) -> io::Result<bool> {
    let name = path.strip_prefix(".").unwrap_or(path).display().to_string();
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => {
            writeln!(errors, "{name}: error: {error}")?;
            return Ok(false);
        }
    };
    match format(&source) {
        Ok(formatted) if formatted == source => Ok(true),
        Ok(_) if check => writeln!(output, "{name}").map(|()| false),
        Ok(formatted) => match fs::write(path, formatted) {
            Ok(()) => Ok(true),
            Err(error) => writeln!(errors, "{name}: error: {error}").map(|()| false),
        },
        Err(error) => report(&name, &error, errors).map(|()| false),
    }
}

/// Writes the errors in a file as `file:line:column: error: message`.
fn report(name: &str, error: &FormatError, errors: &mut impl Write) -> io::Result<()> {
    let FormatError::Syntax(diagnostics) = error else {
        return writeln!(errors, "{name}: error: {error}");
    };
    for diagnostic in diagnostics {
        if diagnostic.severity == Severity::Error {
            let start = diagnostic.span.start;
            let (line, column) = (start.line + 1, start.column + 1);
            writeln!(errors, "{name}:{line}:{column}: error: {diagnostic}")?;
        }
    }
    Ok(())
}
