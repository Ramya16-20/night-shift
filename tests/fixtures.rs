use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("issues.json")
}

fn load_fixture() -> Value {
    let raw = fs::read_to_string(fixture_path()).expect("fixtures/issues.json is readable");
    serde_json::from_str(&raw).expect("fixtures/issues.json is valid JSON")
}

#[test]
fn issue_fixture_is_a_nonempty_array() {
    let fixture = load_fixture();
    let issues = fixture.as_array().expect("fixture root is an array");
    assert!(issues.len() >= 4, "fixture should cover several cases");
}

#[test]
fn every_fixture_issue_has_the_expected_schema() {
    let fixture = load_fixture();
    let issues = fixture.as_array().expect("fixture root is an array");
    let mut numbers = HashSet::new();

    for issue in issues {
        let object = issue.as_object().expect("each issue is an object");

        for field in [
            "number",
            "title",
            "body",
            "state",
            "author",
            "labels",
            "created_at",
            "updated_at",
            "comments",
            "html_url",
        ] {
            assert!(
                object.contains_key(field),
                "issue is missing field '{field}'"
            );
        }

        let number = object["number"]
            .as_u64()
            .expect("issue number is an unsigned integer");
        assert!(number > 0, "issue number must be positive");
        assert!(numbers.insert(number), "issue numbers must be unique");

        for field in ["title", "body", "author", "created_at", "updated_at", "html_url"] {
            let value = object[field]
                .as_str()
                .unwrap_or_else(|| panic!("issue {number} field '{field}' is a string"));
            assert!(
                !value.trim().is_empty(),
                "issue {number} field '{field}' must not be empty"
            );
        }

        assert!(
            matches!(object["state"].as_str(), Some("open") | Some("closed")),
            "issue {number} state must be open or closed"
        );

        let labels = object["labels"]
            .as_array()
            .unwrap_or_else(|| panic!("issue {number} labels is an array"));
        for label in labels {
            let label = label
                .as_str()
                .unwrap_or_else(|| panic!("issue {number} labels are strings"));
            assert!(!label.trim().is_empty(), "issue {number} has empty label");
        }

        assert!(
            object["comments"].is_u64(),
            "issue {number} comments is an unsigned integer"
        );
        assert!(
            object["html_url"]
                .as_str()
                .map_or(false, |url| url.starts_with("https://")),
            "issue {number} html_url is an https URL"
        );
    }
}

#[test]
fn fixture_contains_duplicate_candidates_and_an_unclear_issue() {
    let fixture = load_fixture();
    let issues = fixture.as_array().expect("fixture root is an array");

    let crash_issues = issues
        .iter()
        .filter(|issue| {
            issue["title"]
                .as_str()
                .map_or(false, |title| title.to_lowercase().contains("crash"))
                && issue["body"]
                    .as_str()
                    .map_or(false, |body| body.to_lowercase().contains("overdue"))
        })
        .count();
    assert!(
        crash_issues >= 2,
        "fixture should include at least two similar crash reports"
    );

    let has_unlabeled_issue = issues.iter().any(|issue| {
        issue["labels"]
            .as_array()
            .map_or(false, |labels| labels.is_empty())
    });
    assert!(
        has_unlabeled_issue,
        "fixture should include an unlabeled issue for later classification tests"
    );
}

#[test]
fn fixture_covers_the_documented_case_mix() {
    let fixture = load_fixture();
    let issues = fixture.as_array().expect("fixture root is an array");

    let has_label = |issue: &Value, expected: &str| {
        issue["labels"].as_array().map_or(false, |labels| {
            labels
                .iter()
                .any(|label| label.as_str() == Some(expected))
        })
    };

    assert!(
        issues
            .iter()
            .any(|issue| has_label(issue, "enhancement")),
        "fixture should include a feature request"
    );
    assert!(
        issues
            .iter()
            .any(|issue| has_label(issue, "documentation")),
        "fixture should include a documentation bug"
    );
    assert!(
        issues.iter().any(|issue| {
            issue["state"].as_str() == Some("closed") && has_label(issue, "performance")
        }),
        "fixture should include a closed performance issue"
    );
}
