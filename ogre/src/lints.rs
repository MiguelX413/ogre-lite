//! `--lint name=level`

use std::fmt::Write;
use syntax::{Lint, LintLevel, LintLevels};

const LEVELS: [LintLevel; 3] = [LintLevel::Off, LintLevel::Warning, LintLevel::Error];

/// How each kind of warning is reported.
#[derive(clap::Args)]
pub(crate) struct Lints {
    /// Turn a kind of warning off, or make it a warning or an error
    #[arg(long = "lint", value_name = "NAME=LEVEL", value_parser = setting, long_help = help())]
    settings: Vec<(Lint, LintLevel)>,
}

impl Lints {
    /// The level of every kind. A later setting replaces an earlier one.
    pub(crate) fn levels(&self) -> LintLevels {
        let settings = self.settings.iter();
        settings.fold(LintLevels::default(), |levels, (lint, level)| {
            levels.with(*lint, *level)
        })
    }
}

fn setting(text: &str) -> Result<(Lint, LintLevel), String> {
    let (name, level) = text
        .split_once('=')
        .ok_or("expected something like `unused-name=error`")?;
    let lint = Lint::ALL.into_iter().find(|lint| lint.name() == name);
    let lint = lint.ok_or_else(|| {
        let names = Lint::ALL.map(Lint::name).join(", ");
        format!("there is no `{name}`, only {names}")
    })?;
    let level = LEVELS.into_iter().find(|other| other.name() == level);
    let level = level.ok_or("the level must be off, warning or error")?;
    Ok((lint, level))
}

fn help() -> String {
    let mut help = "Turn a kind of warning off, or make it a warning or an error, as in \
                    `unused-name=error`\n\nThe levels are off, warning and error. The names, with \
                    their usual levels, are:\n"
        .to_owned();
    let levels = LintLevels::default();
    for lint in Lint::ALL {
        let (name, level) = (lint.name(), levels.level(lint).name());
        // Writing to a string never fails.
        let _ = write!(help, "\n  {name} ({level}): {lint}");
    }
    help
}
