//! Command-line definitions using clap.

use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand};

use crate::config::{DEFAULT_CONFIG_FILE, MAX_JOBS};

/// Default fixture path when neither `--fixture` nor `--repo` is provided.
pub const DEFAULT_FIXTURE_PATH: &str = "fixtures/issues.json";
/// Default directory for durable runtime state (`state.json`, `log.jsonl`).
pub const DEFAULT_STATE_DIR: &str = ".night-shift";
/// Default directory for generated reports.
pub const DEFAULT_OUT_DIR: &str = ".night-shift/out";
/// Default polling interval in `--watch` mode.
pub const DEFAULT_WATCH_INTERVAL: &str = "60s";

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
    /// Write a starter `night-shift.toml` configuration template.
    Init(InitArgs),
    /// Regenerate morning reports from saved checkpoint state without refetching.
    Report(ReportArgs),
    /// List stored triage decisions from checkpoint state.
    List(ListArgs),
    /// Show aggregate decision, category, evidence, and duplicate counts from saved state.
    Stats(StatsArgs),
    /// Compare two saved state snapshots and report added, removed, and changed issues.
    Diff(DiffArgs),
    /// Print the validated effective configuration (TOML by default, JSON with `--json`).
    Config(ConfigArgs),
    /// Verify saved checkpoint state integrity, stored hashes, and basis chain offline.
    VerifyState(VerifyStateArgs),
    /// Summarize append-only run log events from `log.jsonl`.
    History(HistoryArgs),
    /// Check configuration, state directory, credentials, and optional GitHub connectivity.
    Doctor(DoctorArgs),
    /// Explain the stored triage decision and evidence for a single issue number.
    Explain(ExplainArgs),
    /// Generate shell completion scripts to stdout.
    Completions(CompletionsArgs),
}

/// Options for the `init` subcommand.
#[derive(Debug, clap::Args)]
pub struct InitArgs {
    /// Destination path for the generated configuration template.
    #[arg(long, value_name = "PATH", default_value = DEFAULT_CONFIG_FILE)]
    pub output: PathBuf,

    /// Overwrite an existing configuration file.
    #[arg(long)]
    pub force: bool,
}

/// Options for the `report` subcommand.
#[derive(Debug, clap::Args)]
pub struct ReportArgs {
    /// Path to a TOML configuration file (auto-loads `night-shift.toml` if present).
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Directory containing durable checkpoint state (`state.json`).
    #[arg(long, value_name = "DIR", default_value = DEFAULT_STATE_DIR)]
    pub state_dir: PathBuf,

    /// Directory for regenerated report files.
    #[arg(long, value_name = "DIR", default_value = DEFAULT_OUT_DIR)]
    pub out: PathBuf,

    /// Report format(s): markdown, json, csv, html (comma-separated or repeated).
    #[arg(long = "format", value_name = "FORMAT", value_delimiter = ',')]
    pub format: Option<Vec<String>>,

    /// Compare regenerated report bytes with existing files under `--out` without writing; exit 3 on missing or drifted files.
    #[arg(long)]
    pub check: bool,

    /// Print `--check` results as pretty-printed JSON (requires `--check`).
    #[arg(long, requires = "check")]
    pub json: bool,
}

/// Stored decision filter for `night-shift list --decision`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum DecisionFilter {
    /// Issues routed to suggestions.
    #[value(name = "suggested")]
    Suggested,
    /// Issues routed to human review.
    #[value(name = "needs_review")]
    NeedsReview,
    /// Closed issues that were skipped.
    #[value(name = "skipped")]
    Skipped,
}

/// Stored category filter for `night-shift list --category`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum CategoryFilter {
    /// Crash, error, or incorrect-behavior reports.
    Bug,
    /// New capability or feature requests.
    Enhancement,
    /// Documentation updates or corrections.
    Documentation,
    /// Speed, memory, or scalability improvements.
    Performance,
    /// Issues whose classification could not be determined.
    Unknown,
}

/// Options for the `list` subcommand.
#[derive(Debug, clap::Args)]
pub struct ListArgs {
    /// Directory containing durable checkpoint state (`state.json`).
    #[arg(long, value_name = "DIR", default_value = DEFAULT_STATE_DIR)]
    pub state_dir: PathBuf,

    /// Only list issues with this stored decision.
    #[arg(long, value_enum, value_name = "DECISION")]
    pub decision: Option<DecisionFilter>,

    /// Only list issues with this stored classification category.
    #[arg(long, value_enum, value_name = "CATEGORY")]
    pub category: Option<CategoryFilter>,

    /// Only list issues whose stored title contains this text (case-insensitive).
    #[arg(long, value_name = "TEXT")]
    pub search: Option<String>,

    /// Only list issues carrying this stored label (case-insensitive exact match).
    #[arg(long, value_name = "LABEL")]
    pub label: Option<String>,

    /// Maximum number of filtered rows to print (must be >= 1).
    #[arg(long, value_name = "N", value_parser = parse_nonzero_usize)]
    pub limit: Option<usize>,

    /// Only list issues whose stored confidence is at least this value (0.0..=1.0).
    #[arg(long, value_name = "CONFIDENCE", value_parser = parse_confidence)]
    pub min_confidence: Option<f64>,

    /// Only list issues whose stored confidence is at most this value (0.0..=1.0).
    #[arg(long, value_name = "CONFIDENCE", value_parser = parse_confidence)]
    pub max_confidence: Option<f64>,

    /// Only list issues with at least one stored classification evidence citation.
    #[arg(long, conflicts_with = "without_evidence")]
    pub with_evidence: bool,

    /// Only list issues with no stored classification evidence citations.
    #[arg(long, conflicts_with = "with_evidence")]
    pub without_evidence: bool,

