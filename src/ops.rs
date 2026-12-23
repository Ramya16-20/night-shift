//! Operator commands: `init`, `report`, `list`, `stats`, `diff`, `config`, `verify-state`, `history`, `doctor`, `explain`, and `completions`.

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use clap::CommandFactory;
use serde::{Deserialize, Serialize};

use crate::cli::{
    CategoryFilter, ChangeFilter, Cli, CompletionsArgs, ConfigArgs, DecisionFilter, DiffArgs,
    DoctorArgs, ExplainArgs, HistoryArgs, InitArgs, ListArgs, ListSort, ReportArgs, StatsArgs,
    VerifyStateArgs,
};
use crate::config::Config;
use crate::error::{ReportError, StateError};
use crate::intake::github::{fetch_rate_limit, parse_repo, HttpTransport, UreqTransport};
use crate::model::{Category, Classification, DuplicateSuggestion, Evidence, Issue};
use crate::report::{
    parse_report_formats, render_csv, render_html, render_json, render_markdown, sanitize_csv_cell,
    write_reports_with_formats, MorningReport, ReportFormat, WrittenReports,
};
use crate::state::{
    compute_basis_hash, compute_content_hash, display_source_label, fixture_source_fingerprint,
    github_source_fingerprint_with_base, IssueRecord, LogEvent, StateSnapshot, StateStore,
    VerifiedOutcome, LOG_FILE, STATE_SCHEMA_VERSION,
};
use crate::verify::{Status, VerifiedIssue};
use crate::BIN_NAME;

static PROBE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Number of hex characters displayed for short content and basis hashes in `explain`.
const SHORT_HASH_LEN: usize = 12;

/// Exit code used when an explicit policy gate detects issues (`--fail-if-needs-review`, `--fail-on-change`).
pub const GATE_EXIT_CODE: u8 = 3;

/// Starter configuration template copied from `night-shift.example.toml` at build time.
pub const CONFIG_TEMPLATE: &str = include_str!("../night-shift.example.toml");

/// Execute `night-shift init` to write a validated starter configuration file.
pub fn run_init(args: &InitArgs) -> Result<String, String> {
    let path = &args.output;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| {
                format!("failed to create directory '{}': {err}", parent.display())
            })?;
        }
    }

    let mut options = OpenOptions::new();
    options.write(true);
    if args.force {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }

    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            return Err(format!(
                "configuration file '{}' already exists; pass --force to overwrite",
                path.display()
            ));
        }
        Err(err) => {
            return Err(format!(
                "failed to create configuration file '{}': {err}",
                path.display()
            ));
        }
    };

    file.write_all(CONFIG_TEMPLATE.as_bytes()).map_err(|err| {
        format!(
            "failed to write configuration file '{}': {err}",
            path.display()
        )
    })?;
    file.sync_all().map_err(|err| {
        format!(
            "failed to flush configuration file '{}': {err}",
            path.display()
        )
    })?;

    Ok(format!(
        "wrote configuration template to '{}'",
        path.display()
    ))
}

/// Status level for an individual [`DoctorCheck`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    /// Check passed with no issues.
    Ok,
    /// Non-fatal condition worth noting (still exits `0`).
    Warn,
    /// Fatal condition that causes `doctor` to exit `1`.
    Fail,
}

impl CheckStatus {
    /// Stable lowercase status name (`"ok"`, `"warn"`, `"fail"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

impl fmt::Display for CheckStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Result of a single health check performed by `night-shift doctor`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorCheck {
    /// Stable machine-readable check identifier.
    pub name: String,
    /// Check outcome (`ok`, `warn`, or `fail`).
    pub status: CheckStatus,
    /// Human-readable explanation of the outcome.
    pub detail: String,
}

impl DoctorCheck {
    /// Construct a new [`DoctorCheck`].
    pub fn new(name: impl Into<String>, status: CheckStatus, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status,
            detail: detail.into(),
        }
    }
}

/// Aggregated report produced by `night-shift doctor`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorReport {
    /// `true` when no check has status [`CheckStatus::Fail`].
    pub ok: bool,
    /// Ordered list of performed checks.
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    /// Build a [`DoctorReport`] from checks, setting `ok` based on the absence of failures.
    pub fn from_checks(checks: Vec<DoctorCheck>) -> Self {
        let ok = !checks.iter().any(|check| check.status == CheckStatus::Fail);
        Self { ok, checks }
    }

    /// `true` when any check emitted a non-fatal warning.
    pub fn has_warnings(&self) -> bool {
        self.checks
            .iter()
            .any(|check| check.status == CheckStatus::Warn)
    }

    /// Render deterministic human-readable status lines (`[ok]`, `[warn]`, `[fail]`).
    pub fn render_text(&self) -> String {
        let mut out = String::new();
        for check in &self.checks {
            let _ = writeln!(
                out,
                "[{}] {}: {}",
                check.status,
                sanitize_inline_title(&check.name),
                sanitize_inline_title(&check.detail)
            );
        }
        out
    }

    /// Render deterministic pretty-printed JSON with a trailing newline.
    pub fn render_json(&self) -> Result<String, serde_json::Error> {
        let mut json = serde_json::to_string_pretty(self)?;
        json.push('\n');
        Ok(json)
    }
}

/// Result of offline report regeneration from saved checkpoint state.
#[derive(Debug, Clone)]
pub struct ReportRun {
    /// Path to the `state.json` snapshot that was read.
    pub state_path: std::path::PathBuf,
    /// Reconstructed deterministic morning report.
    pub report: MorningReport,
    /// Paths of report files written to the output directory.
    pub written: WrittenReports,
    /// Present when `--check` was requested instead of writing files.
    pub check: Option<ReportCheck>,
}

/// Status of one expected report file during `night-shift report --check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReportFileCheck {
    /// Stable format name (`markdown`, `json`, `csv`, `html`).
    pub format: &'static str,
    /// Expected output path under `--out`.
    pub path: std::path::PathBuf,
    /// `match`, `missing`, or `drift`.
    pub status: &'static str,
}

/// Result of comparing regenerated reports against existing files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReportCheck {
    /// Output directory inspected under `--out`.
    pub out_dir: std::path::PathBuf,
    /// Reconstructed source label for the report being checked.
    pub source: String,
    /// Per-format check results in deterministic selected order.
    pub files: Vec<ReportFileCheck>,
    /// Whether every expected file exists and matches byte-for-byte.
    pub all_match: bool,
}

/// Execute `night-shift report` to regenerate morning reports from saved state.
///
/// This command is strictly offline: it reads `<state_dir>/state.json`, never
/// modifies state or logs, and writes only the selected report files to `--out`.
pub fn run_report(args: &ReportArgs) -> Result<ReportRun, String> {
    let app_config = Config::load(args.config.as_deref()).map_err(|err| err.to_string())?;
    let formats = if let Some(cli_formats) = &args.format {
        parse_report_formats(cli_formats)
            .map_err(|message| ReportError::InvalidFormat { message }.to_string())?
    } else {
        app_config
            .report
            .resolved_formats()
            .map_err(|message| ReportError::InvalidFormat { message }.to_string())?
    };

    let store = StateStore::new(&args.state_dir);
    let state_path = store.state_path();
    let snapshot = store
        .load_raw_if_exists()
        .map_err(|err| err.to_string())?
        .ok_or_else(|| {
            format!(
                "no state found at {}; run triage first",
                state_path.display()
            )
        })?;

    if snapshot.schema_version != STATE_SCHEMA_VERSION {
        return Err(StateError::IncompatibleSchemaVersion {
            path: state_path,
            found: snapshot.schema_version,
            expected: STATE_SCHEMA_VERSION,
        }
        .to_string());
    }
    let state_path = store.state_path();

    let mut verified: Vec<VerifiedIssue> = Vec::with_capacity(snapshot.issues.len());
    let mut missing_payload = Vec::new();
    for (&number, record) in &snapshot.issues {
        match record.issue.as_ref() {
            Some(issue) => verified.push(
                record
                    .verified
                    .into_verified_issue(issue, &record.classification),
            ),
            None => missing_payload.push(number),
        }
    }
    if !missing_payload.is_empty() {
        let numbers = missing_payload
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "state snapshot '{}' is missing stored issue payload(s) for: {numbers}; re-run triage to refresh state.json",
            state_path.display()
        ));
    }

    let report = MorningReport::from_verified(display_source_label(&snapshot.source), &verified);
    if args.check {
        return check_reports(&args.out, &report, &formats).map(|check| ReportRun {
            state_path,
            report,
            written: WrittenReports {
                markdown_path: std::path::PathBuf::new(),
                json_path: std::path::PathBuf::new(),
                csv_path: None,
                html_path: None,
            },
            check: Some(check),
        });
    }
    let written =
        write_reports_with_formats(&args.out, &report, &formats).map_err(|err| err.to_string())?;
    Ok(ReportRun {
        state_path,
        report,
        written,
        check: None,
    })
}

fn render_report_format(report: &MorningReport, format: ReportFormat) -> Result<String, String> {
    match format {
        ReportFormat::Markdown => Ok(render_markdown(report)),
        ReportFormat::Json => render_json(report).map_err(|err| err.to_string()),
        ReportFormat::Csv => render_csv(report).map_err(|err| err.to_string()),
        ReportFormat::Html => Ok(render_html(report)),
    }
}

fn check_reports(
    out_dir: &Path,
    report: &MorningReport,
    formats: &[ReportFormat],
) -> Result<ReportCheck, String> {
    let mut unique = Vec::with_capacity(formats.len());
    for &format in formats {
        if !unique.contains(&format) {
            unique.push(format);
        }
    }
    let mut files = Vec::with_capacity(unique.len());
    let mut all_match = true;
    for format in unique {
        let expected = render_report_format(report, format)?;
        let path = out_dir.join(format.file_name());
        let status = match fs::read(&path) {
            Ok(bytes) if bytes == expected.as_bytes() => "match",
            Ok(_) => {
                all_match = false;
                "drift"
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                all_match = false;
                "missing"
            }
            Err(err) => {
                return Err(format!(
                    "failed to read existing report '{}': {err}",
                    path.display()
                ));
            }
        };
        files.push(ReportFileCheck {
            format: format.as_str(),
            path,
            status,
        });
    }
    Ok(ReportCheck {
        out_dir: out_dir.to_path_buf(),
        source: report.source.clone(),
        files,
        all_match,
    })
}

