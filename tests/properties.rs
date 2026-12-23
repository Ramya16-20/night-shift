use std::collections::BTreeMap;

use night_shift::duplicates::{
    compute_similarity, suggest_duplicates_with_threshold, DuplicateIndex,
};
use night_shift::model::{
    Category, Classification, DuplicateSuggestion, Evidence, EvidenceField, Issue,
};
use night_shift::normalize::{normalize_token_set, MIN_TOKEN_LEN, STOPWORDS};
use night_shift::report::{
    render_csv, render_html, render_json, MorningReport, CSV_HEADERS, REPORT_SCHEMA_VERSION,
};
use night_shift::state::{
    compute_basis_hash, compute_content_hash, IssueRecord, StateSnapshot, VerifiedOutcome,
    PIPELINE_VERSION, STATE_SCHEMA_VERSION,
};
use night_shift::verify::{Status, VerifiedIssue};
use proptest::prelude::*;

fn make_issue(
    number: u64,
    title: String,
    body: String,
    state: String,
    labels: Vec<String>,
    updated_at: String,
) -> Issue {
    Issue {
        number,
        title,
        body,
        state,
        author: "proptest".to_string(),
        labels,
        created_at: "2026-01-15T00:00:00Z".to_string(),
        updated_at,
        comments: 0,
        html_url: format!("https://github.com/example/night-shift/issues/{number}"),
    }
}

const VOCAB: &[&str] = &[
    "crash", "panic", "save", "report", "overdue", "filter", "export", "csv", "json", "html",
    "timeout", "slow", "memory", "readme", "typo", "guide", "config", "cache", "watch", "retry",
];

fn small_unicode_text() -> impl Strategy<Value = String> {
    proptest::string::string_regex("[a-zA-Z0-9 _.,:;!?\\-`*/\\[\\]()#@=+\"'\n\t\u{00e9}\u{03b1}\u{4e2d}\u{6587}\u{1f680}]{0,120}")
        .expect("valid regex")
}

fn vocab_sentence(min_words: usize, max_words: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(VOCAB), min_words..=max_words)
        .prop_map(|words| words.join(" "))
}

fn stopword_sentence() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(STOPWORDS), 1..=12).prop_map(|words| words.join(" "))
}

fn numeric_and_short_text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            proptest::string::string_regex("[0-9]{1,8}").expect("valid regex"),
            proptest::string::string_regex("[a-zA-Z]").expect("valid regex"),
        ],
        0..=15,
    )
    .prop_map(|parts| parts.join(" "))
}

fn arb_category() -> impl Strategy<Value = Category> {
    prop_oneof![
        Just(Category::Bug),
        Just(Category::Enhancement),
        Just(Category::Documentation),
        Just(Category::Performance),
        Just(Category::Unknown),
    ]
}

fn arb_status() -> impl Strategy<Value = Status> {
    prop_oneof![
        Just(Status::Suggested),
        Just(Status::NeedsHumanReview),
        Just(Status::SkippedClosed),
    ]
}

fn arb_evidence_field() -> impl Strategy<Value = EvidenceField> {
    prop_oneof![
        Just(EvidenceField::Title),
        Just(EvidenceField::Body),
        Just(EvidenceField::Labels),
    ]
}

fn arb_issue_for_dup(number: u64) -> impl Strategy<Value = Issue> {
    (
        vocab_sentence(0, 6),
        vocab_sentence(0, 10),
        prop_oneof![Just("open".to_string()), Just("closed".to_string())],
    )
        .prop_map(move |(title, body, state)| {
            make_issue(
                number,
                title,
                body,
                state,
                Vec::new(),
                "2026-01-15T00:00:00Z".to_string(),
            )
        })
}

fn arb_issue_set() -> impl Strategy<Value = Vec<Issue>> {
    prop::collection::btree_set(1u64..=200, 1..=10).prop_flat_map(|numbers| {
        let strategies: Vec<_> = numbers.into_iter().map(arb_issue_for_dup).collect();
        strategies
    })
}