    /// Only list issues with at least one stored review reason.
    #[arg(long, conflicts_with = "without_reasons")]
    pub with_reasons: bool,

    /// Only list issues with no stored review reasons (conflicts with `--with-reasons` and `--min-reasons`).
    #[arg(long, conflicts_with_all = ["with_reasons", "min_reasons"])]
    pub without_reasons: bool,

    /// Only list issues with at least this many stored review reasons (>= 1).
    #[arg(long, value_name = "N", value_parser = parse_nonzero_usize)]
    pub min_reasons: Option<usize>,

    /// Only list issues with at most this many stored review reasons (>= 1).
    #[arg(long, value_name = "N", value_parser = parse_nonzero_usize)]
    pub max_reasons: Option<usize>,

    /// Only list issues with at least one verified duplicate suggestion.
    #[arg(long, conflicts_with = "without_duplicates")]
    pub with_duplicates: bool,

    /// Only list issues with no verified duplicate suggestions.
    #[arg(long, conflicts_with_all = ["with_duplicates", "min_duplicates"])]
    pub without_duplicates: bool,

    /// Only list issues with at least this many verified duplicate suggestions (>= 1).
    #[arg(long, value_name = "N", value_parser = parse_nonzero_usize)]
    pub min_duplicates: Option<usize>,

    /// Only list issues with at most this many verified duplicate suggestions (>= 1).
    #[arg(long, value_name = "N", value_parser = parse_nonzero_usize)]
    pub max_duplicates: Option<usize>,

    /// Sort filtered rows before applying `--limit` (default preserves ascending issue number).
    #[arg(long, value_enum, value_name = "ORDER", default_value_t = ListSort::Number)]
    pub sort: ListSort,

    /// Reverse the sorted row order before applying `--limit`.
    #[arg(long)]
    pub reverse: bool,

    /// Print the issue list as pretty-printed JSON.
    #[arg(long, conflicts_with = "csv")]
    pub json: bool,

    /// Print the filtered issue list as CSV with a header row.
    #[arg(long, conflicts_with = "json")]
    pub csv: bool,
}

/// Row ordering for `night-shift list --sort`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum ListSort {
    /// Ascending issue number (default; matches stored order).
    #[default]
    Number,
    /// Highest stored classification confidence first, tie-breaking by issue number.
    Confidence,
    /// Most verified duplicate suggestions first, tie-breaking by issue number.
    Duplicates,
    /// Review-needed issues first, then suggested, then skipped; ties break by issue number.
    Decision,
}

/// Options for the `stats` subcommand.
#[derive(Debug, clap::Args)]
pub struct StatsArgs {
    /// Directory containing durable checkpoint state (`state.json`).
    #[arg(long, value_name = "DIR", default_value = DEFAULT_STATE_DIR)]
    pub state_dir: PathBuf,

    /// Print aggregate statistics as pretty-printed JSON.
    #[arg(long)]
    pub json: bool,

    /// Exit with code 3 after printing output when any issue needs human review.
    #[arg(long)]
    pub fail_if_needs_review: bool,

    /// Exit with code 3 after printing output when state contains zero issues.
    #[arg(long)]
    pub fail_if_empty: bool,

    /// Exit with code 3 after printing output when any issue has no evidence citations.
    #[arg(long)]
    pub fail_if_missing_evidence: bool,

    /// Exit with code 3 after printing output when any issue has verified duplicate suggestions.
    #[arg(long)]
    pub fail_if_duplicates: bool,

    /// Exit with code 3 after printing output when any issue has stored review reasons.
    #[arg(long)]
    pub fail_if_review_reasons: bool,

    /// Exit with code 3 after printing output when any issue was skipped.
    #[arg(long)]
    pub fail_if_skipped: bool,
}

/// Change kind filter for `night-shift diff --change`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ChangeFilter {
    /// Issues present only in the newer snapshot.
    Added,
    /// Issues present only in the baseline snapshot.
    Removed,
    /// Issues present in both snapshots with changed fields.
    Changed,
}

/// Options for the `diff` subcommand.
#[derive(Debug, clap::Args)]
pub struct DiffArgs {
    /// Baseline state directory containing `state.json`.
    #[arg(long, value_name = "DIR")]
    pub from: PathBuf,

    /// Newer state directory containing `state.json`.
    #[arg(long, value_name = "DIR")]
    pub to: PathBuf,

    /// Only report changes of this kind.
    #[arg(long, value_enum, value_name = "KIND")]
    pub change: Option<ChangeFilter>,

    /// Print the comparison as pretty-printed JSON.
    #[arg(long)]
    pub json: bool,

    /// Exit with code 3 after printing output when issues were added, removed, or changed.
    #[arg(long)]
    pub fail_on_change: bool,
}

/// Options for the `config` subcommand.
#[derive(Debug, clap::Args)]
pub struct ConfigArgs {
    /// Path to a TOML configuration file (auto-loads `night-shift.toml` if present).
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Print the effective configuration as pretty-printed JSON.
    #[arg(long)]
    pub json: bool,
}

/// Options for the `verify-state` subcommand.
#[derive(Debug, clap::Args)]
pub struct VerifyStateArgs {
    /// Directory containing durable checkpoint state (`state.json`).
    #[arg(long, value_name = "DIR", default_value = DEFAULT_STATE_DIR)]
    pub state_dir: PathBuf,

    /// Treat records without stored issue payloads as integrity errors (exit 1).
    #[arg(long)]
    pub strict: bool,

    /// Print the verification report as pretty-printed JSON.
    #[arg(long)]
    pub json: bool,
}

/// Options for the `history` subcommand.
#[derive(Debug, clap::Args)]
pub struct HistoryArgs {
    /// Directory containing durable checkpoint state (`log.jsonl`).
    #[arg(long, value_name = "DIR", default_value = DEFAULT_STATE_DIR)]
    pub state_dir: PathBuf,