/// One stored issue row emitted by `night-shift list`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ListEntry {
    /// Issue number.
    pub number: u64,
    /// Human-friendly decision string (`suggested`, `needs_review`, or `skipped`).
    pub decision: &'static str,
    /// Stable classification category name.
    pub category: &'static str,
    /// Stored classification confidence.
    pub confidence: f64,
    /// Number of verified duplicate suggestions kept for this issue.
    pub duplicate_count: usize,
    /// Stored issue title, when the state snapshot includes the issue payload.
    pub title: Option<String>,
}

/// Aggregated output payload for `night-shift list` (text and `--json`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ListOutput {
    /// Human-readable source label reconstructed from the stored fingerprint.
    pub source: String,
    /// Total number of issue records in `state.json`.
    pub total_issues: usize,
    /// Number of records included in `issues` after optional decision filtering.
    pub shown: usize,
    /// Count of stored suggested issues across the full snapshot.
    pub suggested: usize,
    /// Count of stored needs-review issues across the full snapshot.
    pub needs_review: usize,
    /// Count of stored skipped issues across the full snapshot.
    pub skipped: usize,
    /// Matching records sorted by ascending issue number.
    pub issues: Vec<ListEntry>,
}

/// Execute `night-shift list` to display stored triage decisions.
pub fn run_list(args: &ListArgs) -> Result<String, String> {
    let store = StateStore::new(&args.state_dir);
    let state_path = store.state_path();
    let snapshot = store
        .load_raw_if_exists()
        .map_err(|err| err.to_string())?
        .ok_or_else(|| {
            format!(
                "no state found at {}; run triage first",
                state_path.display()
            )
        })?;

    if snapshot.schema_version != STATE_SCHEMA_VERSION {
        return Err(StateError::IncompatibleSchemaVersion {
            path: state_path,
            found: snapshot.schema_version,
            expected: STATE_SCHEMA_VERSION,
        }
        .to_string());
    }

    let mut output = ListOutput {
        source: display_source_label(&snapshot.source),
        total_issues: snapshot.issues.len(),
        shown: 0,
        suggested: 0,
        needs_review: 0,
        skipped: 0,
        issues: Vec::new(),
    };

    for record in snapshot.issues.values() {
        match record.verified.status {
            Status::Suggested => output.suggested += 1,
            Status::NeedsHumanReview => output.needs_review += 1,
            Status::SkippedClosed => output.skipped += 1,
        }
    }

    let mut entries: Vec<ListEntry> = Vec::new();
    let search_query = args.search.as_ref().map(|query| query.to_lowercase());
    let label_filter = args.label.as_ref().map(|label| label.to_lowercase());

    for (&number, record) in &snapshot.issues {
        let matches_filter = match args.decision {
            None => true,
            Some(DecisionFilter::Suggested) => record.verified.status == Status::Suggested,
            Some(DecisionFilter::NeedsReview) => record.verified.status == Status::NeedsHumanReview,
            Some(DecisionFilter::Skipped) => record.verified.status == Status::SkippedClosed,
        };
        if !matches_filter {
            continue;
        }

        let matches_category = match args.category {
            None => true,
            Some(CategoryFilter::Bug) => record.classification.category == Category::Bug,
            Some(CategoryFilter::Enhancement) => {
                record.classification.category == Category::Enhancement
            }
            Some(CategoryFilter::Documentation) => {
                record.classification.category == Category::Documentation
            }
            Some(CategoryFilter::Performance) => {
                record.classification.category == Category::Performance
            }
            Some(CategoryFilter::Unknown) => record.classification.category == Category::Unknown,
        };
        if !matches_category {
            continue;
        }

        if let Some(query) = &search_query {
            let matches_search = record
                .issue
                .as_ref()
                .is_some_and(|issue| issue.title.to_lowercase().contains(query));
            if !matches_search {
                continue;
            }
        }

        if let Some(label) = &label_filter {
            let matches_label = record.issue.as_ref().is_some_and(|issue| {
                issue
                    .labels
                    .iter()
                    .any(|stored| stored.to_lowercase() == *label)
            });
            if !matches_label {
                continue;
            }
        }

        if let Some(min_confidence) = args.min_confidence {
            if record.classification.confidence < min_confidence {
                continue;
            }
        }
        if let Some(max_confidence) = args.max_confidence {
            if record.classification.confidence > max_confidence {
                continue;
            }
        }
        let min_duplicates = args
            .min_duplicates
            .unwrap_or(usize::from(args.with_duplicates));
        if record.verified.duplicates.len() < min_duplicates {
            continue;
        }
        if let Some(max_duplicates) = args.max_duplicates {
            if record.verified.duplicates.len() > max_duplicates {
                continue;
            }
        }
        if args.without_duplicates && !record.verified.duplicates.is_empty() {
            continue;
        }
        if args.with_evidence && record.classification.evidence.is_empty() {
            continue;
        }
        if args.without_evidence && !record.classification.evidence.is_empty() {
            continue;
        }
        if args.with_reasons && record.verified.reasons.is_empty() {
            continue;
        }
        if args.without_reasons && !record.verified.reasons.is_empty() {
            continue;
        }
        if let Some(min_reasons) = args.min_reasons {
            if record.verified.reasons.len() < min_reasons {
                continue;
            }
        }
        if let Some(max_reasons) = args.max_reasons {
            if record.verified.reasons.len() > max_reasons {
                continue;
            }
        }

        entries.push(ListEntry {
            number,
            decision: decision_label(record.verified.status),
            category: record.classification.category.as_str(),
            confidence: record.classification.confidence,
            duplicate_count: record.verified.duplicates.len(),
            title: record.issue.as_ref().map(|issue| issue.title.clone()),
        });
    }

    match args.sort {
        ListSort::Number => {}
        ListSort::Confidence => entries.sort_by(|a, b| {
            b.confidence
                .total_cmp(&a.confidence)
                .then_with(|| a.number.cmp(&b.number))
        }),
        ListSort::Duplicates => entries.sort_by(|a, b| {
            b.duplicate_count
                .cmp(&a.duplicate_count)
                .then_with(|| a.number.cmp(&b.number))
        }),
        ListSort::Decision => entries.sort_by(|a, b| {
            decision_sort_rank(a.decision)
                .cmp(&decision_sort_rank(b.decision))
                .then_with(|| a.number.cmp(&b.number))
        }),
    }

    if args.reverse {
        entries.reverse();
    }

    if let Some(limit) = args.limit {
        entries.truncate(limit);
    }
    output.shown = entries.len();
    output.issues = entries;

    if args.json {
        let mut json = serde_json::to_string_pretty(&output)
            .map_err(|err| format!("failed to serialize issue list JSON: {err}"))?;
        json.push('\n');
        Ok(json)
    } else if args.csv {
        render_list_csv(&output)
    } else {
        Ok(render_list_text(&output))
    }
}

/// CSV header emitted by `night-shift list --csv`.
pub const LIST_CSV_HEADERS: [&str; 6] = [
    "number",
    "decision",
    "category",
    "confidence",
    "duplicate_count",
    "title",
];

fn render_list_csv(output: &ListOutput) -> Result<String, String> {
    let mut writer = csv::WriterBuilder::new()
        .terminator(csv::Terminator::Any(b'\n'))
        .from_writer(Vec::new());
    writer
        .write_record(LIST_CSV_HEADERS)
        .map_err(|err| format!("failed to serialize issue list CSV: {err}"))?;
    for entry in &output.issues {
        let confidence = format!("{:.2}", entry.confidence);
        let title = entry.title.as_deref().unwrap_or("");
        writer
            .write_record([
                entry.number.to_string(),
                entry.decision.to_string(),
                entry.category.to_string(),
                sanitize_csv_cell(&confidence),
                entry.duplicate_count.to_string(),
                sanitize_csv_cell(title),
            ])
            .map_err(|err| format!("failed to serialize issue list CSV: {err}"))?;
    }
    let bytes = writer
        .into_inner()
        .map_err(|err| format!("failed to serialize issue list CSV: {err}"))?;
    String::from_utf8(bytes).map_err(|err| format!("issue list CSV was not valid UTF-8: {err}"))
}

fn render_list_text(output: &ListOutput) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "source: {}", output.source);
    let _ = writeln!(
        out,
        "issues: {} (shown {}; suggested={} needs_review={} skipped={})",
        output.total_issues, output.shown, output.suggested, output.needs_review, output.skipped
    );
    for entry in &output.issues {
        let title = entry
            .title
            .as_deref()
            .map(sanitize_inline_title)
            .unwrap_or_else(|| "(issue payload not stored)".to_string());
        let _ = writeln!(
            out,
            "#{:<5} {:<12} {:<13} {:.2}  dup={:<2} {}",
            entry.number,
            entry.decision,
            entry.category,
            entry.confidence,
            entry.duplicate_count,
            title
        );
    }
    out
}

fn sanitize_inline_title(title: &str) -> String {
    title
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

/// One category count row emitted by `night-shift stats`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CategoryCount {
    /// Stable lowercase category name (`bug`, `enhancement`, `documentation`, `performance`, `unknown`).
    pub category: &'static str,
    /// Number of stored issues classified into this category.
    pub count: usize,
}

/// Aggregated output payload for `night-shift stats` (text and `--json`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatsOutput {
    /// Human-readable source label reconstructed from the stored fingerprint.
    pub source: String,
    /// State schema version stored in `state.json`.
    pub schema_version: u32,
    /// Pipeline version stored in `state.json`.
    pub pipeline_version: String,
    /// Total number of issue records in `state.json`.
    pub total_issues: usize,
    /// Count of stored suggested issues.
    pub suggested: usize,
    /// Count of stored needs-review issues.
    pub needs_review: usize,
    /// Count of stored skipped issues.
    pub skipped: usize,
    /// Count of issues with at least one stored evidence citation.
    pub with_evidence: usize,
    /// Count of issues with no stored evidence citations.
    pub without_evidence: usize,
    /// Count of issues with at least one verified duplicate suggestion.
    pub with_duplicate_suggestions: usize,
    /// Count of issues with at least one stored review reason.
    pub with_review_reasons: usize,
    /// Category counts in fixed deterministic order.
    pub categories: Vec<CategoryCount>,
}

/// Result of `night-shift stats`, including whether a requested CI gate failed.
#[derive(Debug, Clone, PartialEq)]
pub struct StatsRun {
    /// Rendered text or JSON output to print to stdout before exiting.
    pub output: String,
    /// `true` when any requested stats CI gate failed.
    pub gate_failed: bool,
}