fn arb_verified_issue(number: u64) -> impl Strategy<Value = VerifiedIssue> {
    (
        "[a-zA-Z0-9 ,\"'\n\t=<>&+@;:\\-]{0,80}",
        "[a-zA-Z0-9 ,\"'\n\t=<>&+@;:\\-]{0,80}",
        prop_oneof![Just("open".to_string()), Just("closed".to_string())],
        prop_oneof![
            Just(format!(
                "https://github.com/example/night-shift/issues/{number}"
            )),
            Just(format!("http://example.com/issues/{number}")),
            Just("javascript:alert(1)".to_string()),
            Just("JAVASCRIPT:alert(2)".to_string()),
            Just("data:text/html,<script>alert(3)</script>".to_string()),
        ],
        arb_status(),
        arb_category(),
        0u32..=100,
        prop::collection::vec("[a-zA-Z0-9 ,\"'\n=<>&+@;]{0,30}", 0..=3),
    )
        .prop_map(
            move |(title, body, state, url, status, category, conf_pct, reasons)| {
                let mut issue = make_issue(
                    number,
                    title.clone(),
                    body,
                    state,
                    vec!["bug".to_string()],
                    "2026-01-15T00:00:00Z".to_string(),
                );
                issue.html_url = url;
                let evidence = if title.is_empty() {
                    Vec::new()
                } else {
                    vec![Evidence::new(number, EvidenceField::Title, title)]
                };
                VerifiedIssue {
                    issue,
                    status,
                    classification: Classification {
                        issue_number: number,
                        category,
                        confidence: f64::from(conf_pct) / 100.0,
                        evidence,
                    },
                    duplicates: Vec::new(),
                    reasons,
                }
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn normalize_token_set_invariants_on_arbitrary_unicode(input in "\\PC{0,180}") {
        let first = normalize_token_set(&input);
        let second = normalize_token_set(&input);
        prop_assert_eq!(&first, &second);

        let max_tokens = input.chars().count().div_ceil(2);
        prop_assert!(
            first.len() <= max_tokens,
            "token count {} exceeded bound {} for {:?}",
            first.len(),
            max_tokens,
            input
        );

        let max_token_len = input.chars().count().saturating_mul(3).saturating_add(1);
        for token in &first {
            prop_assert!(!token.is_empty());
            prop_assert!(token.chars().count() >= MIN_TOKEN_LEN);
            prop_assert!(token.chars().count() <= max_token_len);
            // Use per-char `to_lowercase` fixed-point check because Unicode has
            // non-cased-mapping symbols like U+1D4D0 (`𝓐`) where `is_uppercase()`
            // is true even though `to_lowercase()` returns the character unchanged,
            // and Greek sigma depends on word-final context in `str::to_lowercase`.
            prop_assert!(token
                .chars()
                .all(|c| c.to_lowercase().eq(std::iter::once(c))));
            prop_assert!(token.chars().any(char::is_alphabetic));
        }
    }

    #[test]
    fn normalize_token_set_drops_stopwords_numbers_and_single_chars(
        stopwords in stopword_sentence(),
        noise in numeric_and_short_text(),
    ) {
        prop_assert!(normalize_token_set(&stopwords).is_empty());
        prop_assert!(normalize_token_set(&noise).is_empty());
    }

    #[test]
    fn normalize_token_set_idempotent_on_representative_vocab(
        sentence in vocab_sentence(0, 16),
    ) {
        // Note: on arbitrary English words, multi-pass suffix stripping can stem twice
        // (e.g. "settings" -> "setting" -> "sett") and stopwords are filtered pre-stemming
        // (e.g. "thes" -> "the"), so idempotence is checked over clean triage vocabulary.
        let once = normalize_token_set(&sentence);
        let joined = once.iter().cloned().collect::<Vec<_>>().join(" ");
        let twice = normalize_token_set(&joined);
        prop_assert_eq!(once, twice);
    }

    #[test]
    fn similarity_is_finite_bounded_symmetric_and_sorted(
        a_title in small_unicode_text(),
        a_body in small_unicode_text(),
        b_title in small_unicode_text(),
        b_body in small_unicode_text(),
    ) {
        let a = make_issue(1, a_title, a_body, "open".to_string(), Vec::new(), "2026-01-15T00:00:00Z".to_string());
        let b = make_issue(2, b_title, b_body, "open".to_string(), Vec::new(), "2026-01-15T00:00:00Z".to_string());

        let (ab_sim, ab_terms) = compute_similarity(&a, &b);
        let (ba_sim, ba_terms) = compute_similarity(&b, &a);

        prop_assert!(ab_sim.is_finite());
        prop_assert!((0.0..=1.0).contains(&ab_sim));
        prop_assert_eq!(ab_sim, ba_sim);
        prop_assert_eq!(&ab_terms, &ba_terms);
        prop_assert!(ab_terms.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn similarity_identity_and_empty_or_stopword_topics(
        sentence in vocab_sentence(1, 10),
        body in vocab_sentence(0, 10),
        stop_title in stopword_sentence(),
        stop_body in stopword_sentence(),
    ) {
        let nonempty = make_issue(1, sentence, body, "open".to_string(), Vec::new(), "2026-01-15T00:00:00Z".to_string());
        let (self_sim, self_terms) = compute_similarity(&nonempty, &nonempty);
        prop_assert_eq!(self_sim, 1.0);
        prop_assert!(!self_terms.is_empty());

        let empty = make_issue(2, String::new(), String::new(), "open".to_string(), Vec::new(), "2026-01-15T00:00:00Z".to_string());
        let stops = make_issue(3, stop_title, stop_body, "open".to_string(), Vec::new(), "2026-01-15T00:00:00Z".to_string());

        prop_assert_eq!(compute_similarity(&empty, &nonempty), (0.0, Vec::new()));
        prop_assert_eq!(compute_similarity(&stops, &nonempty), (0.0, Vec::new()));
        prop_assert_eq!(compute_similarity(&empty, &stops), (0.0, Vec::new()));
    }

    #[test]
    fn duplicate_index_matches_batch_across_thresholds(
        issues in arb_issue_set(),
        max_per_issue in 0usize..=5,
    ) {
        let by_number: BTreeMap<u64, &Issue> = issues.iter().map(|i| (i.number, i)).collect();

        for threshold in [0.0, 0.35, 0.75] {
            let batch = suggest_duplicates_with_threshold(&issues, threshold, max_per_issue);

            let mut index = DuplicateIndex::new();
            let mut incremental = Vec::new();
            for issue in &issues {
                incremental.extend(index.suggest(issue, threshold, max_per_issue));
                index.add(issue);
            }

            prop_assert_eq!(&incremental, &batch);
            for suggestion in &batch {
                let target = by_number[&suggestion.issue_number];
                let candidate = by_number[&suggestion.candidate_number];
                prop_assert!(suggestion.candidate_number < suggestion.issue_number);
                prop_assert!(suggestion.similarity >= threshold);
                prop_assert!(suggestion.validate_against(target, candidate).is_ok());
            }
        }
    }

    #[test]
    fn content_hash_is_deterministic_and_sensitive_to_canonical_fields(
        number in 1u64..1000,
        title in "[a-zA-Z0-9 ]{0,40}",
        body in "[a-zA-Z0-9 ]{0,60}",
        label in "[a-z]{1,12}",
        suffix in "[a-z0-9]{1,8}",
    ) {
        let base = make_issue(
            number,
            title.clone(),
            body.clone(),
            "open".to_string(),
            vec![label.clone()],
            "2026-01-15T00:00:00Z".to_string(),
        );
        let h_base = compute_content_hash(&base);
        prop_assert_eq!(&h_base, &compute_content_hash(&base));

        let mut diff_num = base.clone();
        diff_num.number = number.saturating_add(1);
        prop_assert_ne!(&h_base, &compute_content_hash(&diff_num));

        let mut diff_title = base.clone();
        diff_title.title.push_str(&suffix);
        prop_assert_ne!(&h_base, &compute_content_hash(&diff_title));

        let mut diff_body = base.clone();
        diff_body.body.push_str(&suffix);
        prop_assert_ne!(&h_base, &compute_content_hash(&diff_body));

        let mut diff_state = base.clone();
        diff_state.state = "closed".to_string();
        prop_assert_ne!(&h_base, &compute_content_hash(&diff_state));

        let mut diff_labels = base.clone();
        diff_labels.labels.push(suffix.clone());
        prop_assert_ne!(&h_base, &compute_content_hash(&diff_labels));

        let mut diff_updated = base.clone();
        diff_updated.updated_at = "2026-01-16T00:00:00Z".to_string();
        prop_assert_ne!(&h_base, &compute_content_hash(&diff_updated));
    }

    #[test]
    fn basis_hash_is_deterministic_order_independent_and_change_sensitive(
        pairs in prop::collection::vec((1u64..1000, "[0-9a-f]{8}"), 1..=8),
    ) {
        // Note: `compute_basis_hash` intentionally sorts `(number, content_hash)` pairs
        // before hashing, so it is order-independent rather than order-sensitive.
        let h1 = compute_basis_hash(&pairs);
        let h2 = compute_basis_hash(&pairs);
        prop_assert_eq!(&h1, &h2);

        let mut reversed = pairs.clone();
        reversed.reverse();
        prop_assert_eq!(&h1, &compute_basis_hash(&reversed));

        let mut mutated = pairs.clone();
        mutated[0].1.push('x');
        prop_assert_ne!(&h1, &compute_basis_hash(&mutated));

        let mut extended = pairs;
        extended.push((u64::MAX, "deadbeef".to_string()));
        prop_assert_ne!(&h1, &compute_basis_hash(&extended));
    }

    #[test]
    fn state_snapshot_json_roundtrip_preserves_equality(
        source in "[a-zA-Z0-9_:/.-]{1,32}",
        cursor in proptest::option::of("[0-9TZ:-]{10,25}"),
        etag in proptest::option::of("[a-zA-Z0-9\"-]{1,20}"),
        records in prop::collection::btree_set(1u64..100, 0..=4),
        category in arb_category(),
        status in arb_status(),
        field in arb_evidence_field(),
        conf_pct in 0u32..=100,
    ) {
        let mut snap = StateSnapshot {
            schema_version: STATE_SCHEMA_VERSION,
            pipeline_version: PIPELINE_VERSION.to_string(),
            source,
            cursor,
            etag,
            issues: BTreeMap::new(),
        };

        for number in records {
            let issue = make_issue(
                number,
                format!("Issue {number}"),
                "Body text".to_string(),
                "open".to_string(),
                vec!["bug".to_string()],
                "2026-01-15T00:00:00Z".to_string(),
            );
            let dup = if number > 1 {
                vec![DuplicateSuggestion {
                    issue_number: number,
                    candidate_number: number - 1,
                    similarity: 0.5,
                    shared_terms: vec!["issue".to_string()],
                    evidence: vec![Evidence::new(number, field, "Issue")],
                }]
            } else {
                Vec::new()
            };
            snap.issues.insert(
                number,
                IssueRecord {
                    number,
                    content_hash: compute_content_hash(&issue),
                    basis_hash: compute_basis_hash(&[]),
                    classification: Classification {
                        issue_number: number,
                        category,
                        confidence: f64::from(conf_pct) / 100.0,
                        evidence: vec![Evidence::new(number, EvidenceField::Title, "Issue")],
                    },
                    duplicate_suggestions: dup.clone(),
                    verified: VerifiedOutcome {
                        status,
                        reasons: vec!["check".to_string()],
                        duplicates: dup,
                    },
                    issue: Some(issue),
                },
            );
        }

        let json = serde_json::to_string(&snap).expect("serialize snapshot");
        let parsed: StateSnapshot = serde_json::from_str(&json).expect("deserialize snapshot");
        prop_assert_eq!(parsed, snap);
    }

    #[test]
    fn report_json_and_csv_preserve_structure_and_quote_safely(
        source in "[a-zA-Z0-9 _.,\"'\n<>&]{1,40}",
        items in prop::collection::vec(arb_verified_issue(1), 0..=5).prop_map(|mut v| {
            for (idx, item) in v.iter_mut().enumerate() {
                let n = (idx as u64) + 1;
                item.issue.number = n;
                item.classification.issue_number = n;
                for ev in &mut item.classification.evidence {
                    ev.issue_number = n;
                }
            }
            v
        }),
    ) {
        let report = MorningReport::from_verified(&source, &items);

        // JSON round-trip.
        let json = render_json(&report).expect("json renders");
        let parsed: MorningReport = serde_json::from_str(&json).expect("json parses");
        prop_assert_eq!(parsed.schema_version, REPORT_SCHEMA_VERSION);
        prop_assert_eq!(&parsed.summary, &report.summary);
        prop_assert_eq!(&parsed.source, &report.source);
        prop_assert_eq!(&parsed, &report);

        // CSV structure and escaping.
        let csv_out = render_csv(&report).expect("csv renders");
        let expected_header = CSV_HEADERS.join(",");
        prop_assert!(csv_out.starts_with(&expected_header));
        let has_bom = csv_out.starts_with('\u{feff}');
        prop_assert!(!has_bom, "CSV output must not contain UTF-8 BOM");
        prop_assert!(!csv_out.contains('\r'));

        let mut reader = csv::ReaderBuilder::new()
            .has_headers(true)
            .from_reader(csv_out.as_bytes());
        let rows: Vec<csv::StringRecord> = reader
            .records()
            .map(|r| r.expect("valid CSV record"))
            .collect();
        prop_assert_eq!(rows.len(), report.summary.issues_fetched);
        for row in &rows {
            prop_assert_eq!(row.len(), CSV_HEADERS.len());
            // Formula-injection neutralization check on text columns.
            for col in [1usize, 2, 3, 5, 6, 8, 9] {
                let cell = row.get(col).unwrap_or("");
                if let Some(first_non_ws) = cell.trim_start().chars().next() {
                    prop_assert!(
                        !matches!(first_non_ws, '=' | '+' | '-' | '@'),
                        "unneutralized formula prefix in col {col}: {:?}",
                        cell
                    );
                }
            }
        }
    }

    #[test]
    fn report_html_escapes_script_payloads_and_rejects_unsafe_urls(
        payload in "[a-zA-Z0-9 '\"]{0,30}",
        bad_url in prop_oneof![
            Just("javascript:alert(1)".to_string()),
            Just("  JavaScript:void(0)".to_string()),
            Just("data:text/html,<script>x</script>".to_string()),
            Just("vbscript:msgbox(1)".to_string()),
        ],
    ) {
        let injected = format!("<script>{payload}</script>");
        let mut issue = make_issue(
            1,
            injected.clone(),
            format!("body {injected}"),
            "open".to_string(),
            vec!["bug".to_string()],
            "2026-01-15T00:00:00Z".to_string(),
        );
        issue.html_url = bad_url;
        let verified = vec![VerifiedIssue {
            issue,
            status: Status::NeedsHumanReview,
            classification: Classification {
                issue_number: 1,
                category: Category::Bug,
                confidence: 0.4,
                evidence: vec![Evidence::new(1, EvidenceField::Title, injected.clone())],
            },
            duplicates: Vec::new(),
            reasons: vec![format!("note {injected}")],
        }];
        let report = MorningReport::from_verified(&injected, &verified);
        let html = render_html(&report);

        prop_assert!(!html.contains(&injected));
        prop_assert!(html.contains("&lt;script&gt;"));
        let lower = html.to_ascii_lowercase();
        prop_assert!(!lower.contains("href=\"javascript:"));
        prop_assert!(!lower.contains("href=\"data:"));
        prop_assert!(!lower.contains("href=\"vbscript:"));
    }
}
