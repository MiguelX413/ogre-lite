//! The `ogre` command.

mod files;
mod fmt;

use std::io::{self, Write};
use std::process::ExitCode;

const USAGE: &str = "\
Usage: ogre fmt [--check] [PATH]...

Formats Ogre source files in place. A folder stands for every .ogre file in it, except in
hidden folders and folders named `target`. The default is the current folder.

Arguments:
  PATH       A file or folder, or `-` to read standard input and write to standard output

Options:
  --check    Change nothing, list the files that aren't formatted, and fail if there are any
  --help     Show this text
";

/// The exit code for a command that can't be understood.
const USAGE_ERROR: u8 = 2;

enum Command {
    Help,
    Format(fmt::Options),
}

fn parse(mut arguments: std::iter::Skip<std::env::ArgsOs>) -> Result<Command, String> {
    match arguments.next() {
        None => return Err("expected a command".to_owned()),
        Some(command) if command == "--help" || command == "help" => return Ok(Command::Help),
        Some(command) if command == "fmt" => {}
        Some(command) => return Err(format!("unknown command `{}`", command.display())),
    }
    let mut options = fmt::Options::default();
    let mut only_paths = false;
    for argument in arguments {
        let is_option =
            !only_paths && argument != "-" && argument.as_encoded_bytes().starts_with(b"-");
        if !is_option {
            options.paths.push(argument.into());
        } else if argument == "--" {
            only_paths = true;
        } else if argument == "--check" {
            options.check = true;
        } else if argument == "--help" {
            return Ok(Command::Help);
        } else {
            return Err(format!("unknown option `{}`", argument.display()));
        }
    }
    Ok(Command::Format(options))
}

fn main() -> ExitCode {
    let mut output = io::stdout().lock();
    let mut errors = io::stderr().lock();
    let result = match parse(std::env::args_os().skip(1)) {
        Ok(Command::Help) => output.write_all(USAGE.as_bytes()).map(|()| true),
        Ok(Command::Format(options)) => fmt::run(&options, &mut output, &mut errors),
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
