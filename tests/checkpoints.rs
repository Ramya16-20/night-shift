use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use night_shift::classify::{Classifier, RuleClassifier};
use night_shift::intake::fixture::FixtureSource;
use night_shift::intake::{FetchRequest, FetchResult, IssueSource};
use night_shift::model::{Classification, Issue};
use night_shift::pipeline::{run_pipeline, PipelineConfig, PipelineOutcome, INTERRUPT_EXIT_CODE};
use night_shift::report::{JSON_REPORT_FILE, MARKDOWN_REPORT_FILE};
use night_shift::state::{LogEvent, StateStore, STATE_FILE};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock ok")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "night-shift-checkpoint-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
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

#[test]
fn counting_classifier_resume_content_change_basis_change_and_closed_issue() {
    let temp = TempDir::new("counting");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let config = PipelineConfig {
        source_label: "fixture issues.json",
        source_fingerprint: "fixture:issues.json",
        state_dir: &state_dir,
        out_dir: &out_dir,
        fail_after: Some(2),
    };
    let classifier = CountingClassifier::new();
    let initial = load_fixture_fetch();

    // 1. Interrupt after classifying 2 issues (#101, #102).
    let outcome = run_pipeline(&config, &initial, &classifier).expect("interrupted run ok");
    match outcome {
        PipelineOutcome::Interrupted { stats, .. } => {
            assert_eq!(stats.processed, 2);
            assert_eq!(stats.reused, 0);
            assert!(!stats.resumed);
        }
        PipelineOutcome::Completed { .. } => panic!("expected interruption"),
    }
    assert_eq!(classifier.take_calls(), vec![101, 102]);
    assert!(!out_dir.join(MARKDOWN_REPORT_FILE).exists());
    assert!(!out_dir.join(JSON_REPORT_FILE).exists());

    // 2. Resume without fail_after: #101 and #102 must NOT call the classifier again.
    let resume_config = PipelineConfig {
        fail_after: None,
        ..config.clone()
    };
    let outcome = run_pipeline(&resume_config, &initial, &classifier).expect("resume ok");
    match outcome {
        PipelineOutcome::Completed { stats, .. } => {
            assert!(stats.resumed);
            assert_eq!(stats.processed, 4);
            assert_eq!(stats.reused, 2);
            assert_eq!(stats.duplicates_recomputed, 0);
        }
        PipelineOutcome::Interrupted { .. } => panic!("expected completion"),
    }
    // #106 is closed and classified once here so it is recorded and never re-evaluated.
    assert_eq!(classifier.take_calls(), vec![103, 104, 105, 106]);

    // 3. Idempotent replay: zero classifier calls, all 6 reused (including closed #106).
    let outcome = run_pipeline(&resume_config, &initial, &classifier).expect("replay ok");
    match outcome {
        PipelineOutcome::Completed { stats, .. } => {
            assert!(stats.resumed);
            assert_eq!(stats.processed, 0);
            assert_eq!(stats.reused, 6);
            assert_eq!(stats.duplicates_recomputed, 0);
        }
        PipelineOutcome::Interrupted { .. } => panic!("expected completion"),
    }
    assert!(classifier.take_calls().is_empty());

    // 4. Modify an earlier issue (#101): #101 is reclassified, while #102..#106 reuse
    //    classification and only recompute duplicates/verification.
    let mut modified_earlier = initial.clone();
    modified_earlier.issues[0].body =
        format!("{} Additional context.", modified_earlier.issues[0].body);

    let outcome =
        run_pipeline(&resume_config, &modified_earlier, &classifier).expect("basis change ok");
    match outcome {
        PipelineOutcome::Completed { stats, .. } => {
            assert_eq!(stats.processed, 1);
            assert_eq!(stats.reused, 0);
            assert_eq!(stats.duplicates_recomputed, 5);
        }
        PipelineOutcome::Interrupted { .. } => panic!("expected completion"),
    }
    assert_eq!(classifier.take_calls(), vec![101]);

    // Check log recorded classification_reused=true for #102..#106 after #101 changed.
    let store = StateStore::new(&state_dir);
    let events = store.read_log().expect("read log");
    let tail_processed: Vec<(u64, bool)> = events
        .iter()
        .rev()
        .filter_map(|ev| match ev {
            LogEvent::IssueProcessed {
                number,
                classification_reused,
                ..
            } => Some((*number, *classification_reused)),
            _ => None,
        })
        .take(6)
        .collect();
    assert!(tail_processed.contains(&(101, false)));
    for num in [102, 103, 104, 105, 106] {
        assert!(
            tail_processed.contains(&(num, true)),
            "expected issue #{num} to reuse classification: {tail_processed:?}"
        );
    }

    // 5. Modify a later issue (#105): #101..#104 fully reused, #105 reclassified,
    //    #106 reuses classification with recomputed duplicate basis.
    let mut modified_later = modified_earlier.clone();
    modified_later.issues[4].title = "It broke again urgently".to_string();

    let outcome =
        run_pipeline(&resume_config, &modified_later, &classifier).expect("content change ok");
    match outcome {
        PipelineOutcome::Completed { stats, .. } => {
            assert_eq!(stats.processed, 1);
            assert_eq!(stats.reused, 4);
            assert_eq!(stats.duplicates_recomputed, 1);
        }
        PipelineOutcome::Interrupted { .. } => panic!("expected completion"),
    }
    assert_eq!(classifier.take_calls(), vec![105]);
}

