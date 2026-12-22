//! Deterministic offline duplicate-suggestion detection.
//!
//! Each issue is compared only against earlier issues (strictly smaller
//! `issue.number`) after sorting the input by ascending issue number, so input
//! ordering never changes results. Self-matches and forward-references are never
//! emitted.
//!
//! Both `open` and `closed` issues may participate as targets or candidates at
//! this stage; deciding how to route duplicates of closed issues is left to
//! reporting/human-review in a later issue.
//!
//! ## Similarity formula
//!
//! Each issue is converted into a weighted map of unique normalized terms
//! (using [`crate::normalize::normalize_token_set`]):
//!
//! - If a term appears in `title`, its weight is [`TITLE_TERM_WEIGHT`] (`2.0`).
//! - Otherwise, if it appears in `body`, its weight is [`BODY_TERM_WEIGHT`] (`1.0`).
//!
//! Given weighted maps `A` and `B`, weighted Jaccard similarity is:
//!
//! ```text
//! numerator   = sum_{t in A ∩ B} min(w_A(t), w_B(t))
//! denominator = sum_{t in A ∪ B} max(w_A(t), w_B(t))
//! similarity  = if denominator == 0.0 { 0.0 } else { numerator / denominator }
//! ```
//!
//! Cross-field matches (for example a term in issue #101's body that appears in
//! issue #102's title) are captured naturally while still weighting titles higher
//! than bodies.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{DuplicateSuggestion, Evidence, EvidenceField, Issue};
use crate::normalize::normalize_token_set;

/// Weight assigned to a normalized term appearing in an issue title.
pub const TITLE_TERM_WEIGHT: f64 = 2.0;
/// Weight assigned to a normalized term appearing only in an issue body.
pub const BODY_TERM_WEIGHT: f64 = 1.0;
/// Minimum similarity score required to emit a [`DuplicateSuggestion`].
pub const DUPLICATE_THRESHOLD: f64 = 0.35;
/// Maximum number of duplicate suggestions emitted per issue.
pub const MAX_DUPLICATE_SUGGESTIONS: usize = 3;

/// Compute weighted Jaccard similarity and sorted shared normalized terms between two issues.
pub fn compute_similarity(issue: &Issue, candidate: &Issue) -> (f64, Vec<String>) {
    let left = weighted_terms(issue);
    let right = weighted_terms(candidate);
    similarity_from_maps(&left, &right)
}

/// Suggest duplicate relationships for `issues` using [`DUPLICATE_THRESHOLD`]
/// and [`MAX_DUPLICATE_SUGGESTIONS`].
///
/// Returned suggestions are sorted deterministically by `issue_number` ascending,
/// then `similarity` descending, then `candidate_number` ascending.
pub fn suggest_duplicates(issues: &[Issue]) -> Vec<DuplicateSuggestion> {
    suggest_duplicates_with_threshold(issues, DUPLICATE_THRESHOLD, MAX_DUPLICATE_SUGGESTIONS)
}

/// Suggest duplicate relationships for a single issue against strictly earlier issues
/// using [`DUPLICATE_THRESHOLD`] and [`MAX_DUPLICATE_SUGGESTIONS`].
pub fn suggest_duplicates_for_issue(
    issue: &Issue,
    earlier_issues: &[&Issue],
) -> Vec<DuplicateSuggestion> {
    suggest_duplicates_for_issue_with_threshold(
        issue,
        earlier_issues,
        DUPLICATE_THRESHOLD,
        MAX_DUPLICATE_SUGGESTIONS,
    )
}

/// Suggest duplicate relationships for a single issue using an explicit similarity
/// threshold and per-issue cap.
///
/// Only candidates with `candidate.number < issue.number` are compared.
pub fn suggest_duplicates_for_issue_with_threshold(
    issue: &Issue,
    earlier_issues: &[&Issue],
    threshold: f64,
    max_per_issue: usize,
) -> Vec<DuplicateSuggestion> {
    if earlier_issues.is_empty() || max_per_issue == 0 {
        return Vec::new();
    }

    let issue_terms = weighted_terms(issue);
    let earlier_terms: Vec<(&Issue, BTreeMap<String, f64>)> = earlier_issues
        .iter()
        .copied()
        .filter(|cand| cand.number < issue.number)
        .map(|cand| (cand, weighted_terms(cand)))
        .collect();
    let earlier_refs: Vec<(&Issue, &BTreeMap<String, f64>)> = earlier_terms
        .iter()
        .map(|(cand, terms)| (*cand, terms))
        .collect();

    suggestions_for_term_map(issue, &issue_terms, &earlier_refs, threshold, max_per_issue)
}

