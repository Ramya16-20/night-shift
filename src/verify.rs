//! Verification and human-review routing for issue triage analysis results.
//!
//! Before anything enters a morning report as an automatic suggestion, each
//! classification and duplicate suggestion is checked against the original
//! dataset:
//!
//! - Every evidence entry must reference an existing issue and quote a
//!   non-empty verbatim substring of the cited field (`title`, `body`, or an
//!   exact entry in `labels`).
//! - Confidence and similarity scores must be finite and within `0.0..=1.0`.
//! - Automatic suggestions require a non-[`Category::Unknown`] category, at
//!   least one valid evidence citation, and confidence at least
//!   [`MIN_CLASSIFICATION_CONFIDENCE`].
//! - Duplicate candidates must exist in the dataset, differ from the issue
//!   being triaged, have `candidate_number < issue_number`, meet
//!   [`MIN_DUPLICATE_SIMILARITY`], and carry valid verbatim evidence from both
//!   issues. Invalid duplicate suggestions are dropped and a human-review
//!   reason is recorded so the issue is never silently promoted.
//! - Closed issues (`state == "closed"`) are skipped with reason
//!   [`SKIPPED_CLOSED_REASON`].

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::duplicates::DUPLICATE_THRESHOLD;
use crate::model::{Category, Classification, DuplicateSuggestion, Evidence, Issue};
use crate::IssueAnalysis;

/// Minimum classification confidence required to emit an automatic suggestion.
pub const MIN_CLASSIFICATION_CONFIDENCE: f64 = 0.6;

/// Minimum duplicate similarity score required to keep a duplicate suggestion.
pub const MIN_DUPLICATE_SIMILARITY: f64 = DUPLICATE_THRESHOLD;

/// Reason recorded when an issue is skipped because it is already closed.
pub const SKIPPED_CLOSED_REASON: &str = "issue is closed";

/// Policy thresholds applied during verification and human-review routing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VerificationPolicy {
    /// Minimum classification confidence required for an automatic suggestion.
    pub min_confidence: f64,
    /// Minimum duplicate similarity score required to keep a duplicate suggestion.
    pub min_duplicate_similarity: f64,
}

impl Default for VerificationPolicy {
    fn default() -> Self {
        Self {
            min_confidence: MIN_CLASSIFICATION_CONFIDENCE,
            min_duplicate_similarity: MIN_DUPLICATE_SIMILARITY,
        }
    }
}

impl VerificationPolicy {
    /// Build a [`VerificationPolicy`] from loaded configuration.
    pub fn from_config(config: &Config) -> Self {
        Self {
            min_confidence: config.classifier.min_confidence,
            min_duplicate_similarity: config.duplicates.threshold,
        }
    }
}

/// Routing decision produced for a single issue after verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Passed all evidence and policy checks and may be suggested for approval.
    Suggested,
    /// Requires human review because of uncertainty or failed verification checks.
    NeedsHumanReview,
    /// Skipped from triage because the issue is closed.
    SkippedClosed,
}

