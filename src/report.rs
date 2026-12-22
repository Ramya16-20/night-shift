//! Deterministic morning report generation in Markdown and JSON formats.
//!
//! Reports contain no wall-clock timestamps or random identifiers: given
//! identical inputs, [`render_markdown`] and [`render_json`] produce
//! byte-for-byte identical output.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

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

/// Footer notice included at the end of every Markdown morning report.
pub const DRY_RUN_FOOTER: &str =
    "Dry-run: no GitHub changes were made, and all suggestions require human approval.";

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
/// rendered to `report.md`.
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenReports {
    pub markdown_path: PathBuf,
    pub json_path: PathBuf,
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

/// Create `out_dir` if needed and write `report.md` and `report.json`.
pub fn write_reports(
    out_dir: &Path,
    report: &MorningReport,
) -> Result<WrittenReports, ReportError> {
    fs::create_dir_all(out_dir).map_err(|source| ReportError::Io {
        path: out_dir.to_path_buf(),
        source,
    })?;

    let markdown = render_markdown(report);
    let json = render_json(report)?;

    let markdown_path = out_dir.join(MARKDOWN_REPORT_FILE);
    let json_path = out_dir.join(JSON_REPORT_FILE);

    fs::write(&markdown_path, markdown.as_bytes()).map_err(|source| ReportError::Io {
        path: markdown_path.clone(),
        source,
    })?;
    fs::write(&json_path, json.as_bytes()).map_err(|source| ReportError::Io {
        path: json_path.clone(),
        source,
    })?;

    Ok(WrittenReports {
        markdown_path,
        json_path,
    })
}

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
}
