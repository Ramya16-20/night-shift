use std::fmt::Write as _;
use std::path::PathBuf;

use night_shift::analyze_issues;
use night_shift::classify::RuleClassifier;
use night_shift::intake::fixture::FixtureSource;
use night_shift::intake::{FetchRequest, IssueSource};
use night_shift::model::Issue;
use night_shift::report::{render_csv, render_html, render_json, render_markdown, MorningReport};
use night_shift::verify::verify_analyses;

const STABLE_SOURCE: &str = "fixture fixtures/issues.json";

fn load_fixture_issues() -> Vec<Issue> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("issues.json");
    FixtureSource::new(path)
        .fetch(&FetchRequest::default())
        .expect("fixture loads")
        .issues
}

fn build_fixture_report() -> (Vec<Issue>, Vec<night_shift::IssueAnalysis>, MorningReport) {
    let issues = load_fixture_issues();
    let analyses = analyze_issues(&issues, &RuleClassifier::new());
    let verified = verify_analyses(&issues, &analyses);
    let report = MorningReport::from_verified(STABLE_SOURCE, &verified);
    (issues, analyses, report)
}

#[test]
fn snapshot_fixture_report_markdown() {
    let (_, _, report) = build_fixture_report();
    let md1 = render_markdown(&report);
    let md2 = render_markdown(&report);
    assert_eq!(md1, md2, "markdown rendering must be deterministic");
    insta::assert_snapshot!("fixture_report_markdown", md1);
}

#[test]
fn snapshot_fixture_report_json() {
    let (_, _, report) = build_fixture_report();
    let json1 = render_json(&report).expect("json renders");
    let json2 = render_json(&report).expect("json renders");
    assert_eq!(json1, json2, "json rendering must be deterministic");
    insta::assert_snapshot!("fixture_report_json", json1);
}

#[test]
fn snapshot_fixture_report_csv() {
    let (_, _, report) = build_fixture_report();
    let csv1 = render_csv(&report).expect("csv renders");
    let csv2 = render_csv(&report).expect("csv renders");
    assert_eq!(csv1, csv2, "csv rendering must be deterministic");
    insta::assert_snapshot!("fixture_report_csv", csv1);
}

#[test]
fn snapshot_fixture_report_html() {
    let (_, _, report) = build_fixture_report();
    let html1 = render_html(&report);
    let html2 = render_html(&report);
    assert_eq!(html1, html2, "html rendering must be deterministic");
    insta::assert_snapshot!("fixture_report_html", html1);
}

#[test]
fn snapshot_fixture_classifications_and_duplicates() {
    let (_, analyses, _) = build_fixture_report();
    let mut summary = String::new();

    for analysis in &analyses {
        let c = &analysis.classification;
        let _ = writeln!(
            summary,
            "issue #{} category={} confidence={:.4}",
            c.issue_number, c.category, c.confidence
        );
        for ev in &c.evidence {
            let _ = writeln!(summary, "  evidence [{}]: {:?}", ev.field, ev.quote);
        }
        for dup in &analysis.duplicates {
            let _ = writeln!(
                summary,
                "  duplicate #{} -> #{} similarity={:.4} shared={}",
                dup.issue_number,
                dup.candidate_number,
                dup.similarity,
                dup.shared_terms.join(",")
            );
        }
    }

    insta::assert_snapshot!("fixture_classifications_and_duplicates", summary);
}
