use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use night_shift::analyze_issues;
use night_shift::classify::RuleClassifier;
use night_shift::intake::fixture::FixtureSource;
use night_shift::intake::{FetchRequest, IssueSource};
use night_shift::model::{Category, Issue};
use night_shift::report::{
    render_csv, render_html, render_json, render_markdown, write_reports,
    write_reports_with_formats, MorningReport, ReportFormat, ReportSummary, CSV_REPORT_FILE,
    DRY_RUN_FOOTER, HTML_DRY_RUN_FOOTER, HTML_REPORT_FILE, JSON_REPORT_FILE, MARKDOWN_REPORT_FILE,
    REPORT_SCHEMA_VERSION,
};
use night_shift::verify::{verify_analyses, Status, SKIPPED_CLOSED_REASON};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock is after epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "night-shift-report-test-{label}-{}-{nanos}",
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

fn load_fixture_issues() -> Vec<Issue> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("issues.json");
    FixtureSource::new(path)
        .fetch(&FetchRequest::default())
        .expect("fixture loads")
        .issues
}

#[test]
fn fixture_verification_routes_every_issue_as_expected() {
    let issues = load_fixture_issues();
    let by_number: BTreeMap<u64, &Issue> = issues.iter().map(|i| (i.number, i)).collect();
    let analyses = analyze_issues(&issues, &RuleClassifier::new());
    let verified = verify_analyses(&issues, &analyses);

    let numbers: Vec<u64> = verified.iter().map(|v| v.issue.number).collect();
    assert_eq!(numbers, vec![101, 102, 103, 104, 105, 106]);

    let expected_categories = [
        (101, Category::Bug),
        (102, Category::Bug),
        (103, Category::Enhancement),
        (104, Category::Documentation),
        (106, Category::Performance),
    ];
    for (num, cat) in expected_categories {
        let item = verified.iter().find(|v| v.issue.number == num).unwrap();
        assert_eq!(item.classification.category, cat);
    }

    for num in [101, 102, 103, 104] {
        let item = verified.iter().find(|v| v.issue.number == num).unwrap();
        assert_eq!(item.status, Status::Suggested, "issue #{num}");
        assert!(
            item.reasons.is_empty(),
            "issue #{num} should have no reasons"
        );
        assert!(item.issue.html_url.starts_with("https://"));
        assert!(!item.classification.evidence.is_empty());
        for ev in &item.classification.evidence {
            assert!(!ev.quote.is_empty());
            assert!(ev.is_verbatim_in(by_number[&ev.issue_number]));
        }
    }

    let issue_102 = verified.iter().find(|v| v.issue.number == 102).unwrap();
    assert_eq!(issue_102.duplicates.len(), 1);
    let dup = &issue_102.duplicates[0];
    assert_eq!(dup.issue_number, 102);
    assert_eq!(dup.candidate_number, 101);
    assert!(dup.evidence.iter().any(|e| e.issue_number == 102));
    assert!(dup.evidence.iter().any(|e| e.issue_number == 101));
    dup.validate_against(by_number[&102], by_number[&101])
        .expect("verified duplicate evidence on both sides");

    let issue_105 = verified.iter().find(|v| v.issue.number == 105).unwrap();
    assert_eq!(issue_105.status, Status::NeedsHumanReview);
    assert_eq!(issue_105.classification.category, Category::Unknown);
    assert!(!issue_105.reasons.is_empty());

    let issue_106 = verified.iter().find(|v| v.issue.number == 106).unwrap();
    assert_eq!(issue_106.status, Status::SkippedClosed);
    assert_eq!(issue_106.reasons, vec![SKIPPED_CLOSED_REASON]);
    assert!(issue_106.duplicates.is_empty());
}

