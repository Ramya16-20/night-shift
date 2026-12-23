//! Deterministic, offline rule-based issue classification.
//!
//! [`RuleClassifier`] makes no network calls and uses no language models: it
//! scores each candidate category using explicit named weights over labels,
//! title keywords/phrases, and body keywords/phrases, breaks ties in
//! [`CATEGORY_ORDER`], and cites verbatim substrings from the issue as
//! [`Evidence`]. Optional OpenAI-compatible LLM classification lives in
//! [`crate::llm`] and is disabled by default (`classifier.mode = "rules"`).

use crate::config::{normalize_label, ClassifierConfig};
use crate::model::{Category, Classification, Evidence, EvidenceField, Issue};
use crate::normalize::{find_phrase_span, find_stemmed_word_span, stem, word_spans};

/// Fixed tie-break order when two categories achieve the exact same score.
pub const CATEGORY_ORDER: [Category; 4] = [
    Category::Bug,
    Category::Performance,
    Category::Documentation,
    Category::Enhancement,
];

/// Score weight for a matching label (strongest signal).
pub const LABEL_WEIGHT: f64 = 5.0;
/// Score weight for a strong keyword or phrase in the issue title.
pub const TITLE_STRONG_WEIGHT: f64 = 2.5;
/// Score weight for a weak/generic keyword or phrase in the issue title.
pub const TITLE_WEAK_WEIGHT: f64 = 1.0;
/// Score weight for a strong keyword or phrase in the issue body.
pub const BODY_STRONG_WEIGHT: f64 = 1.5;
/// Score weight for a weak/generic keyword or phrase in the issue body.
pub const BODY_WEAK_WEIGHT: f64 = 0.75;

/// Minimum winning score required to assign a non-[`Category::Unknown`] category.
///
/// A single label (5.0), a single strong title signal (2.5), or two strong body
/// signals (3.0) clear this threshold; vague phrases alone (such as `"broke"` +
/// `"not working"` = 1.75) stay [`Category::Unknown`].
pub const MIN_CLASSIFICATION_SCORE: f64 = 2.5;

/// Saturation parameter `k` in `score / (score + k)` used to map raw score to confidence.
pub const CONFIDENCE_SCALE: f64 = 2.5;
/// Penalty factor applied when a runner-up category competes with the winner:
/// `1.0 - RUNNER_UP_PENALTY * (runner_up_score / best_score)`.
pub const RUNNER_UP_PENALTY: f64 = 0.4;
/// Upper bound on emitted confidence (strictly below `1.0`).
pub const MAX_CONFIDENCE: f64 = 0.98;
/// Confidence assigned when no signal matches any category.
pub const UNKNOWN_ZERO_CONFIDENCE: f64 = 0.10;
/// Maximum confidence assigned when total signal stays below [`MIN_CLASSIFICATION_SCORE`].
pub const UNKNOWN_MAX_CONFIDENCE: f64 = 0.25;
/// Maximum number of evidence quotes attached to a single [`Classification`].
pub const MAX_CLASSIFICATION_EVIDENCE: usize = 4;

/// Trait implemented by issue classifiers.
pub trait Classifier {
    /// Classify a single issue into a category with confidence and verbatim evidence.
    fn classify(&self, issue: &Issue) -> Classification;
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct CategoryExtraRules {
    labels: Vec<String>,
    strong_phrases: Vec<String>,
    strong_terms: Vec<String>,
}

impl CategoryExtraRules {
    const fn new() -> Self {
        Self {
            labels: Vec::new(),
            strong_phrases: Vec::new(),
            strong_terms: Vec::new(),
        }
    }
}

/// Deterministic offline rule-based classifier using labels and keyword/phrase rules.
#[derive(Debug, Default, Clone)]
pub struct RuleClassifier {
    extras: [CategoryExtraRules; 4],
}

impl RuleClassifier {
    /// Construct a new [`RuleClassifier`] with built-in default rules.
    pub const fn new() -> Self {
        Self {
            extras: [
                CategoryExtraRules::new(),
                CategoryExtraRules::new(),
                CategoryExtraRules::new(),
                CategoryExtraRules::new(),
            ],
        }
    }