/// Execute `night-shift stats` to summarize stored triage decisions without refetching.
pub fn run_stats(args: &StatsArgs) -> Result<StatsRun, String> {
    let store = StateStore::new(&args.state_dir);
    let state_path = store.state_path();
    let snapshot = store
        .load_raw_if_exists()
        .map_err(|err| err.to_string())?
        .ok_or_else(|| {
            format!(
                "no state found at {}; run triage first",
                state_path.display()
            )
        })?;

    if snapshot.schema_version != STATE_SCHEMA_VERSION {
        return Err(StateError::IncompatibleSchemaVersion {
            path: state_path,
            found: snapshot.schema_version,
            expected: STATE_SCHEMA_VERSION,
        }
        .to_string());
    }

    let mut output = StatsOutput {
        source: display_source_label(&snapshot.source),
        schema_version: snapshot.schema_version,
        pipeline_version: snapshot.pipeline_version.clone(),
        total_issues: snapshot.issues.len(),
        suggested: 0,
        needs_review: 0,
        skipped: 0,
        with_evidence: 0,
        without_evidence: 0,
        with_duplicate_suggestions: 0,
        with_review_reasons: 0,
        categories: vec![
            CategoryCount {
                category: Category::Bug.as_str(),
                count: 0,
            },
            CategoryCount {
                category: Category::Enhancement.as_str(),
                count: 0,
            },
            CategoryCount {
                category: Category::Documentation.as_str(),
                count: 0,
            },
            CategoryCount {
                category: Category::Performance.as_str(),
                count: 0,
            },
            CategoryCount {
                category: Category::Unknown.as_str(),
                count: 0,
            },
        ],
    };

    for record in snapshot.issues.values() {
        match record.verified.status {
            Status::Suggested => output.suggested += 1,
            Status::NeedsHumanReview => output.needs_review += 1,
            Status::SkippedClosed => output.skipped += 1,
        }
        if record.classification.evidence.is_empty() {
            output.without_evidence += 1;
        } else {
            output.with_evidence += 1;
        }
        if !record.verified.duplicates.is_empty() {
            output.with_duplicate_suggestions += 1;
        }
        if !record.verified.reasons.is_empty() {
            output.with_review_reasons += 1;
        }
        let category = record.classification.category.as_str();
        if let Some(entry) = output
            .categories
            .iter_mut()
            .find(|entry| entry.category == category)
        {
            entry.count += 1;
        }
    }

    let gate_failed = (args.fail_if_needs_review && output.needs_review > 0)
        || (args.fail_if_empty && output.total_issues == 0)
        || (args.fail_if_missing_evidence && output.without_evidence > 0)
        || (args.fail_if_duplicates && output.with_duplicate_suggestions > 0)
        || (args.fail_if_review_reasons && output.with_review_reasons > 0)
        || (args.fail_if_skipped && output.skipped > 0);
    let rendered = if args.json {
        let mut json = serde_json::to_string_pretty(&output)
            .map_err(|err| format!("failed to serialize stats JSON: {err}"))?;
        json.push('\n');
        json
    } else {
        render_stats_text(&output)
    };
    Ok(StatsRun {
        output: rendered,
        gate_failed,
    })
}

fn render_stats_text(output: &StatsOutput) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "source: {}", output.source);
    let _ = writeln!(
        out,
        "state: schema_version={} pipeline_version={}",
        output.schema_version, output.pipeline_version
    );
    let _ = writeln!(out, "issues: {}", output.total_issues);
    let _ = writeln!(
        out,
        "decisions: suggested={} needs_review={} skipped={}",
        output.suggested, output.needs_review, output.skipped
    );
    let categories = output
        .categories
        .iter()
        .map(|entry| format!("{}={}", entry.category, entry.count))
        .collect::<Vec<_>>()
        .join(" ");
    let _ = writeln!(out, "categories: {categories}");
    let _ = writeln!(
        out,
        "evidence: with_evidence={} without_evidence={}",
        output.with_evidence, output.without_evidence
    );
    let _ = writeln!(
        out,
        "duplicates: with_duplicates={}",
        output.with_duplicate_suggestions
    );
    let _ = writeln!(out, "reviews: with_reasons={}", output.with_review_reasons);
    out
}

/// One issue-level difference emitted by `night-shift diff`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IssueDiff {
    /// Issue number.
    pub number: u64,
    /// Kind of change: `added`, `removed`, or `changed`.
    pub change: &'static str,
    /// Changed fields in fixed order (`decision`, `category`, `confidence`, `duplicates`).
    pub fields: Vec<&'static str>,
    /// Baseline decision, or `null` for added issues.
    pub from_decision: Option<&'static str>,
    /// New decision, or `null` for removed issues.
    pub to_decision: Option<&'static str>,
    /// Baseline category, or `null` for added issues.
    pub from_category: Option<&'static str>,
    /// New category, or `null` for removed issues.
    pub to_category: Option<&'static str>,
    /// Baseline classification confidence, or `null` for added issues.
    pub from_confidence: Option<f64>,
    /// New classification confidence, or `null` for removed issues.
    pub to_confidence: Option<f64>,
    /// Baseline verified duplicate candidate issue numbers, sorted ascending.
    pub from_duplicates: Option<Vec<u64>>,
    /// New verified duplicate candidate issue numbers, sorted ascending.
    pub to_duplicates: Option<Vec<u64>>,
    /// Stored issue title when an issue payload is available.
    pub title: Option<String>,
}

/// Aggregated output payload for `night-shift diff` (text and `--json`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiffOutput {
    /// Human-readable source label for the baseline snapshot.
    pub from_source: String,
    /// Human-readable source label for the newer snapshot.
    pub to_source: String,
    /// Baseline state schema version.
    pub from_schema_version: u32,
    /// Newer state schema version.
    pub to_schema_version: u32,
    /// Baseline stored pipeline version.
    pub from_pipeline_version: String,
    /// Newer stored pipeline version.
    pub to_pipeline_version: String,
    /// Number of issues in the baseline snapshot.
    pub from_issues: usize,
    /// Number of issues in the newer snapshot.
    pub to_issues: usize,
    /// Issues present only in the newer snapshot.
    pub added: usize,
    /// Issues present only in the baseline snapshot.
    pub removed: usize,
    /// Issues present in both snapshots with at least one changed field.
    pub changed: usize,
    /// Issues present in both snapshots with identical compared fields.
    pub unchanged: usize,
    /// Added, removed, and changed issues sorted by ascending issue number.
    pub changes: Vec<IssueDiff>,
}

/// Result of `night-shift diff`, including whether a requested CI gate failed.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffRun {
    /// Rendered text or JSON output to print to stdout before exiting.
    pub output: String,
    /// Whether `--fail-on-change` detected added, removed, or changed issues.
    pub gate_failed: bool,
}

/// Execute `night-shift diff` to compare two saved state snapshots offline.
pub fn run_diff(args: &DiffArgs) -> Result<DiffRun, String> {
    let from_snapshot = load_state_for_diff("from", &args.from)?;
    let to_snapshot = load_state_for_diff("to", &args.to)?;

    let mut output = DiffOutput {
        from_source: display_source_label(&from_snapshot.source),
        to_source: display_source_label(&to_snapshot.source),
        from_schema_version: from_snapshot.schema_version,
        to_schema_version: to_snapshot.schema_version,
        from_pipeline_version: from_snapshot.pipeline_version.clone(),
        to_pipeline_version: to_snapshot.pipeline_version.clone(),
        from_issues: from_snapshot.issues.len(),
        to_issues: to_snapshot.issues.len(),
        added: 0,
        removed: 0,
        changed: 0,
        unchanged: 0,
        changes: Vec::new(),
    };

    let numbers: BTreeSet<u64> = from_snapshot
        .issues
        .keys()
        .chain(to_snapshot.issues.keys())
        .copied()
        .collect();

    for number in numbers {
        match (
            from_snapshot.issues.get(&number),
            to_snapshot.issues.get(&number),
        ) {
            (None, Some(to_record)) => {
                output.added += 1;
                output.changes.push(IssueDiff {
                    number,
                    change: "added",
                    fields: Vec::new(),
                    from_decision: None,
                    to_decision: Some(decision_label(to_record.verified.status)),
                    from_category: None,
                    to_category: Some(to_record.classification.category.as_str()),
                    from_confidence: None,
                    to_confidence: Some(to_record.classification.confidence),
                    from_duplicates: None,
                    to_duplicates: Some(duplicate_candidate_numbers(to_record)),
                    title: to_record.issue.as_ref().map(|issue| issue.title.clone()),
                });
            }
            (Some(from_record), None) => {
                output.removed += 1;
                output.changes.push(IssueDiff {
                    number,
                    change: "removed",
                    fields: Vec::new(),
                    from_decision: Some(decision_label(from_record.verified.status)),
                    to_decision: None,
                    from_category: Some(from_record.classification.category.as_str()),
                    to_category: None,
                    from_confidence: Some(from_record.classification.confidence),
                    to_confidence: None,
                    from_duplicates: Some(duplicate_candidate_numbers(from_record)),
                    to_duplicates: None,
                    title: from_record.issue.as_ref().map(|issue| issue.title.clone()),
                });
            }
            (Some(from_record), Some(to_record)) => {
                let from_duplicates = duplicate_candidate_numbers(from_record);
                let to_duplicates = duplicate_candidate_numbers(to_record);
                let mut fields = Vec::new();
                if decision_label(from_record.verified.status)
                    != decision_label(to_record.verified.status)
                {
                    fields.push("decision");
                }
                if from_record.classification.category != to_record.classification.category {
                    fields.push("category");
                }
                if from_record.classification.confidence.to_bits()
                    != to_record.classification.confidence.to_bits()
                {
                    fields.push("confidence");
                }
                if from_duplicates != to_duplicates {
                    fields.push("duplicates");
                }
                if fields.is_empty() {
                    output.unchanged += 1;
                    continue;
                }
                output.changed += 1;
                output.changes.push(IssueDiff {
                    number,
                    change: "changed",
                    fields,
                    from_decision: Some(decision_label(from_record.verified.status)),
                    to_decision: Some(decision_label(to_record.verified.status)),
                    from_category: Some(from_record.classification.category.as_str()),
                    to_category: Some(to_record.classification.category.as_str()),
                    from_confidence: Some(from_record.classification.confidence),
                    to_confidence: Some(to_record.classification.confidence),
                    from_duplicates: Some(from_duplicates),
                    to_duplicates: Some(to_duplicates),
                    title: to_record
                        .issue
                        .as_ref()
                        .or(from_record.issue.as_ref())
                        .map(|issue| issue.title.clone()),
                });
            }
            (None, None) => {}
        }
    }

    if let Some(filter) = args.change {
        let kind = match filter {
            ChangeFilter::Added => "added",
            ChangeFilter::Removed => "removed",
            ChangeFilter::Changed => "changed",
        };
        output.changes.retain(|change| change.change == kind);
    }
    let has_changes = if args.change.is_some() {
        !output.changes.is_empty()
    } else {
        output.added > 0 || output.removed > 0 || output.changed > 0
    };
    let gate_failed = args.fail_on_change && has_changes;
    let rendered = if args.json {
        let mut json = serde_json::to_string_pretty(&output)
            .map_err(|err| format!("failed to serialize diff JSON: {err}"))?;
        json.push('\n');
        json
    } else {
        render_diff_text(&output)
    };
    Ok(DiffRun {
        output: rendered,
        gate_failed,
    })
}

