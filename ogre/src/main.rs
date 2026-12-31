//! The `ogre` command.

mod check;
mod files;
mod fmt;
mod server;

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
Usage: ogre check [PATH]...
       ogre fmt [--check] [PATH]...
       ogre lsp

Commands:
  check      Report problems with syntax, names and types, and fail if any is an error
  fmt        Format source files in place
  lsp        Run the language server, which editors start and talk to over standard input and
             output

Arguments:
  PATH       A file or folder, or `-` to read standard input. A folder stands for every .ogre
             file in it, except in hidden folders and folders named `target`. The default is
             the current folder. `ogre fmt -` writes to standard output.

Options:
  --check    With `fmt`, change nothing, list the files that aren't formatted, and fail if
             there are any
  --help     Show this text
";

/// The exit code for a command that can't be understood.
const USAGE_ERROR: u8 = 2;

enum Command {
    Help,
    Check { paths: Vec<PathBuf> },
    Format { paths: Vec<PathBuf>, check: bool },
    Serve,
}

fn parse(mut arguments: impl Iterator<Item = OsString>) -> Result<Command, String> {
    let is_format = match arguments.next() {
        None => return Err("expected a command".to_owned()),
        Some(command) if command == "--help" || command == "help" => return Ok(Command::Help),
        Some(command) if command == "check" => false,
        Some(command) if command == "fmt" => true,
        Some(command) if command == "lsp" => {
            return match arguments.next() {
                None => Ok(Command::Serve),
                Some(argument) if argument == "--help" => Ok(Command::Help),
                Some(argument) => Err(format!("unexpected argument `{}`", argument.display())),
            };
        }
        Some(command) => return Err(format!("unknown command `{}`", command.display())),
    };
    let mut paths = Vec::new();
    let mut check = false;
    let mut only_paths = false;
    for argument in arguments {
        let is_option =
            !only_paths && argument != "-" && argument.as_encoded_bytes().starts_with(b"-");
        if !is_option {
            paths.push(argument.into());
        } else if argument == "--" {
            only_paths = true;
        } else if argument == "--check" && is_format {
            check = true;
        } else if argument == "--help" {
            return Ok(Command::Help);
        } else {
            return Err(format!("unknown option `{}`", argument.display()));
        }
    }
    Ok(if is_format {
        Command::Format { paths, check }
    } else {
        Command::Check { paths }
    })
}

fn main() -> ExitCode {
    // These aren't locked, since the server writes from a thread of its own.
    let mut output = io::stdout();
    let mut errors = io::stderr();
    let result = match parse(std::env::args_os().skip(1)) {
        Ok(Command::Serve) => return serve(),
        Ok(Command::Help) => output.write_all(USAGE.as_bytes()).map(|()| true),
        Ok(Command::Check { paths }) => check::run(&paths, &mut errors),
        Ok(Command::Format { paths, check }) => fmt::run(&paths, check, &mut output, &mut errors),
        Err(message) => {
            // Nothing is left to do if this can't be written either.
            let _ = write!(errors, "error: {message}\n\n{USAGE}");
            return ExitCode::from(USAGE_ERROR);
        }
    };
    match result.and_then(|succeeded| output.flush().map(|()| succeeded)) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) | Err(_) => ExitCode::FAILURE,
    }
}

fn serve() -> ExitCode {
    match server::run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            // Nothing is left to do if this can't be written either.
            let _ = writeln!(io::stderr(), "error: {error}");
            ExitCode::FAILURE
        }
    }
}