/// Suggest duplicate relationships using an explicit similarity threshold and per-issue cap.
pub fn suggest_duplicates_with_threshold(
    issues: &[Issue],
    threshold: f64,
    max_per_issue: usize,
) -> Vec<DuplicateSuggestion> {
    if issues.len() < 2 || max_per_issue == 0 {
        return Vec::new();
    }

    let mut ordered: Vec<&Issue> = issues.iter().collect();
    ordered.sort_by_key(|issue| issue.number);

    let term_maps: Vec<BTreeMap<String, f64>> =
        ordered.iter().map(|issue| weighted_terms(issue)).collect();

    let mut all_suggestions = Vec::new();

    for (idx, issue) in ordered.iter().enumerate() {
        let earlier: Vec<(&Issue, &BTreeMap<String, f64>)> = (0..idx)
            .map(|cand_idx| (ordered[cand_idx], &term_maps[cand_idx]))
            .collect();
        let candidates_for_issue =
            suggestions_for_term_map(issue, &term_maps[idx], &earlier, threshold, max_per_issue);
        all_suggestions.extend(candidates_for_issue);
    }

    all_suggestions
}

fn suggestions_for_term_map(
    issue: &Issue,
    issue_terms: &BTreeMap<String, f64>,
    earlier: &[(&Issue, &BTreeMap<String, f64>)],
    threshold: f64,
    max_per_issue: usize,
) -> Vec<DuplicateSuggestion> {
    let mut candidates_for_issue = Vec::new();

    for &(candidate, candidate_terms) in earlier {
        if candidate.number >= issue.number {
            continue;
        }

        let (similarity, shared_terms) = similarity_from_maps(issue_terms, candidate_terms);

        if shared_terms.is_empty() || similarity < threshold {
            continue;
        }

        let evidence = collect_pair_evidence(issue, candidate, &shared_terms);
        if !has_evidence_for(&evidence, issue.number)
            || !has_evidence_for(&evidence, candidate.number)
        {
            continue;
        }

        candidates_for_issue.push(DuplicateSuggestion {
            issue_number: issue.number,
            candidate_number: candidate.number,
            similarity,
            shared_terms,
            evidence,
        });
    }

    candidates_for_issue.sort_by(|a, b| {
        b.similarity
            .total_cmp(&a.similarity)
            .then_with(|| a.candidate_number.cmp(&b.candidate_number))
    });
    candidates_for_issue.truncate(max_per_issue);
    candidates_for_issue
}

fn weighted_terms(issue: &Issue) -> BTreeMap<String, f64> {
    let mut weights = BTreeMap::new();
    for term in normalize_token_set(&issue.body) {
        weights.insert(term, BODY_TERM_WEIGHT);
    }
    for term in normalize_token_set(&issue.title) {
        weights.insert(term, TITLE_TERM_WEIGHT);
    }
    weights
}

fn similarity_from_maps(
    left: &BTreeMap<String, f64>,
    right: &BTreeMap<String, f64>,
) -> (f64, Vec<String>) {
    let mut numerator = 0.0_f64;
    let mut denominator = 0.0_f64;
    let mut shared = Vec::new();

    for (term, &left_weight) in left {
        match right.get(term) {
            Some(&right_weight) => {
                numerator += left_weight.min(right_weight);
                denominator += left_weight.max(right_weight);
                shared.push(term.clone());
            }
            None => {
                denominator += left_weight;
            }
        }
    }

    for (term, &right_weight) in right {
        if !left.contains_key(term) {
            denominator += right_weight;
        }
    }

    if denominator <= 0.0 {
        return (0.0, Vec::new());
    }

    let raw = (numerator / denominator).clamp(0.0, 1.0);
    let similarity = ((raw * 10_000.0).round() / 10_000.0).clamp(0.0, 1.0);
    // `left` is a BTreeMap, so `shared` is already strictly sorted and unique.
    (similarity, shared)
}

fn collect_pair_evidence(
    issue: &Issue,
    candidate: &Issue,
    shared_terms: &[String],
) -> Vec<Evidence> {
    let shared_set: BTreeSet<&str> = shared_terms.iter().map(String::as_str).collect();
    let mut evidence = Vec::with_capacity(4);
    evidence.extend(evidence_for_issue(issue, &shared_set));
    evidence.extend(evidence_for_issue(candidate, &shared_set));
    evidence
}

fn evidence_for_issue(issue: &Issue, shared_set: &BTreeSet<&str>) -> Vec<Evidence> {
    let mut quotes = Vec::with_capacity(2);
    let title_terms = normalize_token_set(&issue.title);
    let covered_by_title: BTreeSet<&str> = title_terms
        .iter()
        .map(String::as_str)
        .filter(|term| shared_set.contains(term))
        .collect();

    if !covered_by_title.is_empty() && !issue.title.is_empty() {
        quotes.push(Evidence::new(
            issue.number,
            EvidenceField::Title,
            issue.title.as_str(),
        ));
    }

    let uncovered: BTreeSet<&str> = shared_set.difference(&covered_by_title).copied().collect();

    if quotes.is_empty() || !uncovered.is_empty() {
        let target = if uncovered.is_empty() {
            shared_set
        } else {
            &uncovered
        };
        if let Some(excerpt) = best_body_line(&issue.body, target) {
            quotes.push(Evidence::new(issue.number, EvidenceField::Body, excerpt));
        }
    }

    quotes
}