fn load_state_for_diff(label: &str, dir: &Path) -> Result<StateSnapshot, String> {
    let store = StateStore::new(dir);
    let state_path = store.state_path();
    let snapshot = store
        .load_raw_if_exists()
        .map_err(|err| err.to_string())?
        .ok_or_else(|| {
            format!(
                "no state found for --{label} at {}; run triage first",
                state_path.display()
            )
        })?;
    if snapshot.schema_version != STATE_SCHEMA_VERSION {
        return Err(StateError::IncompatibleSchemaVersion {
            path: state_path,
            found: snapshot.schema_version,
            expected: STATE_SCHEMA_VERSION,
        }
        .to_string());
    }
    Ok(snapshot)
}

fn duplicate_candidate_numbers(record: &IssueRecord) -> Vec<u64> {
    let mut numbers: Vec<u64> = record
        .verified
        .duplicates
        .iter()
        .map(|duplicate| duplicate.candidate_number)
        .collect();
    numbers.sort_unstable();
    numbers
}

fn render_diff_text(output: &DiffOutput) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "from: {}", output.from_source);
    let _ = writeln!(out, "to: {}", output.to_source);
    let _ = writeln!(
        out,
        "versions: from=schema_version:{} pipeline_version:{} to=schema_version:{} pipeline_version:{}",
        output.from_schema_version,
        output.from_pipeline_version,
        output.to_schema_version,
        output.to_pipeline_version
    );
    let _ = writeln!(
        out,
        "issues: from={} to={}",
        output.from_issues, output.to_issues
    );
    let _ = writeln!(
        out,
        "summary: added={} removed={} changed={} unchanged={}",
        output.added, output.removed, output.changed, output.unchanged
    );
    for change in &output.changes {
        let title = change
            .title
            .as_deref()
            .map(sanitize_inline_title)
            .unwrap_or_else(|| "(issue payload not stored)".to_string());
        match change.change {
            "added" => {
                let _ = writeln!(
                    out,
                    "+ #{} added: {}/{} confidence={:.2} duplicates={} title={}",
                    change.number,
                    change.to_decision.unwrap_or("unknown"),
                    change.to_category.unwrap_or("unknown"),
                    change.to_confidence.unwrap_or(0.0),
                    format_duplicate_numbers(change.to_duplicates.as_deref().unwrap_or(&[])),
                    title
                );
            }
            "removed" => {
                let _ = writeln!(
                    out,
                    "- #{} removed: {}/{} confidence={:.2} duplicates={} title={}",
                    change.number,
                    change.from_decision.unwrap_or("unknown"),
                    change.from_category.unwrap_or("unknown"),
                    change.from_confidence.unwrap_or(0.0),
                    format_duplicate_numbers(change.from_duplicates.as_deref().unwrap_or(&[])),
                    title
                );
            }
            _ => {
                let _ = writeln!(
                    out,
                    "~ #{} changed: {} (title={})",
                    change.number,
                    change.fields.join(", "),
                    title
                );
                for field in &change.fields {
                    match *field {
                        "decision" => {
                            let _ = writeln!(
                                out,
                                "  decision: {} -> {}",
                                change.from_decision.unwrap_or("unknown"),
                                change.to_decision.unwrap_or("unknown")
                            );
                        }
                        "category" => {
                            let _ = writeln!(
                                out,
                                "  category: {} -> {}",
                                change.from_category.unwrap_or("unknown"),
                                change.to_category.unwrap_or("unknown")
                            );
                        }
                        "confidence" => {
                            let _ = writeln!(
                                out,
                                "  confidence: {:.2} -> {:.2}",
                                change.from_confidence.unwrap_or(0.0),
                                change.to_confidence.unwrap_or(0.0)
                            );
                        }
                        "duplicates" => {
                            let _ = writeln!(
                                out,
                                "  duplicates: {} -> {}",
                                format_duplicate_numbers(
                                    change.from_duplicates.as_deref().unwrap_or(&[])
                                ),
                                format_duplicate_numbers(
                                    change.to_duplicates.as_deref().unwrap_or(&[])
                                )
                            );
                        }
                        other => {
                            let _ = writeln!(out, "  {other}: changed");
                        }
                    }
                }
            }
        }
    }
    out
}

fn format_duplicate_numbers(numbers: &[u64]) -> String {
    if numbers.is_empty() {
        "[]".to_string()
    } else {
        format!(
            "[{}]",
            numbers
                .iter()
                .map(|number| format!("#{number}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

/// Execute `night-shift config` to print the validated effective configuration.
pub fn run_config(args: &ConfigArgs) -> Result<String, String> {
    let config = Config::load(args.config.as_deref()).map_err(|err| err.to_string())?;
    if args.json {
        let mut json = serde_json::to_string_pretty(&config)
            .map_err(|err| format!("failed to serialize configuration JSON: {err}"))?;
        json.push('\n');
        Ok(json)
    } else {
        toml::to_string_pretty(&config)
            .map_err(|err| format!("failed to serialize configuration TOML: {err}"))
    }
}

/// One integrity error found by `night-shift verify-state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerifyStateError {
    /// Issue number associated with the error, when applicable.
    pub number: Option<u64>,
    /// Stable error code (`number_mismatch`, `payload_number_mismatch`, `content_hash_mismatch`, `basis_hash_mismatch`).
    pub code: &'static str,
    /// Human-readable description of the integrity mismatch.
    pub message: String,
}

/// Output payload for `night-shift verify-state` (text and `--json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerifyStateOutput {
    /// Path to the inspected `state.json`.
    pub state_path: String,
    /// Reconstructed source label from the stored fingerprint.
    pub source: String,
    /// Stored schema version.
    pub schema_version: u32,
    /// Whether every integrity check passed.
    pub valid: bool,
    /// Number of issue records inspected.
    pub checked: usize,
    /// Number of legacy records lacking stored issue payloads whose content hash could not be recomputed.
    pub without_payload: usize,
    /// Number of integrity errors found.
    pub error_count: usize,
    /// Integrity errors in ascending issue-number order.
    pub errors: Vec<VerifyStateError>,
}

/// Result of `night-shift verify-state`, including whether integrity checks passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyStateRun {
    /// Rendered text or JSON report.
    pub output: String,
    /// Whether every integrity check passed.
    pub valid: bool,
}

/// Execute `night-shift verify-state` to validate stored hashes and basis chain offline.
pub fn run_verify_state(args: &VerifyStateArgs) -> Result<VerifyStateRun, String> {
    let store = StateStore::new(&args.state_dir);
    let state_path = store.state_path();
    let snapshot = store
        .load_raw_if_exists()
        .map_err(|err| err.to_string())?
        .ok_or_else(|| {
            format!(
                "no state found at {}; run triage first",
                state_path.display()
            )
        })?;

    if snapshot.schema_version != STATE_SCHEMA_VERSION {
        return Err(StateError::IncompatibleSchemaVersion {
            path: state_path,
            found: snapshot.schema_version,
            expected: STATE_SCHEMA_VERSION,
        }
        .to_string());
    }

    let mut errors = Vec::new();
    let mut without_payload = 0usize;
    let mut earlier_hashes: Vec<(u64, String)> = Vec::with_capacity(snapshot.issues.len());

    for (&number, record) in &snapshot.issues {
        if record.number != number {
            errors.push(VerifyStateError {
                number: Some(number),
                code: "number_mismatch",
                message: format!("record.number is {} but map key is {number}", record.number),
            });
        }

        match &record.issue {
            Some(issue) => {
                if issue.number != number {
                    errors.push(VerifyStateError {
                        number: Some(number),
                        code: "payload_number_mismatch",
                        message: format!(
                            "stored issue.number is {} but map key is {number}",
                            issue.number
                        ),
                    });
                }
                let expected_content_hash = compute_content_hash(issue);
                if expected_content_hash != record.content_hash {
                    errors.push(VerifyStateError {
                        number: Some(number),
                        code: "content_hash_mismatch",
                        message: format!(
                            "stored content_hash {} does not match recomputed {}",
                            record.content_hash, expected_content_hash
                        ),
                    });
                }
            }
            None => {
                without_payload += 1;
                if args.strict {
                    errors.push(VerifyStateError {
                        number: Some(number),
                        code: "missing_payload",
                        message: "stored issue payload is missing; re-run triage to refresh state"
                            .to_string(),
                    });
                }
            }
        }

        let expected_basis_hash = compute_basis_hash(&earlier_hashes);
        if expected_basis_hash != record.basis_hash {
            errors.push(VerifyStateError {
                number: Some(number),
                code: "basis_hash_mismatch",
                message: format!(
                    "stored basis_hash {} does not match recomputed {}",
                    record.basis_hash, expected_basis_hash
                ),
            });
        }
        earlier_hashes.push((number, record.content_hash.clone()));
    }

    let valid = errors.is_empty();
    let output = VerifyStateOutput {
        state_path: state_path.display().to_string(),
        source: display_source_label(&snapshot.source),
        schema_version: snapshot.schema_version,
        valid,
        checked: snapshot.issues.len(),
        without_payload,
        error_count: errors.len(),
        errors,
    };
    let rendered = if args.json {
        let mut json = serde_json::to_string_pretty(&output)
            .map_err(|err| format!("failed to serialize verify-state JSON: {err}"))?;
        json.push('\n');
        json
    } else {
        render_verify_state_text(&output)
    };
    Ok(VerifyStateRun {
        output: rendered,
        valid,
    })
}

fn render_verify_state_text(output: &VerifyStateOutput) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "state: {}", output.state_path);
    let _ = writeln!(out, "source: {}", output.source);
    let _ = writeln!(out, "schema_version: {}", output.schema_version);
    let _ = writeln!(out, "valid: {}", output.valid);
    let _ = writeln!(out, "checked: {}", output.checked);
    let _ = writeln!(out, "without_payload: {}", output.without_payload);
    let _ = writeln!(out, "errors: {}", output.error_count);
    for error in &output.errors {
        match error.number {
            Some(number) => {
                let _ = writeln!(out, "  #{number} {}: {}", error.code, error.message);
            }
            None => {
                let _ = writeln!(out, "  {}: {}", error.code, error.message);
            }
        }
    }
    out
}

