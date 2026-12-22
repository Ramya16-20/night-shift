//! Command-line definitions using clap.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// Default fixture path when neither `--fixture` nor `--repo` is provided.
pub const DEFAULT_FIXTURE_PATH: &str = "fixtures/issues.json";
/// Default directory for durable runtime state (`state.json`, `log.jsonl`).
pub const DEFAULT_STATE_DIR: &str = ".night-shift";
/// Default directory for generated reports.
pub const DEFAULT_OUT_DIR: &str = ".night-shift/out";

/// Overnight issue triage CLI.
#[derive(Debug, Parser)]
#[command(name = "night-shift", version, about = "Overnight issue triage CLI")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Top-level CLI subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Fetch issues from a local fixture or read-only GitHub repository.
    Triage(TriageArgs),
}

/// Options for the `triage` subcommand.
#[derive(Debug, clap::Args)]
pub struct TriageArgs {
    /// Path to an offline JSON fixture file.
    #[arg(long, value_name = "PATH", conflicts_with = "repo")]
    pub fixture: Option<PathBuf>,

    /// GitHub repository in owner/name format (read-only intake).
    #[arg(long, value_name = "OWNER/NAME", conflicts_with = "fixture")]
    pub repo: Option<String>,

    /// Directory for durable checkpoint state (`state.json` and `log.jsonl`).
    #[arg(long, value_name = "DIR", default_value = DEFAULT_STATE_DIR)]
    pub state_dir: PathBuf,

    /// Directory for generated output.
    #[arg(long, value_name = "DIR", default_value = DEFAULT_OUT_DIR)]
    pub out: PathBuf,

    /// Run in dry-run mode (performs no GitHub writes).
    #[arg(long)]
    pub dry_run: bool,

    /// Maximum number of issues to fetch.
    #[arg(long, value_name = "N")]
    pub max_issues: Option<usize>,

    /// Only fetch issues updated at or after this RFC3339 timestamp.
    #[arg(long, value_name = "RFC3339")]
    pub since: Option<String>,

    /// Demo/test-only fault injection: interrupt with exit code 75 after classifying N new issues.
    #[arg(long, value_name = "N")]
    pub fail_after: Option<usize>,
}
