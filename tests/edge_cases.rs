use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use night_shift::analyze_issues;
use night_shift::classify::{Classifier, RuleClassifier};
use night_shift::duplicates::{compute_similarity, DuplicateIndex};
use night_shift::intake::fixture::FixtureSource;
use night_shift::intake::{FetchRequest, IssueSource};
use night_shift::llm::{build_chat_request_body, MAX_PROMPT_BODY_CHARS, MAX_PROMPT_TITLE_CHARS};
use night_shift::model::{Category, Classification, Evidence, EvidenceField, Issue};
use night_shift::normalize::normalize_token_set;
use night_shift::pipeline::{run_pipeline, PipelineConfig, PipelineOutcome};
use night_shift::report::{
    render_csv, render_html, render_json, render_markdown, MorningReport, JSON_REPORT_FILE,
    MARKDOWN_REPORT_FILE,
};
use night_shift::state::{StateStore, STATE_FILE};
use night_shift::verify::{verify_analyses, Status, VerifiedIssue};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock ok")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "night-shift-edge-test-{label}-{}-{nanos}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("issues.json")
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_night-shift"))
        .args(args)
        .output()
        .expect("night-shift binary runs")
}

fn make_issue(number: u64, title: &str, body: &str, labels: &[&str]) -> Issue {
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
        html_url: format!("https://github.com/example/night-shift/issues/{number}"),
    }
}

