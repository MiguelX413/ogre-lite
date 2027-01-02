//! The `ogre` command.

mod check;
mod files;
mod fmt;
mod lints;

use clap::{Parser, Subcommand};
use std::io::{self, Write};
use std::process::ExitCode;

/// Checks and formats Ogre Lite source files
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Report problems with syntax, names and types, and fail if any is an error
    Check(check::Check),
    /// Format source files in place, or standard input to standard output
    Fmt(fmt::Fmt),
    /// Run the language server, which editors start and talk to over standard input and output
    Lsp(lints::Lints),
}

impl Command {
    /// Returns whether the command succeeded.
    fn run(&self) -> io::Result<bool> {
        // These aren't locked, since the server writes from a thread of its own.
        let mut output = io::stdout();
        let mut errors = io::stderr();
        let succeeded = match self {
            Self::Check(check) => check.run(&mut errors)?,
            Self::Fmt(fmt) => fmt.run(&mut output, &mut errors)?,
            Self::Lsp(lints) => server::run(lints.levels()).map_err(io::Error::other)?,
        };
        output.flush()?;
        Ok(succeeded)
    }
}

fn main() -> ExitCode {
    match Cli::parse().command.run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            // Nothing is left to do if this can't be written either.
            let _ = writeln!(io::stderr(), "error: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::CommandFactory;

    #[test]
    fn the_arguments_are_defined_correctly() {
        Cli::command().debug_assert();
    }
}
