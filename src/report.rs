//! Deterministic morning report generation in Markdown, JSON, CSV, and HTML formats.
//!
//! Reports contain no wall-clock timestamps or random identifiers: given
//! identical inputs, [`render_markdown`], [`render_json`], [`render_csv`], and
//! [`render_html`] produce byte-for-byte identical output.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use csv::{Terminator, WriterBuilder};
use serde::{Deserialize, Serialize};

use crate::error::ReportError;
use crate::model::{DuplicateSuggestion, Evidence};
use crate::verify::{Status, VerifiedIssue};

/// Schema version embedded in `report.json`.
pub const REPORT_SCHEMA_VERSION: u32 = 1;

/// Filename for the human-readable Markdown morning report.
pub const MARKDOWN_REPORT_FILE: &str = "report.md";

/// Filename for the machine-readable JSON morning report.
pub const JSON_REPORT_FILE: &str = "report.json";

/// Filename for the spreadsheet-friendly CSV morning report.
pub const CSV_REPORT_FILE: &str = "report.csv";

/// Filename for the single-file self-contained HTML dashboard report.
pub const HTML_REPORT_FILE: &str = "report.html";

/// Default report formats emitted when neither CLI `--format` nor `[report].formats` is set.
pub const DEFAULT_REPORT_FORMATS: [ReportFormat; 2] = [ReportFormat::Markdown, ReportFormat::Json];

/// All supported report formats in canonical output order.
pub const ALL_REPORT_FORMATS: [ReportFormat; 4] = [
    ReportFormat::Markdown,
    ReportFormat::Json,
    ReportFormat::Csv,
    ReportFormat::Html,
];

/// Comma-separated list of allowed format names for error messages.
pub const ALLOWED_REPORT_FORMATS: &str = "markdown, json, csv, html";

/// CSV column header row emitted by [`render_csv`].
pub const CSV_HEADERS: [&str; 11] = [
    "number",
    "title",
    "url",
    "state",
    "decision",
    "category",
    "confidence",
    "duplicate_of",
    "duplicate_similarity",
    "review_reasons",
    "evidence_count",
];

/// Footer notice included at the end of every Markdown morning report.
pub const DRY_RUN_FOOTER: &str =
    "Dry-run: no GitHub changes were made, and all suggestions require human approval.";

/// Footer notice included at the end of a dry-run HTML dashboard report.
pub const HTML_DRY_RUN_FOOTER: &str = "Dry-run: read-only; no GitHub changes were made.";

/// Supported output formats for morning triage reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportFormat {
    Markdown,
    Json,
    Csv,
    Html,
}

impl ReportFormat {
    /// Stable lowercase name matching CLI and configuration values.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Markdown => "markdown",
            Self::Json => "json",
            Self::Csv => "csv",
            Self::Html => "html",
        }
    }

    /// Output filename inside `--out` for this format.
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Markdown => MARKDOWN_REPORT_FILE,
            Self::Json => JSON_REPORT_FILE,
            Self::Csv => CSV_REPORT_FILE,
            Self::Html => HTML_REPORT_FILE,
        }
    }
}

impl fmt::Display for ReportFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for ReportFormat {
    type Err = String;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let trimmed = input.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "markdown" => Ok(Self::Markdown),
            "json" => Ok(Self::Json),
            "csv" => Ok(Self::Csv),
            "html" => Ok(Self::Html),
            _ => Err(format!(
                "invalid report format '{trimmed}': allowed values are {ALLOWED_REPORT_FORMATS}"
            )),
        }
    }
}

/// Validate, parse case-insensitively, and deduplicate a list of report format names.
///
/// Rejects empty lists, empty/whitespace-only entries, and unknown values with
/// an error listing all allowed format names. Preserves first-seen order.
pub fn parse_report_formats<I, S>(inputs: I) -> Result<Vec<ReportFormat>, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut parsed = Vec::new();
    let mut count = 0usize;

    for raw in inputs {
        count += 1;
        let fmt = ReportFormat::from_str(raw.as_ref())?;
        if !parsed.contains(&fmt) {
            parsed.push(fmt);
        }
    }

    if count == 0 || parsed.is_empty() {
        return Err(format!(
            "report formats must not be empty: allowed values are {ALLOWED_REPORT_FORMATS}"
        ));
    }

    Ok(parsed)
}

/// Summary counts for a [`MorningReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportSummary {
    pub issues_fetched: usize,
    pub suggested: usize,
    pub needs_review: usize,
    pub skipped: usize,
    pub duplicate_suggestions: usize,
}

/// Deterministic structured morning report serialized to `report.json` and
/// rendered to `report.md`, `report.csv`, and `report.html`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MorningReport {
    pub schema_version: u32,
    pub source: String,
    pub dry_run: bool,
    pub summary: ReportSummary,
    pub suggestions: Vec<VerifiedIssue>,
    pub needs_review: Vec<VerifiedIssue>,
    pub skipped: Vec<VerifiedIssue>,
}

/// Paths to the generated report files on disk.
///
/// When `markdown` or `json` is omitted from a custom format selection, its
/// `PathBuf` field is left empty; use [`WrittenReports::path_for`] to query
/// whether a given format was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenReports {
    pub markdown_path: PathBuf,
    pub json_path: PathBuf,
    pub csv_path: Option<PathBuf>,
    pub html_path: Option<PathBuf>,
}

impl WrittenReports {
    /// Return the path written for `format`, or `None` if that format was not selected.
    pub fn path_for(&self, format: ReportFormat) -> Option<&Path> {
        match format {
            ReportFormat::Markdown => {
                (!self.markdown_path.as_os_str().is_empty()).then_some(self.markdown_path.as_path())
            }
            ReportFormat::Json => {
                (!self.json_path.as_os_str().is_empty()).then_some(self.json_path.as_path())
            }
            ReportFormat::Csv => self.csv_path.as_deref(),
            ReportFormat::Html => self.html_path.as_deref(),
        }
    }
}

