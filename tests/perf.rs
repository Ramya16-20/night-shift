use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use night_shift::classify::{Classifier, RuleClassifier};
use night_shift::duplicates::{
    compute_similarity, suggest_duplicates_with_threshold, DuplicateIndex, DUPLICATE_THRESHOLD,
    MAX_DUPLICATE_SUGGESTIONS,
};
use night_shift::intake::fixture::FixtureSource;
use night_shift::intake::{FetchRequest, FetchResult, IssueSource};
use night_shift::model::{Classification, DuplicateSuggestion, Issue};
use night_shift::pipeline::{
    run_pipeline_with_policy, run_pipeline_with_policy_parallel, PipelineConfig, PipelineOutcome,
    PipelinePolicy, INTERRUPT_EXIT_CODE,
};
use night_shift::report::{JSON_REPORT_FILE, MARKDOWN_REPORT_FILE};
use night_shift::state::{StateStore, STATE_FILE};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock ok")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "night-shift-perf-test-{label}-{}-{nanos}-{seq}",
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

struct AtomicCountingClassifier {
    inner: RuleClassifier,
    calls: AtomicUsize,
}

impl AtomicCountingClassifier {
    fn new() -> Self {
        Self {
            inner: RuleClassifier::new(),
            calls: AtomicUsize::new(0),
        }
    }

    fn count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Classifier for AtomicCountingClassifier {
    fn classify(&self, issue: &Issue) -> Classification {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.classify(issue)
    }
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("issues.json")
}

fn load_fixture_fetch() -> FetchResult {
    FixtureSource::new(fixture_path())
        .fetch(&FetchRequest::default())
        .expect("fixture loads")
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_night-shift"))
        .args(args)
        .output()
        .expect("night-shift binary runs")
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
    ];
    let mut rng = seed;
    let mut out: Vec<Issue> = Vec::with_capacity(count);
    for idx in 0..count {
        let number = (idx as u64) + 1;
        let (title, body) = if idx >= 10 && idx % 20 == 0 {
            let src = &out[idx - 10];
            (
                format!("{} again", src.title),
                format!("{} Reproduced.", src.body),
            )
        } else {
            let title_len = 3 + (lcg_next(&mut rng) % 4) as usize;
            let body_len = 6 + (lcg_next(&mut rng) % 12) as usize;
            let t: Vec<&str> = (0..title_len)
                .map(|_| VOCAB[(lcg_next(&mut rng) as usize) % VOCAB.len()])
                .collect();
            let b: Vec<&str> = (0..body_len)
                .map(|_| VOCAB[(lcg_next(&mut rng) as usize) % VOCAB.len()])
                .collect();
            (t.join(" "), b.join(" "))
        };
        out.push(Issue {
            number,
            title,
            body,
            state: "open".to_string(),
            author: "perf-test".to_string(),
            labels: Vec::new(),
            created_at: "2026-01-15T00:00:00Z".to_string(),
            updated_at: "2026-01-15T00:00:00Z".to_string(),
            comments: 0,
            html_url: format!("https://github.com/example/perf/issues/{number}"),
        });
    }
    out
}

#[test]
fn duplicate_index_matches_brute_force_on_200_issues() {
    let issues = synthetic_issues(200, 0xABCD_EF01_2345_6789);
    let indexed =
        suggest_duplicates_with_threshold(&issues, DUPLICATE_THRESHOLD, MAX_DUPLICATE_SUGGESTIONS);

    let mut indexed_pairs: BTreeMap<(u64, u64), f64> = BTreeMap::new();
    for s in &indexed {
        indexed_pairs.insert((s.issue_number, s.candidate_number), s.similarity);
    }

    let mut brute_pairs: BTreeMap<(u64, u64), f64> = BTreeMap::new();
    for (idx, target) in issues.iter().enumerate() {
        let mut cands: Vec<(f64, u64)> = Vec::new();
        for cand in &issues[..idx] {
            let (sim, shared) = compute_similarity(target, cand);
            if !shared.is_empty() && sim >= DUPLICATE_THRESHOLD {
                cands.push((sim, cand.number));
            }
        }
        cands.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        cands.truncate(MAX_DUPLICATE_SUGGESTIONS);
        for (sim, cand_num) in cands {
            brute_pairs.insert((target.number, cand_num), sim);
        }
    }

    assert_eq!(indexed_pairs, brute_pairs);
    assert!(!indexed.is_empty(), "expected synthetic duplicates");
}