/// Select the non-empty trimmed line from `body` covering the most terms in `target`.
///
/// Ties break by earliest line order. Returned slice is always a verbatim substring of `body`.
fn best_body_line<'a>(body: &'a str, target: &BTreeSet<&str>) -> Option<&'a str> {
    let mut best: Option<(usize, &'a str)> = None;

    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line_terms = normalize_token_set(trimmed);
        let overlap = line_terms
            .iter()
            .filter(|term| target.contains(term.as_str()))
            .count();
        if overlap == 0 {
            continue;
        }
        if best.is_none_or(|(best_overlap, _)| overlap > best_overlap) {
            best = Some((overlap, trimmed));
        }
    }

    best.map(|(_, line)| line)
}

fn has_evidence_for(evidence: &[Evidence], issue_number: u64) -> bool {
    evidence
        .iter()
        .any(|item| item.issue_number == issue_number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(number: u64, title: &str, body: &str, state: &str) -> Issue {
        Issue {
            number,
            title: title.to_string(),
            body: body.to_string(),
            state: state.to_string(),
            author: "tester".to_string(),
            labels: Vec::new(),
            created_at: "2026-01-15T00:00:00Z".to_string(),
            updated_at: "2026-01-15T00:00:00Z".to_string(),
            comments: 0,
            html_url: format!("https://github.com/example/repo/issues/{number}"),
        }
    }

    #[test]
    fn similarity_weights_title_higher_than_body_and_is_symmetric() {
        let a = issue(1, "Crash saving report", "Unrelated alpha text.", "open");
        let b = issue(2, "Crash saving report", "Different beta words.", "open");
        let c = issue(3, "Unrelated gamma prose", "Crash saving report.", "open");

        let (ab, ab_terms) = compute_similarity(&a, &b);
        let (ba, ba_terms) = compute_similarity(&b, &a);
        let (ac, _) = compute_similarity(&a, &c);

        assert_eq!(ab, ba);
        assert_eq!(ab_terms, ba_terms);
        assert!(
            ab > ac,
            "matching title terms ({ab}) should score higher than cross-field matches ({ac})"
        );
        assert_eq!(ab_terms, vec!["crash", "report", "save"]);
    }

    #[test]
    fn never_suggests_self_or_later_issue_and_is_order_independent() {
        let i1 = issue(
            1,
            "Crash when saving filtered report",
            "Index out of bounds panic on Overdue filter.",
            "open",
        );
        let i2 = issue(
            2,
            "App crashes saving filtered report",
            "Index out of bounds error on Overdue filter.",
            "open",
        );
        let i3 = issue(
            3,
            "Crash saving filtered report again",
            "Overdue filter index out of bounds.",
            "closed",
        );

        let forward = suggest_duplicates(&[i1.clone(), i2.clone(), i3.clone()]);
        let reversed = suggest_duplicates(&[i3.clone(), i1.clone(), i2.clone()]);
        assert_eq!(forward, reversed);
        assert!(!forward.is_empty());

        for suggestion in &forward {
            assert!(
                suggestion.candidate_number < suggestion.issue_number,
                "must only reference strictly earlier issues: {suggestion:?}"
            );
            assert!(suggestion.similarity >= DUPLICATE_THRESHOLD);
        }

        // #3 should rank #1 and #2 by similarity descending, then candidate_number ascending.
        let for_three: Vec<&DuplicateSuggestion> =
            forward.iter().filter(|s| s.issue_number == 3).collect();
        assert_eq!(for_three.len(), 2);
        assert!(for_three[0].similarity >= for_three[1].similarity);
    }

    #[test]
    fn respects_max_suggestions_per_issue_and_emits_verbatim_evidence() {
        let mut issues = Vec::new();
        for n in 1..=5 {
            issues.push(issue(
                n,
                "Crash saving overdue filtered report",
                "Index out of bounds panic in reports view.",
                "open",
            ));
        }

        let suggestions = suggest_duplicates(&issues);
        let for_five: Vec<&DuplicateSuggestion> =
            suggestions.iter().filter(|s| s.issue_number == 5).collect();
        assert_eq!(for_five.len(), MAX_DUPLICATE_SUGGESTIONS);

        for s in &for_five {
            let target = issues.iter().find(|i| i.number == s.issue_number).unwrap();
            let cand = issues
                .iter()
                .find(|i| i.number == s.candidate_number)
                .unwrap();
            s.validate_against(target, cand)
                .expect("verbatim evidence from both sides");
        }
    }

    #[test]
    fn body_only_match_cites_body_excerpts_from_both_sides() {
        let a = issue(
            10,
            "Alpha bug",
            "Database timeout during overnight sync backup.",
            "open",
        );
        let b = issue(
            11,
            "Beta defect",
            "Database timeout during overnight sync backup.",
            "open",
        );

        let suggestions = suggest_duplicates_with_threshold(&[a.clone(), b.clone()], 0.25, 3);
        assert_eq!(suggestions.len(), 1);
        let s = &suggestions[0];
        assert!(s.evidence.iter().all(|e| e.field == EvidenceField::Body));
        s.validate_against(&b, &a)
            .expect("valid body-only evidence");
    }
}