impl MorningReport {
    /// Build a deterministic [`MorningReport`] from verified issue results.
    ///
    /// Each section (`suggestions`, `needs_review`, `skipped`) is sorted by
    /// ascending `issue.number`.
    pub fn from_verified(source: impl Into<String>, verified: &[VerifiedIssue]) -> Self {
        let mut ordered: Vec<&VerifiedIssue> = verified.iter().collect();
        ordered.sort_by_key(|item| item.issue.number);

        let mut suggestions = Vec::new();
        let mut needs_review = Vec::new();
        let mut skipped = Vec::new();
        let mut duplicate_suggestions = 0usize;

        for item in ordered {
            match item.status {
                Status::Suggested => {
                    duplicate_suggestions += item.duplicates.len();
                    suggestions.push(item.clone());
                }
                Status::NeedsHumanReview => {
                    duplicate_suggestions += item.duplicates.len();
                    needs_review.push(item.clone());
                }
                Status::SkippedClosed => {
                    skipped.push(item.clone());
                }
            }
        }

        let summary = ReportSummary {
            issues_fetched: suggestions.len() + needs_review.len() + skipped.len(),
            suggested: suggestions.len(),
            needs_review: needs_review.len(),
            skipped: skipped.len(),
            duplicate_suggestions,
        };

        Self {
            schema_version: REPORT_SCHEMA_VERSION,
            source: source.into(),
            dry_run: true,
            summary,
            suggestions,
            needs_review,
            skipped,
        }
    }

    fn ordered_entries(&self) -> Vec<(&'static str, &VerifiedIssue)> {
        let mut entries = Vec::with_capacity(
            self.suggestions.len() + self.needs_review.len() + self.skipped.len(),
        );
        for item in &self.suggestions {
            entries.push(("suggested", item));
        }
        for item in &self.needs_review {
            entries.push(("needs_review", item));
        }
        for item in &self.skipped {
            entries.push(("skipped", item));
        }
        entries
    }
}

/// Render `report` as a deterministic, human-readable Markdown document.
pub fn render_markdown(report: &MorningReport) -> String {
    let urls = collect_urls(report);
    let mut out = String::new();

    out.push_str("# Night Shift Morning Report\n\n");
    let _ = writeln!(out, "- Source: `{}`", report.source);
    let _ = writeln!(out, "- Mode: dry-run (read-only; no GitHub changes made)");
    let _ = writeln!(out, "- Issues fetched: {}", report.summary.issues_fetched);
    let _ = writeln!(out, "- Suggested: {}", report.summary.suggested);
    let _ = writeln!(out, "- Needs human review: {}", report.summary.needs_review);
    let _ = writeln!(out, "- Skipped: {}", report.summary.skipped);
    let _ = writeln!(
        out,
        "- Duplicate suggestions: {}",
        report.summary.duplicate_suggestions
    );

    out.push_str("\n## Suggested\n\n");
    if report.suggestions.is_empty() {
        out.push_str("_None._\n");
    } else {
        for (idx, item) in report.suggestions.iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            let _ = writeln!(out, "### #{} {}", item.issue.number, item.issue.title);
            let _ = writeln!(out, "- Issue: {}", item.issue.html_url);
            let _ = writeln!(
                out,
                "- Proposed label/category: `{}` (confidence: {:.2})",
                item.classification.category, item.classification.confidence
            );
            write_evidence_list(&mut out, "Evidence", &item.classification.evidence, &urls);
            if !item.duplicates.is_empty() {
                write_duplicates_list(&mut out, &item.duplicates, &urls);
            }
        }
    }

    out.push_str("\n## Needs human review\n\n");
    if report.needs_review.is_empty() {
        out.push_str("_None._\n");
    } else {
        for (idx, item) in report.needs_review.iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            let _ = writeln!(out, "### #{} {}", item.issue.number, item.issue.title);
            let _ = writeln!(out, "- Issue: {}", item.issue.html_url);
            out.push_str("- Reasons:\n");
            for reason in &item.reasons {
                let _ = writeln!(out, "  - {reason}");
            }
            let _ = writeln!(
                out,
                "- Classification attempt: `{}` (confidence: {:.2})",
                item.classification.category, item.classification.confidence
            );
            write_evidence_list(&mut out, "Evidence", &item.classification.evidence, &urls);
            if !item.duplicates.is_empty() {
                write_duplicates_list(&mut out, &item.duplicates, &urls);
            }
        }
    }

    out.push_str("\n## Skipped\n\n");
    if report.skipped.is_empty() {
        out.push_str("_None._\n");
    } else {
        for (idx, item) in report.skipped.iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            let _ = writeln!(out, "### #{} {}", item.issue.number, item.issue.title);
            let _ = writeln!(out, "- Issue: {}", item.issue.html_url);
            let _ = writeln!(out, "- Reason: {}", item.reasons.join("; "));
        }
    }

    out.push_str("\n---\n\n");
    let _ = writeln!(out, "{DRY_RUN_FOOTER}");
    out
}

/// Render `report` as a deterministic, pretty-printed JSON document with a
/// trailing newline.
pub fn render_json(report: &MorningReport) -> Result<String, ReportError> {
    let mut json =
        serde_json::to_string_pretty(report).map_err(|source| ReportError::Json { source })?;
    json.push('\n');
    Ok(json)
}

/// Render `report` as deterministic UTF-8 CSV (no BOM, `\n` line endings).
///
/// Rows follow deterministic report order (`suggestions`, `needs_review`,
/// `skipped`, each ascending by issue number). Text cells starting with `=`,
/// `+`, `-`, or `@` (after optional leading whitespace) are prefixed with `'`
/// to guard against spreadsheet formula injection.
pub fn render_csv(report: &MorningReport) -> Result<String, ReportError> {
    let mut writer = WriterBuilder::new()
        .terminator(Terminator::Any(b'\n'))
        .from_writer(Vec::new());

    writer
        .write_record(CSV_HEADERS)
        .map_err(|source| ReportError::Csv { source })?;

    for (decision, item) in report.ordered_entries() {
        let (duplicate_of, duplicate_similarity) = match item.duplicates.first() {
            Some(dup) => (
                dup.candidate_number.to_string(),
                format!("{:.2}", dup.similarity),
            ),
            None => (String::new(), String::new()),
        };

        let confidence = format!("{:.2}", item.classification.confidence);
        let review_reasons = item.reasons.join("; ");

        writer
            .write_record([
                item.issue.number.to_string(),
                sanitize_csv_cell(&item.issue.title),
                sanitize_csv_cell(&item.issue.html_url),
                sanitize_csv_cell(&item.issue.state),
                decision.to_string(),
                sanitize_csv_cell(item.classification.category.as_str()),
                sanitize_csv_cell(&confidence),
                duplicate_of,
                sanitize_csv_cell(&duplicate_similarity),
                sanitize_csv_cell(&review_reasons),
                item.classification.evidence.len().to_string(),
            ])
            .map_err(|source| ReportError::Csv { source })?;
    }

    let bytes = writer.into_inner().map_err(|err| ReportError::Csv {
        source: err.into_error().into(),
    })?;
    Ok(String::from_utf8(bytes).expect("CSV writer emitted valid UTF-8"))
}