    /// Maximum number of most-recent events to print (default 20; must be >= 1).
    #[arg(long, value_name = "N", value_parser = parse_nonzero_usize)]
    pub limit: Option<usize>,

    /// Only include events at or after this RFC3339 timestamp in the recent list.
    #[arg(long, value_name = "RFC3339", value_parser = parse_history_since)]
    pub since: Option<u64>,

    /// Only include events at or before this RFC3339 timestamp in the recent list.
    #[arg(long, value_name = "RFC3339", value_parser = parse_history_since)]
    pub until: Option<u64>,

    /// Only include events whose rendered summary contains this text (case-insensitive).
    #[arg(long, value_name = "TEXT")]
    pub search: Option<String>,

    /// Exclude events whose rendered summary contains this text (case-insensitive).
    #[arg(long, value_name = "TEXT")]
    pub exclude_search: Option<String>,

    /// Only include events tied to this issue number (`issue_processed`/`checkpoint_saved`).
    #[arg(long, value_name = "N", value_parser = parse_issue_number)]
    pub issue: Option<u64>,

    /// Exclude issue-linked events (`issue_processed`/`checkpoint_saved`) for this issue number from the recent list.
    #[arg(long, value_name = "N", value_parser = parse_issue_number)]
    pub exclude_issue: Option<u64>,

    /// Only include watch-cycle events with this cycle number (`>= 1`).
    #[arg(long, value_name = "N", value_parser = parse_nonzero_usize)]
    pub cycle: Option<usize>,

    /// Exclude watch-cycle events for this watch cycle number (`>= 1`) from the recent list.
    #[arg(long, value_name = "N", value_parser = parse_nonzero_usize)]
    pub exclude_cycle: Option<usize>,

    /// Only include these event types in the recent list (comma-separated or repeated).
    #[arg(long, value_enum, value_name = "EVENT", value_delimiter = ',')]
    pub event: Vec<HistoryEventFilter>,

    /// Exclude these event types from the recent list (comma-separated or repeated).
    #[arg(long, value_enum, value_name = "EVENT", value_delimiter = ',')]
    pub exclude_event: Vec<HistoryEventFilter>,

    /// Exit with code 3 after printing output when any of these event types occurs anywhere in the log (comma-separated or repeated).
    #[arg(long, value_enum, value_name = "EVENT", value_delimiter = ',')]
    pub fail_on_event: Vec<HistoryEventFilter>,

    /// Print the summary and events as pretty-printed JSON.
    #[arg(long)]
    pub json: bool,
}

/// Event type filter for `night-shift history --event`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum HistoryEventFilter {
    /// Run started event.
    #[value(name = "run_started")]
    RunStarted,
    /// Run resumed from existing checkpoint state.
    #[value(name = "run_resumed")]
    RunResumed,
    /// One issue finished classification/verification.
    #[value(name = "issue_processed")]
    IssueProcessed,
    /// One checkpoint saved to state.
    #[value(name = "checkpoint_saved")]
    CheckpointSaved,
    /// Run interrupted (for example `--fail-after`).
    #[value(name = "run_interrupted")]
    RunInterrupted,
    /// Run completed.
    #[value(name = "run_completed")]
    RunCompleted,
    /// Watch cycle started.
    #[value(name = "cycle_started")]
    CycleStarted,
    /// Watch cycle completed.
    #[value(name = "cycle_completed")]
    CycleCompleted,
    /// GitHub rate-limit wait observed.
    #[value(name = "rate_limited")]
    RateLimited,
}

impl HistoryEventFilter {
    /// Stable snake_case event name matching `log.jsonl`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RunStarted => "run_started",
            Self::RunResumed => "run_resumed",
            Self::IssueProcessed => "issue_processed",
            Self::CheckpointSaved => "checkpoint_saved",
            Self::RunInterrupted => "run_interrupted",
            Self::RunCompleted => "run_completed",
            Self::CycleStarted => "cycle_started",
            Self::CycleCompleted => "cycle_completed",
            Self::RateLimited => "rate_limited",
        }
    }
}

/// Options for the `doctor` subcommand.
#[derive(Debug, clap::Args)]
pub struct DoctorArgs {
    /// Path to a TOML configuration file (auto-loads `night-shift.toml` if present).
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Directory for durable checkpoint state (`state.json` and `log.jsonl`).
    #[arg(long, value_name = "DIR", default_value = DEFAULT_STATE_DIR)]
    pub state_dir: PathBuf,

    /// Path to an offline JSON fixture file (validates state source compatibility).
    #[arg(long, value_name = "PATH", conflicts_with = "repo")]
    pub fixture: Option<PathBuf>,

    /// GitHub repository in owner/name format (validates state source compatibility).
    #[arg(long, value_name = "OWNER/NAME", conflicts_with = "fixture")]
    pub repo: Option<String>,

    /// Perform a read-only GET `<api_base>/rate_limit` connectivity check.
    #[arg(long)]
    pub online: bool,

    /// Print results as a single JSON object.
    #[arg(long)]
    pub json: bool,

    /// Exit with code 3 after printing output when any check emits a warning.
    #[arg(long)]
    pub fail_on_warn: bool,
}

/// Options for the `explain` subcommand.
#[derive(Debug, clap::Args)]
pub struct ExplainArgs {
    /// Issue number to look up in `state.json`.
    #[arg(value_name = "NUMBER")]
    pub number: u64,

    /// Directory containing durable checkpoint state (`state.json`).
    #[arg(long, value_name = "DIR", default_value = DEFAULT_STATE_DIR)]
    pub state_dir: PathBuf,

    /// Print the stored record and decision as pretty-printed JSON.
    #[arg(long)]
    pub json: bool,
}

