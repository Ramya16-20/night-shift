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

use std::collections::{BTreeMap, BTreeSet, HashMap};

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

/// Conservative margin subtracted from `threshold` during index pruning.
///
/// [`similarity_from_maps`] rounds raw weighted Jaccard scores to 4 decimal
/// places (`0.0001`), so a raw score up to `0.00005` below `threshold` can
/// round up to `threshold`. Using `0.00006` leaves headroom for floating-point
/// rounding so pruning can never drop a true match.
const ROUNDING_PRUNE_MARGIN: f64 = 0.000_06;

#[derive(Debug, Clone)]
struct IndexedIssue {
    number: u64,
    title: String,
    body: String,
    terms: BTreeMap<String, f64>,
}

/// Exact incremental inverted index for weighted-Jaccard duplicate detection.
///
/// Stores each indexed issue's weighted term map and an inverted posting list
/// mapping each normalized term to `(issue_index, weight)` entries. Querying
/// via [`DuplicateIndex::suggest`] visits only candidates sharing at least one
/// term with the query issue, applies mathematically sound weight-ratio and
/// numerator pruning, and then computes exact similarity and verbatim evidence
/// matching the brute-force reference.
#[derive(Debug, Clone, Default)]
pub struct DuplicateIndex {
    issues: Vec<IndexedIssue>,
    numbers: Vec<u64>,
    total_weights: Vec<f64>,
    postings: HashMap<String, Vec<(usize, f64)>>,
}

impl DuplicateIndex {
    /// Create an empty [`DuplicateIndex`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the number of issues currently indexed.
    pub fn len(&self) -> usize {
        self.issues.len()
    }

    /// Return `true` if no issues have been added to the index.
    pub fn is_empty(&self) -> bool {
        self.issues.is_empty()
    }

    /// Add `issue` to the index for subsequent duplicate lookups.
    pub fn add(&mut self, issue: &Issue) {
        let terms = weighted_terms(issue);
        let total_weight: f64 = terms.values().copied().sum();
        let idx = self.issues.len();

        for (term, &weight) in &terms {
            self.postings
                .entry(term.clone())
                .or_default()
                .push((idx, weight));
        }

        self.numbers.push(issue.number);
        self.total_weights.push(total_weight);
        self.issues.push(IndexedIssue {
            number: issue.number,
            title: issue.title.clone(),
            body: issue.body.clone(),
            terms,
        });
    }

    /// Suggest up to `max_per_issue` duplicates for `issue` with similarity `>= threshold`.
    ///
    /// Only indexed candidates with `candidate.number < issue.number` and at
    /// least one shared normalized term are considered. Results are sorted by
    /// `similarity` descending, then `candidate_number` ascending.
    pub fn suggest(
        &self,
        issue: &Issue,
        threshold: f64,
        max_per_issue: usize,
    ) -> Vec<DuplicateSuggestion> {
        if self.issues.is_empty() || max_per_issue == 0 || threshold > 1.0 {
            return Vec::new();
        }

        let issue_terms = weighted_terms(issue);
        let query_weight: f64 = issue_terms.values().copied().sum();
        if query_weight <= 0.0 {
            return Vec::new();
        }

        // Disable threshold pruning when threshold is NaN or <= 0.0.
        let prune_lb = if threshold.is_finite() && threshold > 0.0 {
            (threshold - ROUNDING_PRUNE_MARGIN).max(0.0)
        } else {
            0.0
        };
        let min_cand_weight = if prune_lb > 0.0 {
            prune_lb * query_weight * (1.0 - 1e-12)
        } else {
            0.0
        };
        let max_cand_weight = if prune_lb > 0.0 {
            (query_weight / prune_lb) * (1.0 + 1e-12)
        } else {
            f64::INFINITY
        };

        // Candidate generation uses an exact weighted prefix filter. If a
        // candidate has rounded similarity >= `threshold`, its raw score is
        // above `prune_lb`. For weighted Jaccard with J >= t:
        //   W_candidate >= t * W_query  and  S >= t * W_query,
        // so the shared terms must contribute weight strictly greater than
        // `(1 - t) * W_query` on the query side. Therefore any true match
        // shares at least one term in the query's rarest-first prefix whose
        // remaining suffix weight is below `t * W_query`.
        let mut sums = vec![0.0_f64; self.issues.len()];
        let mut seen = vec![false; self.issues.len()];
        let mut touched: Vec<usize> = Vec::new();
        let mut suffix_weight = query_weight;

        if prune_lb > 0.0 {
            let target_suffix = prune_lb * query_weight;
            let mut ordered: Vec<(&str, f64, usize)> = issue_terms
                .iter()
                .map(|(term, &weight)| {
                    let posting_len = self.postings.get(term).map_or(0, Vec::len);
                    (term.as_str(), weight, posting_len)
                })
                .collect();
            ordered.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(b.0)));