impl Status {
    /// Stable lowercase snake_case name matching JSON serialization.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Suggested => "suggested",
            Self::NeedsHumanReview => "needs_human_review",
            Self::SkippedClosed => "skipped_closed",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Verified triage outcome for a single issue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerifiedIssue {
    pub issue: Issue,
    pub status: Status,
    pub classification: Classification,
    pub duplicates: Vec<DuplicateSuggestion>,
    pub reasons: Vec<String>,
}

/// Verify all analysis results against `issues` using default policy thresholds
/// and sort deterministically by ascending `issue.number`.
pub fn verify_analyses(issues: &[Issue], analyses: &[IssueAnalysis]) -> Vec<VerifiedIssue> {
    verify_analyses_with_policy(issues, analyses, &VerificationPolicy::default())
}

/// Verify all analysis results against `issues` using `policy` thresholds
/// and sort deterministically by ascending `issue.number`.
pub fn verify_analyses_with_policy(
    issues: &[Issue],
    analyses: &[IssueAnalysis],
    policy: &VerificationPolicy,
) -> Vec<VerifiedIssue> {
    let issues_by_number: BTreeMap<u64, &Issue> =
        issues.iter().map(|issue| (issue.number, issue)).collect();
    let analyses_by_number: BTreeMap<u64, &IssueAnalysis> = analyses
        .iter()
        .map(|analysis| (analysis.classification.issue_number, analysis))
        .collect();

    issues_by_number
        .values()
        .map(|issue| match analyses_by_number.get(&issue.number) {
            Some(analysis) => verify_issue_with_policy(issue, analysis, &issues_by_number, policy),
            None => {
                let fallback = Classification {
                    issue_number: issue.number,
                    category: Category::Unknown,
                    confidence: 0.0,
                    evidence: Vec::new(),
                };
                if issue.state == "closed" {
                    VerifiedIssue {
                        issue: (*issue).clone(),
                        status: Status::SkippedClosed,
                        classification: fallback,
                        duplicates: Vec::new(),
                        reasons: vec![SKIPPED_CLOSED_REASON.to_string()],
                    }
                } else {
                    VerifiedIssue {
                        issue: (*issue).clone(),
                        status: Status::NeedsHumanReview,
                        classification: fallback,
                        duplicates: Vec::new(),
                        reasons: vec![format!(
                            "missing analysis result for issue #{}",
                            issue.number
                        )],
                    }
                }
            }
        })
        .collect()
}

/// Verify a single issue's analysis against the full dataset lookup map using
/// default policy thresholds.
///
/// Closed issues always return [`Status::SkippedClosed`] with reason
/// [`SKIPPED_CLOSED_REASON`] and no duplicate suggestions.
pub fn verify_issue(
    issue: &Issue,
    analysis: &IssueAnalysis,
    issues_by_number: &BTreeMap<u64, &Issue>,
) -> VerifiedIssue {
    verify_issue_with_policy(
        issue,
        analysis,
        issues_by_number,
        &VerificationPolicy::default(),
    )
}

/// Verify a single issue's analysis against the full dataset lookup map using
/// explicit `policy` thresholds.
///
/// Closed issues always return [`Status::SkippedClosed`] with reason
/// [`SKIPPED_CLOSED_REASON`] and no duplicate suggestions.
pub fn verify_issue_with_policy(
    issue: &Issue,
    analysis: &IssueAnalysis,
    issues_by_number: &BTreeMap<u64, &Issue>,
    policy: &VerificationPolicy,
) -> VerifiedIssue {
    if issue.state == "closed" {
        return VerifiedIssue {
            issue: issue.clone(),
            status: Status::SkippedClosed,
            classification: analysis.classification.clone(),
            duplicates: Vec::new(),
            reasons: vec![SKIPPED_CLOSED_REASON.to_string()],
        };
    }

    let mut reasons = Vec::new();
    verify_classification(
        issue,
        &analysis.classification,
        issues_by_number,
        policy,
        &mut reasons,
    );

    let mut verified_duplicates = Vec::new();
    for suggestion in &analysis.duplicates {
        match verify_duplicate(issue, suggestion, issues_by_number, policy) {
            Ok(()) => verified_duplicates.push(suggestion.clone()),
            Err(dup_reasons) => reasons.extend(dup_reasons),
        }
    }

    let status = if reasons.is_empty() {
        Status::Suggested
    } else {
        Status::NeedsHumanReview
    };

    VerifiedIssue {
        issue: issue.clone(),
        status,
        classification: analysis.classification.clone(),
        duplicates: verified_duplicates,
        reasons,
    }
}

fn verify_classification(
    issue: &Issue,
    classification: &Classification,
    issues_by_number: &BTreeMap<u64, &Issue>,
    policy: &VerificationPolicy,
    reasons: &mut Vec<String>,
) {
    if classification.issue_number != issue.number {
        reasons.push(format!(
            "classification issue_number #{} does not match issue #{}",
            classification.issue_number, issue.number
        ));
    }

    if !classification.confidence.is_finite() || !(0.0..=1.0).contains(&classification.confidence) {
        reasons.push(format!(
            "classification confidence {} is out of bounds (must be finite in 0.0..=1.0)",
            classification.confidence
        ));
    } else if classification.confidence < policy.min_confidence {
        reasons.push(format!(
            "classification confidence {:.2} is below minimum threshold {:.2}",
            classification.confidence, policy.min_confidence
        ));
    }

    if classification.category == Category::Unknown {
        reasons.push("classification category is unknown".to_string());
    }

    if classification.evidence.is_empty() {
        reasons.push("classification has no evidence citations".to_string());
    }

    for evidence in &classification.evidence {
        if let Some(reason) = verify_evidence_entry(evidence, "classification", issues_by_number) {
            reasons.push(reason);
        } else if evidence.issue_number != issue.number {
            reasons.push(format!(
                "classification evidence cites issue #{} instead of issue #{}",
                evidence.issue_number, issue.number
            ));
        }
    }
}

fn verify_duplicate(
    issue: &Issue,
    suggestion: &DuplicateSuggestion,
    issues_by_number: &BTreeMap<u64, &Issue>,
    policy: &VerificationPolicy,
) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let label = format!(
        "duplicate suggestion #{} -> #{}",
        suggestion.issue_number, suggestion.candidate_number
    );