/// Render `report` as a single self-contained, deterministic HTML dashboard.
///
/// Contains inline CSS and lightweight inline JS with no external assets,
/// fonts, or scripts, and omits wall-clock timestamps and random identifiers.
/// All dynamic text is HTML-escaped and only `http://` / `https://` URLs are
/// rendered as links.
pub fn render_html(report: &MorningReport) -> String {
    let urls = collect_urls(report);
    let mut out = String::with_capacity(8192);
    let mode_badge = if report.dry_run {
        "Dry-run &middot; read-only"
    } else {
        "Read-only report"
    };
    let footer_text = if report.dry_run {
        HTML_DRY_RUN_FOOTER
    } else {
        "Read-only report generated without --dry-run."
    };
    let dup_issue_count = report
        .suggestions
        .iter()
        .chain(report.needs_review.iter())
        .chain(report.skipped.iter())
        .filter(|item| !item.duplicates.is_empty())
        .count();

    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str("<title>Night Shift Morning Report</title>\n<style>\n");
    out.push_str(HTML_STYLES);
    out.push_str("\n</style>\n</head>\n<body>\n<div class=\"wrap\">\n");

    // Header
    out.push_str("<header class=\"header\">\n<div>\n<h1>Night Shift Morning Report</h1>\n");
    let _ = writeln!(
        out,
        "<p class=\"source\">Source: <code>{}</code></p>",
        escape_html(&report.source)
    );
    out.push_str("</div>\n");
    let _ = writeln!(out, "<span class=\"badge badge-mode\">{mode_badge}</span>");
    out.push_str("</header>\n");

    // Summary cards
    out.push_str("<section class=\"summary\" aria-label=\"Summary\">\n");
    write_summary_card(
        &mut out,
        "Issues fetched",
        report.summary.issues_fetched,
        "neutral",
    );
    write_summary_card(&mut out, "Suggested", report.summary.suggested, "suggested");
    write_summary_card(
        &mut out,
        "Needs review",
        report.summary.needs_review,
        "review",
    );
    write_summary_card(&mut out, "Skipped", report.summary.skipped, "skipped");
    write_summary_card(
        &mut out,
        "Duplicate suggestions",
        report.summary.duplicate_suggestions,
        "duplicate",
    );
    out.push_str("</section>\n");

    // Filter controls
    out.push_str("<nav class=\"filters\" role=\"tablist\" aria-label=\"Filter issues\">\n");
    write_filter_button(&mut out, "all", "All", report.summary.issues_fetched, true);
    write_filter_button(
        &mut out,
        "suggested",
        "Suggested",
        report.summary.suggested,
        false,
    );
    write_filter_button(
        &mut out,
        "needs_review",
        "Needs review",
        report.summary.needs_review,
        false,
    );
    write_filter_button(
        &mut out,
        "skipped",
        "Skipped",
        report.summary.skipped,
        false,
    );
    write_filter_button(&mut out, "duplicates", "Duplicates", dup_issue_count, false);
    out.push_str("</nav>\n");

    // Issue cards
    out.push_str("<main id=\"issues\" class=\"issues\">\n");
    let entries = report.ordered_entries();
    if entries.is_empty() {
        out.push_str("<p class=\"empty\">No issues to display.</p>\n");
    } else {
        for (group, item) in entries {
            write_html_issue_card(&mut out, group, item, &urls);
        }
    }
    out.push_str(
        "<p id=\"empty-filter\" class=\"empty\" hidden>No issues match this filter.</p>\n",
    );
    out.push_str("</main>\n");

    // Footer
    let _ = writeln!(
        out,
        "<footer class=\"footer\"><p>{}</p></footer>",
        escape_html(footer_text)
    );
    out.push_str("</div>\n<script>\n");
    out.push_str(HTML_SCRIPT);
    out.push_str("\n</script>\n</body>\n</html>\n");
    out
}

/// Create `out_dir` if needed and write the default `report.md` and `report.json`.
pub fn write_reports(
    out_dir: &Path,
    report: &MorningReport,
) -> Result<WrittenReports, ReportError> {
    write_reports_with_formats(out_dir, report, &DEFAULT_REPORT_FORMATS)
}

/// Create `out_dir` if needed and write only the selected report `formats`.
pub fn write_reports_with_formats(
    out_dir: &Path,
    report: &MorningReport,
    formats: &[ReportFormat],
) -> Result<WrittenReports, ReportError> {
    if formats.is_empty() {
        return Err(ReportError::InvalidFormat {
            message: format!(
                "report formats must not be empty: allowed values are {ALLOWED_REPORT_FORMATS}"
            ),
        });
    }

    let mut unique = Vec::with_capacity(formats.len());
    for &format in formats {
        if !unique.contains(&format) {
            unique.push(format);
        }
    }

    fs::create_dir_all(out_dir).map_err(|source| ReportError::Io {
        path: out_dir.to_path_buf(),
        source,
    })?;

    let mut markdown_path = PathBuf::new();
    let mut json_path = PathBuf::new();
    let mut csv_path = None;
    let mut html_path = None;

    for format in unique {
        match format {
            ReportFormat::Markdown => {
                let path = out_dir.join(MARKDOWN_REPORT_FILE);
                let content = render_markdown(report);
                write_report_file(&path, content.as_bytes())?;
                markdown_path = path;
            }
            ReportFormat::Json => {
                let path = out_dir.join(JSON_REPORT_FILE);
                let content = render_json(report)?;
                write_report_file(&path, content.as_bytes())?;
                json_path = path;
            }
            ReportFormat::Csv => {
                let path = out_dir.join(CSV_REPORT_FILE);
                let content = render_csv(report)?;
                write_report_file(&path, content.as_bytes())?;
                csv_path = Some(path);
            }
            ReportFormat::Html => {
                let path = out_dir.join(HTML_REPORT_FILE);
                let content = render_html(report);
                write_report_file(&path, content.as_bytes())?;
                html_path = Some(path);
            }
        }
    }

    Ok(WrittenReports {
        markdown_path,
        json_path,
        csv_path,
        html_path,
    })
}

