use std::collections::BTreeMap;
use std::path::PathBuf;

use night_shift::analyze_issues;
use night_shift::classify::{Classifier, RuleClassifier};
use night_shift::duplicates::{suggest_duplicates, DUPLICATE_THRESHOLD};
use night_shift::intake::fixture::FixtureSource;
use night_shift::intake::{FetchRequest, IssueSource};
use night_shift::model::{Category, Evidence, EvidenceField, Issue};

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
fn fixture_classifications_match_expected_categories_and_confidence_bounds() {
    let issues = load_fixture_issues();
    let classifier = RuleClassifier::new();

    let expected = [
        (101, Category::Bug),
        (102, Category::Bug),
        (103, Category::Enhancement),
        (104, Category::Documentation),
        (105, Category::Unknown),
        (106, Category::Performance),
    ];

    for (number, expected_category) in expected {
        let issue = issues
            .iter()
            .find(|i| i.number == number)
            .expect("fixture issue exists");
        let classification = classifier.classify(issue);
        assert_eq!(classification.issue_number, number);
        assert_eq!(
            classification.category, expected_category,
            "unexpected category for #{number}: {classification:?}"
        );
        assert!(classification.confidence.is_finite());
        assert!(
            (0.0..1.0).contains(&classification.confidence),
            "confidence must be in [0.0, 1.0) for #{number}: {}",
            classification.confidence
        );

        if expected_category == Category::Unknown {
            assert!(
                classification.confidence < 0.4,
                "vague issue #{number} should have confidence < 0.4, got {}",
                classification.confidence
            );
            assert!(
                classification.confidence <= 0.25,
                "vague issue #{number} should have confidence <= 0.25, got {}",
                classification.confidence
            );
        } else {
            assert!(
                classification.confidence >= 0.6,
                "issue #{number} should have confidence >= 0.6, got {}",
                classification.confidence
            );
            assert!(
                !classification.evidence.is_empty(),
                "non-unknown issue #{number} must include evidence"
            );
        }

        classification
            .validate_against(issue)
            .expect("all evidence quotes must be verbatim substrings");
    }
}

#[test]
fn fixture_duplicate_suggestions_only_flag_102_as_duplicate_of_101() {
    let issues = load_fixture_issues();
    let suggestions = suggest_duplicates(&issues);

    assert_eq!(
        suggestions.len(),
        1,
        "expected only 102 -> 101, got: {suggestions:?}"
    );

    let s = &suggestions[0];
    assert_eq!(s.issue_number, 102);
    assert_eq!(s.candidate_number, 101);
    assert!(s.similarity >= DUPLICATE_THRESHOLD && s.similarity <= 1.0);
    assert!(s.similarity.is_finite());
    assert!(!s.shared_terms.is_empty());

    let issue_102 = issues.iter().find(|i| i.number == 102).unwrap();
    let issue_101 = issues.iter().find(|i| i.number == 101).unwrap();
    s.validate_against(issue_102, issue_101)
        .expect("duplicate suggestion must cite verbatim evidence from both sides");

    // Verify expected stemmed shared terms are present (e.g. crash/crashes, report/reports, save/saving).
    for term in ["crash", "report", "save", "filter", "overdue"] {
        assert!(
            s.shared_terms.iter().any(|t| t == term),
            "expected shared term '{term}' in {:?}",
            s.shared_terms
        );
    }
}

#[test]
fn analyze_issues_is_deterministic_regardless_of_input_order() {
    let issues = load_fixture_issues();
    let mut reversed = issues.clone();
    reversed.reverse();

    let classifier = RuleClassifier::new();
    let forward = analyze_issues(&issues, &classifier);
    let backward = analyze_issues(&reversed, &classifier);

    assert_eq!(forward, backward);
    let numbers: Vec<u64> = forward
        .iter()
        .map(|a| a.classification.issue_number)
        .collect();
    assert_eq!(numbers, vec![101, 102, 103, 104, 105, 106]);

    let by_num: BTreeMap<u64, &Issue> = issues.iter().map(|i| (i.number, i)).collect();
    for analysis in &forward {
        let issue = by_num[&analysis.classification.issue_number];
        analysis
            .classification
            .validate_against(issue)
            .expect("valid classification");
        for dup in &analysis.duplicates {
            let cand = by_num[&dup.candidate_number];
            dup.validate_against(issue, cand)
                .expect("valid duplicate suggestion");
        }
    }
}

#[test]
fn model_types_serialize_with_stable_snake_case_json() {
    let issues = load_fixture_issues();
    let analyses = analyze_issues(&issues, &RuleClassifier::new());

    let json = serde_json::to_string(&analyses).expect("serializes cleanly");
    let roundtrip: Vec<night_shift::IssueAnalysis> =
        serde_json::from_str(&json).expect("deserializes cleanly");
    assert_eq!(analyses, roundtrip);

    assert_eq!(
        serde_json::to_string(&Category::Documentation).unwrap(),
        "\"documentation\""
    );
    assert_eq!(
        serde_json::to_string(&Category::Unknown).unwrap(),
        "\"unknown\""
    );
    assert_eq!(
        serde_json::to_string(&EvidenceField::Labels).unwrap(),
        "\"labels\""
    );

    let fabricated = Evidence::new(101, EvidenceField::Title, "nonexistent quote");
    assert!(!fabricated.is_verbatim_in(&issues[0]));
    let wrong_case = Evidence::new(101, EvidenceField::Title, "crash");
    assert!(!wrong_case.is_verbatim_in(&issues[0]));
}