/// Count of one run-log event type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EventCount {
    /// Stable snake_case event name from `log.jsonl`.
    pub event: &'static str,
    /// Number of occurrences across the whole log.
    pub count: usize,
}

/// One rendered run-log event entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryEvent {
    /// Stable snake_case event name from `log.jsonl`.
    pub event: &'static str,
    /// Unix epoch seconds recorded on the event.
    pub timestamp: u64,
    /// Human-readable one-line event summary.
    pub summary: String,
}

/// Output payload for `night-shift history` (text and `--json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryOutput {
    /// Path to the inspected `log.jsonl`.
    pub log_path: String,
    /// Total number of parsed events in the log.
    pub total_events: usize,
    /// Counts by event type in lexicographic event-name order.
    pub counts: Vec<EventCount>,
    /// Most-recent events (newest first) limited to the requested count.
    pub events: Vec<HistoryEvent>,
}

/// Result of `night-shift history`, including whether a `--fail-on-event` gate tripped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRun {
    /// Rendered text or JSON report.
    pub output: String,
    /// `true` when at least one requested gate event type occurs anywhere in the log.
    pub gate_failed: bool,
}

/// Execute `night-shift history` to summarize `log.jsonl` offline without modifying it.
pub fn run_history(args: &HistoryArgs) -> Result<HistoryRun, String> {
    let log_path = args.state_dir.join(LOG_FILE);
    let raw = match fs::read_to_string(&log_path) {
        Ok(contents) => contents,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(format!(
                "no log found at {}; run triage first",
                log_path.display()
            ));
        }
        Err(err) => {
            return Err(format!(
                "failed to read log file '{}': {err}",
                log_path.display()
            ));
        }
    };

    let mut parsed = Vec::new();
    for (index, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let event: LogEvent = serde_json::from_str(trimmed).map_err(|err| {
            format!(
                "failed to parse log event at {}:{}: {err}",
                log_path.display(),
                index + 1
            )
        })?;
        parsed.push(event);
    }

    let mut counts: std::collections::BTreeMap<&'static str, usize> =
        std::collections::BTreeMap::new();
    for event in &parsed {
        *counts.entry(history_event_name(event)).or_insert(0) += 1;
    }

    let limit = args.limit.unwrap_or(20);
    let search_query = args.search.as_ref().map(|query| query.to_lowercase());
    let exclude_search_query = args
        .exclude_search
        .as_ref()
        .map(|query| query.to_lowercase());
    let events = parsed
        .iter()
        .rev()
        .filter(|event| {
            args.since
                .is_none_or(|since| history_event_timestamp(event) >= since)
                && args
                    .until
                    .is_none_or(|until| history_event_timestamp(event) <= until)
        })
        .filter(|event| {
            args.event.is_empty()
                || args
                    .event
                    .iter()
                    .any(|filter| filter.as_str() == history_event_name(event))
        })
        .filter(|event| {
            !args
                .exclude_event
                .iter()
                .any(|filter| filter.as_str() == history_event_name(event))
        })
        .filter(|event| {
            search_query
                .as_ref()
                .is_none_or(|query| history_event_summary(event).to_lowercase().contains(query))
        })
        .filter(|event| {
            exclude_search_query
                .as_ref()
                .is_none_or(|query| !history_event_summary(event).to_lowercase().contains(query))
        })
        .filter(|event| {
            args.issue
                .is_none_or(|issue| history_event_issue(event) == Some(issue))
        })
        .filter(|event| {
            args.exclude_issue
                .is_none_or(|issue| history_event_issue(event) != Some(issue))
        })
        .filter(|event| {
            args.cycle
                .is_none_or(|cycle| history_event_cycle(event) == Some(cycle))
        })
        .filter(|event| {
            args.exclude_cycle
                .is_none_or(|cycle| history_event_cycle(event) != Some(cycle))
        })
        .take(limit)
        .map(|event| HistoryEvent {
            event: history_event_name(event),
            timestamp: history_event_timestamp(event),
            summary: history_event_summary(event),
        })
        .collect();
    let output = HistoryOutput {
        log_path: log_path.display().to_string(),
        total_events: parsed.len(),
        counts: counts
            .into_iter()
            .map(|(event, count)| EventCount { event, count })
            .collect(),
        events,
    };

    let gate_failed = !args.fail_on_event.is_empty()
        && parsed.iter().any(|event| {
            args.fail_on_event
                .iter()
                .any(|filter| filter.as_str() == history_event_name(event))
        });

    if args.json {
        let mut json = serde_json::to_string_pretty(&output)
            .map_err(|err| format!("failed to serialize history JSON: {err}"))?;
        json.push('\n');
        Ok(HistoryRun {
            output: json,
            gate_failed,
        })
    } else {
        Ok(HistoryRun {
            output: render_history_text(&output),
            gate_failed,
        })
    }
}

fn history_event_name(event: &LogEvent) -> &'static str {
    match event {
        LogEvent::RunStarted { .. } => "run_started",
        LogEvent::RunResumed { .. } => "run_resumed",
        LogEvent::IssueProcessed { .. } => "issue_processed",
        LogEvent::CheckpointSaved { .. } => "checkpoint_saved",
        LogEvent::RunInterrupted { .. } => "run_interrupted",
        LogEvent::RunCompleted { .. } => "run_completed",
        LogEvent::CycleStarted { .. } => "cycle_started",
        LogEvent::CycleCompleted { .. } => "cycle_completed",
        LogEvent::RateLimited { .. } => "rate_limited",
    }
}

fn decision_sort_rank(decision: &str) -> u8 {
    match decision {
        "needs_review" => 0,
        "suggested" => 1,
        "skipped" => 2,
        _ => 3,
    }
}

fn history_event_issue(event: &LogEvent) -> Option<u64> {
    match event {
        LogEvent::IssueProcessed { number, .. } | LogEvent::CheckpointSaved { number, .. } => {
            Some(*number)
        }
        _ => None,
    }
}

fn history_event_cycle(event: &LogEvent) -> Option<usize> {
    match event {
        LogEvent::CycleStarted { cycle, .. }
        | LogEvent::CycleCompleted { cycle, .. }
        | LogEvent::RateLimited { cycle, .. } => Some(*cycle),
        _ => None,
    }
}

fn history_event_timestamp(event: &LogEvent) -> u64 {
    match event {
        LogEvent::RunStarted { timestamp, .. }
        | LogEvent::RunResumed { timestamp, .. }
        | LogEvent::IssueProcessed { timestamp, .. }
        | LogEvent::CheckpointSaved { timestamp, .. }
        | LogEvent::RunInterrupted { timestamp, .. }
        | LogEvent::RunCompleted { timestamp, .. }
        | LogEvent::CycleStarted { timestamp, .. }
        | LogEvent::CycleCompleted { timestamp, .. }
        | LogEvent::RateLimited { timestamp, .. } => *timestamp,
    }
}

fn history_event_summary(event: &LogEvent) -> String {
    match event {
        LogEvent::RunStarted { source, .. } => {
            format!("source={}", sanitize_inline_title(source))
        }
        LogEvent::RunResumed {
            source,
            existing_records,
            ..
        } => format!(
            "source={} existing_records={existing_records}",
            sanitize_inline_title(source)
        ),
        LogEvent::IssueProcessed {
            number,
            classification_reused,
            ..
        } => format!("number=#{number} classification_reused={classification_reused}"),
        LogEvent::CheckpointSaved {
            number,
            total_records,
            ..
        } => format!("number=#{number} total_records={total_records}"),
        LogEvent::RunInterrupted {
            processed,
            reused,
            reason,
            ..
        } => format!(
            "processed={processed} reused={reused} reason={}",
            sanitize_inline_title(reason)
        ),
        LogEvent::RunCompleted {
            processed,
            reused,
            duplicates_recomputed,
            total_issues,
            ..
        } => format!(
            "processed={processed} reused={reused} duplicates_recomputed={duplicates_recomputed} total_issues={total_issues}"
        ),
        LogEvent::CycleStarted { cycle, source, .. } => {
            format!("cycle={cycle} source={}", sanitize_inline_title(source))
        }
        LogEvent::CycleCompleted {
            cycle,
            issues_fetched,
            processed,
            reused,
            duplicates_recomputed,
            not_modified,
            ..
        } => format!(
            "cycle={cycle} issues_fetched={issues_fetched} processed={processed} reused={reused} duplicates_recomputed={duplicates_recomputed} not_modified={not_modified}"
        ),
        LogEvent::RateLimited {
            cycle,
            status,
            requested_wait_ms,
            wait_ms,
            capped,
            message,
            ..
        } => format!(
            "cycle={cycle} status={status} requested_wait_ms={} wait_ms={wait_ms} capped={capped} message={}",
            requested_wait_ms
                .map(|value| value.to_string())
                .unwrap_or_else(|| "none".to_string()),
            sanitize_inline_title(message)
        ),
    }
}

fn render_history_text(output: &HistoryOutput) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "log: {}", output.log_path);
    let _ = writeln!(out, "total_events: {}", output.total_events);
    for count in &output.counts {
        let _ = writeln!(out, "count {}: {}", count.event, count.count);
    }
    let _ = writeln!(out, "recent ({}):", output.events.len());
    for event in &output.events {
        let _ = writeln!(out, "{} {} {}", event.timestamp, event.event, event.summary);
    }
    out
}