    /// Construct a [`RuleClassifier`] extending built-in rules with configured
    /// extra labels and extra strong keywords/phrases.
    pub fn from_config(config: &ClassifierConfig) -> Self {
        let mut extras = [
            CategoryExtraRules::new(),
            CategoryExtraRules::new(),
            CategoryExtraRules::new(),
            CategoryExtraRules::new(),
        ];

        for (slot, rule) in extras.iter_mut().zip(&RULES) {
            for raw_label in config.extra_labels.for_category(rule.category) {
                let normalized = normalize_label(raw_label);
                if normalized.is_empty()
                    || rule.labels.contains(&normalized.as_str())
                    || slot.labels.contains(&normalized)
                {
                    continue;
                }
                slot.labels.push(normalized);
            }

            for raw_keyword in config.extra_keywords.for_category(rule.category) {
                let trimmed = raw_keyword.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if trimmed.chars().any(char::is_whitespace) {
                    let phrase = trimmed
                        .split_whitespace()
                        .map(str::to_lowercase)
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !rule.strong_phrases.contains(&phrase.as_str())
                        && !slot.strong_phrases.contains(&phrase)
                    {
                        slot.strong_phrases.push(phrase);
                    }
                } else {
                    let term = stem(&trimmed.to_lowercase());
                    if !rule.strong_terms.contains(&term.as_str())
                        && !slot.strong_terms.contains(&term)
                    {
                        slot.strong_terms.push(term);
                    }
                }
            }
        }

        Self { extras }
    }
}

struct CategoryRules {
    category: Category,
    labels: &'static [&'static str],
    strong_phrases: &'static [&'static str],
    strong_terms: &'static [&'static str],
    weak_phrases: &'static [&'static str],
    weak_terms: &'static [&'static str],
    match_duration_phrase: bool,
}

const RULES: [CategoryRules; 4] = [
    CategoryRules {
        category: Category::Bug,
        labels: &["bug", "defect", "crash", "regression"],
        strong_phrases: &[
            "steps to reproduce",
            "stack trace",
            "index out of bounds",
            "null pointer",
        ],
        strong_terms: &[
            "crash",
            "panic",
            "exception",
            "traceback",
            "segfault",
            "regression",
            "error",
            "fail",
            "broken",
        ],
        weak_phrases: &["not working", "does not work"],
        weak_terms: &["broke", "wrong"],
        match_duration_phrase: false,
    },
    CategoryRules {
        category: Category::Performance,
        labels: &["performance", "perf", "speed"],
        strong_phrases: &[],
        strong_terms: &["slow", "slower", "performance", "latency", "memory"],
        weak_phrases: &[],
        weak_terms: &["minute", "second"],
        match_duration_phrase: true,
    },
    CategoryRules {
        category: Category::Documentation,
        labels: &["documentation", "docs", "doc"],
        strong_phrases: &[],
        strong_terms: &[
            "readme",
            "doc",
            "documentation",
            "typo",
            "quickstart",
            "guide",
            "tutorial",
        ],
        weak_phrases: &[],
        weak_terms: &[],
        match_duration_phrase: false,
    },
    CategoryRules {
        category: Category::Enhancement,
        labels: &[
            "enhancement",
            "feature",
            "feature-request",
            "feature request",
        ],
        strong_phrases: &["would help", "feature request", "support for"],
        strong_terms: &["add", "feature", "export"],
        weak_phrases: &[],
        weak_terms: &["request"],
        match_duration_phrase: false,
    },
];

#[derive(Debug, Clone)]
struct MatchedSignal {
    evidence: Evidence,
    field_rank: u8,
    weight_bits: i64,
    position: usize,
}

impl Classifier for RuleClassifier {
    fn classify(&self, issue: &Issue) -> Classification {
        let mut results: Vec<(Category, f64, Vec<MatchedSignal>)> =
            Vec::with_capacity(CATEGORY_ORDER.len());

        for (rule, extra) in RULES.iter().zip(&self.extras) {
            let (score, signals) = score_category(issue, rule, extra);
            results.push((rule.category, score, signals));
        }

        // Select winner using descending score, breaking ties by CATEGORY_ORDER.
        let mut best_idx = 0usize;
        for idx in 1..results.len() {
            if results[idx].1 > results[best_idx].1 {
                best_idx = idx;
            }
        }

        let best_score = results[best_idx].1;
        let runner_up_score = results
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != best_idx)
            .map(|(_, (_, score, _))| *score)
            .fold(0.0_f64, f64::max);