#[test]
fn fail_after_equal_to_issue_count_finishes_normally() {
    let temp = TempDir::new("fail-after-eq");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let fetch = load_fixture_fetch();
    let config = PipelineConfig {
        source_label: "fixture issues.json",
        source_fingerprint: "fixture:issues.json",
        state_dir: &state_dir,
        out_dir: &out_dir,
        fail_after: Some(fetch.issues.len()),
    };

    let outcome = run_pipeline(&config, &fetch, &RuleClassifier::new()).expect("run succeeds");
    match outcome {
        PipelineOutcome::Completed { stats, .. } => {
            assert_eq!(stats.processed, fetch.issues.len());
            assert_eq!(stats.reused, 0);
        }
        PipelineOutcome::Interrupted { .. } => {
            panic!("fail_after >= issues to process must finish normally")
        }
    }
    assert!(out_dir.join(MARKDOWN_REPORT_FILE).is_file());
    assert!(out_dir.join(JSON_REPORT_FILE).is_file());
}

#[test]
fn cli_interrupted_run_resume_and_idempotent_replay_match_uninterrupted_bytes() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path UTF-8");
    let temp = TempDir::new("cli-resume");

    let clean_state = temp.path.join("clean-state");
    let clean_out = temp.path.join("clean-out");
    let clean = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        clean_state.to_str().unwrap(),
        "--out",
        clean_out.to_str().unwrap(),
        "--dry-run",
    ]);
    assert!(
        clean.status.success(),
        "clean stderr: {}",
        String::from_utf8_lossy(&clean.stderr)
    );
    let clean_stdout = String::from_utf8(clean.stdout).unwrap();
    assert!(clean_stdout.contains("processed=6 reused=0"));

    // Interrupted run with --fail-after 2 -> exit 75, no reports written.
    let resume_state = temp.path.join("resume-state");
    let resume_out = temp.path.join("resume-out");
    let interrupted = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        resume_state.to_str().unwrap(),
        "--out",
        resume_out.to_str().unwrap(),
        "--fail-after",
        "2",
        "--dry-run",
    ]);
    assert_eq!(
        interrupted.status.code(),
        Some(i32::from(INTERRUPT_EXIT_CODE)),
        "expected exit 75, stderr: {}",
        String::from_utf8_lossy(&interrupted.stderr)
    );
    assert!(
        !resume_out.join(MARKDOWN_REPORT_FILE).exists(),
        "interrupted run must not write report.md"
    );
    assert!(
        !resume_out.join(JSON_REPORT_FILE).exists(),
        "interrupted run must not write report.json"
    );
    assert!(resume_state.join(STATE_FILE).is_file());

    // Resume without --fail-after -> exit 0, processes remaining 4, reuses 2.
    let resumed = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        resume_state.to_str().unwrap(),
        "--out",
        resume_out.to_str().unwrap(),
        "--dry-run",
    ]);
    assert!(
        resumed.status.success(),
        "resume stderr: {}",
        String::from_utf8_lossy(&resumed.stderr)
    );
    let resumed_stdout = String::from_utf8(resumed.stdout).unwrap();
    assert!(
        resumed_stdout.contains("processed=4 reused=2"),
        "stdout: {resumed_stdout}"
    );
    assert!(String::from_utf8(resumed.stderr)
        .unwrap()
        .contains("dry-run performs no GitHub writes"));

    let clean_md = fs::read(clean_out.join(MARKDOWN_REPORT_FILE)).unwrap();
    let resume_md = fs::read(resume_out.join(MARKDOWN_REPORT_FILE)).unwrap();
    let clean_json = fs::read(clean_out.join(JSON_REPORT_FILE)).unwrap();
    let resume_json = fs::read(resume_out.join(JSON_REPORT_FILE)).unwrap();
    assert_eq!(clean_md, resume_md, "report.md must be byte-identical");
    assert_eq!(
        clean_json, resume_json,
        "report.json must be byte-identical"
    );

    // Verify log.jsonl contains run_interrupted, run_resumed, and run_completed.
    let store = StateStore::new(&resume_state);
    let log_before_replay = store.read_log().unwrap();
    let names: Vec<&str> = log_before_replay.iter().map(LogEvent::name).collect();
    assert!(names.contains(&"run_interrupted"), "log: {names:?}");
    assert!(names.contains(&"run_resumed"), "log: {names:?}");
    assert!(names.contains(&"run_completed"), "log: {names:?}");

    // Second identical run (idempotent replay) -> processed=0 reused=6, identical reports.
    let replay = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        resume_state.to_str().unwrap(),
        "--out",
        resume_out.to_str().unwrap(),
        "--dry-run",
    ]);
    assert!(replay.status.success());
    let replay_stdout = String::from_utf8(replay.stdout).unwrap();
    assert!(
        replay_stdout.contains("processed=0 reused=6"),
        "stdout: {replay_stdout}"
    );
    assert_eq!(
        clean_md,
        fs::read(resume_out.join(MARKDOWN_REPORT_FILE)).unwrap()
    );
    assert_eq!(
        clean_json,
        fs::read(resume_out.join(JSON_REPORT_FILE)).unwrap()
    );

    let log_after_replay = store.read_log().unwrap();
    let new_events: Vec<&str> = log_after_replay[log_before_replay.len()..]
        .iter()
        .map(LogEvent::name)
        .collect();
    assert_eq!(
        new_events,
        vec!["run_started", "run_resumed", "run_completed"],
        "replay must not emit issue_processed or checkpoint_saved"
    );
}

#[test]
fn cli_rejects_mismatched_state_source_with_exit_one() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path UTF-8");
    let temp = TempDir::new("mismatch");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");

    // Seed state.json belonging to a different source.
    let store = StateStore::new(&state_dir);
    let foreign = night_shift::state::StateSnapshot::new("github:other/repo");
    store.save_snapshot(&foreign).expect("seed foreign state");

    let output = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("source mismatch"), "stderr: {stderr}");
    assert!(stderr.contains("fresh --state-dir"), "stderr: {stderr}");
}