#[test]
fn duplicate_index_finds_duplicates_on_600_synthetic_issues() {
    let issues = synthetic_issues(600, 0x1234_5678_9ABC_DEF0);
    let mut index = DuplicateIndex::new();
    let mut total_suggestions = 0usize;
    let mut sample: Option<DuplicateSuggestion> = None;

    for issue in &issues {
        let found = index.suggest(issue, DUPLICATE_THRESHOLD, MAX_DUPLICATE_SUGGESTIONS);
        if sample.is_none() {
            sample = found.first().cloned();
        }
        total_suggestions += found.len();
        index.add(issue);
    }

    assert_eq!(index.len(), 600);
    assert!(
        total_suggestions > 0,
        "expected at least one duplicate suggestion"
    );
    let s = sample.expect("sample suggestion present");
    assert!(s.candidate_number < s.issue_number);
    assert!(s.similarity >= DUPLICATE_THRESHOLD);
}

#[test]
fn cli_jobs_2_produces_byte_identical_reports_and_state_as_jobs_1() {
    let temp = TempDir::new("cli-jobs");
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().unwrap();

    let seq_state = temp.path.join("seq-state");
    let seq_out = temp.path.join("seq-out");
    let seq = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        seq_state.to_str().unwrap(),
        "--out",
        seq_out.to_str().unwrap(),
        "--jobs",
        "1",
    ]);
    assert!(
        seq.status.success(),
        "seq stderr: {}",
        String::from_utf8_lossy(&seq.stderr)
    );

    let par_state = temp.path.join("par-state");
    let par_out = temp.path.join("par-out");
    let par = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        par_state.to_str().unwrap(),
        "--out",
        par_out.to_str().unwrap(),
        "--jobs",
        "2",
    ]);
    assert!(
        par.status.success(),
        "par stderr: {}",
        String::from_utf8_lossy(&par.stderr)
    );

    assert_eq!(
        fs::read(seq_out.join(MARKDOWN_REPORT_FILE)).unwrap(),
        fs::read(par_out.join(MARKDOWN_REPORT_FILE)).unwrap(),
        "report.md must be byte-identical"
    );
    assert_eq!(
        fs::read(seq_out.join(JSON_REPORT_FILE)).unwrap(),
        fs::read(par_out.join(JSON_REPORT_FILE)).unwrap(),
        "report.json must be byte-identical"
    );
    assert_eq!(
        fs::read(seq_state.join(STATE_FILE)).unwrap(),
        fs::read(par_state.join(STATE_FILE)).unwrap(),
        "state.json must be byte-identical"
    );
}

#[test]
fn cli_jobs_65_exits_2_and_config_jobs_is_validated() {
    let bad = run_cli(&[
        "triage",
        "--fixture",
        fixture_path().to_str().unwrap(),
        "--jobs",
        "65",
    ]);
    assert_eq!(
        bad.status.code(),
        Some(2),
        "expected exit 2, stderr: {}",
        String::from_utf8_lossy(&bad.stderr)
    );

    let temp = TempDir::new("cfg-jobs");
    let cfg_path = temp.path.join("bad-jobs.toml");
    fs::write(&cfg_path, "[performance]\njobs = 65\n").unwrap();
    let cfg_bad = run_cli(&[
        "triage",
        "--config",
        cfg_path.to_str().unwrap(),
        "--fixture",
        fixture_path().to_str().unwrap(),
    ]);
    assert_eq!(cfg_bad.status.code(), Some(1));
    let stderr = String::from_utf8(cfg_bad.stderr).unwrap();
    assert!(stderr.contains("performance.jobs"), "{stderr}");

    // Valid config with jobs = 0 (auto) succeeds and CLI --jobs 1 overrides it.
    let ok_cfg = temp.path.join("ok-jobs.toml");
    fs::write(&ok_cfg, "[performance]\njobs = 0\n").unwrap();
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let ok_run = run_cli(&[
        "triage",
        "--config",
        ok_cfg.to_str().unwrap(),
        "--fixture",
        fixture_path().to_str().unwrap(),
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--jobs",
        "1",
    ]);
    assert!(
        ok_run.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&ok_run.stderr)
    );
}

