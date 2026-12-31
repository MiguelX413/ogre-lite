//! Formatting for Ogre source files, in one fixed style.
//!
//! ```
//! use formatter::format;
//!
//! let source = "const add:U24->U24->U24:=x=>y=>{x+y} ;# curried";
//! assert_eq!(
//!     format(source).unwrap(),
//!     "const add: U24 -> U24 -> U24 := x => y => { x + y };    # curried\n"
//! );
//! assert!(format("const add := ;").is_err());
//! ```

pub mod layout;
mod printer;
mod verify;

use parser::{Diagnostic, parse_file};
use std::fmt::{Display, Formatter};

/// The most columns that code uses where it can be split.
pub const WIDTH: usize = 100;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FormatError {
    /// The source has errors. Warnings are included.
    Syntax(Vec<Diagnostic>),
    /// The result would have been a different program, which is a bug in the formatter.
    Changed,
}

impl Display for FormatError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Syntax(_) => "the source has syntax errors",
            Self::Changed => "formatting would have changed the program",
        })
    }
}
impl std::error::Error for FormatError {}

/// Formats a file. Only whitespace and the commas that end lists change.
/// # Errors
/// Returns an error if the source has syntax errors.
pub fn format(source: &str) -> Result<String, FormatError> {
    format_to_width(source, WIDTH)
}

fn format_to_width(source: &str, width: usize) -> Result<String, FormatError> {
    let file = parse_file(source);
    if file.has_errors() {
        return Err(FormatError::Syntax(file.diagnostics().to_vec()));
    }
    let formatted = printer::print(&file).render(width);
    if verify::same_program(&file, &parse_file(&formatted)) {
        Ok(formatted)
    } else {
        Err(FormatError::Changed)
    }
}

#[cfg(test)]
mod tests;
