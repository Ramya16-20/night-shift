//! Night Shift Triage command-line scaffold.
//!
//! This crate contains only the issue 1 scaffold: a small argument parser and
//! usage text. Issue intake, classification, duplicate detection, validation,
//! reporting, and Omega integration are intentionally left for later issues.

use std::fmt;

/// Binary name used in help and error output.
pub const BIN_NAME: &str = "night-shift";

/// Help text printed by the scaffold CLI.
pub const USAGE: &str = "\
Night Shift Triage — scaffold CLI

Usage:
  night-shift [OPTIONS]

Options:
  -h, --help     Show this help text
  -V, --version  Show the version

This is the issue 1 scaffold. Triage commands are not implemented yet.
";

/// Action requested on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Help,
    Version,
}

/// Error returned for invalid command-line input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError {
    message: String,
}

impl CliError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Human-readable error message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for CliError {}

/// Parse command-line arguments, excluding the executable name.
///
/// With no arguments, help is returned. Only the scaffold flags are
/// recognized so that later-issue commands remain explicitly unimplemented.
pub fn parse_args<I, S>(args: I) -> Result<Action, CliError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut args = args.into_iter();
    let first = match args.next() {
        Some(value) => value,
        None => return Ok(Action::Help),
    };

    let action = match first.as_ref() {
        "-h" | "--help" => Action::Help,
        "-V" | "--version" => Action::Version,
        other => {
            return Err(CliError::new(format!(
                "unrecognized argument '{other}'"
            )))
        }
    };

    if let Some(extra) = args.next() {
        return Err(CliError::new(format!(
            "unexpected argument '{}'",
            extra.as_ref()
        )));
    }

    Ok(action)
}

/// Version line printed for `--version`.
pub fn version_line() -> String {
    format!("{BIN_NAME} {}", env!("CARGO_PKG_VERSION"))
}
