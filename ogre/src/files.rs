//! Finds and reads the files that a command is given.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use syntax::{Severity, Span};

/// The source that a command works on.
pub(crate) struct Input {
    /// What messages call it.
    pub(crate) name: String,
    /// This is `None` for standard input.
    pub(crate) path: Option<PathBuf>,
    pub(crate) source: String,
}

/// The paths that a command is given.
#[derive(clap::Args)]
pub(crate) struct Paths {
    /// Files, folders, or `-` for standard input
    ///
    /// A folder stands for every .ogre file in it, except in hidden folders and folders named
    /// `target`.
    #[arg(value_name = "PATH", default_value = ".")]
    paths: Vec<PathBuf>,
}

impl Paths {
    /// Reads every path and runs a command on each file. Returns whether all of them succeeded.
    /// A problem with one file doesn't stop the others.
    /// # Errors
    /// Returns an error if the output can't be written.
    pub(crate) fn each<E: Write>(
        &self,
        errors: &mut E,
        mut visit: impl FnMut(&Input, &mut E) -> io::Result<bool>,
    ) -> io::Result<bool> {
        let mut succeeded = true;
        for path in &self.paths {
            let files = if path.as_os_str() == "-" {
                vec![None]
            } else if path.is_dir() {
                match in_folder(path) {
                    Ok(found) if found.is_empty() => {
                        writeln!(errors, "{}: error: no .ogre files here", path.display())?;
                        succeeded = false;
                        continue;
                    }
                    Ok(found) => found.into_iter().map(Some).collect(),
                    Err(error) => {
                        writeln!(errors, "{}: error: {error}", path.display())?;
                        succeeded = false;
                        continue;
                    }
                }
            } else {
                vec![Some(path.clone())]
            };
            for file in files {
                let (name, source) = read(file.as_deref());
                match source {
                    Ok(source) => {
                        let path = file;
                        succeeded &= visit(&Input { name, path, source }, errors)?;
                    }
                    Err(error) => {
                        writeln!(errors, "{name}: error: {error}")?;
                        succeeded = false;
                    }
                }
            }
        }
        Ok(succeeded)
    }
}

fn read(path: Option<&Path>) -> (String, io::Result<String>) {
    if let Some(path) = path {
        let name = path.strip_prefix(".").unwrap_or(path).display().to_string();
        (name, fs::read_to_string(path))
    } else {
        let mut source = String::new();
        let result = io::stdin().read_to_string(&mut source);
        ("<stdin>".to_owned(), result.map(|_| source))
    }
}

/// Lists the source files in a folder, sorted by path. Links to folders aren't followed.
fn in_folder(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let name = entry.file_name();
            if name.as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                if name != "target" {
                    folders.push(path);
                }
            } else if path
                .extension()
                .is_some_and(|extension| extension == "ogre")
                && path.is_file()
            {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Writes a problem as `file:line:column: error: message`.
pub(crate) fn report(
    name: &str,
    span: Span,
    severity: Severity,
    message: &str,
    errors: &mut impl Write,
) -> io::Result<()> {
    let (line, column) = (span.start.line + 1, span.start.column + 1);
    let severity = match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
    };
    writeln!(errors, "{name}:{line}:{column}: {severity}: {message}")
}