        if best_score < MIN_CLASSIFICATION_SCORE {
            let confidence = if best_score <= 0.0 {
                UNKNOWN_ZERO_CONFIDENCE
            } else {
                let ratio = (best_score / MIN_CLASSIFICATION_SCORE).clamp(0.0, 1.0);
                round_confidence((ratio * UNKNOWN_MAX_CONFIDENCE).min(UNKNOWN_MAX_CONFIDENCE))
            };
            return Classification {
                issue_number: issue.number,
                category: Category::Unknown,
                confidence,
                evidence: Vec::new(),
            };
        }

        let raw_confidence = best_score / (best_score + CONFIDENCE_SCALE);
        let penalty = 1.0 - RUNNER_UP_PENALTY * (runner_up_score / best_score).clamp(0.0, 1.0);
        let confidence = round_confidence((raw_confidence * penalty).clamp(0.0, MAX_CONFIDENCE));

        let category = results[best_idx].0;
        let mut signals = results.swap_remove(best_idx).2;
        signals.sort_by(|a, b| {
            a.field_rank
                .cmp(&b.field_rank)
                .then_with(|| b.weight_bits.cmp(&a.weight_bits))
                .then_with(|| a.position.cmp(&b.position))
                .then_with(|| a.evidence.quote.cmp(&b.evidence.quote))
        });

        let mut evidence = Vec::with_capacity(MAX_CLASSIFICATION_EVIDENCE);
        for signal in signals {
            if evidence.len() >= MAX_CLASSIFICATION_EVIDENCE {
                break;
            }
            if !evidence.iter().any(|existing: &Evidence| {
                existing.field == signal.evidence.field && existing.quote == signal.evidence.quote
            }) {
                evidence.push(signal.evidence);
            }
        }

        Classification {
            issue_number: issue.number,
            category,
            confidence,
            evidence,
        }
    }
}

fn score_category(
    issue: &Issue,
    rule: &CategoryRules,
    extra: &CategoryExtraRules,
) -> (f64, Vec<MatchedSignal>) {
    let mut score = 0.0;
    let mut signals = Vec::new();

    // 1. Labels (strongest signal; cite exact label string).
    for (idx, label) in issue.labels.iter().enumerate() {
        let normalized = normalize_label(label);
        let matched = rule.labels.contains(&normalized.as_str())
            || extra.labels.iter().any(|entry| entry == &normalized);
        if matched {
            score += LABEL_WEIGHT;
            signals.push(MatchedSignal {
                evidence: Evidence::new(issue.number, EvidenceField::Labels, label.as_str()),
                field_rank: 0,
                weight_bits: (LABEL_WEIGHT * 100.0) as i64,
                position: idx,
            });
        }
    }

    // 2. Title signals.
    score += score_text_field(
        FieldSpec {
            issue_number: issue.number,
            field: EvidenceField::Title,
            field_rank: 1,
            text: &issue.title,
            strong_weight: TITLE_STRONG_WEIGHT,
            weak_weight: TITLE_WEAK_WEIGHT,
        },
        rule,
        extra,
        &mut signals,
    );

    // 3. Body signals.
    score += score_text_field(
        FieldSpec {
            issue_number: issue.number,
            field: EvidenceField::Body,
            field_rank: 2,
            text: &issue.body,
            strong_weight: BODY_STRONG_WEIGHT,
            weak_weight: BODY_WEAK_WEIGHT,
        },
        rule,
        extra,
        &mut signals,
    );

    (score, signals)
}

struct FieldSpec<'a> {
    issue_number: u64,
    field: EvidenceField,
    field_rank: u8,
    text: &'a str,
    strong_weight: f64,
    weak_weight: f64,
}