#[test]
fn parallel_classification_classifies_each_needed_issue_once_and_respects_basis_reuse() {
    let temp = TempDir::new("par-counting");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let config = PipelineConfig {
        source_label: "fixture issues.json",
        source_fingerprint: "fixture:issues.json",
        state_dir: &state_dir,
        out_dir: &out_dir,
        fail_after: None,
    };
    let policy = PipelinePolicy {
        jobs: 4,
        ..PipelinePolicy::default()
    };
    let initial = load_fixture_fetch();

    // First run: all 6 issues classified exactly once.
    let clf1 = AtomicCountingClassifier::new();
    let out1 = run_pipeline_with_policy_parallel(&config, &initial, &clf1, &policy)
        .expect("parallel run succeeds");
    match out1 {
        PipelineOutcome::Completed { stats, .. } => {
            assert_eq!(stats.processed, 6);
            assert_eq!(stats.reused, 0);
            assert_eq!(stats.duplicates_recomputed, 0);
        }
        PipelineOutcome::Interrupted { .. } => panic!("expected completion"),
    }
    assert_eq!(clf1.count(), 6);

    // Replay: zero classifier calls.
    let clf2 = AtomicCountingClassifier::new();
    let out2 = run_pipeline_with_policy_parallel(&config, &initial, &clf2, &policy)
        .expect("parallel replay succeeds");
    match out2 {
        PipelineOutcome::Completed { stats, .. } => {
            assert_eq!(stats.processed, 0);
            assert_eq!(stats.reused, 6);
            assert_eq!(stats.duplicates_recomputed, 0);
        }
        PipelineOutcome::Interrupted { .. } => panic!("expected completion"),
    }
    assert_eq!(clf2.count(), 0);

    // Modify #101: only #101 is reclassified; #102..#106 reuse classification.
    let mut modified = initial.clone();
    modified.issues[0].body.push_str(" Updated context.");
    let clf3 = AtomicCountingClassifier::new();
    let out3 = run_pipeline_with_policy_parallel(&config, &modified, &clf3, &policy)
        .expect("parallel basis recompute succeeds");
    match out3 {
        PipelineOutcome::Completed { stats, .. } => {
            assert_eq!(stats.processed, 1);
            assert_eq!(stats.reused, 0);
            assert_eq!(stats.duplicates_recomputed, 5);
        }
        PipelineOutcome::Interrupted { .. } => panic!("expected completion"),
    }
    assert_eq!(clf3.count(), 1);
}

#[test]
fn parallel_fail_after_disables_preclassification_and_matches_sequential() {
    let temp = TempDir::new("par-fail-after");
    let fetch = load_fixture_fetch();

    let seq_state = temp.path.join("seq-state");
    let seq_out = temp.path.join("seq-out");
    let seq_cfg = PipelineConfig {
        source_label: "fixture issues.json",
        source_fingerprint: "fixture:issues.json",
        state_dir: &seq_state,
        out_dir: &seq_out,
        fail_after: Some(2),
    };
    let seq_clf = AtomicCountingClassifier::new();
    let seq_out_res =
        run_pipeline_with_policy(&seq_cfg, &fetch, &seq_clf, &PipelinePolicy::default())
            .expect("seq fail-after ok");

    let par_state = temp.path.join("par-state");
    let par_out = temp.path.join("par-out");
    let par_cfg = PipelineConfig {
        source_label: "fixture issues.json",
        source_fingerprint: "fixture:issues.json",
        state_dir: &par_state,
        out_dir: &par_out,
        fail_after: Some(2),
    };
    let par_policy = PipelinePolicy {
        jobs: 2,
        ..PipelinePolicy::default()
    };
    let par_clf = AtomicCountingClassifier::new();
    let par_out_res = run_pipeline_with_policy_parallel(&par_cfg, &fetch, &par_clf, &par_policy)
        .expect("par fail-after ok");

    match (seq_out_res, par_out_res) {
        (
            PipelineOutcome::Interrupted {
                stats: seq_stats, ..
            },
            PipelineOutcome::Interrupted {
                stats: par_stats, ..
            },
        ) => {
            assert_eq!(par_stats, seq_stats);
        }
        _ => panic!("expected both runs to interrupt"),
    }
    assert_eq!(seq_clf.count(), 2);
    assert_eq!(par_clf.count(), 2);

    let seq_snap = StateStore::new(&seq_state)
        .load_if_exists("fixture:issues.json")
        .unwrap()
        .unwrap();
    let par_snap = StateStore::new(&par_state)
        .load_if_exists("fixture:issues.json")
        .unwrap()
        .unwrap();
    assert_eq!(seq_snap, par_snap);

    // Also verify CLI exits 75 with --jobs 2 --fail-after 2.
    let cli_state = temp.path.join("cli-state");
    let cli_out = temp.path.join("cli-out");
    let cli = run_cli(&[
        "triage",
        "--fixture",
        fixture_path().to_str().unwrap(),
        "--state-dir",
        cli_state.to_str().unwrap(),
        "--out",
        cli_out.to_str().unwrap(),
        "--jobs",
        "2",
        "--fail-after",
        "2",
    ]);
    assert_eq!(cli.status.code(), Some(i32::from(INTERRUPT_EXIT_CODE)));
}