            let mut remaining_suffix = query_weight;
            for (term, left_weight, _) in ordered {
                remaining_suffix -= left_weight;
                if let Some(posting_list) = self.postings.get(term) {
                    for &(cand_idx, right_weight) in posting_list {
                        if self.numbers[cand_idx] >= issue.number {
                            continue;
                        }
                        let cand_weight = self.total_weights[cand_idx];
                        if cand_weight <= 0.0
                            || cand_weight < min_cand_weight
                            || cand_weight > max_cand_weight
                        {
                            continue;
                        }
                        if !seen[cand_idx] {
                            seen[cand_idx] = true;
                            touched.push(cand_idx);
                        }
                        sums[cand_idx] += left_weight.min(right_weight);
                    }
                }
                if remaining_suffix < target_suffix {
                    suffix_weight = remaining_suffix;
                    break;
                }
            }
        } else {
            for (term, &left_weight) in &issue_terms {
                let Some(posting_list) = self.postings.get(term) else {
                    continue;
                };
                for &(cand_idx, right_weight) in posting_list {
                    if self.numbers[cand_idx] >= issue.number {
                        continue;
                    }
                    let cand_weight = self.total_weights[cand_idx];
                    if cand_weight <= 0.0 {
                        continue;
                    }
                    if !seen[cand_idx] {
                        seen[cand_idx] = true;
                        touched.push(cand_idx);
                    }
                    sums[cand_idx] += left_weight.min(right_weight);
                }
            }
        }

        let mut matched_indices: Vec<usize> = touched
            .into_iter()
            .filter(|&cand_idx| {
                if prune_lb > 0.0 {
                    // `sums[cand_idx]` only counts shared prefix terms. Adding
                    // the remaining query suffix weight gives a sound upper
                    // bound on the full shared numerator S. Since weighted
                    // Jaccard J = S / (W_A + W_B - S) is non-decreasing in S,
                    // this bounds J from above and can only drop non-matches.
                    let cand_weight = self.total_weights[cand_idx];
                    let s_upper = (sums[cand_idx] + suffix_weight)
                        .min(query_weight)
                        .min(cand_weight);
                    let denominator = query_weight + cand_weight - s_upper;
                    if denominator <= 0.0 || s_upper / denominator < prune_lb {
                        return false;
                    }
                }
                true
            })
            .collect();
        // Sort by insertion order so even duplicate candidate numbers remain deterministic.
        matched_indices.sort_unstable();

        let mut candidates_for_issue = Vec::new();
        for cand_idx in matched_indices {
            let candidate = &self.issues[cand_idx];
            let (similarity, shared_terms) = similarity_from_maps(&issue_terms, &candidate.terms);

            if shared_terms.is_empty() || similarity < threshold {
                continue;
            }

            let evidence = collect_pair_evidence_parts(
                issue.number,
                &issue.title,
                &issue.body,
                candidate.number,
                &candidate.title,
                &candidate.body,
                &shared_terms,
            );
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
}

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

    let mut index = DuplicateIndex::new();
    for &cand in earlier_issues {
        if cand.number < issue.number {
            index.add(cand);
        }
    }

    index.suggest(issue, threshold, max_per_issue)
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

    let mut index = DuplicateIndex::new();
    let mut all_suggestions = Vec::new();

    for issue in ordered {
        all_suggestions.extend(index.suggest(issue, threshold, max_per_issue));
        index.add(issue);
    }

    all_suggestions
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

fn collect_pair_evidence_parts(
    issue_number: u64,
    issue_title: &str,
    issue_body: &str,
    candidate_number: u64,
    candidate_title: &str,
    candidate_body: &str,
    shared_terms: &[String],
) -> Vec<Evidence> {
    let shared_set: BTreeSet<&str> = shared_terms.iter().map(String::as_str).collect();
    let mut evidence = Vec::with_capacity(4);
    evidence.extend(evidence_for_parts(
        issue_number,
        issue_title,
        issue_body,
        &shared_set,
    ));
    evidence.extend(evidence_for_parts(
        candidate_number,
        candidate_title,
        candidate_body,
        &shared_set,
    ));
    evidence
}