#[test]
fn fixture_morning_report_contains_required_content_and_excludes_closed_from_triage() {
    let issues = load_fixture_issues();
    let analyses = analyze_issues(&issues, &RuleClassifier::new());
    let verified = verify_analyses(&issues, &analyses);
    let report = MorningReport::from_verified("fixture fixtures/issues.json", &verified);

    assert_eq!(report.schema_version, REPORT_SCHEMA_VERSION);
    assert_eq!(
        report.summary,
        ReportSummary {
            issues_fetched: 6,
            suggested: 4,
            needs_review: 1,
            skipped: 1,
            duplicate_suggestions: 1,
        }
    );

    let suggested_nums: Vec<u64> = report.suggestions.iter().map(|i| i.issue.number).collect();
    assert_eq!(suggested_nums, vec![101, 102, 103, 104]);
    let review_nums: Vec<u64> = report.needs_review.iter().map(|i| i.issue.number).collect();
    assert_eq!(review_nums, vec![105]);
    let skipped_nums: Vec<u64> = report.skipped.iter().map(|i| i.issue.number).collect();
    assert_eq!(skipped_nums, vec![106]);

    let markdown = render_markdown(&report);
    for section in ["## Suggested", "## Needs human review", "## Skipped"] {
        assert!(markdown.contains(section), "missing section {section}");
    }
    assert!(markdown.contains(DRY_RUN_FOOTER));

    for item in &report.suggestions {
        assert!(
            markdown.contains(&item.issue.html_url),
            "missing URL for #{}",
            item.issue.number
        );
        for ev in &item.classification.evidence {
            assert!(
                markdown.contains(&format!("\"{}\"", ev.quote)),
                "missing quoted evidence {:?} for #{}",
                ev.quote,
                item.issue.number
            );
        }
    }

    let issue_102 = report
        .suggestions
        .iter()
        .find(|i| i.issue.number == 102)
        .unwrap();
    for ev in &issue_102.duplicates[0].evidence {
        assert!(
            markdown.contains(&format!("\"{}\"", ev.quote)),
            "missing duplicate evidence quote {:?}",
            ev.quote
        );
    }

    let json = render_json(&report).expect("json renders");
    let parsed: MorningReport = serde_json::from_str(&json).expect("json parses");
    assert_eq!(parsed, report);
}

#[test]
fn generating_reports_twice_produces_byte_identical_files() {
    let issues = load_fixture_issues();
    let analyses = analyze_issues(&issues, &RuleClassifier::new());
    let verified = verify_analyses(&issues, &analyses);
    let report = MorningReport::from_verified("fixture fixtures/issues.json", &verified);

    let dir_a = TempDir::new("determinism-a");
    let dir_b = TempDir::new("determinism-b");

    let written_a = write_reports(&dir_a.path, &report).expect("write report A");
    let written_b = write_reports(&dir_b.path, &report).expect("write report B");

    assert_eq!(
        written_a.markdown_path,
        dir_a.path.join(MARKDOWN_REPORT_FILE)
    );
    assert_eq!(written_a.json_path, dir_a.path.join(JSON_REPORT_FILE));

    let md_a = fs::read(&written_a.markdown_path).expect("read md A");
    let md_b = fs::read(&written_b.markdown_path).expect("read md B");
    assert_eq!(md_a, md_b);

    let json_a = fs::read(&written_a.json_path).expect("read json A");
    let json_b = fs::read(&written_b.json_path).expect("read json B");
    assert_eq!(json_a, json_b);
}

#[test]
fn csv_and_html_fixture_reports_are_deterministic_and_complete() {
    let issues = load_fixture_issues();
    let analyses = analyze_issues(&issues, &RuleClassifier::new());
    let verified = verify_analyses(&issues, &analyses);
    let report = MorningReport::from_verified("fixture fixtures/issues.json", &verified);

    let dir_a = TempDir::new("csv-html-a");
    let dir_b = TempDir::new("csv-html-b");
    let formats = [ReportFormat::Csv, ReportFormat::Html];

    let written_a = write_reports_with_formats(&dir_a.path, &report, &formats).expect("write A");
    let written_b = write_reports_with_formats(&dir_b.path, &report, &formats).expect("write B");

    assert!(written_a.path_for(ReportFormat::Markdown).is_none());
    assert!(written_a.path_for(ReportFormat::Json).is_none());
    assert!(!dir_a.path.join(MARKDOWN_REPORT_FILE).exists());
    assert!(!dir_a.path.join(JSON_REPORT_FILE).exists());

    let csv_a = fs::read(dir_a.path.join(CSV_REPORT_FILE)).expect("read csv A");
    let csv_b = fs::read(dir_b.path.join(CSV_REPORT_FILE)).expect("read csv B");
    assert_eq!(csv_a, csv_b);
    assert_eq!(written_a.csv_path, Some(dir_a.path.join(CSV_REPORT_FILE)));
    assert_eq!(written_b.csv_path, Some(dir_b.path.join(CSV_REPORT_FILE)));

    let csv_text = String::from_utf8(csv_a).expect("utf-8 csv");
    assert!(csv_text.contains("103,Add CSV export for the morning report"));

    let html_a = fs::read(dir_a.path.join(HTML_REPORT_FILE)).expect("read html A");
    let html_b = fs::read(dir_b.path.join(HTML_REPORT_FILE)).expect("read html B");
    assert_eq!(html_a, html_b);
    let html_text = String::from_utf8(html_a).expect("utf-8 html");
    assert!(html_text.contains(HTML_DRY_RUN_FOOTER));
    assert!(html_text.contains("Add CSV export for the morning report"));
    assert_eq!(render_csv(&report).unwrap(), csv_text);
    assert_eq!(render_html(&report), html_text);
}