    if suggestion.issue_number != issue.number {
        errors.push(format!(
            "{label} dropped: issue_number #{} does not match issue #{}",
            suggestion.issue_number, issue.number
        ));
    }

    let candidate = issues_by_number.get(&suggestion.candidate_number).copied();
    if candidate.is_none() {
        errors.push(format!(
            "{label} dropped: candidate issue #{} does not exist in dataset",
            suggestion.candidate_number
        ));
    }

    if suggestion.candidate_number == issue.number {
        errors.push(format!(
            "{label} dropped: issue cannot be a duplicate of itself"
        ));
    } else if suggestion.candidate_number > issue.number {
        errors.push(format!(
            "{label} dropped: candidate #{} is not earlier than issue #{}",
            suggestion.candidate_number, issue.number
        ));
    }

    if !suggestion.similarity.is_finite() || !(0.0..=1.0).contains(&suggestion.similarity) {
        errors.push(format!(
            "{label} dropped: similarity {} is out of bounds (must be finite in 0.0..=1.0)",
            suggestion.similarity
        ));
    } else if suggestion.similarity < policy.min_duplicate_similarity {
        errors.push(format!(
            "{label} dropped: similarity {:.2} is below minimum threshold {:.2}",
            suggestion.similarity, policy.min_duplicate_similarity
        ));
    }

    if suggestion
        .shared_terms
        .windows(2)
        .any(|pair| pair[0] >= pair[1])
    {
        errors.push(format!(
            "{label} dropped: shared_terms must be sorted and unique"
        ));
    }

    let mut cited_issue = false;
    let mut cited_candidate = false;

    for evidence in &suggestion.evidence {
        if let Some(reason) = verify_evidence_entry(evidence, "duplicate", issues_by_number) {
            errors.push(format!("{label} dropped: {reason}"));
            continue;
        }
        if evidence.issue_number == issue.number {
            cited_issue = true;
        } else if evidence.issue_number == suggestion.candidate_number {
            cited_candidate = true;
        } else {
            errors.push(format!(
                "{label} dropped: duplicate evidence cites unrelated issue #{}",
                evidence.issue_number
            ));
        }
    }