/// Options for the `completions` subcommand.
#[derive(Debug, clap::Args)]
pub struct CompletionsArgs {
    /// Target shell (`bash`, `zsh`, `fish`, `powershell`, or `elvish`).
    #[arg(value_enum, value_name = "SHELL")]
    pub shell: clap_complete::Shell,
}

/// Options for the `triage` subcommand.
#[derive(Debug, clap::Args)]
pub struct TriageArgs {
    /// Path to a TOML configuration file (auto-loads `night-shift.toml` if present).
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,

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

    /// Report format(s): markdown, json, csv, html (comma-separated or repeated).
    #[arg(long = "format", value_name = "FORMAT", value_delimiter = ',')]
    pub format: Option<Vec<String>>,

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

    /// Poll repeatedly until `--cycles`, `--duration`, or Ctrl+C.
    #[arg(long)]
    pub watch: bool,

    /// Delay between watch cycles (e.g. `100ms`, `5s`, `15m`, `6h`, or plain seconds).
    #[arg(
        long,
        value_name = "DURATION",
        default_value = DEFAULT_WATCH_INTERVAL,
        value_parser = parse_duration
    )]
    pub interval: Duration,

    /// Optional total duration for `--watch` mode (e.g. `500ms`, `30s`, `15m`, `6h`).
    #[arg(long, value_name = "DURATION", value_parser = parse_duration)]
    pub duration: Option<Duration>,

    /// Optional maximum number of iterations for `--watch` mode (must be >= 1).
    #[arg(long, value_name = "N", value_parser = parse_nonzero_usize)]
    pub cycles: Option<usize>,

    /// Number of classification worker threads (default 1; 0 = auto, max 64).
    #[arg(long, value_name = "N", value_parser = parse_jobs)]
    pub jobs: Option<usize>,
}

/// Parse a positive duration string accepting `ms`, `s`, `m`, `h`, or plain seconds.
///
/// Rejects empty, negative, fractional, unknown-unit, overflowing, and zero values.
pub fn parse_duration(input: &str) -> Result<Duration, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(
            "duration cannot be empty (expected e.g. 100ms, 5s, 15m, 6h, or plain seconds)"
                .to_string(),
        );
    }

    let (digits, unit) = if let Some(prefix) = trimmed.strip_suffix("ms") {
        (prefix, "ms")
    } else if let Some(prefix) = trimmed.strip_suffix('s') {
        (prefix, "s")
    } else if let Some(prefix) = trimmed.strip_suffix('m') {
        (prefix, "m")
    } else if let Some(prefix) = trimmed.strip_suffix('h') {
        (prefix, "h")
    } else {
        (trimmed, "s")
    };

    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "invalid duration '{input}': expected positive integer with optional unit (ms, s, m, h)"
        ));
    }

    let value: u64 = digits
        .parse()
        .map_err(|_| format!("invalid duration '{input}': value is out of range"))?;

    if value == 0 {
        return Err(format!(
            "invalid duration '{input}': duration must be greater than zero"
        ));
    }

    let duration = match unit {
        "ms" => Duration::from_millis(value),
        "s" => Duration::from_secs(value),
        "m" => value
            .checked_mul(60)
            .map(Duration::from_secs)
            .ok_or_else(|| format!("invalid duration '{input}': value overflows"))?,
        "h" => value
            .checked_mul(3600)
            .map(Duration::from_secs)
            .ok_or_else(|| format!("invalid duration '{input}': value overflows"))?,
        _ => unreachable!("unit is restricted above"),
    };

    Ok(duration)
}

/// Parse a strictly positive `usize` value (used for `--cycles`).
pub fn parse_nonzero_usize(input: &str) -> Result<usize, String> {
    let value: usize = input
        .trim()
        .parse()
        .map_err(|_| format!("invalid cycle count '{input}': expected integer >= 1"))?;
    if value == 0 {
        return Err("cycle count must be greater than zero".to_string());
    }
    Ok(value)
}

/// Parse a worker thread count in `0..=64` (used for `--jobs`).
pub fn parse_jobs(input: &str) -> Result<usize, String> {
    let value: usize = input
        .trim()
        .parse()
        .map_err(|_| format!("invalid jobs value '{input}': expected integer in 0..={MAX_JOBS}"))?;
    if value > MAX_JOBS {
        return Err(format!(
            "invalid jobs value '{value}': must be between 0 and {MAX_JOBS}"
        ));
    }
    Ok(value)
}

/// Parse a confidence threshold in `0.0..=1.0` (used for `--min-confidence`).
pub fn parse_confidence(input: &str) -> Result<f64, String> {
    let value: f64 = input
        .trim()
        .parse()
        .map_err(|_| format!("invalid confidence '{input}': expected a number in 0.0..=1.0"))?;
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(format!(
            "invalid confidence '{input}': expected a number in 0.0..=1.0"
        ));
    }
    Ok(value)
}

/// Parse a positive GitHub issue number for `night-shift history --issue`.
pub fn parse_issue_number(input: &str) -> Result<u64, String> {
    let value: u64 = input
        .trim()
        .parse()
        .map_err(|_| format!("invalid issue number '{input}': expected integer >= 1"))?;
    if value == 0 {
        return Err("issue number must be greater than zero".to_string());
    }
    Ok(value)
}