/// Execute `night-shift doctor`, remaining offline unless `args.online` is set.
pub fn run_doctor(args: &DoctorArgs) -> DoctorReport {
    if args.online {
        let transport = UreqTransport::new();
        run_doctor_with_transport(args, Some(&transport))
    } else {
        run_doctor_with_transport::<UreqTransport>(args, None)
    }
}

/// Execute `night-shift doctor` using an optional caller-supplied [`HttpTransport`]
/// for the `--online` check (no network activity occurs unless `args.online` is `true`).
pub fn run_doctor_with_transport<T: HttpTransport>(
    args: &DoctorArgs,
    transport: Option<&T>,
) -> DoctorReport {
    let mut checks = Vec::new();

    let loaded_config = match Config::load_with_source(args.config.as_deref()) {
        Ok((config, source_path)) => {
            let source_label = source_path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "built-in defaults".to_string());
            let format_list = config
                .report
                .resolved_formats()
                .map(|formats| {
                    formats
                        .iter()
                        .map(|fmt| fmt.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_else(|_| config.report.formats.join(","));
            checks.push(DoctorCheck::new(
                "config",
                CheckStatus::Ok,
                format!(
                    "source={source_label}; min_confidence={:.2}, duplicate_threshold={:.2}, max_suggestions={}, report_formats={format_list}, api_base={}, token_env={}",
                    config.classifier.min_confidence,
                    config.duplicates.threshold,
                    config.duplicates.max_suggestions,
                    config.github.api_base,
                    config.github.token_env,
                ),
            ));
            checks.push(DoctorCheck::new(
                "report_formats",
                CheckStatus::Ok,
                format!("valid ({format_list})"),
            ));
            Some(config)
        }
        Err(err) => {
            checks.push(DoctorCheck::new(
                "config",
                CheckStatus::Fail,
                err.to_string(),
            ));
            None
        }
    };

    checks.push(check_state_dir(&args.state_dir));

    let store = StateStore::new(&args.state_dir);
    checks.push(check_state_file(
        &store,
        loaded_config.as_ref(),
        args.fixture.as_deref(),
        args.repo.as_deref(),
    ));
    checks.push(check_log_file(&store));

    if let Some(config) = loaded_config.as_ref() {
        let token_env = &config.github.token_env;
        let token_value = std::env::var(token_env)
            .ok()
            .filter(|value| !value.trim().is_empty());
        let fixture_note = if args.fixture.is_some() {
            " (not required in fixture mode)"
        } else {
            ""
        };
        let cred_check = if token_value.is_some() {
            DoctorCheck::new(
                "credentials",
                CheckStatus::Ok,
                format!("env var '{token_env}' is set (value hidden){fixture_note}"),
            )
        } else {
            let suffix = if args.fixture.is_some() {
                " (optional; not required in fixture mode)"
            } else {
                " (optional for public repos; lower rate limits apply)"
            };
            DoctorCheck::new(
                "credentials",
                CheckStatus::Warn,
                format!("env var '{token_env}' is unset or blank{suffix}"),
            )
        };
        checks.push(cred_check);

        if args.online {
            let online_check = match transport {
                Some(http) => {
                    check_online_rate_limit(&config.github.api_base, token_value.as_deref(), http)
                }
                None => DoctorCheck::new(
                    "online",
                    CheckStatus::Fail,
                    "no HTTP transport configured for online check",
                ),
            };
            checks.push(online_check);
        }
    }

    DoctorReport::from_checks(checks)
}

/// Perform the read-only `GET <api_base>/rate_limit` check for `doctor --online`.
pub fn check_online_rate_limit<T: HttpTransport>(
    api_base: &str,
    token: Option<&str>,
    transport: &T,
) -> DoctorCheck {
    match fetch_rate_limit(api_base, token, transport) {
        Ok(info) if info.remaining == 0 => DoctorCheck::new(
            "online",
            CheckStatus::Warn,
            format!(
                "GET {}/rate_limit succeeded; core rate limit exhausted (remaining=0/{}, reset={})",
                api_base.trim_end_matches('/'),
                info.limit,
                info.reset
            ),
        ),
        Ok(info) => DoctorCheck::new(
            "online",
            CheckStatus::Ok,
            format!(
                "GET {}/rate_limit succeeded; core remaining={}/{}, reset={}",
                api_base.trim_end_matches('/'),
                info.remaining,
                info.limit,
                info.reset
            ),
        ),
        Err(err) => DoctorCheck::new(
            "online",
            CheckStatus::Fail,
            format!(
                "GET {}/rate_limit failed: {err}",
                api_base.trim_end_matches('/')
            ),
        ),
    }
}

fn check_state_dir(dir: &Path) -> DoctorCheck {
    match fs::metadata(dir) {
        Ok(meta) if !meta.is_dir() => DoctorCheck::new(
            "state_dir",
            CheckStatus::Fail,
            format!("'{}' exists and is not a directory", dir.display()),
        ),
        Ok(_) => match probe_writable(dir) {
            Ok(()) => DoctorCheck::new(
                "state_dir",
                CheckStatus::Ok,
                format!("'{}' exists and is writable", dir.display()),
            ),
            Err(err) => DoctorCheck::new(
                "state_dir",
                CheckStatus::Fail,
                format!("'{}' is not writable: {err}", dir.display()),
            ),
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => DoctorCheck::new(
            "state_dir",
            CheckStatus::Warn,
            format!(
                "'{}' does not exist yet (will be created on first run)",
                dir.display()
            ),
        ),
        Err(err) => DoctorCheck::new(
            "state_dir",
            CheckStatus::Fail,
            format!("failed to inspect '{}': {err}", dir.display()),
        ),
    }
}

fn probe_writable(dir: &Path) -> io::Result<()> {
    let seq = PROBE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let probe_path = dir.join(format!(
        ".night-shift-doctor-{}-{nanos}-{seq}.tmp",
        std::process::id()
    ));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe_path)?;
    drop(file);
    fs::remove_file(&probe_path)?;
    Ok(())
}

fn check_state_file(
    store: &StateStore,
    config: Option<&Config>,
    fixture: Option<&Path>,
    repo: Option<&str>,
) -> DoctorCheck {
    let path = store.state_path();

    // Validate explicit --repo syntax even when state.json does not exist yet.
    let canonical_repo = if let Some(raw_repo) = repo {
        match parse_repo(raw_repo) {
            Ok((owner, name)) => Some(format!("{owner}/{name}")),
            Err(err) => {
                return DoctorCheck::new("state", CheckStatus::Fail, err.to_string());
            }
        }
    } else {
        None
    };

    let snapshot = match store.load_raw_if_exists() {
        Ok(Some(snapshot)) => snapshot,
        Ok(None) => {
            return DoctorCheck::new(
                "state",
                CheckStatus::Ok,
                format!(
                    "'{}' not present yet (will be created on first run)",
                    path.display()
                ),
            );
        }
        Err(err) => {
            return DoctorCheck::new("state", CheckStatus::Fail, err.to_string());
        }
    };

    let Some(cfg) = config else {
        if snapshot.schema_version != STATE_SCHEMA_VERSION {
            let err = StateError::IncompatibleSchemaVersion {
                path,
                found: snapshot.schema_version,
                expected: STATE_SCHEMA_VERSION,
            };
            return DoctorCheck::new("state", CheckStatus::Fail, err.to_string());
        }
        return DoctorCheck::new(
            "state",
            CheckStatus::Warn,
            format!(
                "'{}' parsed (schema_version={}, issues={}), but pipeline_version compatibility check was skipped because config failed to load",
                path.display(),
                snapshot.schema_version,
                snapshot.issues.len()
            ),
        );
    };

    let expected_source = if let Some(ref repo_name) = canonical_repo {
        github_source_fingerprint_with_base(repo_name, &cfg.github.api_base)
    } else if let Some(fixture_path) = fixture {
        fixture_source_fingerprint(fixture_path)
    } else {
        snapshot.source.clone()
    };

    let expected_pipeline_version = cfg.pipeline_version();
    if let Err(err) =
        snapshot.validate_with_pipeline_version(&path, &expected_source, &expected_pipeline_version)
    {
        return DoctorCheck::new("state", CheckStatus::Fail, err.to_string());
    }

    let source_note = if canonical_repo.is_some() || fixture.is_some() {
        "source matches"
    } else {
        "source not specified"
    };
    DoctorCheck::new(
        "state",
        CheckStatus::Ok,
        format!(
            "'{}' valid (schema_version={}, pipeline_version={}, source={}, issues={}, {source_note})",
            path.display(),
            snapshot.schema_version,
            snapshot.pipeline_version,
            snapshot.source,
            snapshot.issues.len()
        ),
    )
}

fn check_log_file(store: &StateStore) -> DoctorCheck {
    let path = store.log_path();
    match fs::metadata(&path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => DoctorCheck::new(
            "log",
            CheckStatus::Ok,
            format!("'{}' not present yet", path.display()),
        ),
        Err(err) => DoctorCheck::new(
            "log",
            CheckStatus::Fail,
            format!("failed to inspect '{}': {err}", path.display()),
        ),
        Ok(_) => match store.read_log() {
            Ok(events) => DoctorCheck::new(
                "log",
                CheckStatus::Ok,
                format!("'{}' valid ({} event(s))", path.display(), events.len()),
            ),
            Err(err) => DoctorCheck::new("log", CheckStatus::Fail, err.to_string()),
        },
    }
}

/// Map a stored [`Status`] to the short operator decision string used by `explain`.
pub fn decision_label(status: Status) -> &'static str {
    match status {
        Status::Suggested => "suggested",
        Status::NeedsHumanReview => "needs_review",
        Status::SkippedClosed => "skipped",
    }
}

/// JSON output payload emitted by `night-shift explain <NUMBER> --json`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExplainOutput<'a> {
    /// Issue number.
    pub number: u64,
    /// Human-friendly decision string (`suggested`, `needs_review`, or `skipped`).
    pub decision: &'static str,
    /// Deterministic SHA-256 content hash.
    pub content_hash: &'a str,
    /// Deterministic SHA-256 basis hash over earlier issues.
    pub basis_hash: &'a str,
    /// Stored classification result.
    pub classification: &'a Classification,
    /// Duplicate suggestions computed for this issue.
    pub duplicate_suggestions: &'a [DuplicateSuggestion],
    /// Stored verification outcome.
    pub verified: &'a VerifiedOutcome,
    /// Stored issue payload when available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue: Option<&'a Issue>,
}