fn score_text_field(
    spec: FieldSpec<'_>,
    rule: &CategoryRules,
    extra: &CategoryExtraRules,
    signals: &mut Vec<MatchedSignal>,
) -> f64 {
    let FieldSpec {
        issue_number,
        field,
        field_rank,
        text,
        strong_weight,
        weak_weight,
    } = spec;
    let mut score = 0.0;
    let mut matched_duration: Option<&str> = None;

    if rule.match_duration_phrase {
        if let Some(span) = find_duration_phrase(text) {
            matched_duration = Some(span);
            score += strong_weight;
            signals.push(MatchedSignal {
                evidence: Evidence::new(issue_number, field, span),
                field_rank,
                weight_bits: (strong_weight * 100.0) as i64,
                position: span_position(text, span),
            });
        }
    }

    for phrase in rule
        .strong_phrases
        .iter()
        .copied()
        .chain(extra.strong_phrases.iter().map(String::as_str))
    {
        if let Some(span) = find_phrase_span(text, phrase) {
            score += strong_weight;
            signals.push(MatchedSignal {
                evidence: Evidence::new(issue_number, field, span),
                field_rank,
                weight_bits: (strong_weight * 100.0) as i64,
                position: span_position(text, span),
            });
        }
    }

    for term in rule
        .strong_terms
        .iter()
        .copied()
        .chain(extra.strong_terms.iter().map(String::as_str))
    {
        if let Some(span) = find_stemmed_word_span(text, term) {
            score += strong_weight;
            signals.push(MatchedSignal {
                evidence: Evidence::new(issue_number, field, span),
                field_rank,
                weight_bits: (strong_weight * 100.0) as i64,
                position: span_position(text, span),
            });
        }
    }

    for &phrase in rule.weak_phrases {
        if let Some(span) = find_phrase_span(text, phrase) {
            score += weak_weight;
            signals.push(MatchedSignal {
                evidence: Evidence::new(issue_number, field, span),
                field_rank,
                weight_bits: (weak_weight * 100.0) as i64,
                position: span_position(text, span),
            });
        }
    }

    for &term in rule.weak_terms {
        if let Some(span) = find_stemmed_word_span(text, term) {
            // Avoid double-counting `minute`/`second` already covered by a duration phrase.
            if matched_duration.is_some_and(|dur| dur.contains(span)) {
                continue;
            }
            score += weak_weight;
            signals.push(MatchedSignal {
                evidence: Evidence::new(issue_number, field, span),
                field_rank,
                weight_bits: (weak_weight * 100.0) as i64,
                position: span_position(text, span),
            });
        }
    }

    score
}

/// Find a verbatim duration phrase such as `"takes several minutes"` or `"takes 30 seconds"`.
fn find_duration_phrase(source: &str) -> Option<&str> {
    let words = word_spans(source);
    for (idx, &(_, _, word)) in words.iter().enumerate() {
        let lower = word.to_lowercase();
        if !matches!(lower.as_str(), "take" | "takes" | "took") {
            continue;
        }
        let max_end = (idx + 5).min(words.len());
        for &(end_start, end_byte, unit) in &words[idx + 1..max_end] {
            let unit_stem = stem(&unit.to_lowercase());
            if matches!(unit_stem.as_str(), "minute" | "second") {
                let start_byte = words[idx].0;
                // Only match within the same sentence/line (no newlines or sentence terminators).
                let between = &source[start_byte..end_start];
                if !between.contains(['\n', '.', '!', '?']) {
                    return Some(&source[start_byte..end_byte]);
                }
            }
        }
    }
    None
}

fn span_position(text: &str, span: &str) -> usize {
    text.find(span).unwrap_or(usize::MAX)
}