/// Parse an RFC3339 timestamp for `night-shift history --since` into Unix seconds.
pub fn parse_history_since(input: &str) -> Result<u64, String> {
    let trimmed = input.trim();
    let parsed = crate::intake::parse_rfc3339(trimmed)
        .map_err(|err| format!("invalid RFC3339 timestamp '{input}': {err}"))?;
    let secs = parsed.unix_secs();
    u64::try_from(secs).map_err(|_| {
        format!("invalid RFC3339 timestamp '{input}': must be on or after 1970-01-01T00:00:00Z")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_duration_accepts_supported_units_and_plain_seconds() {
        assert_eq!(parse_duration("100ms").unwrap(), Duration::from_millis(100));
        assert_eq!(parse_duration("1ms").unwrap(), Duration::from_millis(1));
        assert_eq!(parse_duration("5s").unwrap(), Duration::from_secs(5));
        assert_eq!(parse_duration("15m").unwrap(), Duration::from_secs(15 * 60));
        assert_eq!(parse_duration("6h").unwrap(), Duration::from_secs(6 * 3600));
        assert_eq!(parse_duration("45").unwrap(), Duration::from_secs(45));
        assert_eq!(parse_duration(" 10s ").unwrap(), Duration::from_secs(10));
    }

    #[test]
    fn parse_duration_rejects_zero_and_invalid_values() {
        for bad in [
            "",
            "   ",
            "0",
            "0ms",
            "0s",
            "0m",
            "0h",
            "ms",
            "s",
            "-5s",
            "+5s",
            "1.5s",
            "5d",
            "5sec",
            "5 s",
            "abc",
            "999999999999999999999h",
            "99999999999999999999ms",
        ] {
            let err = parse_duration(bad).expect_err(&format!("expected '{bad}' to fail"));
            assert!(!err.is_empty());
        }
    }

    #[test]
    fn parse_nonzero_usize_rejects_zero_and_invalid_values() {
        assert_eq!(parse_nonzero_usize("1").unwrap(), 1);
        assert_eq!(parse_nonzero_usize("25").unwrap(), 25);
        for bad in ["0", "-1", "", "abc", "2.5"] {
            assert!(
                parse_nonzero_usize(bad).is_err(),
                "expected '{bad}' to fail"
            );
        }
    }

    #[test]
    fn parse_jobs_accepts_zero_through_64_and_rejects_out_of_range() {
        assert_eq!(parse_jobs("0").unwrap(), 0);
        assert_eq!(parse_jobs("1").unwrap(), 1);
        assert_eq!(parse_jobs("4").unwrap(), 4);
        assert_eq!(parse_jobs("64").unwrap(), 64);
        for bad in ["65", "100", "-1", "", "abc", "1.5"] {
            assert!(parse_jobs(bad).is_err(), "expected '{bad}' to fail");
        }
    }

    #[test]
    fn parse_confidence_accepts_unit_interval_and_rejects_out_of_range() {
        assert_eq!(parse_confidence("0").unwrap(), 0.0);
        assert_eq!(parse_confidence("0.0").unwrap(), 0.0);
        assert_eq!(parse_confidence("0.5").unwrap(), 0.5);
        assert_eq!(parse_confidence("1").unwrap(), 1.0);
        assert_eq!(parse_confidence(" 0.75 ").unwrap(), 0.75);
        for bad in ["-0.1", "1.1", "NaN", "inf", "-inf", "", "abc"] {
            assert!(parse_confidence(bad).is_err(), "expected '{bad}' to fail");
        }
    }

    #[test]
    fn parse_issue_number_accepts_positive_numbers_and_rejects_zero_or_invalid() {
        assert_eq!(parse_issue_number("1").unwrap(), 1);
        assert_eq!(parse_issue_number("103").unwrap(), 103);
        assert_eq!(parse_issue_number(" 42 ").unwrap(), 42);
        for bad in ["0", "-1", "", "abc", "1.5", "18446744073709551616"] {
            assert!(parse_issue_number(bad).is_err(), "expected '{bad}' to fail");
        }
    }

    #[test]
    fn parse_history_since_accepts_rfc3339_and_rejects_invalid() {
        assert_eq!(parse_history_since("1970-01-01T00:00:00Z").unwrap(), 0);
        assert_eq!(
            parse_history_since("2023-11-14T22:13:20Z").unwrap(),
            1_700_000_000
        );
        assert_eq!(
            parse_history_since(" 2023-11-15T00:13:20+02:00 ").unwrap(),
            1_700_000_000
        );
        assert_eq!(
            parse_history_since("2023-11-14T22:13:20.500Z").unwrap(),
            1_700_000_000
        );
        for bad in [
            "",
            "2023-11-14",
            "2023-11-14T22:13:20",
            "1969-12-31T23:59:59Z",
            "not-a-timestamp",
        ] {
            assert!(
                parse_history_since(bad).is_err(),
                "expected '{bad}' to fail"
            );
        }
    }

    #[test]
    fn cli_parses_report_check_options_and_requires_check_for_json() {
        let cli = Cli::try_parse_from([
            "night-shift",
            "report",
            "--state-dir",
            "/tmp/state",
            "--out",
            "/tmp/out",
            "--format",
            "markdown,csv",
            "--format",
            "html",
            "--check",
            "--json",
        ])
        .expect("valid report args");
        let Some(Command::Report(args)) = cli.command else {
            panic!("expected report command");
        };
        assert_eq!(args.state_dir, PathBuf::from("/tmp/state"));
        assert_eq!(args.out, PathBuf::from("/tmp/out"));
        assert_eq!(
            args.format,
            Some(vec![
                "markdown".to_string(),
                "csv".to_string(),
                "html".to_string()
            ])
        );
        assert!(args.check);
        assert!(args.json);

        let default = Cli::try_parse_from(["night-shift", "report"]).expect("default report args");
        let Some(Command::Report(default_args)) = default.command else {
            panic!("expected report command");
        };
        assert_eq!(default_args.state_dir, PathBuf::from(DEFAULT_STATE_DIR));
        assert_eq!(default_args.out, PathBuf::from(DEFAULT_OUT_DIR));
        assert!(!default_args.check);
        assert!(!default_args.json);

        let err = Cli::try_parse_from(["night-shift", "report", "--json"])
            .expect_err("--json requires --check");
        assert!(err.to_string().contains("--check"), "{err}");
    }

    #[test]
    fn cli_parses_list_filters_sort_search_and_rejects_conflicts() {
        let cli = Cli::try_parse_from([
            "night-shift",
            "list",
            "--state-dir",
            "/tmp/state",
            "--decision",
            "needs_review",
            "--category",
            "bug",
            "--search",
            "Crash",
            "--label",
            "bug",
            "--limit",
            "5",
            "--min-confidence",
            "0.75",
            "--max-confidence",
            "0.85",
            "--with-evidence",
            "--with-reasons",
            "--min-reasons",
            "1",
            "--max-reasons",
            "2",
            "--with-duplicates",
            "--min-duplicates",
            "2",
            "--max-duplicates",
            "3",
            "--sort",
            "confidence",
            "--reverse",
            "--csv",
        ])
        .expect("valid list args");
        let Some(Command::List(args)) = cli.command else {
            panic!("expected list command");
        };
        assert_eq!(args.state_dir, PathBuf::from("/tmp/state"));
        assert_eq!(args.decision, Some(DecisionFilter::NeedsReview));
        assert_eq!(args.category, Some(CategoryFilter::Bug));
        assert_eq!(args.search.as_deref(), Some("Crash"));
        assert_eq!(args.label.as_deref(), Some("bug"));
        assert_eq!(args.limit, Some(5));
        assert_eq!(args.min_confidence, Some(0.75));
        assert_eq!(args.max_confidence, Some(0.85));
        assert!(args.with_evidence);
        assert!(!args.without_evidence);
        assert!(args.with_reasons);
        assert!(!args.without_reasons);
        assert_eq!(args.min_reasons, Some(1));
        assert_eq!(args.max_reasons, Some(2));
        assert!(args.with_duplicates);
        assert_eq!(args.min_duplicates, Some(2));
        assert_eq!(args.max_duplicates, Some(3));
        assert_eq!(args.sort, ListSort::Confidence);
        assert!(args.reverse);

        let by_decision = Cli::try_parse_from(["night-shift", "list", "--sort", "decision"])
            .expect("valid decision sort");
        let Some(Command::List(by_decision_args)) = by_decision.command else {
            panic!("expected list command");
        };
        assert_eq!(by_decision_args.sort, ListSort::Decision);
        assert!(args.csv);
        assert!(!args.json);

        let without = Cli::try_parse_from(["night-shift", "list", "--without-evidence"])
            .expect("valid evidence absence filter");
        let Some(Command::List(without_args)) = without.command else {
            panic!("expected list command");
        };
        assert!(!without_args.with_evidence);
        assert!(without_args.without_evidence);

        let without_reasons = Cli::try_parse_from(["night-shift", "list", "--without-reasons"])
            .expect("valid reason absence filter");
        let Some(Command::List(without_reasons_args)) = without_reasons.command else {
            panic!("expected list command");
        };
        assert!(!without_reasons_args.with_reasons);
        assert!(without_reasons_args.without_reasons);

        let without_duplicates =
            Cli::try_parse_from(["night-shift", "list", "--without-duplicates"])
                .expect("valid duplicate absence filter");
        let Some(Command::List(without_duplicates_args)) = without_duplicates.command else {
            panic!("expected list command");
        };
        assert!(!without_duplicates_args.with_duplicates);
        assert!(without_duplicates_args.without_duplicates);

        let default = Cli::try_parse_from(["night-shift", "list"]).expect("default list args");
        let Some(Command::List(default_args)) = default.command else {
            panic!("expected list command");
        };
        assert_eq!(default_args.sort, ListSort::Number);
        assert!(!default_args.reverse);
        assert_eq!(default_args.search, None);
        assert_eq!(default_args.label, None);
        assert_eq!(default_args.limit, None);
        assert_eq!(default_args.min_confidence, None);
        assert_eq!(default_args.max_confidence, None);
        assert_eq!(default_args.min_duplicates, None);
        assert_eq!(default_args.max_duplicates, None);
        assert_eq!(default_args.min_reasons, None);
        assert_eq!(default_args.max_reasons, None);
        assert!(!default_args.with_evidence);
        assert!(!default_args.without_evidence);
        assert!(!default_args.with_reasons);
        assert!(!default_args.without_reasons);
        assert!(!default_args.with_duplicates);
        assert!(!default_args.without_duplicates);
        assert!(!default_args.json);
        assert!(!default_args.csv);

        let conflict = Cli::try_parse_from(["night-shift", "list", "--json", "--csv"])
            .expect_err("--json and --csv conflict");
        assert!(
            conflict.to_string().contains("--json") || conflict.to_string().contains("--csv"),
            "{conflict}"
        );

        let evidence_conflict = Cli::try_parse_from([
            "night-shift",
            "list",
            "--with-evidence",
            "--without-evidence",
        ])
        .expect_err("--with-evidence and --without-evidence conflict");
        assert!(
            evidence_conflict.to_string().contains("--with-evidence")
                || evidence_conflict.to_string().contains("--without-evidence"),
            "{evidence_conflict}"
        );

        let reasons_conflict =
            Cli::try_parse_from(["night-shift", "list", "--with-reasons", "--without-reasons"])
                .expect_err("--with-reasons and --without-reasons conflict");
        assert!(
            reasons_conflict.to_string().contains("--with-reasons")
                || reasons_conflict.to_string().contains("--without-reasons"),
            "{reasons_conflict}"
        );

        let reasons_threshold_conflict = Cli::try_parse_from([
            "night-shift",
            "list",
            "--without-reasons",
            "--min-reasons",
            "1",
        ])
        .expect_err("--without-reasons and --min-reasons conflict");
        assert!(
            reasons_threshold_conflict
                .to_string()
                .contains("--without-reasons")
                || reasons_threshold_conflict
                    .to_string()
                    .contains("--min-reasons"),
            "{reasons_threshold_conflict}"
        );

        let duplicate_conflict = Cli::try_parse_from([
            "night-shift",
            "list",
            "--with-duplicates",
            "--without-duplicates",
        ])
        .expect_err("--with-duplicates and --without-duplicates conflict");
        assert!(
            duplicate_conflict.to_string().contains("--with-duplicates")
                || duplicate_conflict
                    .to_string()
                    .contains("--without-duplicates"),
            "{duplicate_conflict}"
        );

        let duplicate_threshold_conflict = Cli::try_parse_from([
            "night-shift",
            "list",
            "--without-duplicates",
            "--min-duplicates",
            "1",
        ])
        .expect_err("--without-duplicates and --min-duplicates conflict");
        assert!(
            duplicate_threshold_conflict
                .to_string()
                .contains("--without-duplicates")
                || duplicate_threshold_conflict
                    .to_string()
                    .contains("--min-duplicates"),
            "{duplicate_threshold_conflict}"
        );

        for bad in [
            ["night-shift", "list", "--limit", "0"],
            ["night-shift", "list", "--min-duplicates", "0"],
            ["night-shift", "list", "--max-duplicates", "0"],
            ["night-shift", "list", "--min-reasons", "0"],
            ["night-shift", "list", "--max-reasons", "0"],
            ["night-shift", "list", "--min-confidence", "1.5"],
            ["night-shift", "list", "--max-confidence", "-0.1"],
            ["night-shift", "list", "--sort", "oldest"],
            ["night-shift", "list", "--category", "security"],
        ] {
            assert!(
                Cli::try_parse_from(bad).is_err(),
                "expected {bad:?} to fail"
            );
        }
    }

    #[test]
    fn cli_parses_history_event_filters_and_gates() {
        let cli = Cli::try_parse_from([
            "night-shift",
            "history",
            "--state-dir",
            "/tmp/state",
            "--limit",
            "7",
            "--since",
            "2023-11-14T22:13:20Z",
            "--until",
            "2023-11-14T22:30:00Z",
            "--search",
            "rate",
            "--exclude-search",
            "slow",
            "--issue",
            "103",
            "--exclude-issue",
            "106",
            "--cycle",
            "2",
            "--exclude-cycle",
            "3",
            "--event",
            "run_started,run_completed",
            "--event",
            "rate_limited",
            "--exclude-event",
            "checkpoint_saved,issue_processed",
            "--fail-on-event",
            "run_interrupted",
            "--fail-on-event",
            "rate_limited",
            "--json",
        ])
        .expect("valid history args");
        let Some(Command::History(args)) = cli.command else {
            panic!("expected history command");
        };
        assert_eq!(args.state_dir, PathBuf::from("/tmp/state"));
        assert_eq!(args.limit, Some(7));
        assert_eq!(args.since, Some(1_700_000_000));
        assert_eq!(args.until, Some(1_700_001_000));
        assert_eq!(args.search.as_deref(), Some("rate"));
        assert_eq!(args.exclude_search.as_deref(), Some("slow"));
        assert_eq!(args.issue, Some(103));
        assert_eq!(args.exclude_issue, Some(106));
        assert_eq!(args.cycle, Some(2));
        assert_eq!(args.exclude_cycle, Some(3));
        assert_eq!(
            args.event,
            vec![
                HistoryEventFilter::RunStarted,
                HistoryEventFilter::RunCompleted,
                HistoryEventFilter::RateLimited
            ]
        );
        assert_eq!(
            args.exclude_event,
            vec![
                HistoryEventFilter::CheckpointSaved,
                HistoryEventFilter::IssueProcessed
            ]
        );
        assert_eq!(
            args.fail_on_event,
            vec![
                HistoryEventFilter::RunInterrupted,
                HistoryEventFilter::RateLimited
            ]
        );
        assert!(args.json);

        let default =
            Cli::try_parse_from(["night-shift", "history"]).expect("default history args");
        let Some(Command::History(default_args)) = default.command else {
            panic!("expected history command");
        };
        assert_eq!(default_args.limit, None);
        assert_eq!(default_args.since, None);
        assert_eq!(default_args.until, None);
        assert_eq!(default_args.search, None);
        assert_eq!(default_args.exclude_search, None);
        assert_eq!(default_args.issue, None);
        assert_eq!(default_args.exclude_issue, None);
        assert_eq!(default_args.cycle, None);
        assert_eq!(default_args.exclude_cycle, None);
        assert!(default_args.event.is_empty());
        assert!(default_args.exclude_event.is_empty());
        assert!(default_args.fail_on_event.is_empty());

        for flag in ["--event", "--exclude-event", "--fail-on-event"] {
            assert!(
                Cli::try_parse_from(["night-shift", "history", flag, "not_an_event"]).is_err(),
                "expected invalid {flag} value to fail"
            );
        }
        assert!(Cli::try_parse_from(["night-shift", "history", "--limit", "0"]).is_err());
        for bad in ["0", "-1", "abc"] {
            assert!(
                Cli::try_parse_from(["night-shift", "history", "--issue", bad]).is_err(),
                "expected invalid --issue value '{bad}' to fail"
            );
            assert!(
                Cli::try_parse_from(["night-shift", "history", "--exclude-issue", bad]).is_err(),
                "expected invalid --exclude-issue value '{bad}' to fail"
            );
            assert!(
                Cli::try_parse_from(["night-shift", "history", "--cycle", bad]).is_err(),
                "expected invalid --cycle value '{bad}' to fail"
            );
            assert!(
                Cli::try_parse_from(["night-shift", "history", "--exclude-cycle", bad]).is_err(),
                "expected invalid --exclude-cycle value '{bad}' to fail"
            );
        }
        for bad in ["1969-12-31T23:59:59Z", "yesterday"] {
            for flag in ["--since", "--until"] {
                assert!(
                    Cli::try_parse_from(["night-shift", "history", flag, bad]).is_err(),
                    "expected invalid {flag} value '{bad}' to fail"
                );
            }
        }
    }

    #[test]
    fn cli_parses_remaining_operator_subcommands_and_flag_defaults() {
        let stats = Cli::try_parse_from([
            "night-shift",
            "stats",
            "--state-dir",
            "/tmp/state",
            "--json",
            "--fail-if-needs-review",
            "--fail-if-empty",
            "--fail-if-missing-evidence",
            "--fail-if-duplicates",
            "--fail-if-review-reasons",
            "--fail-if-skipped",
        ])
        .expect("valid stats args");
        let Some(Command::Stats(args)) = stats.command else {
            panic!("expected stats command");
        };
        assert_eq!(args.state_dir, PathBuf::from("/tmp/state"));
        assert!(args.json);
        assert!(args.fail_if_needs_review);
        assert!(args.fail_if_empty);
        assert!(args.fail_if_missing_evidence);
        assert!(args.fail_if_duplicates);
        assert!(args.fail_if_review_reasons);
        assert!(args.fail_if_skipped);

        let default_stats =
            Cli::try_parse_from(["night-shift", "stats"]).expect("default stats args");
        let Some(Command::Stats(default_stats_args)) = default_stats.command else {
            panic!("expected stats command");
        };
        assert!(!default_stats_args.fail_if_needs_review);
        assert!(!default_stats_args.fail_if_empty);
        assert!(!default_stats_args.fail_if_missing_evidence);
        assert!(!default_stats_args.fail_if_duplicates);
        assert!(!default_stats_args.fail_if_review_reasons);
        assert!(!default_stats_args.fail_if_skipped);

        let diff = Cli::try_parse_from([
            "night-shift",
            "diff",
            "--from",
            "/tmp/from",
            "--to",
            "/tmp/to",
            "--change",
            "added",
            "--json",
            "--fail-on-change",
        ])
        .expect("valid diff args");
        let Some(Command::Diff(args)) = diff.command else {
            panic!("expected diff command");
        };
        assert_eq!(args.from, PathBuf::from("/tmp/from"));
        assert_eq!(args.to, PathBuf::from("/tmp/to"));
        assert_eq!(args.change, Some(ChangeFilter::Added));
        assert!(args.json);
        assert!(args.fail_on_change);

        let verify = Cli::try_parse_from([
            "night-shift",
            "verify-state",
            "--state-dir",
            "/tmp/state",
            "--strict",
            "--json",
        ])
        .expect("valid verify-state args");
        let Some(Command::VerifyState(args)) = verify.command else {
            panic!("expected verify-state command");
        };
        assert_eq!(args.state_dir, PathBuf::from("/tmp/state"));
        assert!(args.strict);
        assert!(args.json);

        let doctor = Cli::try_parse_from([
            "night-shift",
            "doctor",
            "--config",
            "/tmp/night-shift.toml",
            "--state-dir",
            "/tmp/state",
            "--fixture",
            "/tmp/issues.json",
            "--online",
            "--fail-on-warn",
            "--json",
        ])
        .expect("valid doctor args");
        let Some(Command::Doctor(args)) = doctor.command else {
            panic!("expected doctor command");
        };
        assert_eq!(args.config, Some(PathBuf::from("/tmp/night-shift.toml")));
        assert_eq!(args.state_dir, PathBuf::from("/tmp/state"));
        assert_eq!(args.fixture, Some(PathBuf::from("/tmp/issues.json")));
        assert_eq!(args.repo, None);
        assert!(args.online);
        assert!(args.fail_on_warn);
        assert!(args.json);

        let default_doctor =
            Cli::try_parse_from(["night-shift", "doctor"]).expect("default doctor args");
        let Some(Command::Doctor(default_args)) = default_doctor.command else {
            panic!("expected doctor command");
        };
        assert!(!default_args.fail_on_warn);
        assert!(!default_args.online);
        assert!(!default_args.json);

        let conflict = Cli::try_parse_from([
            "night-shift",
            "doctor",
            "--fixture",
            "/tmp/issues.json",
            "--repo",
            "owner/name",
        ])
        .expect_err("--fixture and --repo conflict");
        assert!(
            conflict.to_string().contains("--fixture") || conflict.to_string().contains("--repo"),
            "{conflict}"
        );

        let config = Cli::try_parse_from([
            "night-shift",
            "config",
            "--config",
            "/tmp/night-shift.toml",
            "--json",
        ])
        .expect("valid config args");
        let Some(Command::Config(args)) = config.command else {
            panic!("expected config command");
        };
        assert_eq!(args.config, Some(PathBuf::from("/tmp/night-shift.toml")));
        assert!(args.json);

        let init = Cli::try_parse_from([
            "night-shift",
            "init",
            "--output",
            "/tmp/night-shift.toml",
            "--force",
        ])
        .expect("valid init args");
        let Some(Command::Init(args)) = init.command else {
            panic!("expected init command");
        };
        assert_eq!(args.output, PathBuf::from("/tmp/night-shift.toml"));
        assert!(args.force);

        let explain = Cli::try_parse_from([
            "night-shift",
            "explain",
            "105",
            "--state-dir",
            "/tmp/state",
            "--json",
        ])
        .expect("valid explain args");
        let Some(Command::Explain(args)) = explain.command else {
            panic!("expected explain command");
        };
        assert_eq!(args.number, 105);
        assert_eq!(args.state_dir, PathBuf::from("/tmp/state"));
        assert!(args.json);
    }
}