impl<'a> ExplainOutput<'a> {
    /// Build an [`ExplainOutput`] from a stored [`IssueRecord`].
    pub fn from_record(record: &'a IssueRecord) -> Self {
        Self {
            number: record.number,
            decision: decision_label(record.verified.status),
            content_hash: &record.content_hash,
            basis_hash: &record.basis_hash,
            classification: &record.classification,
            duplicate_suggestions: &record.duplicate_suggestions,
            verified: &record.verified,
            issue: record.issue.as_ref(),
        }
    }
}

/// Execute `night-shift explain <NUMBER>` and return formatted text or JSON output.
pub fn run_explain(args: &ExplainArgs) -> Result<String, String> {
    let store = StateStore::new(&args.state_dir);
    let state_path = store.state_path();

    let snapshot = store
        .load_raw_if_exists()
        .map_err(|err| err.to_string())?
        .ok_or_else(|| {
            format!(
                "no state found at {}; run triage first",
                state_path.display()
            )
        })?;

    if snapshot.schema_version != STATE_SCHEMA_VERSION {
        return Err(StateError::IncompatibleSchemaVersion {
            path: state_path,
            found: snapshot.schema_version,
            expected: STATE_SCHEMA_VERSION,
        }
        .to_string());
    }

    let Some(record) = snapshot.issues.get(&args.number) else {
        let available = if snapshot.issues.is_empty() {
            "none".to_string()
        } else {
            snapshot
                .issues
                .keys()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        return Err(format!(
            "issue #{} not found in '{}'; available issues: {available}",
            args.number,
            state_path.display()
        ));
    };

    if args.json {
        let payload = ExplainOutput::from_record(record);
        let mut json = serde_json::to_string_pretty(&payload)
            .map_err(|err| format!("failed to serialize explanation JSON: {err}"))?;
        json.push('\n');
        Ok(json)
    } else {
        Ok(render_explain_text(record, &snapshot))
    }
}

fn render_explain_text(record: &IssueRecord, snapshot: &StateSnapshot) -> String {
    let mut out = String::new();
    match &record.issue {
        Some(issue) => {
            let _ = writeln!(
                out,
                "Issue #{}: {}",
                record.number,
                sanitize_inline_title(&issue.title)
            );
            let _ = writeln!(out, "State: {}", sanitize_inline_title(&issue.state));
            let _ = writeln!(out, "URL: {}", sanitize_inline_title(&issue.html_url));
        }
        None => {
            let _ = writeln!(
                out,
                "Issue #{} (issue payload not stored in state)",
                record.number
            );
        }
    }

    let _ = writeln!(out, "Decision: {}", decision_label(record.verified.status));
    let _ = writeln!(
        out,
        "Category: {} (confidence: {:.2})",
        record.classification.category, record.classification.confidence
    );

    if record.classification.evidence.is_empty() {
        out.push_str("Evidence: none\n");
    } else {
        out.push_str("Evidence:\n");
        for ev in &record.classification.evidence {
            write_evidence_line(&mut out, "  ", ev, snapshot);
        }
    }

    let duplicates = &record.verified.duplicates;
    if duplicates.is_empty() {
        out.push_str("Duplicate suggestions: none\n");
    } else {
        out.push_str("Duplicate suggestions:\n");
        for dup in duplicates {
            let _ = writeln!(
                out,
                "  - #{} similarity={:.2}",
                dup.candidate_number, dup.similarity
            );
            for ev in &dup.evidence {
                write_evidence_line(&mut out, "    ", ev, snapshot);
            }
        }
    }

    let dropped_count = record
        .duplicate_suggestions
        .len()
        .saturating_sub(duplicates.len());
    if dropped_count > 0 {
        let _ = writeln!(
            out,
            "Note: {dropped_count} duplicate suggestion(s) dropped during verification"
        );
    }

    if record.verified.reasons.is_empty() {
        out.push_str("Review reasons: none\n");
    } else {
        out.push_str("Review reasons:\n");
        for reason in &record.verified.reasons {
            let _ = writeln!(out, "  - {}", sanitize_inline_title(reason));
        }
    }

    let _ = writeln!(
        out,
        "Hashes: content={} basis={}",
        short_hash(&record.content_hash),
        short_hash(&record.basis_hash)
    );
    out
}

fn write_evidence_line(out: &mut String, indent: &str, ev: &Evidence, snapshot: &StateSnapshot) {
    let url = snapshot
        .issues
        .get(&ev.issue_number)
        .and_then(|rec| rec.issue.as_ref())
        .map(|issue| issue.html_url.as_str());
    match url {
        Some(source_url) => {
            let _ = writeln!(
                out,
                "{indent}- {}: {:?} ({})",
                ev.field,
                ev.quote,
                sanitize_inline_title(source_url)
            );
        }
        None => {
            let _ = writeln!(out, "{indent}- {}: {:?}", ev.field, ev.quote);
        }
    }
}

fn short_hash(hash: &str) -> &str {
    hash.get(..SHORT_HASH_LEN).unwrap_or(hash)
}

/// Generate shell completion script for `args.shell` and write it to `stdout`.
pub fn run_completions(args: &CompletionsArgs) -> io::Result<()> {
    let mut cmd = Cli::command();
    let mut stdout = io::stdout().lock();
    clap_complete::generate(args.shell, &mut cmd, BIN_NAME, &mut stdout);
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intake::github::HttpResponse;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    type RecordedRequest = (String, Vec<(String, String)>);

    struct FakeTransport {
        response: Result<HttpResponse, crate::error::IntakeError>,
        requests: RefCell<Vec<RecordedRequest>>,
    }

    impl FakeTransport {
        fn new(response: Result<HttpResponse, crate::error::IntakeError>) -> Self {
            Self {
                response,
                requests: RefCell::new(Vec::new()),
            }
        }
    }

    impl HttpTransport for FakeTransport {
        fn get(
            &self,
            url: &str,
            headers: &[(String, String)],
        ) -> Result<HttpResponse, crate::error::IntakeError> {
            self.requests
                .borrow_mut()
                .push((url.to_string(), headers.to_vec()));
            match &self.response {
                Ok(resp) => Ok(resp.clone()),
                Err(crate::error::IntakeError::Transport { message }) => {
                    Err(crate::error::IntakeError::Transport {
                        message: message.clone(),
                    })
                }
                Err(_) => unreachable!("only Transport used in fake"),
            }
        }
    }

    fn http_response(status: u16, headers: &[(&str, &str)], body: &str) -> HttpResponse {
        let mut map = BTreeMap::new();
        for (k, v) in headers {
            map.insert(k.to_ascii_lowercase(), (*v).to_string());
        }
        HttpResponse {
            status,
            headers: map,
            body: body.to_string(),
        }
    }

    #[test]
    fn online_check_sends_auth_to_configured_origin_and_reports_remaining() {
        let transport = FakeTransport::new(Ok(http_response(
            200,
            &[],
            r#"{"resources":{"core":{"limit":5000,"remaining":4992,"reset":1700000000}}}"#,
        )));
        let check = check_online_rate_limit(
            "https://github.example.com/api/v3/",
            Some("secret-token-value"),
            &transport,
        );
        assert_eq!(check.status, CheckStatus::Ok);
        assert!(check.detail.contains("4992/5000"), "{}", check.detail);
        assert!(check.detail.contains("1700000000"), "{}", check.detail);
        assert!(
            !check.detail.contains("secret-token-value"),
            "token must never appear in check detail"
        );

        let recorded = transport.requests.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(
            recorded[0].0,
            "https://github.example.com/api/v3/rate_limit"
        );
        assert!(recorded[0]
            .1
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer secret-token-value"));
    }

    #[test]
    fn online_check_warns_when_exhausted_and_fails_on_rate_limit_or_auth_errors() {
        let exhausted = FakeTransport::new(Ok(http_response(
            200,
            &[],
            r#"{"resources":{"core":{"limit":60,"remaining":0,"reset":1700000123}}}"#,
        )));
        let check = check_online_rate_limit("https://api.github.com", None, &exhausted);
        assert_eq!(check.status, CheckStatus::Warn);
        assert!(check.detail.contains("0/60"), "{}", check.detail);
        assert!(
            !exhausted.requests.borrow()[0]
                .1
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("authorization")),
            "no Authorization header when token is absent"
        );

        let rate_limited = FakeTransport::new(Ok(http_response(
            429,
            &[("retry-after", "120")],
            r#"{"message":"secondary rate limit"}"#,
        )));
        let check = check_online_rate_limit("https://api.github.com", None, &rate_limited);
        assert_eq!(check.status, CheckStatus::Fail);
        assert!(check.detail.contains("rate limit"), "{}", check.detail);
        assert!(check.detail.contains("120s"), "{}", check.detail);

        let unauthorized = FakeTransport::new(Ok(http_response(
            401,
            &[],
            r#"{"message":"Bad credentials"}"#,
        )));
        let check = check_online_rate_limit("https://api.github.com", Some("bad"), &unauthorized);
        assert_eq!(check.status, CheckStatus::Fail);
        assert!(check.detail.contains("401"), "{}", check.detail);

        let bad_json = FakeTransport::new(Ok(http_response(200, &[], "not-json")));
        let check = check_online_rate_limit("https://api.github.com", None, &bad_json);
        assert_eq!(check.status, CheckStatus::Fail);
        assert!(check.detail.contains("parse JSON"), "{}", check.detail);

        let net_err = FakeTransport::new(Err(crate::error::IntakeError::Transport {
            message: "connection refused".to_string(),
        }));
        let check = check_online_rate_limit("https://api.github.com", None, &net_err);
        assert_eq!(check.status, CheckStatus::Fail);
        assert!(
            check.detail.contains("connection refused"),
            "{}",
            check.detail
        );
    }

    #[test]
    fn online_check_rejects_non_https_api_base_without_calling_transport() {
        let transport = FakeTransport::new(Ok(http_response(200, &[], "{}")));
        let check = check_online_rate_limit("http://api.github.com", Some("secret"), &transport);
        assert_eq!(check.status, CheckStatus::Fail);
        assert!(check.detail.contains("https://"), "{}", check.detail);
        assert!(transport.requests.borrow().is_empty());
    }

    #[test]
    fn decision_labels_sanitize_titles_and_format_duplicate_lists() {
        assert_eq!(decision_label(Status::Suggested), "suggested");
        assert_eq!(decision_label(Status::NeedsHumanReview), "needs_review");
        assert_eq!(decision_label(Status::SkippedClosed), "skipped");
        assert_eq!(sanitize_inline_title("ok"), "ok");
        assert_eq!(
            sanitize_inline_title("line1\nline2\t\r\x1b[31m"),
            "line1 line2   [31m"
        );
        assert_eq!(format_duplicate_numbers(&[]), "[]");
        assert_eq!(format_duplicate_numbers(&[7]), "[#7]");
        assert_eq!(format_duplicate_numbers(&[7, 9, 11]), "[#7, #9, #11]");
    }

    #[test]
    fn render_stats_text_formats_all_sections_and_zero_counts() {
        let output = StatsOutput {
            source: "fixture /tmp/issues.json".to_string(),
            schema_version: 1,
            pipeline_version: "rules-v1".to_string(),
            total_issues: 0,
            suggested: 0,
            needs_review: 0,
            skipped: 0,
            with_evidence: 0,
            without_evidence: 0,
            with_duplicate_suggestions: 0,
            with_review_reasons: 0,
            categories: vec![
                CategoryCount {
                    category: "bug",
                    count: 0,
                },
                CategoryCount {
                    category: "unknown",
                    count: 2,
                },
            ],
        };
        let text = render_stats_text(&output);
        assert_eq!(
            text,
            "source: fixture /tmp/issues.json\nstate: schema_version=1 pipeline_version=rules-v1\nissues: 0\ndecisions: suggested=0 needs_review=0 skipped=0\ncategories: bug=0 unknown=2\nevidence: with_evidence=0 without_evidence=0\nduplicates: with_duplicates=0\nreviews: with_reasons=0\n"
        );
    }

    #[test]
    fn render_diff_text_covers_added_removed_and_every_changed_field() {
        let output = DiffOutput {
            from_source: "fixture /a.json".to_string(),
            to_source: "fixture /b.json".to_string(),
            from_schema_version: 1,
            to_schema_version: 1,
            from_pipeline_version: "rules-v1".to_string(),
            to_pipeline_version: "rules-v2".to_string(),
            from_issues: 3,
            to_issues: 3,
            added: 1,
            removed: 1,
            changed: 1,
            unchanged: 0,
            changes: vec![
                IssueDiff {
                    number: 1,
                    change: "added",
                    fields: vec![],
                    from_decision: None,
                    to_decision: Some("suggested"),
                    from_category: None,
                    to_category: Some("bug"),
                    from_confidence: None,
                    to_confidence: Some(0.9),
                    from_duplicates: None,
                    to_duplicates: Some(vec![]),
                    title: Some("New".to_string()),
                },
                IssueDiff {
                    number: 2,
                    change: "removed",
                    fields: vec![],
                    from_decision: Some("needs_review"),
                    to_decision: None,
                    from_category: Some("unknown"),
                    to_category: None,
                    from_confidence: Some(0.1),
                    to_confidence: None,
                    from_duplicates: Some(vec![1, 3]),
                    to_duplicates: None,
                    title: None,
                },
                IssueDiff {
                    number: 3,
                    change: "changed",
                    fields: vec!["decision", "category", "confidence", "duplicates"],
                    from_decision: Some("suggested"),
                    to_decision: Some("needs_review"),
                    from_category: Some("bug"),
                    to_category: Some("documentation"),
                    from_confidence: Some(0.8),
                    to_confidence: Some(0.4),
                    from_duplicates: Some(vec![1]),
                    to_duplicates: Some(vec![1, 2]),
                    title: Some("Changed\nTitle".to_string()),
                },
            ],
        };
        let text = render_diff_text(&output);
        for needle in [
            "from: fixture /a.json",
            "to: fixture /b.json",
            "versions: from=schema_version:1 pipeline_version:rules-v1 to=schema_version:1 pipeline_version:rules-v2",
            "issues: from=3 to=3",
            "summary: added=1 removed=1 changed=1 unchanged=0",
            "+ #1 added: suggested/bug confidence=0.90 duplicates=[] title=New",
            "- #2 removed: needs_review/unknown confidence=0.10 duplicates=[#1, #3] title=(issue payload not stored)",
            "~ #3 changed: decision, category, confidence, duplicates (title=Changed Title)",
            "  decision: suggested -> needs_review",
            "  category: bug -> documentation",
            "  confidence: 0.80 -> 0.40",
            "  duplicates: [#1] -> [#1, #2]",
        ] {
            assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
        }
        assert_eq!(format_duplicate_numbers(&[]), "[]");
    }

    #[test]
    fn history_event_summaries_cover_all_variants_and_sanitize_free_text() {
        let events = [
            LogEvent::RunStarted {
                timestamp: 1,
                source: "src\none".to_string(),
            },
            LogEvent::RunResumed {
                timestamp: 2,
                source: "src".to_string(),
                existing_records: 4,
            },
            LogEvent::IssueProcessed {
                timestamp: 3,
                number: 7,
                classification_reused: true,
            },
            LogEvent::CheckpointSaved {
                timestamp: 4,
                number: 7,
                total_records: 1,
            },
            LogEvent::RunInterrupted {
                timestamp: 5,
                processed: 2,
                reused: 1,
                reason: "stop\ttest".to_string(),
            },
            LogEvent::RunCompleted {
                timestamp: 6,
                processed: 2,
                reused: 1,
                duplicates_recomputed: 3,
                total_issues: 3,
            },
            LogEvent::CycleStarted {
                timestamp: 7,
                cycle: 2,
                source: "src".to_string(),
            },
            LogEvent::CycleCompleted {
                timestamp: 8,
                cycle: 2,
                issues_fetched: 3,
                processed: 1,
                reused: 2,
                duplicates_recomputed: 0,
                not_modified: true,
            },
            LogEvent::RateLimited {
                timestamp: 9,
                cycle: 2,
                status: 429,
                requested_wait_ms: Some(3000),
                wait_ms: 1000,
                capped: true,
                message: "slow\nnow".to_string(),
            },
        ];
        let names: Vec<&'static str> = events.iter().map(history_event_name).collect();
        assert_eq!(
            names,
            vec![
                "run_started",
                "run_resumed",
                "issue_processed",
                "checkpoint_saved",
                "run_interrupted",
                "run_completed",
                "cycle_started",
                "cycle_completed",
                "rate_limited",
            ]
        );
        let timestamps: Vec<u64> = events.iter().map(history_event_timestamp).collect();
        assert_eq!(timestamps, vec![1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let summaries: Vec<String> = events.iter().map(history_event_summary).collect();
        assert_eq!(summaries[0], "source=src one");
        assert_eq!(summaries[1], "source=src existing_records=4");
        assert_eq!(summaries[2], "number=#7 classification_reused=true");
        assert_eq!(summaries[3], "number=#7 total_records=1");
        assert_eq!(summaries[4], "processed=2 reused=1 reason=stop test");
        assert_eq!(
            summaries[5],
            "processed=2 reused=1 duplicates_recomputed=3 total_issues=3"
        );
        assert_eq!(summaries[6], "cycle=2 source=src");
        assert_eq!(
            summaries[7],
            "cycle=2 issues_fetched=3 processed=1 reused=2 duplicates_recomputed=0 not_modified=true"
        );
        assert_eq!(
            summaries[8],
            "cycle=2 status=429 requested_wait_ms=3000 wait_ms=1000 capped=true message=slow now"
        );
    }

    #[test]
    fn render_verify_state_and_history_text_cover_errors_and_counts() {
        let verify = VerifyStateOutput {
            state_path: "/tmp/state.json".to_string(),
            source: "fixture /tmp/issues.json".to_string(),
            schema_version: 1,
            valid: false,
            checked: 2,
            without_payload: 1,
            error_count: 2,
            errors: vec![
                VerifyStateError {
                    number: Some(101),
                    code: "content_hash_mismatch",
                    message: "stored hash differs".to_string(),
                },
                VerifyStateError {
                    number: None,
                    code: "source_mismatch",
                    message: "unexpected shape".to_string(),
                },
            ],
        };
        let verify_text = render_verify_state_text(&verify);
        assert_eq!(
            verify_text,
            "state: /tmp/state.json\nsource: fixture /tmp/issues.json\nschema_version: 1\nvalid: false\nchecked: 2\nwithout_payload: 1\nerrors: 2\n  #101 content_hash_mismatch: stored hash differs\n  source_mismatch: unexpected shape\n"
        );

        let history = HistoryOutput {
            log_path: "/tmp/log.jsonl".to_string(),
            total_events: 3,
            counts: vec![
                EventCount {
                    event: "rate_limited",
                    count: 2,
                },
                EventCount {
                    event: "run_started",
                    count: 1,
                },
            ],
            events: vec![HistoryEvent {
                event: "run_started",
                timestamp: 42,
                summary: "source=fixture".to_string(),
            }],
        };
        let history_text = render_history_text(&history);
        assert_eq!(
            history_text,
            "log: /tmp/log.jsonl\ntotal_events: 3\ncount rate_limited: 2\ncount run_started: 1\nrecent (1):\n42 run_started source=fixture\n"
        );
    }

    #[test]
    fn doctor_report_text_sanitizes_control_characters_but_json_preserves_them() {
        let report = DoctorReport::from_checks(vec![
            DoctorCheck::new(
                "config",
                CheckStatus::Ok,
                "source=cfg\u{1b}[31m\nfake detail",
            ),
            DoctorCheck::new("state", CheckStatus::Warn, "path\r\nnext\tcol"),
        ]);
        assert!(report.ok);
        assert!(report.has_warnings());

        let text = report.render_text();
        assert!(
            !text.chars().any(|ch| ch.is_control() && ch != '\n'),
            "control character leaked: {text:?}"
        );
        assert_eq!(text.lines().count(), 2, "{text:?}");
        assert!(
            text.contains("[ok] config: source=cfg [31m fake detail"),
            "{text:?}"
        );
        assert!(text.contains("[warn] state: path  next col"), "{text:?}");

        // JSON output escapes and preserves the raw stored details.
        let json = report.render_json().expect("valid doctor JSON");
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            parsed["checks"][0]["detail"],
            serde_json::Value::from("source=cfg\u{1b}[31m\nfake detail")
        );
        assert_eq!(
            parsed["checks"][1]["detail"],
            serde_json::Value::from("path\r\nnext\tcol")
        );
    }
}