fn round_confidence(value: f64) -> f64 {
    let rounded = (value * 10_000.0).round() / 10_000.0;
    rounded.clamp(0.0, MAX_CONFIDENCE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(number: u64, title: &str, body: &str, labels: &[&str]) -> Issue {
        Issue {
            number,
            title: title.to_string(),
            body: body.to_string(),
            state: "open".to_string(),
            author: "tester".to_string(),
            labels: labels.iter().map(|s| (*s).to_string()).collect(),
            created_at: "2026-01-15T00:00:00Z".to_string(),
            updated_at: "2026-01-15T00:00:00Z".to_string(),
            comments: 0,
            html_url: format!("https://github.com/example/repo/issues/{number}"),
        }
    }

    #[test]
    fn rules_table_matches_category_order() {
        let rule_categories: Vec<Category> = RULES.iter().map(|r| r.category).collect();
        assert_eq!(rule_categories, CATEGORY_ORDER);
    }

    #[test]
    fn classifies_unlabeled_synthetic_issues_for_every_category() {
        let clf = RuleClassifier::new();

        let bug = issue(
            1,
            "Export fails with panic",
            "Steps to reproduce: click export, stack trace appears.",
            &[],
        );
        let c_bug = clf.classify(&bug);
        assert_eq!(c_bug.category, Category::Bug);
        assert!(c_bug.confidence >= 0.6 && c_bug.confidence < 1.0);
        c_bug.validate_against(&bug).expect("valid bug evidence");

        let enh = issue(
            2,
            "Add JSON output option",
            "It would help to support for scripting.",
            &[],
        );
        let c_enh = clf.classify(&enh);
        assert_eq!(c_enh.category, Category::Enhancement);
        assert!(c_enh.confidence >= 0.6 && c_enh.confidence < 1.0);
        c_enh.validate_against(&enh).expect("valid enh evidence");

        let docs = issue(
            3,
            "Typo in README guide",
            "The tutorial link in documentation is stale.",
            &[],
        );
        let c_docs = clf.classify(&docs);
        assert_eq!(c_docs.category, Category::Documentation);
        assert!(c_docs.confidence >= 0.6 && c_docs.confidence < 1.0);
        c_docs.validate_against(&docs).expect("valid docs evidence");

        let perf = issue(
            4,
            "Slow startup latency",
            "Initial scan takes 45 seconds and uses too much memory.",
            &[],
        );
        let c_perf = clf.classify(&perf);
        assert_eq!(c_perf.category, Category::Performance);
        assert!(c_perf.confidence >= 0.6 && c_perf.confidence < 1.0);
        c_perf.validate_against(&perf).expect("valid perf evidence");

        let vague = issue(5, "Question", "Hello, just checking in.", &[]);
        let c_vague = clf.classify(&vague);
        assert_eq!(c_vague.category, Category::Unknown);
        assert!(c_vague.confidence <= 0.25);
        assert!(c_vague.evidence.is_empty());
        c_vague
            .validate_against(&vague)
            .expect("valid unknown result");
    }

    #[test]
    fn tie_breaks_deterministically_by_category_order() {
        let clf = RuleClassifier::new();
        // Equal strong title signal for Bug ("crash") and Performance ("slow"), no body/label hits.
        let exact_tie = issue(10, "Crash when slow", "Neutral details only.", &[]);
        let result = clf.classify(&exact_tie);
        assert_eq!(result.category, Category::Bug);
        assert!(result.confidence < 0.5, "tied confidence should be lowered");
        result
            .validate_against(&exact_tie)
            .expect("valid tie evidence");
    }

    #[test]
    fn evidence_preserves_exact_source_casing_and_rejects_mismatched_case() {
        let clf = RuleClassifier::new();
        let item = issue(
            20,
            "CrAsH during export",
            "A Panic occurred while running the command.",
            &["Bug"],
        );
        let result = clf.classify(&item);
        assert_eq!(result.category, Category::Bug);
        assert!(result.evidence.len() <= MAX_CLASSIFICATION_EVIDENCE);
        assert!(result
            .evidence
            .iter()
            .any(|e| e.field == EvidenceField::Labels && e.quote == "Bug"));
        assert!(result
            .evidence
            .iter()
            .any(|e| e.field == EvidenceField::Title && e.quote == "CrAsH"));
        result.validate_against(&item).expect("verbatim quotes");

        let fabricated = Evidence::new(20, EvidenceField::Title, "crash");
        assert!(
            !fabricated.is_verbatim_in(&item),
            "case-mismatched quote must not validate as verbatim"
        );
    }

    #[test]
    fn duration_phrase_matches_exact_substring() {
        assert_eq!(
            find_duration_phrase("Triage run takes several minutes on large repos"),
            Some("takes several minutes")
        );
        assert_eq!(
            find_duration_phrase("Pass takes over four minutes on laptop."),
            Some("takes over four minutes")
        );
        assert_eq!(
            find_duration_phrase("Job took 12 seconds total."),
            Some("took 12 seconds")
        );
        assert_eq!(find_duration_phrase("No duration mentioned."), None);
    }

    #[test]
    fn extra_labels_and_keywords_classify_and_stay_isolated_by_category() {
        let mut cfg = ClassifierConfig::default();
        cfg.extra_labels.bug = vec!["  Sev:Critical  ".to_string()];
        cfg.extra_keywords.bug = vec!["frobnicate".to_string(), "outage banner".to_string()];
        cfg.extra_keywords.documentation = vec!["runbook".to_string()];
        let clf = RuleClassifier::from_config(&cfg);

        // Custom label matched case-insensitively with verbatim evidence quote.
        let by_label = issue(30, "Misc item", "Neutral text.", &["sev:critical"]);
        let c_label = clf.classify(&by_label);
        assert_eq!(c_label.category, Category::Bug);
        assert!(c_label.confidence >= 0.6);
        assert!(c_label
            .evidence
            .iter()
            .any(|e| e.field == EvidenceField::Labels && e.quote == "sev:critical"));
        c_label.validate_against(&by_label).expect("verbatim label");

        // Custom single-word keyword uses stemmed matching and stays verbatim.
        let by_kw = issue(31, "Panel frobnicates on login", "Neutral text.", &[]);
        let c_kw = clf.classify(&by_kw);
        assert_eq!(c_kw.category, Category::Bug);
        assert!(c_kw
            .evidence
            .iter()
            .any(|e| e.field == EvidenceField::Title && e.quote == "frobnicates"));
        c_kw.validate_against(&by_kw).expect("verbatim keyword");

        // Custom multi-word phrase works verbatim.
        let by_phrase = issue(32, "Outage Banner stuck", "Neutral text.", &[]);
        let c_phrase = clf.classify(&by_phrase);
        assert_eq!(c_phrase.category, Category::Bug);
        assert!(c_phrase
            .evidence
            .iter()
            .any(|e| e.field == EvidenceField::Title && e.quote == "Outage Banner"));
        c_phrase
            .validate_against(&by_phrase)
            .expect("verbatim phrase");

        // Category isolation: documentation keyword must not trigger bug.
        let doc_only = issue(33, "Refresh runbook", "Neutral text.", &[]);
        let c_doc = clf.classify(&doc_only);
        assert_eq!(c_doc.category, Category::Documentation);
        c_doc.validate_against(&doc_only).expect("verbatim doc");

        // Default classifier does NOT have the custom rules.
        let default_clf = RuleClassifier::new();
        assert_eq!(default_clf.classify(&by_label).category, Category::Unknown);
        assert_eq!(default_clf.classify(&by_kw).category, Category::Unknown);
        assert_eq!(default_clf.classify(&by_phrase).category, Category::Unknown);
        assert_eq!(default_clf.classify(&doc_only).category, Category::Unknown);
    }

    #[test]
    fn from_config_default_matches_new_on_bundled_fixture() {
        use crate::intake::fixture::FixtureSource;
        use crate::intake::{FetchRequest, IssueSource};

        let fixture_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("issues.json");
        let issues = FixtureSource::new(fixture_path)
            .fetch(&FetchRequest::default())
            .expect("fixture loads")
            .issues;

        let baseline = RuleClassifier::new();
        let configured = RuleClassifier::from_config(&ClassifierConfig::default());
        for item in &issues {
            assert_eq!(baseline.classify(item), configured.classify(item));
        }
    }

    #[test]
    fn duplicate_builtin_extras_do_not_double_score() {
        let mut cfg = ClassifierConfig::default();
        cfg.extra_labels.bug = vec!["bug".to_string(), "BUG".to_string()];
        cfg.extra_keywords.bug = vec!["crash".to_string(), "stack trace".to_string()];
        let baseline = RuleClassifier::new();
        let configured = RuleClassifier::from_config(&cfg);
        let item = issue(40, "Crash report", "See stack trace.", &["bug"]);
        assert_eq!(baseline.classify(&item), configured.classify(&item));
    }
}