fn evidence_for_parts(
    issue_number: u64,
    title: &str,
    body: &str,
    shared_set: &BTreeSet<&str>,
) -> Vec<Evidence> {
    let mut quotes = Vec::with_capacity(2);
    let title_terms = normalize_token_set(title);
    let covered_by_title: BTreeSet<&str> = title_terms
        .iter()
        .map(String::as_str)
        .filter(|term| shared_set.contains(term))
        .collect();

    if !covered_by_title.is_empty() && !title.is_empty() {
        quotes.push(Evidence::new(issue_number, EvidenceField::Title, title));
    }

    let uncovered: BTreeSet<&str> = shared_set.difference(&covered_by_title).copied().collect();

    if quotes.is_empty() || !uncovered.is_empty() {
        let target = if uncovered.is_empty() {
            shared_set
        } else {
            &uncovered
        };
        if let Some(excerpt) = best_body_line(body, target) {
            quotes.push(Evidence::new(issue_number, EvidenceField::Body, excerpt));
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

    fn brute_force_for_issue(
        issue: &Issue,
        earlier_issues: &[&Issue],
        threshold: f64,
        max_per_issue: usize,
    ) -> Vec<DuplicateSuggestion> {
        if earlier_issues.is_empty() || max_per_issue == 0 {
            return Vec::new();
        }
        let issue_terms = weighted_terms(issue);
        let mut candidates = Vec::new();
        for &candidate in earlier_issues {
            if candidate.number >= issue.number {
                continue;
            }
            let cand_terms = weighted_terms(candidate);
            let (similarity, shared_terms) = similarity_from_maps(&issue_terms, &cand_terms);
            if shared_terms.is_empty() || similarity < threshold {
                continue;
            }
            let evidence = collect_pair_evidence_parts(
                issue.number,
                &issue.title,
                &issue.body,
                candidate.number,
                &candidate.title,
                &candidate.body,
                &shared_terms,
            );
            if !has_evidence_for(&evidence, issue.number)
                || !has_evidence_for(&evidence, candidate.number)
            {
                continue;
            }
            candidates.push(DuplicateSuggestion {
                issue_number: issue.number,
                candidate_number: candidate.number,
                similarity,
                shared_terms,
                evidence,
            });
        }
        candidates.sort_by(|a, b| {
            b.similarity
                .total_cmp(&a.similarity)
                .then_with(|| a.candidate_number.cmp(&b.candidate_number))
        });
        candidates.truncate(max_per_issue);
        candidates
    }

    fn brute_force_suggest_duplicates(
        issues: &[Issue],
        threshold: f64,
        max_per_issue: usize,
    ) -> Vec<DuplicateSuggestion> {
        if issues.len() < 2 || max_per_issue == 0 {
            return Vec::new();
        }
        let mut ordered: Vec<&Issue> = issues.iter().collect();
        ordered.sort_by_key(|i| i.number);
        let mut all = Vec::new();
        for (idx, &target) in ordered.iter().enumerate() {
            all.extend(brute_force_for_issue(
                target,
                &ordered[..idx],
                threshold,
                max_per_issue,
            ));
        }
        all
    }

    fn load_fixture_issues() -> Vec<Issue> {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("issues.json");
        let raw = std::fs::read_to_string(path).expect("fixture readable");
        serde_json::from_str(&raw).expect("fixture valid json")
    }

    fn lcg_next(state: &mut u64) -> u64 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        *state
    }

    fn synthetic_issues(count: usize, seed: u64) -> Vec<Issue> {
        const VOCAB: &[&str] = &[
            "crash",
            "panic",
            "saving",
            "report",
            "overdue",
            "filter",
            "export",
            "csv",
            "json",
            "html",
            "timeout",
            "database",
            "backup",
            "sync",
            "memory",
            "leak",
            "latency",
            "slow",
            "startup",
            "login",
            "token",
            "header",
            "pagination",
            "rate",
            "limit",
            "readme",
            "typo",
            "guide",
            "quickstart",
            "config",
            "toml",
            "checkpoint",
            "resume",
            "watch",
            "interval",
            "windows",
            "path",
            "unicode",
            "button",
            "modal",
        ];
        let mut rng = seed;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let title_len = 2 + (lcg_next(&mut rng) % 5) as usize;
            let body_len = 4 + (lcg_next(&mut rng) % 14) as usize;
            let mut title_words = Vec::with_capacity(title_len);
            for _ in 0..title_len {
                let w = VOCAB[(lcg_next(&mut rng) as usize) % VOCAB.len()];
                title_words.push(w);
            }
            let mut body_words = Vec::with_capacity(body_len);
            for _ in 0..body_len {
                let w = VOCAB[(lcg_next(&mut rng) as usize) % VOCAB.len()];
                body_words.push(w);
            }
            let number = (i as u64) + 1;
            out.push(issue(
                number,
                &title_words.join(" "),
                &body_words.join(" "),
                if i % 5 == 0 { "closed" } else { "open" },
            ));
        }
        out
    }

    #[test]
    fn index_matches_brute_force_on_fixture_across_thresholds() {
        let issues = load_fixture_issues();
        for threshold in [0.0, 0.1, 0.35, 0.5, 0.9, 1.0] {
            for max_per_issue in [0, 1, 3, 10] {
                let expected = brute_force_suggest_duplicates(&issues, threshold, max_per_issue);
                let actual = suggest_duplicates_with_threshold(&issues, threshold, max_per_issue);
                assert_eq!(
                    actual, expected,
                    "mismatch at threshold={threshold} max={max_per_issue}"
                );
            }
        }
    }

    #[test]
    fn index_is_order_independent_and_matches_incremental_adds() {
        let issues = load_fixture_issues();
        let mut descending = issues.clone();
        descending.reverse();
        let mut shuffled = issues.clone();
        let mut rng = 42_u64;
        for i in (1..shuffled.len()).rev() {
            let j = (lcg_next(&mut rng) as usize) % (i + 1);
            shuffled.swap(i, j);
        }

        let baseline = suggest_duplicates_with_threshold(&issues, 0.1, 5);
        assert_eq!(
            suggest_duplicates_with_threshold(&descending, 0.1, 5),
            baseline
        );
        assert_eq!(
            suggest_duplicates_with_threshold(&shuffled, 0.1, 5),
            baseline
        );

        // Build index incrementally in arbitrary order (including larger numbers before smaller).
        let mut index = DuplicateIndex::new();
        assert!(index.is_empty());
        assert_eq!(index.len(), 0);
        for item in &shuffled {
            index.add(item);
        }
        assert_eq!(index.len(), shuffled.len());
        assert!(!index.is_empty());

        for target in &issues {
            let refs: Vec<&Issue> = shuffled.iter().collect();
            let expected = brute_force_for_issue(target, &refs, 0.1, 5);
            let actual = index.suggest(target, 0.1, 5);
            assert_eq!(
                actual, expected,
                "incremental mismatch for #{}",
                target.number
            );
        }
    }

    #[test]
    fn index_handles_edge_cases_defensive_thresholds_and_duplicates() {
        let empty = issue(1, "", "", "open");
        let stopwords_only = issue(2, "the and or", "of to in a", "open");
        let a1 = issue(3, "Crash saving report", "Panic on overdue filter", "open");
        let a2 = issue(3, "Crash saving report", "Panic on overdue filter", "open");
        let b = issue(4, "Crash saving report", "Panic on overdue filter", "open");
        let larger = issue(10, "Crash saving report", "Panic on overdue filter", "open");

        let mut index = DuplicateIndex::new();
        for item in [&empty, &stopwords_only, &a1, &a2, &larger] {
            index.add(item);
        }
        assert_eq!(index.len(), 5);

        // Empty query and stopwords-only query produce no matches.
        assert!(index.suggest(&empty, 0.0, 5).is_empty());
        assert!(index.suggest(&stopwords_only, 0.0, 5).is_empty());

        // max_per_issue == 0 returns empty early.
        assert!(index.suggest(&b, 0.0, 0).is_empty());

        // Candidates with equal or larger number are ignored.
        let refs = [&empty, &stopwords_only, &a1, &a2, &larger];
        assert!(index.suggest(&a1, 0.0, 5).is_empty());
        let matches_b = index.suggest(&b, 0.35, 5);
        assert!(matches_b.iter().all(|s| s.candidate_number < b.number));
        assert_eq!(matches_b, brute_force_for_issue(&b, &refs, 0.35, 5));

        // Defensive thresholds: negative, > 1.0, NaN, infinities.
        for threshold in [
            -1.0,
            0.0,
            1.0,
            1.01,
            2.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            let expected = brute_force_for_issue(&b, &refs, threshold, 10);
            let actual = index.suggest(&b, threshold, 10);
            assert_eq!(actual, expected, "mismatch for threshold={threshold}");
        }
    }

    #[test]
    fn index_matches_brute_force_on_150_synthetic_issues() {
        let issues = synthetic_issues(150, 0xC0FF_EE42_1234_5678);
        for threshold in [0.0, 0.1, 0.25, 0.35, 0.5, 0.75, 1.0] {
            let expected = brute_force_suggest_duplicates(&issues, threshold, 3);
            let actual = suggest_duplicates_with_threshold(&issues, threshold, 3);
            assert_eq!(
                actual, expected,
                "synthetic mismatch at threshold={threshold}"
            );
        }
    }
}