    if !cited_issue {
        errors.push(format!(
            "{label} dropped: missing valid verbatim evidence for issue #{}",
            issue.number
        ));
    }
    if !cited_candidate {
        errors.push(format!(
            "{label} dropped: missing valid verbatim evidence for candidate #{}",
            suggestion.candidate_number
        ));
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn verify_evidence_entry(
    evidence: &Evidence,
    context: &str,
    issues_by_number: &BTreeMap<u64, &Issue>,
) -> Option<String> {
    if evidence.quote.is_empty() {
        return Some(format!(
            "{context} evidence for issue #{} field '{}' is empty",
            evidence.issue_number, evidence.field
        ));
    }

    let Some(target) = issues_by_number.get(&evidence.issue_number) else {
        return Some(format!(
            "{context} evidence references unknown issue #{}",
            evidence.issue_number
        ));
    };

    if !evidence.is_verbatim_in(target) {
        return Some(format!(
            "{context} evidence quote {:?} is not a verbatim match in issue #{} field '{}'",
            evidence.quote, evidence.issue_number, evidence.field
        ));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EvidenceField;

    fn make_issue(number: u64, title: &str, body: &str, labels: &[&str], state: &str) -> Issue {
        Issue {
            number,
            title: title.to_string(),
            body: body.to_string(),
            state: state.to_string(),
            author: "tester".to_string(),
            labels: labels.iter().map(|s| (*s).to_string()).collect(),
            created_at: "2026-01-15T00:00:00Z".to_string(),
            updated_at: "2026-01-15T00:00:00Z".to_string(),
            comments: 0,
            html_url: format!("https://github.com/example/repo/issues/{number}"),
        }
    }

    fn valid_classification(number: u64, quote: &str) -> Classification {
        Classification {
            issue_number: number,
            category: Category::Bug,
            confidence: 0.85,
            evidence: vec![Evidence::new(number, EvidenceField::Title, quote)],
        }
    }

    fn valid_duplicate(issue: u64, candidate: u64, iq: &str, cq: &str) -> DuplicateSuggestion {
        DuplicateSuggestion {
            issue_number: issue,
            candidate_number: candidate,
            similarity: 0.50,
            shared_terms: vec!["crash".to_string(), "report".to_string()],
            evidence: vec![
                Evidence::new(issue, EvidenceField::Title, iq),
                Evidence::new(candidate, EvidenceField::Title, cq),
            ],
        }
    }

    fn map_of(issues: &[Issue]) -> BTreeMap<u64, &Issue> {
        issues.iter().map(|i| (i.number, i)).collect()
    }

    #[test]
    fn valid_classification_and_duplicate_pass_verification() {
        let issues = vec![
            make_issue(1, "Crash saving report", "Panic in view", &["bug"], "open"),
            make_issue(
                2,
                "Crash saving report again",
                "Same panic",
                &["bug"],
                "open",
            ),
        ];
        let analysis = IssueAnalysis {
            classification: valid_classification(2, "Crash saving report"),
            duplicates: vec![valid_duplicate(
                2,
                1,
                "Crash saving report",
                "Crash saving report",
            )],
        };

        let verified = verify_issue(&issues[1], &analysis, &map_of(&issues));
        assert_eq!(verified.status, Status::Suggested);
        assert!(verified.reasons.is_empty());
        assert_eq!(verified.duplicates.len(), 1);
    }

    #[test]
    fn fabricated_wrong_field_wrong_issue_and_empty_quotes_fail() {
        let issues = vec![
            make_issue(1, "Alpha title", "Alpha body text", &["bug"], "open"),
            make_issue(2, "Beta title", "Beta body text", &["enhancement"], "open"),
        ];
        let map = map_of(&issues);

        for (bad_evidence, expected_fragment) in [
            (
                Evidence::new(2, EvidenceField::Title, "fabricated phrase"),
                "not a verbatim match",
            ),
            (
                Evidence::new(2, EvidenceField::Title, "Beta body text"),
                "not a verbatim match",
            ),
            (
                Evidence::new(2, EvidenceField::Labels, "enh"),
                "not a verbatim match",
            ),
            (
                Evidence::new(1, EvidenceField::Title, "Alpha title"),
                "cites issue #1 instead of issue #2",
            ),
            (
                Evidence::new(999, EvidenceField::Title, "Ghost"),
                "unknown issue #999",
            ),
            (Evidence::new(2, EvidenceField::Body, ""), "is empty"),
        ] {
            let mut clf = valid_classification(2, "Beta title");
            clf.evidence = vec![bad_evidence];
            let analysis = IssueAnalysis {
                classification: clf,
                duplicates: Vec::new(),
            };
            let verified = verify_issue(&issues[1], &analysis, &map);
            assert_eq!(verified.status, Status::NeedsHumanReview);
            assert!(
                verified
                    .reasons
                    .iter()
                    .any(|r| r.contains(expected_fragment)),
                "expected reason containing {expected_fragment:?}, got {:?}",
                verified.reasons
            );
        }
    }

    #[test]
    fn out_of_range_nan_low_confidence_unknown_and_no_evidence_route_to_review() {
        let issues = vec![make_issue(
            1,
            "Crash saving report",
            "Details here",
            &["bug"],
            "open",
        )];
        let map = map_of(&issues);

        for bad_conf in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 1.01] {
            let mut clf = valid_classification(1, "Crash");
            clf.confidence = bad_conf;
            let verified = verify_issue(
                &issues[0],
                &IssueAnalysis {
                    classification: clf,
                    duplicates: Vec::new(),
                },
                &map,
            );
            assert_eq!(verified.status, Status::NeedsHumanReview);
            assert!(verified.reasons.iter().any(|r| r.contains("out of bounds")));
        }

        let mut low = valid_classification(1, "Crash");
        low.confidence = MIN_CLASSIFICATION_CONFIDENCE - 0.01;
        let verified = verify_issue(
            &issues[0],
            &IssueAnalysis {
                classification: low,
                duplicates: Vec::new(),
            },
            &map,
        );
        assert_eq!(verified.status, Status::NeedsHumanReview);
        assert!(verified
            .reasons
            .iter()
            .any(|r| r.contains("below minimum threshold")));

        let mut unknown = valid_classification(1, "Crash");
        unknown.category = Category::Unknown;
        let verified = verify_issue(
            &issues[0],
            &IssueAnalysis {
                classification: unknown,
                duplicates: Vec::new(),
            },
            &map,
        );
        assert_eq!(verified.status, Status::NeedsHumanReview);
        assert!(verified.reasons.iter().any(|r| r.contains("unknown")));

        let mut no_ev = valid_classification(1, "Crash");
        no_ev.evidence.clear();
        let verified = verify_issue(
            &issues[0],
            &IssueAnalysis {
                classification: no_ev,
                duplicates: Vec::new(),
            },
            &map,
        );
        assert_eq!(verified.status, Status::NeedsHumanReview);
        assert!(verified.reasons.iter().any(|r| r.contains("no evidence")));
    }

    #[test]
    fn invalid_duplicates_are_dropped_and_route_issue_to_review() {
        let issues = vec![
            make_issue(1, "Crash report", "Panic", &[], "open"),
            make_issue(2, "Crash report again", "Panic", &[], "open"),
            make_issue(3, "Later crash report", "Panic", &[], "open"),
        ];
        let map = map_of(&issues);

        let bad_cases: Vec<(DuplicateSuggestion, &str)> = vec![
            (
                DuplicateSuggestion {
                    similarity: f64::NAN,
                    ..valid_duplicate(2, 1, "Crash", "Crash")
                },
                "out of bounds",
            ),
            (
                DuplicateSuggestion {
                    similarity: 1.5,
                    ..valid_duplicate(2, 1, "Crash", "Crash")
                },
                "out of bounds",
            ),
            (
                DuplicateSuggestion {
                    similarity: MIN_DUPLICATE_SIMILARITY - 0.01,
                    ..valid_duplicate(2, 1, "Crash", "Crash")
                },
                "below minimum threshold",
            ),
            (
                valid_duplicate(2, 2, "Crash", "Crash"),
                "duplicate of itself",
            ),
            (
                valid_duplicate(2, 3, "Crash", "Later"),
                "not earlier than issue #2",
            ),
            (
                valid_duplicate(2, 99, "Crash", "Missing"),
                "does not exist in dataset",
            ),
            (
                DuplicateSuggestion {
                    evidence: vec![
                        Evidence::new(2, EvidenceField::Title, "fabricated"),
                        Evidence::new(1, EvidenceField::Title, "Crash"),
                    ],
                    ..valid_duplicate(2, 1, "Crash", "Crash")
                },
                "not a verbatim match",
            ),
            (
                DuplicateSuggestion {
                    evidence: vec![Evidence::new(2, EvidenceField::Title, "Crash")],
                    ..valid_duplicate(2, 1, "Crash", "Crash")
                },
                "missing valid verbatim evidence for candidate #1",
            ),
            (
                DuplicateSuggestion {
                    evidence: vec![
                        Evidence::new(2, EvidenceField::Title, "Crash"),
                        Evidence::new(1, EvidenceField::Title, "Crash"),
                        Evidence::new(3, EvidenceField::Title, "Later"),
                    ],
                    ..valid_duplicate(2, 1, "Crash", "Crash")
                },
                "unrelated issue #3",
            ),
        ];

        for (bad_dup, expected_fragment) in bad_cases {
            let analysis = IssueAnalysis {
                classification: valid_classification(2, "Crash report"),
                duplicates: vec![bad_dup],
            };
            let verified = verify_issue(&issues[1], &analysis, &map);
            assert_eq!(verified.status, Status::NeedsHumanReview);
            assert!(
                verified.duplicates.is_empty(),
                "invalid duplicate suggestion must be dropped"
            );
            assert!(
                verified
                    .reasons
                    .iter()
                    .any(|r| r.contains(expected_fragment)),
                "expected reason containing {expected_fragment:?}, got {:?}",
                verified.reasons
            );
        }
    }

    #[test]
    fn closed_issue_is_skipped_even_when_analysis_is_clean() {
        let issues = vec![
            make_issue(1, "Old crash", "Old panic", &["bug"], "open"),
            make_issue(2, "Closed crash", "Closed panic", &["bug"], "closed"),
        ];
        let analysis = IssueAnalysis {
            classification: valid_classification(2, "Closed crash"),
            duplicates: vec![valid_duplicate(2, 1, "Closed crash", "Old crash")],
        };

        let verified = verify_issue(&issues[1], &analysis, &map_of(&issues));
        assert_eq!(verified.status, Status::SkippedClosed);
        assert_eq!(verified.reasons, vec![SKIPPED_CLOSED_REASON]);
        assert!(verified.duplicates.is_empty());
        assert_eq!(verified.classification.category, Category::Bug);
    }

    #[test]
    fn verification_policy_thresholds_change_routing_and_duplicates() {
        let issues = vec![
            make_issue(1, "Crash report", "Panic", &["bug"], "open"),
            make_issue(2, "Crash report again", "Panic", &["bug"], "open"),
        ];
        let map = map_of(&issues);
        let mut clf = valid_classification(2, "Crash report");
        clf.confidence = 0.70;
        let dup = DuplicateSuggestion {
            similarity: 0.45,
            ..valid_duplicate(2, 1, "Crash report", "Crash report")
        };
        let analysis = IssueAnalysis {
            classification: clf,
            duplicates: vec![dup],
        };

        let permissive = VerificationPolicy {
            min_confidence: 0.65,
            min_duplicate_similarity: 0.40,
        };
        let ok = verify_issue_with_policy(&issues[1], &analysis, &map, &permissive);
        assert_eq!(ok.status, Status::Suggested);
        assert_eq!(ok.duplicates.len(), 1);

        let strict_conf = VerificationPolicy {
            min_confidence: 0.75,
            min_duplicate_similarity: 0.40,
        };
        let low_conf = verify_issue_with_policy(&issues[1], &analysis, &map, &strict_conf);
        assert_eq!(low_conf.status, Status::NeedsHumanReview);
        assert_eq!(low_conf.duplicates.len(), 1);
        assert!(low_conf
            .reasons
            .iter()
            .any(|r| r.contains("below minimum threshold 0.75")));

        let strict_dup = VerificationPolicy {
            min_confidence: 0.65,
            min_duplicate_similarity: 0.50,
        };
        let dropped_dup = verify_issue_with_policy(&issues[1], &analysis, &map, &strict_dup);
        assert_eq!(dropped_dup.status, Status::NeedsHumanReview);
        assert!(dropped_dup.duplicates.is_empty());
        assert!(dropped_dup
            .reasons
            .iter()
            .any(|r| r.contains("below minimum threshold 0.50")));
    }
}