fn write_report_file(path: &Path, bytes: &[u8]) -> Result<(), ReportError> {
    fs::write(path, bytes).map_err(|source| ReportError::Io {
        path: path.to_path_buf(),
        source,
    })
}

pub fn sanitize_csv_cell(value: &str) -> String {
    if value
        .trim_start()
        .chars()
        .next()
        .is_some_and(|ch| matches!(ch, '=' | '+' | '-' | '@'))
    {
        format!("'{value}")
    } else {
        value.to_string()
    }
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

fn is_safe_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

fn write_summary_card(out: &mut String, label: &str, value: usize, tone: &str) {
    let _ = writeln!(
        out,
        "<div class=\"stat stat-{tone}\"><span class=\"stat-label\">{}</span><strong class=\"stat-value\">{value}</strong></div>",
        escape_html(label)
    );
}

fn write_filter_button(out: &mut String, filter: &str, label: &str, count: usize, active: bool) {
    let active_cls = if active { " active" } else { "" };
    let selected = if active { "true" } else { "false" };
    let _ = writeln!(
        out,
        "<button type=\"button\" class=\"filter-btn{active_cls}\" role=\"tab\" aria-selected=\"{selected}\" data-filter=\"{filter}\">{} <span class=\"pill\">{count}</span></button>",
        escape_html(label)
    );
}

fn write_html_issue_link(out: &mut String, url: &str, label: &str, class: &str) {
    let trimmed = url.trim();
    if is_safe_http_url(trimmed) {
        let _ = write!(
            out,
            "<a class=\"{class}\" href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{}</a>",
            escape_html(trimmed),
            escape_html(label)
        );
    } else {
        let _ = write!(out, "<span class=\"{class}\">{}</span>", escape_html(label));
    }
}

fn write_html_issue_ref(out: &mut String, issue_number: u64, urls: &BTreeMap<u64, &str>) {
    let label = format!("#{issue_number}");
    match urls.get(&issue_number) {
        Some(url) if is_safe_http_url(url) => {
            write_html_issue_link(out, url, &label, "ref-link");
        }
        _ => {
            let _ = write!(
                out,
                "<span class=\"ref-link\">{}</span>",
                escape_html(&label)
            );
        }
    }
}

fn write_html_issue_card(
    out: &mut String,
    group: &str,
    item: &VerifiedIssue,
    urls: &BTreeMap<u64, &str>,
) {
    let has_dup = if item.duplicates.is_empty() {
        "false"
    } else {
        "true"
    };
    let decision_label = match group {
        "suggested" => "Suggested",
        "needs_review" => "Needs review",
        "skipped" => "Skipped",
        _ => group,
    };

    let _ = writeln!(
        out,
        "<article class=\"card card-{group}\" data-group=\"{group}\" data-has-dup=\"{has_dup}\">"
    );
    out.push_str("<div class=\"card-head\">\n<div class=\"card-title-row\">\n");
    let _ = write!(
        out,
        "<span class=\"issue-num\">#{}</span> ",
        item.issue.number
    );
    let _ = writeln!(
        out,
        "<h2 class=\"issue-title\">{}</h2>",
        escape_html(&item.issue.title)
    );
    out.push_str("</div>\n<div class=\"badges\">");
    let _ = write!(
        out,
        "<span class=\"badge badge-{group}\">{decision_label}</span>"
    );
    let _ = write!(
        out,
        "<span class=\"badge badge-state\">{}</span>",
        escape_html(&item.issue.state)
    );
    let _ = write!(
        out,
        "<span class=\"badge badge-cat\">{}</span>",
        escape_html(item.classification.category.as_str())
    );
    let _ = write!(
        out,
        "<span class=\"badge badge-conf\">conf {:.2}</span>",
        item.classification.confidence
    );
    out.push_str("</div>\n</div>\n");

    // Link line
    out.push_str("<div class=\"meta-line\">");
    write_html_issue_link(
        out,
        &item.issue.html_url,
        &item.issue.html_url,
        "issue-link",
    );
    out.push_str("</div>\n");

    // Reasons
    if !item.reasons.is_empty() {
        let heading = if group == "skipped" {
            "Skip reason"
        } else {
            "Review reasons"
        };
        out.push_str("<div class=\"block block-reasons\">\n");
        let _ = writeln!(out, "<h3>{heading}</h3><ul>");
        for reason in &item.reasons {
            let _ = writeln!(out, "<li>{}</li>", escape_html(reason));
        }
        out.push_str("</ul>\n</div>\n");
    }

    // Evidence
    if group != "skipped" || !item.classification.evidence.is_empty() {
        out.push_str("<div class=\"block\">\n<h3>Evidence</h3>\n");
        if item.classification.evidence.is_empty() {
            out.push_str("<p class=\"muted\">None</p>\n");
        } else {
            out.push_str("<ul class=\"evidence-list\">");
            for ev in &item.classification.evidence {
                out.push_str("<li>");
                write_html_issue_ref(out, ev.issue_number, urls);
                let _ = writeln!(
                    out,
                    " <code>{}</code>: <blockquote>{}</blockquote></li>",
                    escape_html(ev.field.as_str()),
                    escape_html(&ev.quote)
                );
            }
            out.push_str("</ul>\n");
        }
        out.push_str("</div>\n");
    }

    // Duplicates
    if !item.duplicates.is_empty() {
        out.push_str("<div class=\"block block-dup\">\n<h3>Duplicate candidates</h3>\n<ul class=\"dup-list\">");
        for dup in &item.duplicates {
            out.push_str("<li><div class=\"dup-head\">Possible duplicate of ");
            write_html_issue_ref(out, dup.candidate_number, urls);
            let _ = write!(
                out,
                " <span class=\"badge badge-dup\">similarity {:.2}</span>",
                dup.similarity
            );
            if !dup.shared_terms.is_empty() {
                let terms = dup
                    .shared_terms
                    .iter()
                    .map(|term| format!("<code>{}</code>", escape_html(term)))
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = write!(out, " <span class=\"muted\">shared: {terms}</span>");
            }
            out.push_str("</div>");
            if !dup.evidence.is_empty() {
                out.push_str("<ul class=\"evidence-list\">");
                for ev in &dup.evidence {
                    out.push_str("<li>");
                    write_html_issue_ref(out, ev.issue_number, urls);
                    let _ = writeln!(
                        out,
                        " <code>{}</code>: <blockquote>{}</blockquote></li>",
                        escape_html(ev.field.as_str()),
                        escape_html(&ev.quote)
                    );
                }
                out.push_str("</ul>");
            }
            out.push_str("</li>\n");
        }
        out.push_str("</ul>\n</div>\n");
    }

    out.push_str("</article>\n");
}

const HTML_STYLES: &str = r#":root {
  color-scheme: light dark;
  --bg: #f6f8fa;
  --surface: #ffffff;
  --surface-alt: #f0f3f7;
  --border: #d8dee6;
  --text: #1b2430;
  --muted: #5a6676;
  --accent: #2563eb;
  --ok-bg: #e7f6ec;
  --ok-fg: #146338;
  --warn-bg: #fef3dc;
  --warn-fg: #8a5200;
  --skip-bg: #eef1f5;
  --skip-fg: #4b5563;
  --dup-bg: #efeafd;
  --dup-fg: #5432a8;
  --mono: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #0f141b;
    --surface: #171e27;
    --surface-alt: #1f2834;
    --border: #2c3747;
    --text: #e6ecf2;
    --muted: #98a6b8;
    --accent: #60a5fa;
    --ok-bg: #123322;
    --ok-fg: #7ae0a5;
    --warn-bg: #3b2a0e;
    --warn-fg: #f7c46c;
    --skip-bg: #232c38;
    --skip-fg: #b6c2d2;
    --dup-bg: #261d45;
    --dup-fg: #c2b0ff;
  }
}
* { box-sizing: border-box; }
body {
  margin: 0;
  font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
  background: var(--bg);
  color: var(--text);
  line-height: 1.5;
}
.wrap { max-width: 1080px; margin: 0 auto; padding: 28px 20px 44px; }
.header {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  align-items: flex-start;
  gap: 12px;
  margin-bottom: 22px;
}
h1 { margin: 0 0 6px; font-size: 1.6rem; letter-spacing: -0.02em; }
.source { margin: 0; color: var(--muted); font-size: 0.92rem; }
code {
  font-family: var(--mono);
  font-size: 0.88em;
  background: var(--surface-alt);
  padding: 1px 6px;
  border-radius: 4px;
}
.summary {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
  gap: 12px;
  margin-bottom: 20px;
}
.stat {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 14px 16px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.stat-label { font-size: 0.8rem; color: var(--muted); text-transform: uppercase; letter-spacing: 0.04em; }
.stat-value { font-size: 1.65rem; font-variant-numeric: tabular-nums; }
.stat-suggested .stat-value { color: var(--ok-fg); }
.stat-review .stat-value { color: var(--warn-fg); }
.stat-skipped .stat-value { color: var(--skip-fg); }
.stat-duplicate .stat-value { color: var(--dup-fg); }
.filters { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 18px; }
.filter-btn {
  border: 1px solid var(--border);
  background: var(--surface);
  color: var(--text);
  border-radius: 999px;
  padding: 7px 14px;
  font: inherit;
  font-size: 0.88rem;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  gap: 6px;
}
.filter-btn:hover { border-color: var(--accent); }
.filter-btn.active {
  background: var(--accent);
  border-color: var(--accent);
  color: #ffffff;
}
.filter-btn .pill {
  font-family: var(--mono);
  font-size: 0.78rem;
  padding: 1px 7px;
  border-radius: 999px;
  background: rgba(128, 128, 128, 0.18);
}
.filter-btn.active .pill { background: rgba(255, 255, 255, 0.25); }
.issues { display: flex; flex-direction: column; gap: 14px; }
.card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-left: 4px solid var(--border);
  border-radius: 10px;
  padding: 16px 18px;
}
.card-suggested { border-left-color: var(--ok-fg); }
.card-needs_review { border-left-color: var(--warn-fg); }
.card-skipped { border-left-color: var(--skip-fg); }
.card[hidden] { display: none; }
.card-head {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  align-items: flex-start;
  gap: 10px;
}
.card-title-row { display: flex; align-items: baseline; gap: 8px; flex: 1 1 320px; }
.issue-num { font-family: var(--mono); font-weight: 700; color: var(--muted); }
.issue-title { margin: 0; font-size: 1.05rem; }
.badges { display: flex; flex-wrap: wrap; gap: 6px; }
.badge {
  display: inline-block;
  padding: 2px 9px;
  border-radius: 999px;
  font-size: 0.78rem;
  font-weight: 600;
  white-space: nowrap;
}
.badge-mode { background: var(--ok-bg); color: var(--ok-fg); border: 1px solid var(--border); }
.badge-suggested { background: var(--ok-bg); color: var(--ok-fg); }
.badge-needs_review { background: var(--warn-bg); color: var(--warn-fg); }
.badge-skipped { background: var(--skip-bg); color: var(--skip-fg); }
.badge-dup { background: var(--dup-bg); color: var(--dup-fg); }
.badge-state, .badge-cat, .badge-conf { background: var(--surface-alt); color: var(--text); }
.badge-conf { font-family: var(--mono); }
.meta-line { margin: 6px 0 12px; font-size: 0.85rem; word-break: break-all; }
.issue-link, .ref-link { color: var(--accent); text-decoration: none; }
.issue-link:hover, .ref-link:hover { text-decoration: underline; }
span.issue-link, span.ref-link { color: var(--muted); }
.block { margin-top: 12px; }
.block h3 {
  margin: 0 0 6px;
  font-size: 0.8rem;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--muted);
}
.block ul { margin: 0; padding-left: 18px; }
.block li { margin-bottom: 6px; }
.evidence-list blockquote {
  display: inline;
  margin: 0;
  padding: 1px 6px;
  background: var(--surface-alt);
  border-left: 2px solid var(--border);
  font-family: var(--mono);
  font-size: 0.85em;
}
.block-reasons li { color: var(--warn-fg); }
.card-skipped .block-reasons li { color: var(--muted); }
.dup-head { margin-bottom: 4px; }
.muted { color: var(--muted); margin: 0; font-size: 0.9rem; }
.empty {
  text-align: center;
  padding: 28px;
  color: var(--muted);
  background: var(--surface);
  border: 1px dashed var(--border);
  border-radius: 10px;
}
.footer {
  margin-top: 26px;
  padding-top: 14px;
  border-top: 1px solid var(--border);
  color: var(--muted);
  font-size: 0.88rem;
  text-align: center;
}
@media (max-width: 600px) {
  .wrap { padding: 18px 14px 32px; }
  .card { padding: 14px; }
}"#;