#[test]
fn unicode_emoji_and_cjk_flow_through_pipeline_and_all_reports() {
    let i1 = make_issue(
        1,
        "Crash 🚨 日本語のレポート保存 <script>alert(1)</script>",
        "クラッシュします café naïve 🚀 中文测试 index out of bounds",
        &["bug"],
    );
    let i2 = make_issue(
        2,
        "Crash 🚨 日本語のレポート保存 again",
        "同じエラー café naïve 🚀 中文测试 index out of bounds",
        &["bug"],
    );
    let issues = vec![i1.clone(), i2.clone()];

    // Classification and duplicates handle multibyte UTF-8 deterministically.
    let analyses_a = analyze_issues(&issues, &RuleClassifier::new());
    let analyses_b = analyze_issues(&issues, &RuleClassifier::new());
    assert_eq!(analyses_a, analyses_b);

    let (sim, shared) = compute_similarity(&i1, &i2);
    assert!(sim.is_finite() && (0.0..=1.0).contains(&sim));
    assert!(!shared.is_empty());

    let mut index = DuplicateIndex::new();
    index.add(&i1);
    let _ = index.suggest(&i2, 0.25, 3);

    let verified = verify_analyses(&issues, &analyses_a);
    let report = MorningReport::from_verified("unicode-edge", &verified);

    let md = render_markdown(&report);
    assert!(md.contains("日本語のレポート保存"));
    assert!(md.contains("🚨"));

    let json = render_json(&report).expect("json renders");
    let parsed: MorningReport = serde_json::from_str(&json).expect("json parses");
    assert_eq!(parsed, report);

    let csv_out = render_csv(&report).expect("csv renders");
    assert!(csv_out.contains("日本語のレポート保存"));
    assert!(csv_out.contains("🚨"));

    let html = render_html(&report);
    assert!(html.contains("日本語のレポート保存"));
    assert!(html.contains("🚨"));
    assert!(!html.contains("<script>alert(1)</script>"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
}

#[test]
fn csv_injection_variants_are_all_neutralized() {
    let variants = [
        "=cmd",
        "+1",
        "-2+3",
        "@SUM(A1:A2)",
        "\t=cmd",
        "  +1",
        "\t -2+3",
        "   @SUM(A1)",
        "\r\n=1+1",
    ];

    let verified: Vec<VerifiedIssue> = variants
        .iter()
        .enumerate()
        .map(|(idx, title)| {
            let number = (idx as u64) + 1;
            VerifiedIssue {
                issue: make_issue(number, title, "body", &["bug"]),
                status: Status::NeedsHumanReview,
                classification: Classification {
                    issue_number: number,
                    category: Category::Bug,
                    confidence: 0.5,
                    evidence: vec![Evidence::new(number, EvidenceField::Title, *title)],
                },
                duplicates: Vec::new(),
                reasons: vec![(*title).to_string()],
            }
        })
        .collect();

    let report = MorningReport::from_verified("csv-injection", &verified);
    let csv_out = render_csv(&report).expect("csv renders");
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .from_reader(csv_out.as_bytes());
    let rows: Vec<csv::StringRecord> = reader.records().map(|r| r.expect("row parses")).collect();
    assert_eq!(rows.len(), variants.len());

    let by_num: BTreeMap<usize, &csv::StringRecord> = rows
        .iter()
        .map(|r| (r.get(0).unwrap().parse::<usize>().unwrap(), r))
        .collect();

    for (idx, raw) in variants.iter().enumerate() {
        let row = by_num[&(idx + 1)];
        let expected = format!("'{raw}");
        assert_eq!(row.get(1), Some(expected.as_str()), "title col for {raw:?}");
        assert_eq!(
            row.get(9),
            Some(expected.as_str()),
            "review_reasons col for {raw:?}"
        );
    }
}

#[test]
fn very_long_multibyte_issue_and_llm_prompt_truncation_do_not_panic() {
    let long_title = "🚀crash ".repeat(16_000); // > 100k chars
    let long_body = "é日本語 panic report ".repeat(8_000); // > 100k chars
    assert!(long_title.chars().count() > 100_000);
    assert!(long_body.chars().count() > 100_000);

    let issue = make_issue(1, &long_title, &long_body, &["bug"]);

    // Normalization and classification are deterministic and handle 100k+ chars.
    let tokens1 = normalize_token_set(&issue.title);
    let tokens2 = normalize_token_set(&issue.title);
    assert_eq!(tokens1, tokens2);
    assert!(tokens1.contains("crash"));

    let clf = RuleClassifier::new();
    let c1 = clf.classify(&issue);
    let c2 = clf.classify(&issue);
    assert_eq!(c1, c2);
    assert_eq!(c1.category, Category::Bug);

    let (sim, _) = compute_similarity(&issue, &issue);
    assert_eq!(sim, 1.0);

    // Report rendering succeeds and is deterministic.
    let verified = verify_analyses(
        std::slice::from_ref(&issue),
        &[night_shift::IssueAnalysis {
            classification: c1,
            duplicates: Vec::new(),
        }],
    );
    let report = MorningReport::from_verified("long-issue", &verified);
    let json1 = render_json(&report).expect("json renders");
    let json2 = render_json(&report).expect("json renders");
    assert_eq!(json1, json2);

    // LLM prompt builder truncates strictly on UTF-8 char boundaries.
    let body_json = build_chat_request_body("gpt-4o-mini", &issue).expect("prompt builds");
    let parsed: serde_json::Value = serde_json::from_str(&body_json).expect("valid JSON");
    let user_content = parsed["messages"][1]["content"].as_str().expect("user str");
    let payload: serde_json::Value =
        serde_json::from_str(user_content).expect("valid payload JSON");
    let prompt_title = payload["title"].as_str().expect("title str");
    let prompt_body = payload["body"].as_str().expect("body str");
    assert_eq!(prompt_title.chars().count(), MAX_PROMPT_TITLE_CHARS);
    assert_eq!(prompt_body.chars().count(), MAX_PROMPT_BODY_CHARS);
}

#[test]
fn config_empty_file_uses_defaults_and_unknown_nested_key_exits_one() {
    let temp = TempDir::new("config-edge");
    let fixture = fixture_path();

    // Empty config file produces byte-identical reports to default invocation.
    let empty_cfg = temp.path.join("empty.toml");
    fs::write(&empty_cfg, "").unwrap();

    let default_state = temp.path.join("default-state");
    let default_out = temp.path.join("default-out");
    let empty_state = temp.path.join("empty-state");
    let empty_out = temp.path.join("empty-out");

    let d = run_cli(&[
        "triage",
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        default_state.to_str().unwrap(),
        "--out",
        default_out.to_str().unwrap(),
    ]);
    assert!(d.status.success());

    let e = run_cli(&[
        "triage",
        "--config",
        empty_cfg.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        empty_state.to_str().unwrap(),
        "--out",
        empty_out.to_str().unwrap(),
    ]);
    assert!(
        e.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&e.stderr)
    );
    assert_eq!(
        fs::read(default_out.join(MARKDOWN_REPORT_FILE)).unwrap(),
        fs::read(empty_out.join(MARKDOWN_REPORT_FILE)).unwrap()
    );
    assert_eq!(
        fs::read(default_out.join(JSON_REPORT_FILE)).unwrap(),
        fs::read(empty_out.join(JSON_REPORT_FILE)).unwrap()
    );

    // Unknown nested key exits 1 naming the file and field.
    let bad_cfg = temp.path.join("nested-unknown.toml");
    fs::write(&bad_cfg, "[classifier.llm]\nextra_nested_key = true\n").unwrap();
    let bad = run_cli(&[
        "triage",
        "--config",
        bad_cfg.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
    ]);
    assert_eq!(bad.status.code(), Some(1));
    let stderr = String::from_utf8(bad.stderr).unwrap();
    assert!(stderr.contains("nested-unknown.toml"), "{stderr}");
    assert!(stderr.contains("extra_nested_key"), "{stderr}");
}

#[test]
fn cli_jobs_overrides_config_jobs() {
    let temp = TempDir::new("jobs-override");
    let fixture = fixture_path();
    let cfg_path = temp.path.join("jobs.toml");
    fs::write(&cfg_path, "[performance]\njobs = 4\n").unwrap();

    let state_cfg = temp.path.join("state-cfg");
    let out_cfg = temp.path.join("out-cfg");
    let state_cli = temp.path.join("state-cli");
    let out_cli = temp.path.join("out-cli");

    let run_cfg = run_cli(&[
        "triage",
        "--config",
        cfg_path.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        state_cfg.to_str().unwrap(),
        "--out",
        out_cfg.to_str().unwrap(),
    ]);
    assert!(run_cfg.status.success());

    let run_override = run_cli(&[
        "triage",
        "--config",
        cfg_path.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        state_cli.to_str().unwrap(),
        "--out",
        out_cli.to_str().unwrap(),
        "--jobs",
        "1",
    ]);
    assert!(run_override.status.success());
    assert_eq!(
        fs::read(out_cfg.join(JSON_REPORT_FILE)).unwrap(),
        fs::read(out_cli.join(JSON_REPORT_FILE)).unwrap()
    );
}

#[test]
fn state_compatibility_mode_mismatch_malformed_json_and_unwritable_dir() {
    let temp = TempDir::new("state-compat");
    let fixture = fixture_path();

    // 1. Classifier mode mismatch fails with exit 1.
    let mode_state = temp.path.join("mode-state");
    let mode_out = temp.path.join("mode-out");
    let first = run_cli(&[
        "triage",
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        mode_state.to_str().unwrap(),
        "--out",
        mode_out.to_str().unwrap(),
    ]);
    assert!(first.status.success());

    let hybrid_cfg = temp.path.join("hybrid.toml");
    fs::write(
        &hybrid_cfg,
        "[classifier]\nmode = \"hybrid\"\n[classifier.llm]\napi_key_env = \"NIGHT_SHIFT_EDGE_UNSET\"\n",
    )
    .unwrap();
    let mismatch = run_cli(&[
        "triage",
        "--config",
        hybrid_cfg.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        mode_state.to_str().unwrap(),
        "--out",
        mode_out.to_str().unwrap(),
    ]);
    assert_eq!(mismatch.status.code(), Some(1));
    let mismatch_err = String::from_utf8(mismatch.stderr).unwrap();
    assert!(mismatch_err.contains("pipeline_version"), "{mismatch_err}");
    assert!(mismatch_err.contains("fresh --state-dir"), "{mismatch_err}");

    // 2. Malformed state.json fails cleanly with exit 1.
    let corrupt_state = temp.path.join("corrupt-state");
    fs::create_dir_all(&corrupt_state).unwrap();
    fs::write(corrupt_state.join(STATE_FILE), "{truncated-json").unwrap();
    let corrupt = run_cli(&[
        "triage",
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        corrupt_state.to_str().unwrap(),
        "--out",
        temp.path.join("corrupt-out").to_str().unwrap(),
    ]);
    assert_eq!(corrupt.status.code(), Some(1));
    let corrupt_err = String::from_utf8(corrupt.stderr).unwrap();
    assert!(corrupt_err.contains("state.json"), "{corrupt_err}");

    // 3. State dir pointing to an existing regular file fails cleanly with exit 1.
    let file_as_dir = temp.path.join("not-a-dir");
    fs::write(&file_as_dir, "plain file").unwrap();
    let unwritable = run_cli(&[
        "triage",
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        file_as_dir.to_str().unwrap(),
        "--out",
        temp.path.join("file-out").to_str().unwrap(),
    ]);
    assert_eq!(unwritable.status.code(), Some(1));
    let unwritable_err = String::from_utf8(unwritable.stderr).unwrap();
    assert!(unwritable_err.starts_with("error: "), "{unwritable_err}");
    assert!(StateStore::new(&file_as_dir).ensure_dir().is_err());
    let absent_dir = temp.path.join("absent-state-dir");
    assert!(matches!(
        StateStore::new(&absent_dir).load_raw_if_exists(),
        Ok(None)
    ));
}

struct CountingClassifier {
    inner: RuleClassifier,
    calls: RefCell<Vec<u64>>,
}

impl CountingClassifier {
    fn new() -> Self {
        Self {
            inner: RuleClassifier::new(),
            calls: RefCell::new(Vec::new()),
        }
    }

    fn take_calls(&self) -> Vec<u64> {
        std::mem::take(&mut *self.calls.borrow_mut())
    }
}

impl Classifier for CountingClassifier {
    fn classify(&self, issue: &Issue) -> Classification {
        self.calls.borrow_mut().push(issue.number);
        self.inner.classify(issue)
    }
}

#[test]
fn resume_with_single_changed_issue_reclassifies_only_that_issue() {
    let temp = TempDir::new("single-change");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let cfg = PipelineConfig {
        source_label: "fixture issues.json",
        source_fingerprint: "fixture:issues.json",
        state_dir: &state_dir,
        out_dir: &out_dir,
        fail_after: None,
    };
    let classifier = CountingClassifier::new();
    let mut fetch = FixtureSource::new(fixture_path())
        .fetch(&FetchRequest::default())
        .expect("fixture loads");

    let first = run_pipeline(&cfg, &fetch, &classifier).expect("initial run succeeds");
    assert!(matches!(first, PipelineOutcome::Completed { .. }));
    assert_eq!(classifier.take_calls().len(), 6);

    // Edit only issue #104 (index 3); only #104 should be reclassified.
    fetch.issues[3].body.push_str(" Clarified example.");
    let second = run_pipeline(&cfg, &fetch, &classifier).expect("second run succeeds");
    match second {
        PipelineOutcome::Completed { stats, .. } => {
            assert_eq!(stats.processed, 1);
            assert_eq!(stats.reused, 3); // #101, #102, #103
            assert_eq!(stats.duplicates_recomputed, 2); // #105, #106
        }
        PipelineOutcome::Interrupted { .. } => panic!("expected completion"),
    }
    assert_eq!(classifier.take_calls(), vec![104]);
}

#[test]
fn watch_cycles_zero_exits_two_with_clear_error() {
    let output = run_cli(&[
        "triage",
        "--fixture",
        fixture_path().to_str().unwrap(),
        "--watch",
        "--cycles",
        "0",
    ]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("greater than zero"), "{stderr}");
}
