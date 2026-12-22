//! Night Shift Triage library and CLI runner.
//!
//! Issue 02 provides read-only issue intake from offline JSON fixtures and the
//! GitHub REST API (with pagination, conditional requests, and rate-limit
//! reporting). Classification, duplicate detection, reporting, and checkpoint
//! resume are planned for later issues.

pub mod cli;
pub mod error;
pub mod intake;
pub mod model;

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

use clap::{CommandFactory, Parser};

use crate::cli::{Cli, Command, TriageArgs, DEFAULT_FIXTURE_PATH};
use crate::error::IntakeError;
use crate::intake::fixture::FixtureSource;
use crate::intake::github::GitHubSource;
use crate::intake::{FetchRequest, IssueSource};

/// Binary name used in CLI output.
pub const BIN_NAME: &str = "night-shift";

/// Run the CLI using the provided argument iterator (including argv[0]).
pub fn run<I, S>(args: I) -> ExitCode
where
    I: IntoIterator<Item = S>,
    S: Into<OsString> + Clone,
{
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    if args.len() <= 1 {
        let mut stdout = io::stdout().lock();
        let mut cmd = Cli::command();
        if cmd.write_help(&mut stdout).is_ok() {
            let _ = writeln!(stdout);
        }
        return ExitCode::SUCCESS;
    }

    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(err) => {
            let _ = err.print();
            let code = u8::try_from(err.exit_code()).unwrap_or(2);
            return ExitCode::from(code);
        }
    };

    match cli.command {
        None => {
            let mut stdout = io::stdout().lock();
            let mut cmd = Cli::command();
            if cmd.write_help(&mut stdout).is_ok() {
                let _ = writeln!(stdout);
            }
            ExitCode::SUCCESS
        }
        Some(Command::Triage(triage_args)) => match execute_triage(&triage_args) {
            Ok(summary) => {
                if triage_args.dry_run {
                    eprintln!("note: dry-run performs no GitHub writes");
                }
                println!("{summary}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
    }
}

fn execute_triage(args: &TriageArgs) -> Result<String, IntakeError> {
    let request = FetchRequest {
        since: args.since.clone(),
        etag: None,
        max_issues: args.max_issues,
    };

    if let Some(repo) = &args.repo {
        let token = std::env::var("GITHUB_TOKEN").ok();
        let source = GitHubSource::new(repo, token)?;
        let result = source.fetch(&request)?;
        Ok(format!(
            "fetched {} issue(s) from github {}",
            result.issues.len(),
            source.repo()
        ))
    } else {
        let path = args
            .fixture
            .clone()
            .unwrap_or_else(|| DEFAULT_FIXTURE_PATH.into());
        let source = FixtureSource::new(&path);
        let result = source.fetch(&request)?;
        Ok(format!(
            "fetched {} issue(s) from fixture {}",
            result.issues.len(),
            path.display()
        ))
    }
}