const HTML_SCRIPT: &str = r#"(function () {
  var buttons = document.querySelectorAll('.filter-btn');
  var cards = document.querySelectorAll('#issues .card');
  var empty = document.getElementById('empty-filter');
  function applyFilter(filter) {
    var shown = 0;
    for (var i = 0; i < cards.length; i++) {
      var card = cards[i];
      var match =
        filter === 'all' ||
        (filter === 'duplicates' ? card.getAttribute('data-has-dup') === 'true' : card.getAttribute('data-group') === filter);
      card.hidden = !match;
      if (match) shown++;
    }
    if (empty) empty.hidden = shown > 0 || cards.length === 0;
    for (var j = 0; j < buttons.length; j++) {
      var active = buttons[j].getAttribute('data-filter') === filter;
      buttons[j].classList.toggle('active', active);
      buttons[j].setAttribute('aria-selected', active ? 'true' : 'false');
    }
  }
  for (var k = 0; k < buttons.length; k++) {
    buttons[k].addEventListener('click', function () {
      applyFilter(this.getAttribute('data-filter'));
    });
  }
})();"#;

fn collect_urls(report: &MorningReport) -> BTreeMap<u64, &str> {
    let mut urls = BTreeMap::new();
    for item in report
        .suggestions
        .iter()
        .chain(report.needs_review.iter())
        .chain(report.skipped.iter())
    {
        urls.insert(item.issue.number, item.issue.html_url.as_str());
    }
    urls
}

fn format_issue_ref(issue_number: u64, urls: &BTreeMap<u64, &str>) -> String {
    match urls.get(&issue_number) {
        Some(url) => format!("[#{issue_number}]({url})"),
        None => format!("#{issue_number}"),
    }
}

fn write_evidence_list(
    out: &mut String,
    heading: &str,
    evidence: &[Evidence],
    urls: &BTreeMap<u64, &str>,
) {
    if evidence.is_empty() {
        let _ = writeln!(out, "- {heading}: none");
        return;
    }

    let _ = writeln!(out, "- {heading}:");
    for item in evidence {
        let _ = writeln!(
            out,
            "  - {} `{}`: \"{}\"",
            format_issue_ref(item.issue_number, urls),
            item.field,
            item.quote
        );
    }
}

fn write_duplicates_list(
    out: &mut String,
    duplicates: &[DuplicateSuggestion],
    urls: &BTreeMap<u64, &str>,
) {
    out.push_str("- Duplicate suggestions:\n");
    for dup in duplicates {
        let terms = dup
            .shared_terms
            .iter()
            .map(|term| format!("`{term}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "  - Possible duplicate of {} (similarity: {:.2}; shared terms: {terms})",
            format_issue_ref(dup.candidate_number, urls),
            dup.similarity
        );
        for ev in &dup.evidence {
            let _ = writeln!(
                out,
                "    - {} `{}`: \"{}\"",
                format_issue_ref(ev.issue_number, urls),
                ev.field,
                ev.quote
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Category, Classification, EvidenceField, Issue};
    use crate::verify::SKIPPED_CLOSED_REASON;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock ok")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "night-shift-report-unit-{label}-{}-{nanos}-{seq}",
                std::process::id()
            ));
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn sample_issue(number: u64, title: &str, state: &str) -> Issue {
        Issue {
            number,
            title: title.to_string(),
            body: "Sample body text".to_string(),
            state: state.to_string(),
            author: "tester".to_string(),
            labels: vec!["bug".to_string()],
            created_at: "2026-01-15T00:00:00Z".to_string(),
            updated_at: "2026-01-15T00:00:00Z".to_string(),
            comments: 0,
            html_url: format!("https://github.com/example/repo/issues/{number}"),
        }
    }

    fn sample_report() -> MorningReport {
        let i1 = sample_issue(1, "Crash saving report", "open");
        let i2 = sample_issue(2, "App crashes saving report", "open");
        let i3 = sample_issue(3, "It broke", "open");
        let i4 = sample_issue(4, "Closed issue", "closed");

        let verified = vec![
            VerifiedIssue {
                issue: i4.clone(),
                status: Status::SkippedClosed,
                classification: Classification {
                    issue_number: 4,
                    category: Category::Bug,
                    confidence: 0.75,
                    evidence: vec![Evidence::new(4, EvidenceField::Labels, "bug")],
                },
                duplicates: Vec::new(),
                reasons: vec![SKIPPED_CLOSED_REASON.to_string()],
            },
            VerifiedIssue {
                issue: i2.clone(),
                status: Status::Suggested,
                classification: Classification {
                    issue_number: 2,
                    category: Category::Bug,
                    confidence: 0.83,
                    evidence: vec![Evidence::new(2, EvidenceField::Title, "crashes")],
                },
                duplicates: vec![DuplicateSuggestion {
                    issue_number: 2,
                    candidate_number: 1,
                    similarity: 0.50,
                    shared_terms: vec!["crash".to_string(), "report".to_string()],
                    evidence: vec![
                        Evidence::new(2, EvidenceField::Title, "App crashes saving report"),
                        Evidence::new(1, EvidenceField::Title, "Crash saving report"),
                    ],
                }],
                reasons: Vec::new(),
            },
            VerifiedIssue {
                issue: i3.clone(),
                status: Status::NeedsHumanReview,
                classification: Classification {
                    issue_number: 3,
                    category: Category::Unknown,
                    confidence: 0.17,
                    evidence: Vec::new(),
                },
                duplicates: Vec::new(),
                reasons: vec!["classification category is unknown".to_string()],
            },
            VerifiedIssue {
                issue: i1.clone(),
                status: Status::Suggested,
                classification: Classification {
                    issue_number: 1,
                    category: Category::Bug,
                    confidence: 0.83,
                    evidence: vec![Evidence::new(1, EvidenceField::Title, "Crash")],
                },
                duplicates: Vec::new(),
                reasons: Vec::new(),
            },
        ];

        MorningReport::from_verified("fixture test.json", &verified)
    }

    #[test]
    fn report_orders_sections_by_issue_number_and_counts_accurately() {
        let report = sample_report();
        assert_eq!(report.schema_version, REPORT_SCHEMA_VERSION);
        assert!(report.dry_run);
        assert_eq!(
            report.summary,
            ReportSummary {
                issues_fetched: 4,
                suggested: 2,
                needs_review: 1,
                skipped: 1,
                duplicate_suggestions: 1,
            }
        );

        let suggested_nums: Vec<u64> = report.suggestions.iter().map(|i| i.issue.number).collect();
        assert_eq!(suggested_nums, vec![1, 2]);
        assert_eq!(report.needs_review[0].issue.number, 3);
        assert_eq!(report.skipped[0].issue.number, 4);
    }

    #[test]
    fn markdown_and_json_are_deterministic_and_include_required_sections() {
        let report = sample_report();
        let md1 = render_markdown(&report);
        let md2 = render_markdown(&report);
        assert_eq!(md1.as_bytes(), md2.as_bytes());

        let json1 = render_json(&report).expect("json renders");
        let json2 = render_json(&report).expect("json renders");
        assert_eq!(json1.as_bytes(), json2.as_bytes());

        for required in [
            "# Night Shift Morning Report",
            "Source: `fixture test.json`",
            "## Suggested",
            "## Needs human review",
            "## Skipped",
            "https://github.com/example/repo/issues/1",
            "https://github.com/example/repo/issues/2",
            "\"Crash saving report\"",
            "\"App crashes saving report\"",
            "`crash`, `report`",
            DRY_RUN_FOOTER,
        ] {
            assert!(md1.contains(required), "missing {required:?} in:\n{md1}");
        }

        let parsed: MorningReport = serde_json::from_str(&json1).expect("valid report json");
        assert_eq!(parsed, report);
    }

    #[test]
    fn parse_report_formats_dedupes_case_insensitively_and_rejects_invalid() {
        assert_eq!(
            parse_report_formats(["CSV", " html ", "csv", "Markdown", "JSON"]).unwrap(),
            vec![
                ReportFormat::Csv,
                ReportFormat::Html,
                ReportFormat::Markdown,
                ReportFormat::Json,
            ]
        );

        let empty: [&str; 0] = [];
        let err = parse_report_formats(empty).unwrap_err();
        assert!(err.contains(ALLOWED_REPORT_FORMATS), "{err}");

        let err_blank = parse_report_formats([""]).unwrap_err();
        assert!(err_blank.contains(ALLOWED_REPORT_FORMATS), "{err_blank}");

        let err_unknown = parse_report_formats(["xml"]).unwrap_err();
        assert!(err_unknown.contains("xml"), "{err_unknown}");
        assert!(
            err_unknown.contains(ALLOWED_REPORT_FORMATS),
            "{err_unknown}"
        );
    }

    #[test]
    fn csv_is_deterministic_plain_utf8_lf_and_matches_schema_and_order() {
        let report = sample_report();
        let csv1 = render_csv(&report).expect("csv renders");
        let csv2 = render_csv(&report).expect("csv renders");
        assert_eq!(csv1.as_bytes(), csv2.as_bytes());
        assert!(!csv1.starts_with('\u{feff}'), "must not include UTF-8 BOM");
        assert!(!csv1.contains('\r'), "must use LF line endings");

        let mut reader = csv::ReaderBuilder::new()
            .has_headers(true)
            .from_reader(csv1.as_bytes());
        let headers: Vec<String> = reader
            .headers()
            .expect("headers parse")
            .iter()
            .map(ToOwned::to_owned)
            .collect();
        assert_eq!(
            headers,
            CSV_HEADERS
                .iter()
                .map(|s| (*s).to_string())
                .collect::<Vec<_>>()
        );

        let rows: Vec<csv::StringRecord> =
            reader.records().map(|r| r.expect("row parses")).collect();
        assert_eq!(rows.len(), 4);

        // Order: suggestions (1, 2), needs_review (3), skipped (4)
        assert_eq!(rows[0].get(0), Some("1"));
        assert_eq!(rows[0].get(4), Some("suggested"));
        assert_eq!(rows[0].get(5), Some("bug"));
        assert_eq!(rows[0].get(6), Some("0.83"));
        assert_eq!(rows[0].get(7), Some(""));
        assert_eq!(rows[0].get(8), Some(""));
        assert_eq!(rows[0].get(9), Some(""));
        assert_eq!(rows[0].get(10), Some("1"));

        assert_eq!(rows[1].get(0), Some("2"));
        assert_eq!(rows[1].get(4), Some("suggested"));
        assert_eq!(rows[1].get(7), Some("1"));
        assert_eq!(rows[1].get(8), Some("0.50"));

        assert_eq!(rows[2].get(0), Some("3"));
        assert_eq!(rows[2].get(4), Some("needs_review"));
        assert_eq!(rows[2].get(5), Some("unknown"));
        assert_eq!(rows[2].get(6), Some("0.17"));
        assert_eq!(rows[2].get(9), Some("classification category is unknown"));
        assert_eq!(rows[2].get(10), Some("0"));

        assert_eq!(rows[3].get(0), Some("4"));
        assert_eq!(rows[3].get(4), Some("skipped"));
        assert_eq!(rows[3].get(9), Some(SKIPPED_CLOSED_REASON));
    }

    #[test]
    fn csv_neutralizes_formula_injection_and_quotes_commas() {
        let mut issue = sample_issue(10, "=HYPERLINK(\"http://evil\")", "open");
        issue.html_url = "https://example.com/10".to_string();
        let i_tab = sample_issue(11, "\t+cmd|' /C calc'!A0", "open");
        let i_space_minus = sample_issue(12, "  -SUM(1,2)", "open");
        let i_at = sample_issue(13, "@IMPORT(\"http://evil\")", "open");

        let verified = vec![
            VerifiedIssue {
                issue,
                status: Status::NeedsHumanReview,
                classification: Classification {
                    issue_number: 10,
                    category: Category::Bug,
                    confidence: 0.5,
                    evidence: Vec::new(),
                },
                duplicates: Vec::new(),
                reasons: vec!["=1+1".to_string(), "second; reason".to_string()],
            },
            VerifiedIssue {
                issue: i_tab,
                status: Status::Suggested,
                classification: Classification {
                    issue_number: 11,
                    category: Category::Bug,
                    confidence: 0.8,
                    evidence: Vec::new(),
                },
                duplicates: Vec::new(),
                reasons: Vec::new(),
            },
            VerifiedIssue {
                issue: i_space_minus,
                status: Status::Suggested,
                classification: Classification {
                    issue_number: 12,
                    category: Category::Bug,
                    confidence: 0.8,
                    evidence: Vec::new(),
                },
                duplicates: Vec::new(),
                reasons: Vec::new(),
            },
            VerifiedIssue {
                issue: i_at,
                status: Status::Suggested,
                classification: Classification {
                    issue_number: 13,
                    category: Category::Bug,
                    confidence: 0.8,
                    evidence: Vec::new(),
                },
                duplicates: Vec::new(),
                reasons: Vec::new(),
            },
        ];
        let report = MorningReport::from_verified("formula-test", &verified);
        let csv_out = render_csv(&report).expect("csv renders");
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(true)
            .from_reader(csv_out.as_bytes());
        let rows: Vec<csv::StringRecord> = reader.records().map(|r| r.unwrap()).collect();

        let by_num: BTreeMap<&str, &csv::StringRecord> =
            rows.iter().map(|r| (r.get(0).unwrap(), r)).collect();

        assert_eq!(by_num["10"].get(1), Some("'=HYPERLINK(\"http://evil\")"));
        assert_eq!(by_num["10"].get(9), Some("'=1+1; second; reason"));
        assert_eq!(by_num["11"].get(1), Some("'\t+cmd|' /C calc'!A0"));
        assert_eq!(by_num["12"].get(1), Some("'  -SUM(1,2)"));
        assert_eq!(by_num["13"].get(1), Some("'@IMPORT(\"http://evil\")"));
    }

    #[test]
    fn html_escapes_script_tags_blocks_unsafe_urls_and_is_deterministic() {
        let mut xss = sample_issue(9, "<script>alert('xss')</script> & \"quotes\"", "open");
        xss.html_url = "javascript:alert(1)".to_string();
        xss.body = "Contains <img src=x onerror=alert(1)> payload".to_string();

        let verified = vec![VerifiedIssue {
            issue: xss,
            status: Status::NeedsHumanReview,
            classification: Classification {
                issue_number: 9,
                category: Category::Bug,
                confidence: 0.45,
                evidence: vec![Evidence::new(
                    9,
                    EvidenceField::Body,
                    "<img src=x onerror=alert(1)>",
                )],
            },
            duplicates: Vec::new(),
            reasons: vec!["reason with <b>tag</b> & 'quote'".to_string()],
        }];

        let mut report = MorningReport::from_verified("source <evil>", &verified);
        let html1 = render_html(&report);
        let html2 = render_html(&report);
        assert_eq!(html1.as_bytes(), html2.as_bytes());

        assert!(!html1.contains("<script>alert('xss')</script>"));
        assert!(!html1.contains("<img src=x"));
        assert!(!html1.contains("href=\"javascript:"));
        assert!(html1.contains(
            "&lt;script&gt;alert(&#x27;xss&#x27;)&lt;/script&gt; &amp; &quot;quotes&quot;"
        ));
        assert!(html1.contains("&lt;img src=x onerror=alert(1)&gt;"));
        assert!(html1.contains("source &lt;evil&gt;"));
        assert!(html1.contains("reason with &lt;b&gt;tag&lt;/b&gt; &amp; &#x27;quote&#x27;"));
        assert!(html1.contains(HTML_DRY_RUN_FOOTER));

        // Verify no external URLs are referenced for CSS/fonts/scripts.
        assert!(!html1.contains("https://cdn"));
        assert!(!html1.contains("<link "));
        assert!(!html1.contains("<script src="));

        // Verify footer reflects report.dry_run = false.
        report.dry_run = false;
        let non_dry = render_html(&report);
        assert!(!non_dry.contains(HTML_DRY_RUN_FOOTER));
        assert!(non_dry.contains("without --dry-run"));
    }

    #[test]
    fn write_reports_with_formats_writes_only_selected_files() {
        let report = sample_report();
        let dir = TempDir::new("selected-only");
        let written = write_reports_with_formats(
            &dir.path,
            &report,
            &[ReportFormat::Csv, ReportFormat::Html],
        )
        .expect("write csv + html");

        assert!(written.path_for(ReportFormat::Markdown).is_none());
        assert!(written.path_for(ReportFormat::Json).is_none());
        assert_eq!(
            written.path_for(ReportFormat::Csv),
            Some(dir.path.join(CSV_REPORT_FILE).as_path())
        );
        assert_eq!(
            written.path_for(ReportFormat::Html),
            Some(dir.path.join(HTML_REPORT_FILE).as_path())
        );

        assert!(!dir.path.join(MARKDOWN_REPORT_FILE).exists());
        assert!(!dir.path.join(JSON_REPORT_FILE).exists());
        assert!(dir.path.join(CSV_REPORT_FILE).is_file());
        assert!(dir.path.join(HTML_REPORT_FILE).is_file());
    }
}
