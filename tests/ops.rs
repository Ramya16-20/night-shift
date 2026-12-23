use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use night_shift::model::Category;
use night_shift::state::{StateSnapshot, StateStore, LOG_FILE, STATE_FILE};
use night_shift::verify::Status;
use serde_json::Value;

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
            "night-shift-ops-test-{label}-{}-{nanos}-{seq}",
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

fn example_config_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("night-shift.example.toml")
}

fn cli_cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_night-shift"))
}

fn run_cli(args: &[&str]) -> Output {
    cli_cmd().args(args).output().expect("night-shift runs")
}

fn run_fixture_triage(state_dir: &std::path::Path, out_dir: &std::path::Path) {
    let fixture = fixture_path();
    let output = run_cli(&[
        "triage",
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "fixture triage failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn top_level_help_lists_all_operator_commands() {
    let output = run_cli(&["--help"]);
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    for cmd in [
        "triage",
        "init",
        "report",
        "list",
        "stats",
        "diff",
        "config",
        "verify-state",
        "history",
        "doctor",
        "explain",
        "completions",
    ] {
        assert!(stdout.contains(cmd), "help missing '{cmd}':\n{stdout}");
    }
}

#[test]
fn init_creates_default_template_and_doctor_accepts_it() {
    let temp = TempDir::new("init-default");
    let output = cli_cmd()
        .current_dir(&temp.path)
        .args(["init"])
        .output()
        .expect("init runs");
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("wrote configuration template"), "{stdout}");
    assert!(stdout.contains("night-shift.toml"), "{stdout}");

    let cfg_path = temp.path.join("night-shift.toml");
    let written = fs::read_to_string(&cfg_path).expect("default config written");
    let expected = fs::read_to_string(example_config_path()).expect("example template readable");
    assert_eq!(written, expected);

    let doctor = run_cli(&[
        "doctor",
        "--config",
        cfg_path.to_str().unwrap(),
        "--state-dir",
        temp.path.join("state").to_str().unwrap(),
    ]);
    assert_eq!(doctor.status.code(), Some(0));
    let doctor_stdout = String::from_utf8(doctor.stdout).unwrap();
    assert!(doctor_stdout.contains("[ok] config:"), "{doctor_stdout}");
    assert!(
        doctor_stdout.contains("night-shift.toml"),
        "{doctor_stdout}"
    );
}

#[test]
fn init_creates_parent_directories_and_requires_force_to_overwrite() {
    let temp = TempDir::new("init-nested");
    let cfg_path = temp.path.join("nested").join("config").join("custom.toml");
    let first = run_cli(&["init", "--output", cfg_path.to_str().unwrap()]);
    assert_eq!(first.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(&cfg_path).unwrap(),
        fs::read_to_string(example_config_path()).unwrap()
    );

    fs::write(&cfg_path, "# custom settings\n").unwrap();
    let refused = run_cli(&["init", "--output", cfg_path.to_str().unwrap()]);
    assert_eq!(refused.status.code(), Some(1));
    let stderr = String::from_utf8(refused.stderr).unwrap();
    assert!(stderr.contains("already exists"), "{stderr}");
    assert!(stderr.contains("--force"), "{stderr}");
    assert_eq!(
        fs::read_to_string(&cfg_path).unwrap(),
        "# custom settings\n"
    );

    let forced = run_cli(&["init", "--output", cfg_path.to_str().unwrap(), "--force"]);
    assert_eq!(forced.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(&cfg_path).unwrap(),
        fs::read_to_string(example_config_path()).unwrap()
    );
}

#[test]
fn report_regenerates_byte_identical_outputs_without_touching_state() {
    let temp = TempDir::new("report-deterministic");
    let state_dir = temp.path.join("state");
    let first_out = temp.path.join("out-first");
    run_fixture_triage(&state_dir, &first_out);

    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();
    let log_before = fs::read(state_dir.join(LOG_FILE)).unwrap();

    let second_out = temp.path.join("out-second");
    let output = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        second_out.to_str().unwrap(),
        "--format",
        "markdown,json,csv,html",
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("regenerated report from"), "{stdout}");
    assert!(
        stdout.contains("issues=6 suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1"),
        "{stdout}"
    );
    for format in ["markdown", "json", "csv", "html"] {
        assert!(
            stdout.contains(&format!("report {format}:")),
            "missing {format} line: {stdout}"
        );
    }

    assert_eq!(
        fs::read(second_out.join("report.md")).unwrap(),
        fs::read(first_out.join("report.md")).unwrap()
    );
    assert_eq!(
        fs::read(second_out.join("report.json")).unwrap(),
        fs::read(first_out.join("report.json")).unwrap()
    );
    assert!(second_out.join("report.csv").is_file());
    assert!(second_out.join("report.html").is_file());
    assert_eq!(fs::read(state_dir.join(STATE_FILE)).unwrap(), state_before);
    assert_eq!(fs::read(state_dir.join(LOG_FILE)).unwrap(), log_before);
}

#[test]
fn report_respects_config_formats_and_rejects_bad_inputs() {
    let temp = TempDir::new("report-formats");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let cfg_path = temp.path.join("html-only.toml");
    fs::write(&cfg_path, "[report]\nformats = [\"html\"]\n").unwrap();
    let html_out = temp.path.join("out-html");
    let configured = run_cli(&[
        "report",
        "--config",
        cfg_path.to_str().unwrap(),
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        html_out.to_str().unwrap(),
    ]);
    assert_eq!(configured.status.code(), Some(0));
    let configured_stdout = String::from_utf8(configured.stdout).unwrap();
    assert!(
        configured_stdout.contains("report html:"),
        "{configured_stdout}"
    );
    assert!(!configured_stdout.contains("report markdown:"));
    assert!(html_out.join("report.html").is_file());
    assert!(!html_out.join("report.md").exists());

    let csv_out = temp.path.join("out-csv");
    let overridden = run_cli(&[
        "report",
        "--config",
        cfg_path.to_str().unwrap(),
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        csv_out.to_str().unwrap(),
        "--format",
        "csv",
    ]);
    assert_eq!(overridden.status.code(), Some(0));
    let overridden_stdout = String::from_utf8(overridden.stdout).unwrap();
    assert!(
        overridden_stdout.contains("report csv:"),
        "{overridden_stdout}"
    );
    assert!(!overridden_stdout.contains("report html:"));
    assert!(csv_out.join("report.csv").is_file());
    assert!(!csv_out.join("report.html").exists());

    let invalid_out = temp.path.join("out-invalid");
    let invalid = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        invalid_out.to_str().unwrap(),
        "--format",
        "pdf",
    ]);
    assert_eq!(invalid.status.code(), Some(1));
    let invalid_stderr = String::from_utf8(invalid.stderr).unwrap();
    assert!(
        invalid_stderr.contains("allowed values"),
        "{invalid_stderr}"
    );
    assert!(!invalid_out.exists());

    let missing = run_cli(&[
        "report",
        "--state-dir",
        temp.path.join("absent").to_str().unwrap(),
        "--out",
        temp.path.join("out-missing").to_str().unwrap(),
    ]);
    assert_eq!(missing.status.code(), Some(1));
    let missing_stderr = String::from_utf8(missing.stderr).unwrap();
    assert!(
        missing_stderr.contains("no state found at"),
        "{missing_stderr}"
    );
    assert!(
        missing_stderr.contains("run triage first"),
        "{missing_stderr}"
    );

    let bad_state_dir = temp.path.join("bad-state");
    let mut bad_snapshot = StateSnapshot::new("fixture:test.json");
    bad_snapshot.schema_version = 42;
    StateStore::new(&bad_state_dir)
        .save_snapshot(&bad_snapshot)
        .unwrap();
    let bad_schema = run_cli(&[
        "report",
        "--state-dir",
        bad_state_dir.to_str().unwrap(),
        "--out",
        temp.path.join("out-bad-schema").to_str().unwrap(),
    ]);
    assert_eq!(bad_schema.status.code(), Some(1));
    let bad_schema_stderr = String::from_utf8(bad_schema.stderr).unwrap();
    assert!(
        bad_schema_stderr.contains("schema_version"),
        "{bad_schema_stderr}"
    );
}

#[test]
fn report_rejects_state_without_stored_issue_payload() {
    let temp = TempDir::new("report-legacy-state");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.get_mut(&101).unwrap().issue = None;
    store.save_snapshot(&snapshot).unwrap();

    let regenerated_out = temp.path.join("out-regenerated");
    let output = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        regenerated_out.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("missing stored issue payload"), "{stderr}");
    assert!(stderr.contains("101"), "{stderr}");
    assert!(stderr.contains("re-run triage"), "{stderr}");
    assert!(!regenerated_out.exists());
}

#[test]
fn report_check_detects_match_drift_and_missing_without_writing() {
    let temp = TempDir::new("report-check");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let markdown_before = fs::read(out_dir.join("report.md")).unwrap();
    let json_before = fs::read(out_dir.join("report.json")).unwrap();

    let ok = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--check",
    ]);
    assert_eq!(
        ok.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let ok_text = String::from_utf8(ok.stdout).unwrap();
    assert!(
        ok_text.contains("files=2 match=2 missing=0 drift=0"),
        "{ok_text}"
    );
    assert!(ok_text.contains("markdown: match"), "{ok_text}");
    assert!(ok_text.contains("json: match"), "{ok_text}");
    assert_eq!(
        fs::read(out_dir.join("report.md")).unwrap(),
        markdown_before
    );
    assert_eq!(fs::read(out_dir.join("report.json")).unwrap(), json_before);

    // Drift is reported with exit code 3 and is not overwritten by check mode.
    fs::write(
        out_dir.join("report.md"),
        format!(
            "{}DRIFT",
            String::from_utf8(markdown_before.clone()).unwrap()
        ),
    )
    .unwrap();
    let drifted_before = fs::read(out_dir.join("report.md")).unwrap();
    let drift = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--check",
        "--format",
        "markdown,json",
    ]);
    assert_eq!(drift.status.code(), Some(3));
    let drift_text = String::from_utf8(drift.stdout).unwrap();
    assert!(
        drift_text.contains("files=2 match=1 missing=0 drift=1"),
        "{drift_text}"
    );
    assert!(drift_text.contains("markdown: drift"), "{drift_text}");
    assert!(drift_text.contains("json: match"), "{drift_text}");
    assert_eq!(fs::read(out_dir.join("report.md")).unwrap(), drifted_before);

    // Additional selected format that has never been generated is reported missing.
    let partial = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--check",
        "--format",
        "markdown,json,csv",
    ]);
    assert_eq!(partial.status.code(), Some(3));
    let partial_text = String::from_utf8(partial.stdout).unwrap();
    assert!(
        partial_text.contains("files=3 match=1 missing=1 drift=1"),
        "{partial_text}"
    );
    assert!(partial_text.contains("csv: missing"), "{partial_text}");
    assert!(!out_dir.join("report.csv").exists());

    // Missing output directory remains absent in check mode.
    let absent_out = temp.path.join("absent-out");
    let missing = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        absent_out.to_str().unwrap(),
        "--check",
    ]);
    assert_eq!(missing.status.code(), Some(3));
    let missing_text = String::from_utf8(missing.stdout).unwrap();
    assert!(
        missing_text.contains("files=2 match=0 missing=2 drift=0"),
        "{missing_text}"
    );
    assert!(!absent_out.exists());

    let bad_format = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--check",
        "--format",
        "pdf",
    ]);
    assert_eq!(bad_format.status.code(), Some(1));
}

#[test]
fn report_check_json_emits_machine_readable_status_and_exit_codes() {
    let temp = TempDir::new("report-check-json");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let matching = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--check",
        "--json",
    ]);
    assert_eq!(
        matching.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&matching.stderr)
    );
    assert!(
        matching.stdout.starts_with(b"{"),
        "stdout must be JSON only"
    );
    let matching_json: Value = serde_json::from_slice(&matching.stdout).unwrap();
    assert_eq!(matching_json["all_match"], Value::from(true));
    assert_eq!(
        matching_json["out_dir"],
        Value::from(out_dir.to_string_lossy().as_ref())
    );
    assert!(
        matching_json["source"]
            .as_str()
            .unwrap()
            .starts_with("fixture "),
        "{}",
        matching_json["source"]
    );
    let files = matching_json["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["format"], Value::from("markdown"));
    assert_eq!(files[0]["status"], Value::from("match"));
    assert!(files[0]["path"].as_str().unwrap().ends_with("report.md"));
    assert_eq!(files[1]["format"], Value::from("json"));
    assert_eq!(files[1]["status"], Value::from("match"));

    let markdown_before = fs::read(out_dir.join("report.md")).unwrap();
    fs::write(out_dir.join("report.md"), b"drifted").unwrap();
    let drifted_before = fs::read(out_dir.join("report.md")).unwrap();
    let drifted = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--format",
        "markdown,json,csv",
        "--check",
        "--json",
    ]);
    assert_eq!(drifted.status.code(), Some(3));
    let drifted_json: Value = serde_json::from_slice(&drifted.stdout).unwrap();
    assert_eq!(drifted_json["all_match"], Value::from(false));
    let drifted_files = drifted_json["files"].as_array().unwrap();
    let statuses: Vec<&str> = drifted_files
        .iter()
        .map(|file| file["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, vec!["drift", "match", "missing"]);
    assert_eq!(fs::read(out_dir.join("report.md")).unwrap(), drifted_before);
    assert_ne!(markdown_before, drifted_before);
    assert!(!out_dir.join("report.csv").exists());

    let absent_out = temp.path.join("absent-out");
    let missing = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        absent_out.to_str().unwrap(),
        "--check",
        "--json",
    ]);
    assert_eq!(missing.status.code(), Some(3));
    let missing_json: Value = serde_json::from_slice(&missing.stdout).unwrap();
    assert_eq!(missing_json["all_match"], Value::from(false));
    let missing_statuses: Vec<&str> = missing_json["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["status"].as_str().unwrap())
        .collect();
    assert_eq!(missing_statuses, vec!["missing", "missing"]);
    assert!(!absent_out.exists());

    let json_without_check = run_cli(&[
        "report",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(json_without_check.status.code(), Some(2));
    let err = String::from_utf8(json_without_check.stderr).unwrap();
    assert!(err.contains("--check"), "{err}");
}

#[test]
fn stats_reports_fixture_aggregates_and_json_without_touching_state() {
    let temp = TempDir::new("stats");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();
    let log_before = fs::read(state_dir.join(LOG_FILE)).unwrap();

    let text_out = run_cli(&["stats", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(text_out.status.code(), Some(0));
    let text = String::from_utf8(text_out.stdout).unwrap();
    assert!(text.contains("source: fixture "), "{text}");
    assert!(
        text.contains("state: schema_version=1 pipeline_version=rules-v1/dup-weighted-jaccard-v1"),
        "{text}"
    );
    assert!(text.contains("issues: 6"), "{text}");
    assert!(
        text.contains("decisions: suggested=4 needs_review=1 skipped=1"),
        "{text}"
    );
    assert!(
        text.contains("categories: bug=2 enhancement=1 documentation=1 performance=1 unknown=1"),
        "{text}"
    );
    assert!(
        text.contains("evidence: with_evidence=5 without_evidence=1"),
        "{text}"
    );
    assert!(text.contains("duplicates: with_duplicates=1"), "{text}");
    assert!(text.contains("reviews: with_reasons=2"), "{text}");

    let json_out = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(json_out.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(parsed["total_issues"], Value::from(6));
    assert_eq!(parsed["suggested"], Value::from(4));
    assert_eq!(parsed["needs_review"], Value::from(1));
    assert_eq!(parsed["skipped"], Value::from(1));
    assert_eq!(parsed["with_evidence"], Value::from(5));
    assert_eq!(parsed["without_evidence"], Value::from(1));
    assert_eq!(parsed["with_duplicate_suggestions"], Value::from(1));
    assert_eq!(parsed["with_review_reasons"], Value::from(2));
    assert_eq!(parsed["schema_version"], Value::from(1));
    assert_eq!(
        parsed["pipeline_version"],
        Value::from("rules-v1/dup-weighted-jaccard-v1")
    );
    let categories = parsed["categories"].as_array().unwrap();
    let pairs = categories
        .iter()
        .map(|entry| {
            (
                entry["category"].as_str().unwrap().to_string(),
                entry["count"].as_u64().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        pairs,
        vec![
            ("bug".to_string(), 2),
            ("enhancement".to_string(), 1),
            ("documentation".to_string(), 1),
            ("performance".to_string(), 1),
            ("unknown".to_string(), 1),
        ]
    );

    assert_eq!(fs::read(state_dir.join(STATE_FILE)).unwrap(), state_before);
    assert_eq!(fs::read(state_dir.join(LOG_FILE)).unwrap(), log_before);
}

#[test]
fn stats_rejects_missing_state_and_incompatible_schema() {
    let temp = TempDir::new("stats-errors");
    let missing = run_cli(&[
        "stats",
        "--state-dir",
        temp.path.join("absent").to_str().unwrap(),
    ]);
    assert_eq!(missing.status.code(), Some(1));
    let missing_stderr = String::from_utf8(missing.stderr).unwrap();
    assert!(
        missing_stderr.contains("no state found at"),
        "{missing_stderr}"
    );
    assert!(
        missing_stderr.contains("run triage first"),
        "{missing_stderr}"
    );

    let bad_state_dir = temp.path.join("bad-schema");
    let mut bad_snapshot = StateSnapshot::new("fixture:test.json");
    bad_snapshot.schema_version = 99;
    StateStore::new(&bad_state_dir)
        .save_snapshot(&bad_snapshot)
        .unwrap();
    let bad = run_cli(&["stats", "--state-dir", bad_state_dir.to_str().unwrap()]);
    assert_eq!(bad.status.code(), Some(1));
    let bad_stderr = String::from_utf8(bad.stderr).unwrap();
    assert!(bad_stderr.contains("schema_version"), "{bad_stderr}");
}

#[test]
fn diff_reports_added_removed_and_changed_issues_with_json() {
    let temp = TempDir::new("diff-changes");
    let from_dir = temp.path.join("from");
    let from_out = temp.path.join("from-out");
    run_fixture_triage(&from_dir, &from_out);

    let to_dir = temp.path.join("to");
    let to_out = temp.path.join("to-out");
    run_fixture_triage(&to_dir, &to_out);

    let to_store = StateStore::new(&to_dir);
    let mut snapshot = to_store.load_raw_if_exists().unwrap().unwrap();

    // #101: decision, category, and confidence change.
    {
        let record = snapshot.issues.get_mut(&101).unwrap();
        record.verified.status = Status::NeedsHumanReview;
        record.verified.reasons = vec!["diff test review".to_string()];
        record.classification.category = Category::Documentation;
        record.classification.confidence = 0.1234;
    }
    // #102: verified duplicate suggestion removed.
    snapshot
        .issues
        .get_mut(&102)
        .unwrap()
        .verified
        .duplicates
        .clear();
    // #104: removed.
    snapshot.issues.remove(&104);
    // #107: added, with stored title.
    {
        let mut record = snapshot.issues[&103].clone();
        record.number = 107;
        if let Some(issue) = record.issue.as_mut() {
            issue.number = 107;
            issue.title = "New feature request".to_string();
            issue.html_url = "https://github.com/example/night-shift/issues/107".to_string();
        }
        snapshot.issues.insert(107, record);
    }
    to_store.save_snapshot(&snapshot).unwrap();

    let from_state_before = fs::read(from_dir.join(STATE_FILE)).unwrap();
    let to_state_before = fs::read(to_dir.join(STATE_FILE)).unwrap();
    let to_log_before = fs::read(to_dir.join(LOG_FILE)).unwrap();

    let text_out = run_cli(&[
        "diff",
        "--from",
        from_dir.to_str().unwrap(),
        "--to",
        to_dir.to_str().unwrap(),
    ]);
    assert_eq!(
        text_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&text_out.stderr)
    );
    let text = String::from_utf8(text_out.stdout).unwrap();
    assert!(text.contains("from: fixture "), "{text}");
    assert!(text.contains("to: fixture "), "{text}");
    assert!(
        text.contains(
            "versions: from=schema_version:1 pipeline_version:rules-v1/dup-weighted-jaccard-v1"
        ),
        "{text}"
    );
    assert!(
        text.contains("to=schema_version:1 pipeline_version:rules-v1/dup-weighted-jaccard-v1"),
        "{text}"
    );
    assert!(text.contains("issues: from=6 to=6"), "{text}");
    assert!(
        text.contains("summary: added=1 removed=1 changed=2 unchanged=3"),
        "{text}"
    );
    for needle in [
        "+ #107 added: suggested/enhancement confidence=0.84 duplicates=[] title=New feature request",
        "- #104 removed: suggested/documentation confidence=0.79 duplicates=[] title=README quickstart has the wrong binary name",
        "~ #101 changed: decision, category, confidence (title=Crash when saving a filtered report)",
        "  decision: suggested -> needs_review",
        "  category: bug -> documentation",
        "  confidence: 0.83 -> 0.12",
        "~ #102 changed: duplicates (title=App crashes saving report with Overdue filter)",
        "  duplicates: [#101] -> []",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
    }
    assert!(
        text.find("~ #101").unwrap() < text.find("~ #102").unwrap(),
        "changes must be sorted by issue number:\n{text}"
    );

    let json_out = run_cli(&[
        "diff",
        "--from",
        from_dir.to_str().unwrap(),
        "--to",
        to_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(json_out.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(parsed["from_issues"], Value::from(6));
    assert_eq!(parsed["to_issues"], Value::from(6));
    assert_eq!(parsed["added"], Value::from(1));
    assert_eq!(parsed["removed"], Value::from(1));
    assert_eq!(parsed["changed"], Value::from(2));
    assert_eq!(parsed["unchanged"], Value::from(3));
    assert_eq!(
        parsed["from_pipeline_version"],
        Value::from("rules-v1/dup-weighted-jaccard-v1")
    );
    let changes = parsed["changes"].as_array().unwrap();
    let numbers = changes
        .iter()
        .map(|change| change["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(numbers, vec![101, 102, 104, 107]);

    let changed_101 = &changes[0];
    assert_eq!(changed_101["change"], Value::from("changed"));
    assert_eq!(
        changed_101["fields"],
        serde_json::json!(["decision", "category", "confidence"])
    );
    assert_eq!(changed_101["from_decision"], Value::from("suggested"));
    assert_eq!(changed_101["to_decision"], Value::from("needs_review"));
    assert_eq!(changed_101["from_category"], Value::from("bug"));
    assert_eq!(changed_101["to_category"], Value::from("documentation"));

    let changed_102 = &changes[1];
    assert_eq!(changed_102["fields"], serde_json::json!(["duplicates"]));
    assert_eq!(changed_102["from_duplicates"], serde_json::json!([101]));
    assert_eq!(changed_102["to_duplicates"], serde_json::json!([]));

    let removed_104 = &changes[2];
    assert_eq!(removed_104["change"], Value::from("removed"));
    assert_eq!(removed_104["to_decision"], Value::Null);
    assert_eq!(
        removed_104["title"],
        Value::from("README quickstart has the wrong binary name")
    );

    let added_107 = &changes[3];
    assert_eq!(added_107["change"], Value::from("added"));
    assert_eq!(added_107["from_decision"], Value::Null);
    assert_eq!(added_107["to_decision"], Value::from("suggested"));
    assert_eq!(added_107["title"], Value::from("New feature request"));

    assert_eq!(
        fs::read(from_dir.join(STATE_FILE)).unwrap(),
        from_state_before
    );
    assert_eq!(fs::read(to_dir.join(STATE_FILE)).unwrap(), to_state_before);
    assert_eq!(fs::read(to_dir.join(LOG_FILE)).unwrap(), to_log_before);
}

#[test]
fn diff_handles_identical_snapshots_and_rejects_errors() {
    let temp = TempDir::new("diff-identical");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let text_out = run_cli(&[
        "diff",
        "--from",
        state_dir.to_str().unwrap(),
        "--to",
        state_dir.to_str().unwrap(),
    ]);
    assert_eq!(text_out.status.code(), Some(0));
    let text = String::from_utf8(text_out.stdout).unwrap();
    assert!(
        text.contains("summary: added=0 removed=0 changed=0 unchanged=6"),
        "{text}"
    );

    let json_out = run_cli(&[
        "diff",
        "--from",
        state_dir.to_str().unwrap(),
        "--to",
        state_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(json_out.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(parsed["changes"], serde_json::json!([]));
    assert_eq!(parsed["unchanged"], Value::from(6));

    let missing_from = run_cli(&[
        "diff",
        "--from",
        temp.path.join("absent").to_str().unwrap(),
        "--to",
        state_dir.to_str().unwrap(),
    ]);
    assert_eq!(missing_from.status.code(), Some(1));
    let stderr = String::from_utf8(missing_from.stderr).unwrap();
    assert!(stderr.contains("no state found for --from"), "{stderr}");

    let missing_to = run_cli(&[
        "diff",
        "--from",
        state_dir.to_str().unwrap(),
        "--to",
        temp.path.join("absent").to_str().unwrap(),
    ]);
    assert_eq!(missing_to.status.code(), Some(1));
    let stderr = String::from_utf8(missing_to.stderr).unwrap();
    assert!(stderr.contains("no state found for --to"), "{stderr}");

    let bad_dir = temp.path.join("bad-schema");
    let mut bad_snapshot = StateSnapshot::new("fixture:test.json");
    bad_snapshot.schema_version = 42;
    StateStore::new(&bad_dir)
        .save_snapshot(&bad_snapshot)
        .unwrap();
    let bad = run_cli(&[
        "diff",
        "--from",
        state_dir.to_str().unwrap(),
        "--to",
        bad_dir.to_str().unwrap(),
    ]);
    assert_eq!(bad.status.code(), Some(1));
    let bad_stderr = String::from_utf8(bad.stderr).unwrap();
    assert!(bad_stderr.contains("schema_version"), "{bad_stderr}");

    let misuse = run_cli(&["diff", "--from", state_dir.to_str().unwrap()]);
    assert_eq!(misuse.status.code(), Some(2));
}

#[test]
fn list_shows_stored_decisions_supports_filters_and_json() {
    let temp = TempDir::new("list");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let all = run_cli(&["list", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(all.status.code(), Some(0));
    let text = String::from_utf8(all.stdout).unwrap();
    assert!(text.contains("source: fixture "), "{text}");
    assert!(
        text.contains("issues: 6 (shown 6; suggested=4 needs_review=1 skipped=1)"),
        "{text}"
    );
    for needle in [
        "#101",
        "#105",
        "#106",
        "Crash when saving a filtered report",
        "It broke again",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
    }
    assert!(
        text.find("#101").unwrap() < text.find("#106").unwrap(),
        "issues must be sorted:\n{text}"
    );

    let json_out = run_cli(&["list", "--state-dir", state_dir.to_str().unwrap(), "--json"]);
    assert_eq!(json_out.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(parsed["total_issues"], Value::from(6));
    assert_eq!(parsed["shown"], Value::from(6));
    assert_eq!(parsed["suggested"], Value::from(4));
    assert_eq!(parsed["needs_review"], Value::from(1));
    assert_eq!(parsed["skipped"], Value::from(1));
    let issues = parsed["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 6);
    assert_eq!(issues[0]["number"], Value::from(101));
    assert_eq!(issues[0]["decision"], Value::from("suggested"));
    assert_eq!(issues[0]["category"], Value::from("bug"));
    assert_eq!(
        issues[0]["title"],
        Value::from("Crash when saving a filtered report")
    );
    let issue_102 = issues
        .iter()
        .find(|entry| entry["number"].as_u64() == Some(102))
        .unwrap();
    assert_eq!(issue_102["duplicate_count"], Value::from(1));
    let issue_105 = issues
        .iter()
        .find(|entry| entry["number"].as_u64() == Some(105))
        .unwrap();
    assert_eq!(issue_105["decision"], Value::from("needs_review"));
    let issue_106 = issues
        .iter()
        .find(|entry| entry["number"].as_u64() == Some(106))
        .unwrap();
    assert_eq!(issue_106["decision"], Value::from("skipped"));

    let skipped = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--decision",
        "skipped",
    ]);
    assert_eq!(skipped.status.code(), Some(0));
    let skipped_text = String::from_utf8(skipped.stdout).unwrap();
    assert!(
        skipped_text.contains("issues: 6 (shown 1; suggested=4 needs_review=1 skipped=1)"),
        "{skipped_text}"
    );
    assert!(skipped_text.contains("#106"), "{skipped_text}");
    assert!(!skipped_text.contains("#101"), "{skipped_text}");

    let review = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--decision",
        "needs_review",
        "--json",
    ]);
    assert_eq!(review.status.code(), Some(0));
    let review_json: Value = serde_json::from_slice(&review.stdout).unwrap();
    assert_eq!(review_json["shown"], Value::from(1));
    assert_eq!(review_json["issues"].as_array().unwrap().len(), 1);
    assert_eq!(review_json["issues"][0]["number"], Value::from(105));

    let invalid = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--decision",
        "bogus",
    ]);
    assert_eq!(invalid.status.code(), Some(2));

    let missing = run_cli(&[
        "list",
        "--state-dir",
        temp.path.join("absent").to_str().unwrap(),
    ]);
    assert_eq!(missing.status.code(), Some(1));
    let missing_stderr = String::from_utf8(missing.stderr).unwrap();
    assert!(
        missing_stderr.contains("no state found at"),
        "{missing_stderr}"
    );
}

#[test]
fn list_supports_category_and_limit_filters() {
    let temp = TempDir::new("list-filters");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let bug_out = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--category",
        "bug",
        "--json",
    ]);
    assert_eq!(bug_out.status.code(), Some(0));
    let bug_json: Value = serde_json::from_slice(&bug_out.stdout).unwrap();
    assert_eq!(bug_json["total_issues"], Value::from(6));
    assert_eq!(bug_json["shown"], Value::from(2));
    assert_eq!(bug_json["suggested"], Value::from(4));
    assert_eq!(bug_json["needs_review"], Value::from(1));
    assert_eq!(bug_json["skipped"], Value::from(1));
    let bug_numbers = bug_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(bug_numbers, vec![101, 102]);

    let unknown_text = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--category",
        "unknown",
    ]);
    assert_eq!(unknown_text.status.code(), Some(0));
    let unknown = String::from_utf8(unknown_text.stdout).unwrap();
    assert!(
        unknown.contains("issues: 6 (shown 1; suggested=4 needs_review=1 skipped=1)"),
        "{unknown}"
    );
    assert!(unknown.contains("#105"), "{unknown}");
    assert!(!unknown.contains("#101"), "{unknown}");

    let limited = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--limit",
        "2",
        "--json",
    ]);
    assert_eq!(limited.status.code(), Some(0));
    let limited_json: Value = serde_json::from_slice(&limited.stdout).unwrap();
    assert_eq!(limited_json["shown"], Value::from(2));
    assert_eq!(limited_json["suggested"], Value::from(4));
    assert_eq!(limited_json["needs_review"], Value::from(1));
    assert_eq!(limited_json["skipped"], Value::from(1));
    let limited_numbers = limited_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(limited_numbers, vec![101, 102]);

    let limited_text = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--decision",
        "suggested",
        "--limit",
        "2",
    ]);
    assert_eq!(limited_text.status.code(), Some(0));
    let limited_text = String::from_utf8(limited_text.stdout).unwrap();
    assert!(
        limited_text.contains("issues: 6 (shown 2; suggested=4 needs_review=1 skipped=1)"),
        "{limited_text}"
    );

    let combined = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--decision",
        "suggested",
        "--category",
        "documentation",
        "--limit",
        "5",
        "--json",
    ]);
    assert_eq!(combined.status.code(), Some(0));
    let combined_json: Value = serde_json::from_slice(&combined.stdout).unwrap();
    assert_eq!(combined_json["shown"], Value::from(1));
    assert_eq!(combined_json["suggested"], Value::from(4));
    assert_eq!(combined_json["needs_review"], Value::from(1));
    assert_eq!(combined_json["skipped"], Value::from(1));
    assert_eq!(combined_json["issues"][0]["number"], Value::from(104));

    let invalid_category = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--category",
        "security",
    ]);
    assert_eq!(invalid_category.status.code(), Some(2));

    let zero_limit = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--limit",
        "0",
    ]);
    assert_eq!(zero_limit.status.code(), Some(2));
}

#[test]
fn list_supports_sorting_by_confidence_and_duplicates() {
    let temp = TempDir::new("list-sort");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let default_text = run_cli(&["list", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(default_text.status.code(), Some(0));
    let explicit_number = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--sort",
        "number",
    ]);
    assert_eq!(explicit_number.status.code(), Some(0));
    assert_eq!(explicit_number.stdout, default_text.stdout);

    let by_confidence = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--sort",
        "confidence",
        "--json",
    ]);
    assert_eq!(
        by_confidence.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&by_confidence.stderr)
    );
    let confidence_json: Value = serde_json::from_slice(&by_confidence.stdout).unwrap();
    let confidence_numbers = confidence_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(confidence_numbers, vec![103, 101, 102, 104, 106, 105]);
    assert_eq!(confidence_json["suggested"], Value::from(4));
    assert_eq!(confidence_json["needs_review"], Value::from(1));
    assert_eq!(confidence_json["skipped"], Value::from(1));

    let top_two = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--sort",
        "confidence",
        "--limit",
        "2",
        "--json",
    ]);
    assert_eq!(top_two.status.code(), Some(0));
    let top_two_json: Value = serde_json::from_slice(&top_two.stdout).unwrap();
    assert_eq!(top_two_json["shown"], Value::from(2));
    assert_eq!(top_two_json["suggested"], Value::from(4));
    assert_eq!(top_two_json["needs_review"], Value::from(1));
    assert_eq!(top_two_json["skipped"], Value::from(1));
    let top_two_numbers = top_two_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(top_two_numbers, vec![103, 101]);

    let by_duplicates = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--sort",
        "duplicates",
        "--json",
    ]);
    assert_eq!(by_duplicates.status.code(), Some(0));
    let duplicates_json: Value = serde_json::from_slice(&by_duplicates.stdout).unwrap();
    let duplicate_numbers = duplicates_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(duplicate_numbers, vec![102, 101, 103, 104, 105, 106]);
    assert_eq!(
        duplicates_json["issues"][0]["duplicate_count"],
        Value::from(1)
    );

    let sorted_csv = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--decision",
        "suggested",
        "--sort",
        "confidence",
        "--csv",
    ]);
    assert_eq!(sorted_csv.status.code(), Some(0));
    let csv_text = String::from_utf8(sorted_csv.stdout).unwrap();
    let csv_lines: Vec<&str> = csv_text.lines().collect();
    assert_eq!(csv_lines.len(), 5, "{csv_text}");
    assert_eq!(
        csv_lines[0],
        "number,decision,category,confidence,duplicate_count,title"
    );
    assert!(
        csv_lines[1].starts_with("103,suggested,enhancement,0.84,0,"),
        "{csv_text}"
    );
    assert!(
        csv_lines[2].starts_with("101,suggested,bug,0.83,0,"),
        "{csv_text}"
    );
    assert!(
        csv_lines[3].starts_with("102,suggested,bug,0.83,1,"),
        "{csv_text}"
    );
    assert!(
        csv_lines[4].starts_with("104,suggested,documentation,0.79,0,"),
        "{csv_text}"
    );

    let invalid = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--sort",
        "oldest",
    ]);
    assert_eq!(invalid.status.code(), Some(2));
}

#[test]
fn list_filters_by_case_insensitive_title_search() {
    let temp = TempDir::new("list-search");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let report = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--search",
        "REPORT",
        "--json",
    ]);
    assert_eq!(
        report.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&report.stderr)
    );
    let report_json: Value = serde_json::from_slice(&report.stdout).unwrap();
    let report_numbers: Vec<u64> = report_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect();
    assert_eq!(report_numbers, vec![101, 102, 103]);
    assert_eq!(report_json["shown"], Value::from(3));
    assert_eq!(report_json["suggested"], Value::from(4));
    assert_eq!(report_json["needs_review"], Value::from(1));
    assert_eq!(report_json["skipped"], Value::from(1));

    let combined = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--search",
        "report",
        "--decision",
        "suggested",
        "--sort",
        "confidence",
        "--json",
    ]);
    assert_eq!(combined.status.code(), Some(0));
    let combined_json: Value = serde_json::from_slice(&combined.stdout).unwrap();
    let combined_numbers: Vec<u64> = combined_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect();
    assert_eq!(combined_numbers, vec![103, 101, 102]);

    let exact = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--search",
        "add csv",
    ]);
    assert_eq!(exact.status.code(), Some(0));
    let exact_text = String::from_utf8(exact.stdout).unwrap();
    assert!(exact_text.contains("shown 1;"), "{exact_text}");
    assert!(
        exact_text.contains("#103   suggested    enhancement"),
        "{exact_text}"
    );
    assert!(!exact_text.contains("#101"), "{exact_text}");

    let none = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--search",
        "no such title",
        "--json",
    ]);
    assert_eq!(none.status.code(), Some(0));
    let none_json: Value = serde_json::from_slice(&none.stdout).unwrap();
    assert_eq!(none_json["shown"], Value::from(0));
    assert_eq!(none_json["issues"], serde_json::json!([]));
    assert_eq!(none_json["total_issues"], Value::from(6));
    assert_eq!(none_json["suggested"], Value::from(4));

    // Legacy records without stored payloads never match a title search.
    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.get_mut(&103).unwrap().issue = None;
    store.save_snapshot(&snapshot).unwrap();
    let legacy = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--search",
        "report",
        "--json",
    ]);
    assert_eq!(legacy.status.code(), Some(0));
    let legacy_json: Value = serde_json::from_slice(&legacy.stdout).unwrap();
    let legacy_numbers: Vec<u64> = legacy_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect();
    assert_eq!(legacy_numbers, vec![101, 102]);
    assert_eq!(legacy_json["suggested"], Value::from(4));
}

#[test]
fn list_filters_by_case_insensitive_exact_label() {
    let temp = TempDir::new("list-label");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let bug = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--label",
        "BUG",
        "--json",
    ]);
    assert_eq!(bug.status.code(), Some(0));
    let bug_json: Value = serde_json::from_slice(&bug.stdout).unwrap();
    let bug_numbers: Vec<u64> = bug_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect();
    assert_eq!(bug_numbers, vec![101, 102]);
    assert_eq!(bug_json["shown"], Value::from(2));
    assert_eq!(bug_json["total_issues"], Value::from(6));
    assert_eq!(bug_json["suggested"], Value::from(4));
    assert_eq!(bug_json["needs_review"], Value::from(1));
    assert_eq!(bug_json["skipped"], Value::from(1));

    // Matching is exact, not a substring: "report" does not match "reports"/"reporting".
    let substring = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--label",
        "report",
        "--json",
    ]);
    assert_eq!(substring.status.code(), Some(0));
    let substring_json: Value = serde_json::from_slice(&substring.stdout).unwrap();
    assert_eq!(substring_json["shown"], Value::from(0));
    assert_eq!(substring_json["issues"], serde_json::json!([]));
    assert_eq!(substring_json["suggested"], Value::from(4));

    // Labels combine with other filters, sorting, and limits while preserving full counts.
    let combined = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--label",
        "bug",
        "--decision",
        "suggested",
        "--search",
        "crash",
        "--sort",
        "confidence",
        "--limit",
        "1",
    ]);
    assert_eq!(combined.status.code(), Some(0));
    let combined_text = String::from_utf8(combined.stdout).unwrap();
    assert!(combined_text.contains("shown 1;"), "{combined_text}");
    assert!(
        combined_text.contains("#101   suggested    bug"),
        "{combined_text}"
    );
    assert!(!combined_text.contains("#102"), "{combined_text}");

    // Skipped issues carry labels too; label filter does not exclude skipped decisions.
    let performance = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--label",
        "performance",
        "--csv",
    ]);
    assert_eq!(performance.status.code(), Some(0));
    let performance_csv = String::from_utf8(performance.stdout).unwrap();
    let lines: Vec<&str> = performance_csv.lines().collect();
    assert_eq!(lines.len(), 2, "{performance_csv}");
    assert!(lines[1].starts_with("106,skipped,"), "{performance_csv}");

    // Legacy payload-less records never match a label filter even if they carried labels.
    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.get_mut(&101).unwrap().issue = None;
    store.save_snapshot(&snapshot).unwrap();
    let legacy = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--label",
        "bug",
        "--json",
    ]);
    assert_eq!(legacy.status.code(), Some(0));
    let legacy_json: Value = serde_json::from_slice(&legacy.stdout).unwrap();
    let legacy_numbers: Vec<u64> = legacy_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect();
    assert_eq!(legacy_numbers, vec![102]);
    assert_eq!(legacy_json["suggested"], Value::from(4));
}

#[test]
fn list_supports_confidence_and_duplicate_filters() {
    let temp = TempDir::new("list-quality-filters");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let high_confidence = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-confidence",
        "0.8",
        "--json",
    ]);
    assert_eq!(
        high_confidence.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&high_confidence.stderr)
    );
    let parsed: Value = serde_json::from_slice(&high_confidence.stdout).unwrap();
    assert_eq!(parsed["shown"], Value::from(3));
    let numbers = parsed["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(numbers, vec![101, 102, 103]);

    let zero = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-confidence",
        "0",
        "--json",
    ]);
    assert_eq!(zero.status.code(), Some(0));
    let zero_json: Value = serde_json::from_slice(&zero.stdout).unwrap();
    assert_eq!(zero_json["shown"], Value::from(6));

    let duplicates = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-duplicates",
        "--json",
    ]);
    assert_eq!(duplicates.status.code(), Some(0));
    let dup_json: Value = serde_json::from_slice(&duplicates.stdout).unwrap();
    assert_eq!(dup_json["shown"], Value::from(1));
    assert_eq!(dup_json["issues"][0]["number"], Value::from(102));
    assert_eq!(dup_json["issues"][0]["duplicate_count"], Value::from(1));

    let combined = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-duplicates",
        "--min-confidence",
        "0.8",
        "--json",
    ]);
    assert_eq!(combined.status.code(), Some(0));
    let combined_json: Value = serde_json::from_slice(&combined.stdout).unwrap();
    assert_eq!(combined_json["shown"], Value::from(1));

    let combined_empty = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-duplicates",
        "--category",
        "documentation",
    ]);
    assert_eq!(combined_empty.status.code(), Some(0));
    let empty_text = String::from_utf8(combined_empty.stdout).unwrap();
    assert!(
        empty_text.contains("issues: 6 (shown 0; suggested=4 needs_review=1 skipped=1)"),
        "{empty_text}"
    );

    for bad in ["-0.1", "1.1", "nan", "abc"] {
        let invalid = run_cli(&[
            "list",
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--min-confidence",
            bad,
        ]);
        assert_eq!(invalid.status.code(), Some(2), "input {bad} should fail");
    }
}

#[test]
fn list_filters_by_minimum_duplicate_count() {
    let temp = TempDir::new("list-min-duplicates");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    let existing = snapshot.issues.get(&102).unwrap().verified.duplicates[0].clone();
    let mut first = existing.clone();
    first.issue_number = 103;
    first.candidate_number = 101;
    first.similarity = 0.5;
    let mut second = existing;
    second.issue_number = 103;
    second.candidate_number = 102;
    second.similarity = 0.4;
    snapshot.issues.get_mut(&103).unwrap().verified.duplicates = vec![first, second];
    store.save_snapshot(&snapshot).unwrap();
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    let two = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-duplicates",
        "2",
        "--json",
    ]);
    assert_eq!(two.status.code(), Some(0));
    let two_json: Value = serde_json::from_slice(&two.stdout).unwrap();
    assert_eq!(two_json["shown"], Value::from(1));
    assert_eq!(two_json["issues"][0]["number"], Value::from(103));
    assert_eq!(two_json["issues"][0]["duplicate_count"], Value::from(2));
    assert_eq!(two_json["total_issues"], Value::from(6));
    assert_eq!(two_json["suggested"], Value::from(4));

    let one = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-duplicates",
        "1",
    ]);
    assert_eq!(one.status.code(), Some(0));
    let one_text = String::from_utf8(one.stdout).unwrap();
    assert!(
        one_text.contains("issues: 6 (shown 2; suggested=4 needs_review=1 skipped=1)"),
        "{one_text}"
    );
    assert!(one_text.contains("#102   suggested    bug"), "{one_text}");
    assert!(
        one_text.contains("#103   suggested    enhancement"),
        "{one_text}"
    );
    assert!(!one_text.contains("#101"), "{one_text}");

    // Combining --with-duplicates with --min-duplicates keeps the stricter threshold.
    let combined = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-duplicates",
        "--min-duplicates",
        "2",
        "--sort",
        "duplicates",
        "--limit",
        "1",
        "--csv",
    ]);
    assert_eq!(combined.status.code(), Some(0));
    let combined_csv = String::from_utf8(combined.stdout).unwrap();
    let lines: Vec<&str> = combined_csv.lines().collect();
    assert_eq!(lines.len(), 2, "{combined_csv}");
    assert!(lines[1].starts_with("103,"), "{combined_csv}");
    assert!(combined_csv.contains("0.84,2,"), "{combined_csv}");

    let none = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-duplicates",
        "3",
        "--json",
    ]);
    assert_eq!(none.status.code(), Some(0));
    let none_json: Value = serde_json::from_slice(&none.stdout).unwrap();
    assert_eq!(none_json["shown"], Value::from(0));
    assert_eq!(none_json["issues"], serde_json::json!([]));
    assert_eq!(none_json["total_issues"], Value::from(6));

    for bad in ["0", "-1", "abc"] {
        let invalid = run_cli(&[
            "list",
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--min-duplicates",
            bad,
        ]);
        assert_eq!(invalid.status.code(), Some(2), "input {bad} should fail");
    }

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "list must not modify state"
    );
}

#[test]
fn list_filters_by_evidence_presence() {
    let temp = TempDir::new("list-evidence");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    let without = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--without-evidence",
        "--json",
    ]);
    assert_eq!(
        without.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&without.stderr)
    );
    let without_json: Value = serde_json::from_slice(&without.stdout).unwrap();
    assert_eq!(without_json["shown"], Value::from(1));
    assert_eq!(without_json["issues"][0]["number"], Value::from(105));
    assert_eq!(without_json["total_issues"], Value::from(6));
    assert_eq!(without_json["suggested"], Value::from(4));
    assert_eq!(without_json["needs_review"], Value::from(1));
    assert_eq!(without_json["skipped"], Value::from(1));

    let with = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-evidence",
    ]);
    assert_eq!(with.status.code(), Some(0));
    let with_text = String::from_utf8(with.stdout).unwrap();
    assert!(
        with_text.contains("issues: 6 (shown 5; suggested=4 needs_review=1 skipped=1)"),
        "{with_text}"
    );
    for number in [101, 102, 103, 104, 106] {
        assert!(with_text.contains(&format!("#{number}")), "{with_text}");
    }
    assert!(!with_text.contains("#105"), "{with_text}");

    // Filters combine with other predicates and preserve full-snapshot counts.
    let combined = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-evidence",
        "--decision",
        "suggested",
        "--category",
        "bug",
        "--sort",
        "number",
        "--json",
    ]);
    assert_eq!(combined.status.code(), Some(0));
    let combined_json: Value = serde_json::from_slice(&combined.stdout).unwrap();
    assert_eq!(combined_json["shown"], Value::from(2));
    let numbers = combined_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(numbers, vec![101, 102]);
    assert_eq!(combined_json["total_issues"], Value::from(6));

    let none = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-evidence",
        "--search",
        "It broke again",
        "--json",
    ]);
    assert_eq!(none.status.code(), Some(0));
    let none_json: Value = serde_json::from_slice(&none.stdout).unwrap();
    assert_eq!(none_json["shown"], Value::from(0));
    assert_eq!(none_json["issues"], serde_json::json!([]));

    let conflict = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-evidence",
        "--without-evidence",
    ]);
    assert_eq!(conflict.status.code(), Some(2));

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "list must not modify state"
    );
}

#[test]
fn list_reverses_sorted_rows_before_limit() {
    let temp = TempDir::new("list-reverse");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    let reversed = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--reverse",
        "--json",
    ]);
    assert_eq!(
        reversed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&reversed.stderr)
    );
    let reversed_json: Value = serde_json::from_slice(&reversed.stdout).unwrap();
    assert_eq!(reversed_json["total_issues"], Value::from(6));
    let numbers = reversed_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(numbers, vec![106, 105, 104, 103, 102, 101]);

    // Reversal applies after sorting and before --limit.
    let decision_reversed = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--sort",
        "decision",
        "--reverse",
        "--limit",
        "2",
        "--json",
    ]);
    assert_eq!(decision_reversed.status.code(), Some(0));
    let decision_json: Value = serde_json::from_slice(&decision_reversed.stdout).unwrap();
    assert_eq!(decision_json["shown"], Value::from(2));
    let decision_numbers = decision_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(decision_numbers, vec![106, 104]);

    // Reversal applies to CSV output and combines with filters.
    let csv = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--decision",
        "suggested",
        "--reverse",
        "--csv",
    ]);
    assert_eq!(csv.status.code(), Some(0));
    let csv_text = String::from_utf8(csv.stdout).unwrap();
    let lines: Vec<&str> = csv_text.lines().collect();
    assert_eq!(lines.len(), 5, "{csv_text}");
    assert!(lines[1].starts_with("104,suggested,"), "{csv_text}");
    assert!(lines[4].starts_with("101,suggested,"), "{csv_text}");

    // Reversal keeps full-snapshot counts and does not touch state.
    let default = run_cli(&["list", "--state-dir", state_dir.to_str().unwrap(), "--json"]);
    assert_eq!(default.status.code(), Some(0));
    let default_json: Value = serde_json::from_slice(&default.stdout).unwrap();
    assert_eq!(default_json["suggested"], Value::from(4));
    assert_eq!(reversed_json["suggested"], Value::from(4));
    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "list must not modify state"
    );
}

#[test]
fn list_filters_by_reason_count_bounds() {
    let temp = TempDir::new("list-reasons-bounds");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    // Fixture #105 has three review reasons and #106 has one; the rest have none.
    let at_least_two = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-reasons",
        "2",
        "--json",
    ]);
    assert_eq!(
        at_least_two.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&at_least_two.stderr)
    );
    let at_least_two_json: Value = serde_json::from_slice(&at_least_two.stdout).unwrap();
    assert_eq!(at_least_two_json["total_issues"], Value::from(6));
    assert_eq!(at_least_two_json["shown"], Value::from(1));
    assert_eq!(at_least_two_json["issues"][0]["number"], Value::from(105));

    let exact_one = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-reasons",
        "1",
        "--max-reasons",
        "1",
        "--json",
    ]);
    assert_eq!(exact_one.status.code(), Some(0));
    let exact_one_json: Value = serde_json::from_slice(&exact_one.stdout).unwrap();
    assert_eq!(exact_one_json["shown"], Value::from(1));
    assert_eq!(exact_one_json["issues"][0]["number"], Value::from(106));

    let with_reasons = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-reasons",
        "--max-reasons",
        "1",
        "--json",
    ]);
    assert_eq!(with_reasons.status.code(), Some(0));
    let with_reasons_json: Value = serde_json::from_slice(&with_reasons.stdout).unwrap();
    assert_eq!(with_reasons_json["shown"], Value::from(1));
    assert_eq!(with_reasons_json["issues"][0]["number"], Value::from(106));

    let without_reasons = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--without-reasons",
        "--max-reasons",
        "1",
        "--json",
    ]);
    assert_eq!(without_reasons.status.code(), Some(0));
    let without_reasons_json: Value = serde_json::from_slice(&without_reasons.stdout).unwrap();
    assert_eq!(without_reasons_json["shown"], Value::from(4));
    assert!(without_reasons_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry["number"] != 105 && entry["number"] != 106));

    // Inverted bounds yield an empty list without failing.
    let inverted = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-reasons",
        "2",
        "--max-reasons",
        "1",
        "--json",
    ]);
    assert_eq!(inverted.status.code(), Some(0));
    let inverted_json: Value = serde_json::from_slice(&inverted.stdout).unwrap();
    assert_eq!(inverted_json["shown"], Value::from(0));
    assert_eq!(inverted_json["issues"], serde_json::json!([]));

    for bad in ["0", "-1", "abc"] {
        let invalid = run_cli(&[
            "list",
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--min-reasons",
            bad,
        ]);
        assert_eq!(invalid.status.code(), Some(2), "input {bad} should fail");
        assert!(invalid.stdout.is_empty());
    }

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "list must not modify state"
    );
}

#[test]
fn list_filters_by_duplicate_upper_bound() {
    let temp = TempDir::new("list-max-duplicates");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    // Fixture duplicate counts are 0 for five issues and 1 for #102.
    let all = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--max-duplicates",
        "1",
        "--json",
    ]);
    assert_eq!(
        all.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&all.stderr)
    );
    let all_json: Value = serde_json::from_slice(&all.stdout).unwrap();
    assert_eq!(all_json["shown"], Value::from(6));
    assert_eq!(all_json["total_issues"], Value::from(6));
    assert_eq!(all_json["suggested"], Value::from(4));
    assert_eq!(all_json["needs_review"], Value::from(1));
    assert_eq!(all_json["skipped"], Value::from(1));

    // Combining min and max forms a closed duplicate-count range.
    let exact_one = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-duplicates",
        "1",
        "--max-duplicates",
        "1",
        "--json",
    ]);
    assert_eq!(exact_one.status.code(), Some(0));
    let exact_one_json: Value = serde_json::from_slice(&exact_one.stdout).unwrap();
    assert_eq!(exact_one_json["shown"], Value::from(1));
    assert_eq!(exact_one_json["issues"][0]["number"], Value::from(102));

    let with_duplicates = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-duplicates",
        "--max-duplicates",
        "1",
        "--json",
    ]);
    assert_eq!(with_duplicates.status.code(), Some(0));
    let with_duplicates_json: Value = serde_json::from_slice(&with_duplicates.stdout).unwrap();
    assert_eq!(with_duplicates_json["shown"], Value::from(1));
    assert_eq!(
        with_duplicates_json["issues"][0]["number"],
        Value::from(102)
    );

    // Inverted bounds yield an empty list without failing.
    let inverted = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-duplicates",
        "2",
        "--max-duplicates",
        "1",
        "--json",
    ]);
    assert_eq!(inverted.status.code(), Some(0));
    let inverted_json: Value = serde_json::from_slice(&inverted.stdout).unwrap();
    assert_eq!(inverted_json["shown"], Value::from(0));
    assert_eq!(inverted_json["issues"], serde_json::json!([]));

    // Combines with search and --without-duplicates while keeping full counts.
    let searched = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--max-duplicates",
        "1",
        "--without-duplicates",
        "--search",
        "Crash",
        "--json",
    ]);
    assert_eq!(searched.status.code(), Some(0));
    let searched_json: Value = serde_json::from_slice(&searched.stdout).unwrap();
    assert_eq!(searched_json["shown"], Value::from(1));
    assert_eq!(searched_json["issues"][0]["number"], Value::from(101));

    for bad in ["0", "-1", "abc"] {
        let invalid = run_cli(&[
            "list",
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--max-duplicates",
            bad,
        ]);
        assert_eq!(invalid.status.code(), Some(2), "input {bad} should fail");
        assert!(invalid.stdout.is_empty());
    }

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "list must not modify state"
    );
}

#[test]
fn list_sorts_by_decision_priority() {
    let temp = TempDir::new("list-sort-decision");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    let all = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--sort",
        "decision",
        "--json",
    ]);
    assert_eq!(
        all.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&all.stderr)
    );
    let all_json: Value = serde_json::from_slice(&all.stdout).unwrap();
    assert_eq!(all_json["total_issues"], Value::from(6));
    assert_eq!(all_json["suggested"], Value::from(4));
    assert_eq!(all_json["needs_review"], Value::from(1));
    assert_eq!(all_json["skipped"], Value::from(1));
    let numbers = all_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    // needs_review first, then suggested, then skipped; ties by issue number.
    assert_eq!(numbers, vec![105, 101, 102, 103, 104, 106]);

    // Combines with filters, limit, and CSV while preserving full-snapshot counts.
    let filtered = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--sort",
        "decision",
        "--without-duplicates",
        "--limit",
        "2",
        "--json",
    ]);
    assert_eq!(filtered.status.code(), Some(0));
    let filtered_json: Value = serde_json::from_slice(&filtered.stdout).unwrap();
    assert_eq!(filtered_json["total_issues"], Value::from(6));
    assert_eq!(filtered_json["shown"], Value::from(2));
    let filtered_numbers = filtered_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(filtered_numbers, vec![105, 101]);

    let csv = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--sort",
        "decision",
        "--with-reasons",
        "--csv",
    ]);
    assert_eq!(csv.status.code(), Some(0));
    let csv_text = String::from_utf8(csv.stdout).unwrap();
    let lines: Vec<&str> = csv_text.lines().collect();
    assert_eq!(lines.len(), 3, "{csv_text}");
    assert!(lines[1].starts_with("105,needs_review,"), "{csv_text}");
    assert!(lines[2].starts_with("106,skipped,"), "{csv_text}");

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "list must not modify state"
    );
}

#[test]
fn list_filters_by_duplicate_absence() {
    let temp = TempDir::new("list-without-duplicates");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    let without = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--without-duplicates",
        "--json",
    ]);
    assert_eq!(
        without.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&without.stderr)
    );
    let without_json: Value = serde_json::from_slice(&without.stdout).unwrap();
    assert_eq!(without_json["total_issues"], Value::from(6));
    assert_eq!(without_json["suggested"], Value::from(4));
    assert_eq!(without_json["needs_review"], Value::from(1));
    assert_eq!(without_json["skipped"], Value::from(1));
    assert_eq!(without_json["shown"], Value::from(5));
    let numbers = without_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(numbers, vec![101, 103, 104, 105, 106]);

    let with = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-duplicates",
    ]);
    assert_eq!(with.status.code(), Some(0));
    let with_text = String::from_utf8(with.stdout).unwrap();
    assert!(
        with_text.contains("issues: 6 (shown 1; suggested=4 needs_review=1 skipped=1)"),
        "{with_text}"
    );
    assert!(with_text.contains("#102"), "{with_text}");

    // Combines with decision, sorting, limit, and CSV while keeping full counts.
    let sorted = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--without-duplicates",
        "--decision",
        "suggested",
        "--sort",
        "confidence",
        "--limit",
        "2",
        "--csv",
    ]);
    assert_eq!(sorted.status.code(), Some(0));
    let sorted_csv = String::from_utf8(sorted.stdout).unwrap();
    let lines: Vec<&str> = sorted_csv.lines().collect();
    assert_eq!(lines.len(), 3, "{sorted_csv}");
    assert!(lines[1].starts_with("103,"), "{sorted_csv}");
    assert!(lines[2].starts_with("101,"), "{sorted_csv}");

    let searched = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--without-duplicates",
        "--search",
        "Crash",
        "--json",
    ]);
    assert_eq!(searched.status.code(), Some(0));
    let searched_json: Value = serde_json::from_slice(&searched.stdout).unwrap();
    assert_eq!(searched_json["shown"], Value::from(1));
    assert_eq!(searched_json["issues"][0]["number"], Value::from(101));

    let none = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--without-duplicates",
        "--with-duplicates",
    ]);
    assert_eq!(none.status.code(), Some(2));

    let threshold_conflict = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--without-duplicates",
        "--min-duplicates",
        "1",
    ]);
    assert_eq!(threshold_conflict.status.code(), Some(2));

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "list must not modify state"
    );
}

#[test]
fn list_filters_by_confidence_range() {
    let temp = TempDir::new("list-confidence-range");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    let at_most = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--max-confidence",
        "0.80",
        "--json",
    ]);
    assert_eq!(
        at_most.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&at_most.stderr)
    );
    let at_most_json: Value = serde_json::from_slice(&at_most.stdout).unwrap();
    assert_eq!(at_most_json["total_issues"], Value::from(6));
    assert_eq!(at_most_json["suggested"], Value::from(4));
    assert_eq!(at_most_json["needs_review"], Value::from(1));
    assert_eq!(at_most_json["skipped"], Value::from(1));
    let numbers = at_most_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(numbers, vec![104, 105, 106]);
    assert_eq!(at_most_json["shown"], Value::from(3));

    // Inclusive bounds combine into a closed confidence range.
    let range = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-confidence",
        "0.70",
        "--max-confidence",
        "0.80",
    ]);
    assert_eq!(range.status.code(), Some(0));
    let range_text = String::from_utf8(range.stdout).unwrap();
    assert!(
        range_text.contains("issues: 6 (shown 2; suggested=4 needs_review=1 skipped=1)"),
        "{range_text}"
    );
    assert!(range_text.contains("#104"), "{range_text}");
    assert!(range_text.contains("#106"), "{range_text}");
    assert!(!range_text.contains("#101"), "{range_text}");

    // Exact boundary values are included.
    let boundary = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-confidence",
        "0.7929",
        "--max-confidence",
        "0.7929",
        "--csv",
    ]);
    assert_eq!(boundary.status.code(), Some(0));
    let boundary_csv = String::from_utf8(boundary.stdout).unwrap();
    let lines: Vec<&str> = boundary_csv.lines().collect();
    assert_eq!(lines.len(), 2, "{boundary_csv}");
    assert!(lines[1].starts_with("104,"), "{boundary_csv}");

    // Conflicting bounds yield an empty list without failing.
    let inverted = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--min-confidence",
        "0.90",
        "--max-confidence",
        "0.10",
        "--json",
    ]);
    assert_eq!(inverted.status.code(), Some(0));
    let inverted_json: Value = serde_json::from_slice(&inverted.stdout).unwrap();
    assert_eq!(inverted_json["shown"], Value::from(0));
    assert_eq!(inverted_json["issues"], serde_json::json!([]));
    assert_eq!(inverted_json["total_issues"], Value::from(6));

    // Combines with sorting, limit, and other filters while keeping full counts.
    let sorted = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--max-confidence",
        "0.80",
        "--sort",
        "confidence",
        "--limit",
        "2",
        "--json",
    ]);
    assert_eq!(sorted.status.code(), Some(0));
    let sorted_json: Value = serde_json::from_slice(&sorted.stdout).unwrap();
    let sorted_numbers = sorted_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    // Descending confidence: #104 (0.7929), then #106 (0.78).
    assert_eq!(sorted_numbers, vec![104, 106]);

    for bad in ["1.5", "-0.1", "abc"] {
        let invalid = run_cli(&[
            "list",
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--max-confidence",
            bad,
        ]);
        assert_eq!(invalid.status.code(), Some(2), "input {bad} should fail");
        assert!(invalid.stdout.is_empty());
    }

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "list must not modify state"
    );
}

#[test]
fn list_filters_by_review_reason_presence() {
    let temp = TempDir::new("list-reasons");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    let without = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--without-reasons",
        "--json",
    ]);
    assert_eq!(
        without.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&without.stderr)
    );
    let without_json: Value = serde_json::from_slice(&without.stdout).unwrap();
    assert_eq!(without_json["shown"], Value::from(4));
    let numbers = without_json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["number"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(numbers, vec![101, 102, 103, 104]);
    assert_eq!(without_json["total_issues"], Value::from(6));
    assert_eq!(without_json["suggested"], Value::from(4));
    assert_eq!(without_json["needs_review"], Value::from(1));
    assert_eq!(without_json["skipped"], Value::from(1));

    let with = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-reasons",
    ]);
    assert_eq!(with.status.code(), Some(0));
    let with_text = String::from_utf8(with.stdout).unwrap();
    assert!(
        with_text.contains("issues: 6 (shown 2; suggested=4 needs_review=1 skipped=1)"),
        "{with_text}"
    );
    assert!(with_text.contains("#105"), "{with_text}");
    assert!(with_text.contains("#106"), "{with_text}");
    assert!(!with_text.contains("#101"), "{with_text}");

    // Filters combine with decision, sorting, and limit while keeping full counts.
    let needs_review = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-reasons",
        "--decision",
        "needs_review",
        "--json",
    ]);
    assert_eq!(needs_review.status.code(), Some(0));
    let needs_review_json: Value = serde_json::from_slice(&needs_review.stdout).unwrap();
    assert_eq!(needs_review_json["shown"], Value::from(1));
    assert_eq!(needs_review_json["issues"][0]["number"], Value::from(105));

    let sorted = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--without-reasons",
        "--sort",
        "confidence",
        "--limit",
        "2",
        "--csv",
    ]);
    assert_eq!(sorted.status.code(), Some(0));
    let sorted_csv = String::from_utf8(sorted.stdout).unwrap();
    let lines: Vec<&str> = sorted_csv.lines().collect();
    assert_eq!(lines.len(), 3, "{sorted_csv}");
    assert!(lines[1].starts_with("103,"), "{sorted_csv}");
    assert!(lines[2].starts_with("101,"), "{sorted_csv}");

    let none = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-reasons",
        "--search",
        "Crash",
        "--json",
    ]);
    assert_eq!(none.status.code(), Some(0));
    let none_json: Value = serde_json::from_slice(&none.stdout).unwrap();
    assert_eq!(none_json["shown"], Value::from(0));
    assert_eq!(none_json["issues"], serde_json::json!([]));

    let conflict = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--with-reasons",
        "--without-reasons",
    ]);
    assert_eq!(conflict.status.code(), Some(2));

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "list must not modify state"
    );
}

#[test]
fn list_sanitizes_control_characters_and_handles_missing_issue_payloads() {
    let temp = TempDir::new("list-legacy");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.get_mut(&101).unwrap().issue = None;
    snapshot
        .issues
        .get_mut(&102)
        .unwrap()
        .issue
        .as_mut()
        .unwrap()
        .title = "Line1\nLine2\u{1b}[31m".to_string();
    store.save_snapshot(&snapshot).unwrap();

    let text_out = run_cli(&["list", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(text_out.status.code(), Some(0));
    let text = String::from_utf8(text_out.stdout).unwrap();
    assert!(text.contains("(issue payload not stored)"), "{text}");
    assert!(text.contains("Line1 Line2 [31m"), "{text}");
    assert!(!text.contains('\u{1b}'), "escape byte leaked: {text:?}");
    assert_eq!(
        text.lines().count(),
        8,
        "header plus six issues expected:\n{text}"
    );

    let json_out = run_cli(&["list", "--state-dir", state_dir.to_str().unwrap(), "--json"]);
    assert_eq!(json_out.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    let issues = parsed["issues"].as_array().unwrap();
    assert!(issues[0]["title"].is_null());
    assert_eq!(issues[1]["title"], Value::from("Line1\nLine2\u{1b}[31m"));
}

#[test]
fn doctor_offline_missing_state_dir_warns_without_creating_it_and_hides_token() {
    let temp = TempDir::new("doctor-offline");
    let state_dir = temp.path.join("not-created-yet");
    let cfg_path = temp.path.join("night-shift.toml");
    let env_name = "NIGHT_SHIFT_TEST_DOCTOR_SECRET_TOKEN";
    let secret = "ghp_SUPERSECRET_SHOULD_NEVER_PRINT_12345";
    fs::write(&cfg_path, format!("[github]\ntoken_env = \"{env_name}\"\n")).unwrap();

    let output = cli_cmd()
        .args([
            "doctor",
            "--config",
            cfg_path.to_str().unwrap(),
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--fixture",
            fixture_path().to_str().unwrap(),
        ])
        .env(env_name, secret)
        .output()
        .expect("doctor runs");

    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !state_dir.exists(),
        "doctor must not create missing state_dir"
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stdout.contains("[ok] config:"), "{stdout}");
    assert!(stdout.contains("[ok] report_formats:"), "{stdout}");
    assert!(stdout.contains("[warn] state_dir:"), "{stdout}");
    assert!(stdout.contains("[ok] credentials:"), "{stdout}");
    assert!(stdout.contains(env_name), "{stdout}");
    assert!(stdout.contains("set (value hidden)"), "{stdout}");
    assert!(
        !stdout.contains(secret) && !stderr.contains(secret),
        "doctor leaked secret value"
    );
    assert!(!stdout.contains("[ok] online:") && !stdout.contains("online:"));

    // Also confirm --json hides the secret and reports unset token as warn.
    let json_output = cli_cmd()
        .args([
            "doctor",
            "--config",
            cfg_path.to_str().unwrap(),
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--json",
        ])
        .env_remove(env_name)
        .output()
        .expect("doctor json runs");
    assert_eq!(json_output.status.code(), Some(0));
    let json_raw = String::from_utf8(json_output.stdout).unwrap();
    let parsed: Value = serde_json::from_str(&json_raw).expect("valid doctor JSON");
    assert_eq!(parsed["ok"], Value::Bool(true));
    let checks = parsed["checks"].as_array().expect("checks array");
    assert!(checks
        .iter()
        .any(|c| c["name"] == "config" && c["status"] == "ok"));
    assert!(checks
        .iter()
        .any(|c| c["name"] == "state_dir" && c["status"] == "warn"));
    assert!(checks
        .iter()
        .any(|c| c["name"] == "credentials" && c["status"] == "warn"));
    for check in checks {
        assert!(check["name"].is_string());
        assert!(matches!(
            check["status"].as_str(),
            Some("ok" | "warn" | "fail")
        ));
        assert!(check["detail"].is_string());
    }
}

#[test]
fn doctor_fail_on_warn_gate_exits_three_only_for_warnings() {
    let temp = TempDir::new("doctor-gate");
    let missing_state = temp.path.join("missing-state");

    let warned = run_cli(&[
        "doctor",
        "--state-dir",
        missing_state.to_str().unwrap(),
        "--fail-on-warn",
    ]);
    assert_eq!(
        warned.status.code(),
        Some(3),
        "stderr: {}",
        String::from_utf8_lossy(&warned.stderr)
    );
    assert!(warned.stderr.is_empty());
    let warned_text = String::from_utf8(warned.stdout).unwrap();
    assert!(warned_text.contains("[warn] state_dir:"), "{warned_text}");
    assert!(!missing_state.exists(), "doctor must not create state dir");

    let warned_json = run_cli(&[
        "doctor",
        "--state-dir",
        missing_state.to_str().unwrap(),
        "--fail-on-warn",
        "--json",
    ]);
    assert_eq!(warned_json.status.code(), Some(3));
    let parsed: Value = serde_json::from_slice(&warned_json.stdout).unwrap();
    assert_eq!(parsed["ok"], Value::Bool(true));
    assert!(parsed["checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|check| check["status"] == "warn"));

    // Without the gate flag, warnings still exit 0.
    let plain = run_cli(&["doctor", "--state-dir", missing_state.to_str().unwrap()]);
    assert_eq!(plain.status.code(), Some(0));

    // All-ok checks pass the gate after a successful triage run.
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let env_name = "NIGHT_SHIFT_TEST_DOCTOR_GATE_TOKEN";
    let ok_cfg_path = temp.path.join("ok.toml");
    fs::write(
        &ok_cfg_path,
        format!("[github]\ntoken_env = \"{env_name}\"\n"),
    )
    .unwrap();
    let ok = cli_cmd()
        .args([
            "doctor",
            "--config",
            ok_cfg_path.to_str().unwrap(),
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--fixture",
            fixture_path().to_str().unwrap(),
            "--fail-on-warn",
        ])
        .env(env_name, "gate-test-secret")
        .output()
        .expect("doctor runs");
    assert_eq!(
        ok.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&ok.stdout),
        String::from_utf8_lossy(&ok.stderr)
    );
    let ok_text = String::from_utf8(ok.stdout).unwrap();
    assert!(!ok_text.contains("[warn]"), "{ok_text}");
    assert!(!ok_text.contains("[fail]"), "{ok_text}");

    // Fatal failures keep exit code 1 even when --fail-on-warn is also set.
    let bad_config = temp.path.join("bad.toml");
    fs::write(&bad_config, "not = [valid").unwrap();
    let failed = run_cli(&[
        "doctor",
        "--config",
        bad_config.to_str().unwrap(),
        "--state-dir",
        missing_state.to_str().unwrap(),
        "--fail-on-warn",
    ]);
    assert_eq!(failed.status.code(), Some(1));
    let failed_text = String::from_utf8(failed.stdout).unwrap();
    assert!(failed_text.contains("[fail] config:"), "{failed_text}");
}

#[test]
fn doctor_validates_state_source_and_log_after_triage() {
    let temp = TempDir::new("doctor-valid-state");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let fixture = fixture_path();
    let ok_out = run_cli(&[
        "doctor",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
    ]);
    assert_eq!(ok_out.status.code(), Some(0));
    let stdout = String::from_utf8(ok_out.stdout).unwrap();
    assert!(stdout.contains("[ok] state_dir:"), "{stdout}");
    assert!(stdout.contains("[ok] state:"), "{stdout}");
    assert!(stdout.contains("source matches"), "{stdout}");
    assert!(stdout.contains("[ok] log:"), "{stdout}");

    // Checking against a different source (--repo) must fail.
    let mismatch = run_cli(&[
        "doctor",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--repo",
        "owner/other",
    ]);
    assert_eq!(mismatch.status.code(), Some(1));
    let mismatch_stdout = String::from_utf8(mismatch.stdout).unwrap();
    assert!(
        mismatch_stdout.contains("[fail] state:"),
        "{mismatch_stdout}"
    );
    assert!(
        mismatch_stdout.contains("source mismatch"),
        "{mismatch_stdout}"
    );

    // Checking against a config with different triage thresholds must fail.
    let cfg_path = temp.path.join("changed.toml");
    fs::write(&cfg_path, "[duplicates]\nthreshold = 0.55\n").unwrap();
    let cfg_mismatch = run_cli(&[
        "doctor",
        "--config",
        cfg_path.to_str().unwrap(),
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
    ]);
    assert_eq!(cfg_mismatch.status.code(), Some(1));
    let cfg_stdout = String::from_utf8(cfg_mismatch.stdout).unwrap();
    assert!(cfg_stdout.contains("[fail] state:"), "{cfg_stdout}");
    assert!(cfg_stdout.contains("pipeline_version"), "{cfg_stdout}");
}

#[test]
fn doctor_fails_on_invalid_config_corrupt_state_and_corrupt_log() {
    let temp = TempDir::new("doctor-failures");
    let state_dir = temp.path.join("state");
    fs::create_dir_all(&state_dir).unwrap();

    // Invalid config -> exit 1 (and JSON ok=false).
    let bad_cfg = temp.path.join("bad.toml");
    fs::write(&bad_cfg, "[classifier]\nmin_confidence = 2.0\n").unwrap();
    let bad_cfg_out = run_cli(&[
        "doctor",
        "--config",
        bad_cfg.to_str().unwrap(),
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(bad_cfg_out.status.code(), Some(1));
    let parsed: Value = serde_json::from_slice(&bad_cfg_out.stdout).unwrap();
    assert_eq!(parsed["ok"], Value::Bool(false));
    assert!(parsed["checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["name"] == "config" && c["status"] == "fail"));

    // Corrupt state.json -> exit 1.
    fs::write(state_dir.join(STATE_FILE), "{not valid json").unwrap();
    let corrupt_out = run_cli(&["doctor", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(corrupt_out.status.code(), Some(1));
    let corrupt_stdout = String::from_utf8(corrupt_out.stdout).unwrap();
    assert!(corrupt_stdout.contains("[fail] state:"), "{corrupt_stdout}");

    // Incompatible schema_version -> exit 1.
    let mut bad_schema = StateSnapshot::new("fixture:test.json");
    bad_schema.schema_version = 42;
    StateStore::new(&state_dir)
        .save_snapshot(&bad_schema)
        .unwrap();
    let schema_out = run_cli(&["doctor", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(schema_out.status.code(), Some(1));
    let schema_stdout = String::from_utf8(schema_out.stdout).unwrap();
    assert!(schema_stdout.contains("[fail] state:"), "{schema_stdout}");
    assert!(schema_stdout.contains("schema_version"), "{schema_stdout}");

    // Valid state.json with corrupt log.jsonl -> exit 1.
    let good_snap = StateSnapshot::new("fixture:test.json");
    StateStore::new(&state_dir)
        .save_snapshot(&good_snap)
        .unwrap();
    fs::write(state_dir.join(LOG_FILE), "{broken-log-line\n").unwrap();
    let log_out = run_cli(&["doctor", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(log_out.status.code(), Some(1));
    let log_stdout = String::from_utf8(log_out.stdout).unwrap();
    assert!(log_stdout.contains("[fail] log:"), "{log_stdout}");
}

#[test]
fn doctor_reports_built_in_defaults_when_no_config_file_present() {
    let temp = TempDir::new("doctor-defaults");
    let state_dir = temp.path.join("state");
    let output = cli_cmd()
        .current_dir(&temp.path)
        .args(["doctor", "--state-dir", state_dir.to_str().unwrap()])
        .output()
        .expect("doctor runs");
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("built-in defaults"), "{stdout}");
    assert!(stdout.contains("min_confidence=0.60"), "{stdout}");
    assert!(stdout.contains("duplicate_threshold=0.35"), "{stdout}");
    assert!(stdout.contains("max_suggestions=3"), "{stdout}");
    assert!(stdout.contains("report_formats=markdown,json"), "{stdout}");
}

#[test]
fn explain_reports_decisions_evidence_duplicates_reasons_and_json() {
    let temp = TempDir::new("explain");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    // #101 -> suggested bug with evidence.
    let out_101 = run_cli(&["explain", "101", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(out_101.status.code(), Some(0));
    let text_101 = String::from_utf8(out_101.stdout).unwrap();
    assert!(text_101.contains("Issue #101:"), "{text_101}");
    assert!(text_101.contains("Decision: suggested"), "{text_101}");
    assert!(text_101.contains("Category: bug"), "{text_101}");
    assert!(text_101.contains("Evidence:"), "{text_101}");
    assert!(text_101.contains("labels: \"bug\""), "{text_101}");
    assert!(text_101.contains("Review reasons: none"), "{text_101}");
    assert!(text_101.contains("Hashes: content="), "{text_101}");

    // #102 -> duplicate suggestion referencing #101.
    let out_102 = run_cli(&["explain", "102", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(out_102.status.code(), Some(0));
    let text_102 = String::from_utf8(out_102.stdout).unwrap();
    assert!(text_102.contains("Duplicate suggestions:"), "{text_102}");
    assert!(text_102.contains("#101 similarity="), "{text_102}");

    // #105 -> needs_review with reasons.
    let out_105 = run_cli(&["explain", "105", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(out_105.status.code(), Some(0));
    let text_105 = String::from_utf8(out_105.stdout).unwrap();
    assert!(text_105.contains("Decision: needs_review"), "{text_105}");
    assert!(text_105.contains("Review reasons:"), "{text_105}");
    assert!(!text_105.contains("Review reasons: none"), "{text_105}");

    // #106 -> skipped (closed).
    let out_106 = run_cli(&["explain", "106", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(out_106.status.code(), Some(0));
    let text_106 = String::from_utf8(out_106.stdout).unwrap();
    assert!(text_106.contains("Decision: skipped"), "{text_106}");
    assert!(text_106.contains("issue is closed"), "{text_106}");

    // --json parses with expected fields and deterministic keys.
    let out_json = run_cli(&[
        "explain",
        "101",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(out_json.status.code(), Some(0));
    let json_text = String::from_utf8(out_json.stdout).unwrap();
    let parsed: Value = serde_json::from_str(&json_text).expect("valid explain JSON");
    assert_eq!(parsed["number"], Value::from(101));
    assert_eq!(parsed["decision"], Value::from("suggested"));
    for key in [
        "number",
        "decision",
        "content_hash",
        "basis_hash",
        "classification",
        "duplicate_suggestions",
        "verified",
        "issue",
    ] {
        assert!(
            parsed.get(key).is_some(),
            "missing key '{key}': {json_text}"
        );
    }

    // Unknown issue #999 -> exit 1 listing available issues.
    let out_999 = run_cli(&["explain", "999", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(out_999.status.code(), Some(1));
    let err_999 = String::from_utf8(out_999.stderr).unwrap();
    assert!(err_999.contains("999"), "{err_999}");
    for num in ["101", "102", "103", "104", "105", "106"] {
        assert!(err_999.contains(num), "missing {num} in: {err_999}");
    }
}

#[test]
fn explain_missing_state_file_exits_one_with_clear_message() {
    let temp = TempDir::new("explain-missing");
    let state_dir = temp.path.join("empty");
    let output = run_cli(&["explain", "101", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("no state found at"), "{stderr}");
    assert!(stderr.contains("run triage first"), "{stderr}");
}

#[test]
fn explain_text_sanitizes_control_characters_while_json_preserves_data() {
    let temp = TempDir::new("explain-sanitize");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    let record = snapshot.issues.get_mut(&105).unwrap();
    let issue = record.issue.as_mut().unwrap();
    issue.title = "bad\u{1b}[31m title\nline".to_string();
    issue.state = "open\u{7}".to_string();
    issue.html_url = "https://example.test/\u{1b}]8;;x".to_string();
    record.verified.reasons = vec!["needs\treview\u{0}".to_string()];
    store.save_snapshot(&snapshot).unwrap();

    let output = run_cli(&["explain", "105", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        !text.chars().any(|ch| ch.is_control() && ch != '\n'),
        "control character leaked: {text:?}"
    );
    assert!(text.contains("Issue #105: bad [31m title line"), "{text:?}");
    assert!(text.contains("State: open "), "{text:?}");
    assert!(
        text.contains("URL: https://example.test/ ]8;;x"),
        "{text:?}"
    );
    assert!(text.contains("  - needs review "), "{text:?}");

    // JSON output keeps the raw stored strings (escaped by serde_json).
    let json_out = run_cli(&[
        "explain",
        "105",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(json_out.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(
        parsed["issue"]["title"],
        Value::from("bad\u{1b}[31m title\nline")
    );
    assert_eq!(parsed["issue"]["state"], Value::from("open\u{7}"));
    assert_eq!(
        parsed["issue"]["html_url"],
        Value::from("https://example.test/\u{1b}]8;;x")
    );
    assert_eq!(
        parsed["verified"]["reasons"][0],
        Value::from("needs\treview\u{0}")
    );

    // Evidence source URLs are also sanitized in text output while JSON keeps them raw.
    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot
        .issues
        .get_mut(&101)
        .unwrap()
        .issue
        .as_mut()
        .unwrap()
        .html_url = "https://example.test/101\u{1b}[0m".to_string();
    store.save_snapshot(&snapshot).unwrap();
    let evidence_text = run_cli(&["explain", "101", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(evidence_text.status.code(), Some(0));
    let evidence_text = String::from_utf8(evidence_text.stdout).unwrap();
    assert!(
        !evidence_text
            .chars()
            .any(|ch| ch.is_control() && ch != '\n'),
        "control character leaked in evidence output: {evidence_text:?}"
    );
    assert!(
        evidence_text.contains("https://example.test/101 [0m"),
        "{evidence_text:?}"
    );
    let evidence_json = run_cli(&[
        "explain",
        "101",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(evidence_json.status.code(), Some(0));
    let evidence_parsed: Value = serde_json::from_slice(&evidence_json.stdout).unwrap();
    assert_eq!(
        evidence_parsed["issue"]["html_url"],
        Value::from("https://example.test/101\u{1b}[0m")
    );
}

#[test]
fn completions_generate_scripts_and_reject_invalid_shell() {
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let output = run_cli(&["completions", shell]);
        assert!(
            output.status.success(),
            "shell {shell} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(!stdout.trim().is_empty(), "shell {shell} output empty");
        assert!(
            stdout.contains("night-shift"),
            "shell {shell} missing binary name"
        );
    }

    let bad = run_cli(&["completions", "cmdexe"]);
    assert_eq!(bad.status.code(), Some(2));
}

#[test]
fn history_summarizes_log_events_with_limit_and_json() {
    let temp = TempDir::new("history");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let log_before = fs::read(state_dir.join(LOG_FILE)).unwrap();
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    let text_out = run_cli(&["history", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(
        text_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&text_out.stderr)
    );
    let text = String::from_utf8(text_out.stdout).unwrap();
    assert!(text.contains("log: "), "{text}");
    assert!(text.contains("total_events: "), "{text}");
    assert!(text.contains("count run_started: 1"), "{text}");
    assert!(text.contains("count issue_processed: 6"), "{text}");
    assert!(text.contains("count checkpoint_saved: 6"), "{text}");
    assert!(text.contains("count run_completed: 1"), "{text}");
    assert!(
        text.contains("run_completed processed=6 reused=0 duplicates_recomputed=0 total_issues=6"),
        "{text}"
    );
    let recent_index = text.find("recent (").unwrap();
    let first_event_line = text[recent_index..].lines().nth(1).unwrap();
    assert!(
        first_event_line.contains("run_completed"),
        "newest event must be first: {first_event_line}"
    );

    let limited = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--limit",
        "2",
        "--json",
    ]);
    assert_eq!(limited.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&limited.stdout).unwrap();
    assert!(parsed["total_events"].as_u64().unwrap() >= 14);
    let counts = parsed["counts"].as_array().unwrap();
    let issue_count = counts
        .iter()
        .find(|entry| entry["event"] == "issue_processed")
        .unwrap();
    assert_eq!(issue_count["count"], Value::from(6));
    let events = parsed["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], Value::from("run_completed"));
    assert_eq!(events[1]["event"], Value::from("checkpoint_saved"));
    assert!(events[0]["timestamp"].as_u64().is_some());

    // Extra rate-limited event exercises message sanitization and Option rendering.
    let extra_log = format!(
        "{}\n{}\n",
        String::from_utf8_lossy(&log_before).trim_end(),
        serde_json::json!({
            "event": "rate_limited",
            "timestamp": 1700000000u64,
            "cycle": 1,
            "status": 403,
            "requested_wait_ms": null,
            "wait_ms": 1000,
            "capped": true,
            "message": "slow\ndown"
        })
    );
    fs::write(state_dir.join(LOG_FILE), extra_log).unwrap();
    let rate = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--limit",
        "1",
    ]);
    assert_eq!(rate.status.code(), Some(0));
    let rate_text = String::from_utf8(rate.stdout).unwrap();
    assert!(rate_text.contains("count rate_limited: 1"), "{rate_text}");
    assert!(
        rate_text.contains("requested_wait_ms=none wait_ms=1000 capped=true message=slow down"),
        "{rate_text}"
    );
    assert!(!rate_text.contains("slow\ndown"), "{rate_text}");
    // History never mutates state, and leaves the log byte-identical.
    assert_eq!(fs::read(state_dir.join(STATE_FILE)).unwrap(), state_before);
    let log_before_edit = fs::read(state_dir.join(LOG_FILE)).unwrap();
    let again = run_cli(&["history", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(again.status.code(), Some(0));
    assert_eq!(fs::read(state_dir.join(LOG_FILE)).unwrap(), log_before_edit);
}

#[test]
fn history_filters_recent_events_by_type_with_limits_and_full_counts() {
    let temp = TempDir::new("history-filter");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let processed = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--event",
        "issue_processed",
        "--limit",
        "2",
        "--json",
    ]);
    assert_eq!(
        processed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&processed.stderr)
    );
    let parsed: Value = serde_json::from_slice(&processed.stdout).unwrap();
    assert_eq!(parsed["total_events"], Value::from(14));
    let events = parsed["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], Value::from("issue_processed"));
    assert_eq!(events[1]["event"], Value::from("issue_processed"));
    assert!(
        events[0]["summary"]
            .as_str()
            .unwrap()
            .contains("number=#106"),
        "{}",
        events[0]["summary"]
    );
    assert!(
        events[1]["summary"]
            .as_str()
            .unwrap()
            .contains("number=#105"),
        "{}",
        events[1]["summary"]
    );
    // Counts remain full-log even when the recent list is filtered.
    let counts = parsed["counts"].as_array().unwrap();
    let checkpoint_count = counts
        .iter()
        .find(|entry| entry["event"] == "checkpoint_saved")
        .unwrap();
    assert_eq!(checkpoint_count["count"], Value::from(6));
    let completed_count = counts
        .iter()
        .find(|entry| entry["event"] == "run_completed")
        .unwrap();
    assert_eq!(completed_count["count"], Value::from(1));

    let comma = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--event",
        "run_started,run_completed",
        "--json",
    ]);
    assert_eq!(comma.status.code(), Some(0));
    let comma_json: Value = serde_json::from_slice(&comma.stdout).unwrap();
    let comma_events: Vec<&str> = comma_json["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["event"].as_str().unwrap())
        .collect();
    assert_eq!(comma_events, vec!["run_completed", "run_started"]);

    let repeated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--event",
        "checkpoint_saved",
        "--event",
        "run_completed",
        "--limit",
        "3",
    ]);
    assert_eq!(repeated.status.code(), Some(0));
    let repeated_text = String::from_utf8(repeated.stdout).unwrap();
    assert!(
        repeated_text.contains("total_events: 14"),
        "{repeated_text}"
    );
    assert!(repeated_text.contains("recent (3):"), "{repeated_text}");
    assert!(
        repeated_text.contains("run_completed processed=6 reused=0"),
        "{repeated_text}"
    );
    assert!(
        repeated_text.contains("checkpoint_saved number=#106"),
        "{repeated_text}"
    );
    assert!(
        repeated_text.contains("checkpoint_saved number=#105"),
        "{repeated_text}"
    );
    let recent_section = repeated_text
        .split("recent (3):")
        .nth(1)
        .expect("missing recent section");
    assert!(
        !recent_section.contains("issue_processed"),
        "{repeated_text}"
    );

    let none = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--event",
        "rate_limited",
        "--json",
    ]);
    assert_eq!(none.status.code(), Some(0));
    let none_json: Value = serde_json::from_slice(&none.stdout).unwrap();
    assert_eq!(none_json["events"], serde_json::json!([]));
    assert_eq!(none_json["total_events"], Value::from(14));

    let invalid = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--event",
        "not_an_event",
    ]);
    assert_eq!(invalid.status.code(), Some(2));
}

#[test]
fn history_filters_recent_events_by_watch_cycle() {
    let temp = TempDir::new("history-cycle");
    let state_dir = temp.path.join("state");
    fs::create_dir_all(&state_dir).unwrap();
    let log = [
        serde_json::json!({
            "event": "run_started",
            "timestamp": 1700000000u64,
            "source": "fixture:log.json"
        }),
        serde_json::json!({
            "event": "cycle_started",
            "timestamp": 1700000100u64,
            "cycle": 1usize,
            "source": "fixture:log.json"
        }),
        serde_json::json!({
            "event": "issue_processed",
            "timestamp": 1700000200u64,
            "number": 101u64,
            "classification_reused": false
        }),
        serde_json::json!({
            "event": "cycle_completed",
            "timestamp": 1700000300u64,
            "cycle": 1usize,
            "issues_fetched": 1usize,
            "processed": 1usize,
            "reused": 0usize,
            "duplicates_recomputed": 0usize,
            "not_modified": false
        }),
        serde_json::json!({
            "event": "cycle_started",
            "timestamp": 1700000400u64,
            "cycle": 2usize,
            "source": "fixture:log.json"
        }),
        serde_json::json!({
            "event": "rate_limited",
            "timestamp": 1700000500u64,
            "cycle": 2usize,
            "status": 403,
            "requested_wait_ms": 5000u64,
            "wait_ms": 1000u64,
            "capped": true,
            "message": "slow down"
        }),
        serde_json::json!({
            "event": "cycle_completed",
            "timestamp": 1700000600u64,
            "cycle": 2usize,
            "issues_fetched": 0usize,
            "processed": 0usize,
            "reused": 0usize,
            "duplicates_recomputed": 0usize,
            "not_modified": true
        }),
        serde_json::json!({
            "event": "run_completed",
            "timestamp": 1700001000u64,
            "processed": 1usize,
            "reused": 0usize,
            "duplicates_recomputed": 0usize,
            "total_issues": 1usize
        }),
    ];
    let log_text = format!(
        "{}\n",
        log.iter()
            .map(|event| serde_json::to_string(event).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    );
    fs::write(state_dir.join(LOG_FILE), &log_text).unwrap();

    let cycle_two = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--cycle",
        "2",
        "--json",
    ]);
    assert_eq!(
        cycle_two.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&cycle_two.stderr)
    );
    let cycle_two_json: Value = serde_json::from_slice(&cycle_two.stdout).unwrap();
    assert_eq!(cycle_two_json["total_events"], Value::from(8));
    assert_eq!(cycle_two_json["counts"].as_array().unwrap().len(), 6);
    let events = cycle_two_json["events"].as_array().unwrap();
    let names: Vec<&str> = events
        .iter()
        .map(|entry| entry["event"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec!["cycle_completed", "rate_limited", "cycle_started"]
    );
    assert!(events[0]["summary"].as_str().unwrap().contains(
        "cycle=2 issues_fetched=0 processed=0 reused=0 duplicates_recomputed=0 not_modified=true"
    ));
    assert!(events[1]["summary"]
        .as_str()
        .unwrap()
        .contains("cycle=2 status=403"));
    assert!(events[2]["summary"]
        .as_str()
        .unwrap()
        .contains("cycle=2 source=fixture:log.json"));

    // --cycle combines with event and summary search filters.
    let started = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--cycle",
        "1",
        "--event",
        "cycle_started",
        "--search",
        "source=fixture",
        "--json",
    ]);
    assert_eq!(started.status.code(), Some(0));
    let started_json: Value = serde_json::from_slice(&started.stdout).unwrap();
    assert_eq!(started_json["total_events"], Value::from(8));
    let started_events = started_json["events"].as_array().unwrap();
    assert_eq!(started_events.len(), 1);
    assert_eq!(started_events[0]["event"], Value::from("cycle_started"));
    assert!(started_events[0]["summary"]
        .as_str()
        .unwrap()
        .contains("cycle=1"));

    let none = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--cycle",
        "9",
        "--json",
    ]);
    assert_eq!(none.status.code(), Some(0));
    let none_json: Value = serde_json::from_slice(&none.stdout).unwrap();
    assert_eq!(none_json["total_events"], Value::from(8));
    assert_eq!(none_json["events"], serde_json::json!([]));

    // The gate still inspects the full log even when --cycle hides rate_limited.
    let gated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--cycle",
        "1",
        "--fail-on-event",
        "rate_limited",
    ]);
    assert_eq!(gated.status.code(), Some(3));
    let gated_text = String::from_utf8(gated.stdout).unwrap();
    assert!(gated_text.contains("total_events: 8"), "{gated_text}");
    assert!(gated_text.contains("recent (2):"), "{gated_text}");
    let recent_section = gated_text.split("recent (2):").nth(1).unwrap();
    assert!(
        recent_section.contains("cycle_completed cycle=1"),
        "{gated_text}"
    );
    assert!(
        recent_section.contains("cycle_started cycle=1"),
        "{gated_text}"
    );
    assert!(!recent_section.contains("rate_limited"), "{gated_text}");
    assert!(!recent_section.contains("run_started"), "{gated_text}");
    assert!(!recent_section.contains("issue_processed"), "{gated_text}");

    for bad in ["0", "-1", "abc"] {
        let invalid = run_cli(&[
            "history",
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--cycle",
            bad,
        ]);
        assert_eq!(invalid.status.code(), Some(2), "input {bad} should fail");
        assert!(invalid.stdout.is_empty());
    }

    assert_eq!(
        fs::read_to_string(state_dir.join(LOG_FILE)).unwrap(),
        log_text,
        "history must not modify the log"
    );
}

#[test]
fn history_filters_recent_events_by_issue_number() {
    let temp = TempDir::new("history-issue");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let log_before = fs::read(state_dir.join(LOG_FILE)).unwrap();

    let issue = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--issue",
        "103",
        "--json",
    ]);
    assert_eq!(
        issue.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&issue.stderr)
    );
    let issue_json: Value = serde_json::from_slice(&issue.stdout).unwrap();
    // Full-log totals and counts remain unchanged by the recent-list filter.
    assert_eq!(issue_json["total_events"], Value::from(14));
    let counts = issue_json["counts"].as_array().unwrap();
    assert_eq!(counts.len(), 4);
    let checkpoint_count = counts
        .iter()
        .find(|entry| entry["event"] == "checkpoint_saved")
        .unwrap();
    assert_eq!(checkpoint_count["count"], Value::from(6));
    let processed_count = counts
        .iter()
        .find(|entry| entry["event"] == "issue_processed")
        .unwrap();
    assert_eq!(processed_count["count"], Value::from(6));

    let events = issue_json["events"].as_array().unwrap();
    assert_eq!(events.len(), 2, "{issue_json}");
    assert_eq!(events[0]["event"], Value::from("checkpoint_saved"));
    assert!(events[0]["summary"]
        .as_str()
        .unwrap()
        .contains("number=#103"));
    assert_eq!(events[1]["event"], Value::from("issue_processed"));
    assert!(events[1]["summary"]
        .as_str()
        .unwrap()
        .contains("number=#103"));

    // --issue combines with event and summary search filters.
    let checkpoint = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--issue",
        "103",
        "--event",
        "checkpoint_saved",
        "--search",
        "total_records",
        "--json",
    ]);
    assert_eq!(checkpoint.status.code(), Some(0));
    let checkpoint_json: Value = serde_json::from_slice(&checkpoint.stdout).unwrap();
    assert_eq!(checkpoint_json["total_events"], Value::from(14));
    let checkpoint_events = checkpoint_json["events"].as_array().unwrap();
    assert_eq!(checkpoint_events.len(), 1);
    assert_eq!(
        checkpoint_events[0]["event"],
        Value::from("checkpoint_saved")
    );

    let none = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--issue",
        "999",
        "--json",
    ]);
    assert_eq!(none.status.code(), Some(0));
    let none_json: Value = serde_json::from_slice(&none.stdout).unwrap();
    assert_eq!(none_json["total_events"], Value::from(14));
    assert_eq!(none_json["events"], serde_json::json!([]));

    // Non-issue events such as run_completed never match an --issue filter.
    let non_issue = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--issue",
        "103",
        "--search",
        "run_completed",
        "--json",
    ]);
    assert_eq!(non_issue.status.code(), Some(0));
    let non_issue_json: Value = serde_json::from_slice(&non_issue.stdout).unwrap();
    assert_eq!(non_issue_json["events"], serde_json::json!([]));

    // The gate still inspects the full log even when --issue filters the recent list.
    let gated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--issue",
        "103",
        "--fail-on-event",
        "run_completed",
    ]);
    assert_eq!(gated.status.code(), Some(3));
    let gated_text = String::from_utf8(gated.stdout).unwrap();
    assert!(gated_text.contains("total_events: 14"), "{gated_text}");
    assert!(gated_text.contains("recent (2):"), "{gated_text}");
    assert!(
        gated_text.contains("issue_processed number=#103"),
        "{gated_text}"
    );
    assert!(
        gated_text.contains("checkpoint_saved number=#103"),
        "{gated_text}"
    );
    let recent_section = gated_text.split("recent (2):").nth(1).unwrap();
    assert!(!recent_section.contains("run_completed"), "{gated_text}");

    for bad in ["0", "-1", "abc"] {
        let invalid = run_cli(&[
            "history",
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--issue",
            bad,
        ]);
        assert_eq!(invalid.status.code(), Some(2), "input {bad} should fail");
        assert!(invalid.stdout.is_empty());
    }

    assert_eq!(
        fs::read(state_dir.join(LOG_FILE)).unwrap(),
        log_before,
        "history must not modify the log"
    );
}

#[test]
fn history_searches_recent_summary_text_case_insensitively() {
    let temp = TempDir::new("history-search");
    let state_dir = temp.path.join("state");
    fs::create_dir_all(&state_dir).unwrap();
    let log = [
        serde_json::json!({
            "event": "run_started",
            "timestamp": 1700000000u64,
            "source": "fixture:log.json"
        }),
        serde_json::json!({
            "event": "issue_processed",
            "timestamp": 1700001000u64,
            "number": 101u64,
            "classification_reused": false
        }),
        serde_json::json!({
            "event": "rate_limited",
            "timestamp": 1700002000u64,
            "cycle": 1,
            "status": 403,
            "requested_wait_ms": null,
            "wait_ms": 100,
            "capped": true,
            "message": "slow down"
        }),
        serde_json::json!({
            "event": "run_completed",
            "timestamp": 1700003000u64,
            "processed": 3,
            "reused": 0,
            "duplicates_recomputed": 0,
            "total_issues": 3
        }),
    ];
    let log_text = format!(
        "{}\n",
        log.iter()
            .map(|event| serde_json::to_string(event).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    );
    fs::write(state_dir.join(LOG_FILE), &log_text).unwrap();

    let rate = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--search",
        "SLOW DOWN",
        "--json",
    ]);
    assert_eq!(rate.status.code(), Some(0));
    let rate_json: Value = serde_json::from_slice(&rate.stdout).unwrap();
    assert_eq!(rate_json["total_events"], Value::from(4));
    assert_eq!(rate_json["counts"].as_array().unwrap().len(), 4);
    let rate_events = rate_json["events"].as_array().unwrap();
    assert_eq!(rate_events.len(), 1);
    assert_eq!(rate_events[0]["event"], Value::from("rate_limited"));

    // Search matches rendered summaries (e.g. issue number) and combines with filters.
    let processed = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--search",
        "number=#101",
        "--event",
        "issue_processed",
        "--limit",
        "1",
        "--json",
    ]);
    assert_eq!(processed.status.code(), Some(0));
    let processed_json: Value = serde_json::from_slice(&processed.stdout).unwrap();
    assert_eq!(processed_json["total_events"], Value::from(4));
    let processed_events = processed_json["events"].as_array().unwrap();
    assert_eq!(processed_events.len(), 1);
    assert_eq!(processed_events[0]["event"], Value::from("issue_processed"));

    let none = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--search",
        "no such summary text",
        "--json",
    ]);
    assert_eq!(none.status.code(), Some(0));
    let none_json: Value = serde_json::from_slice(&none.stdout).unwrap();
    assert_eq!(none_json["total_events"], Value::from(4));
    assert_eq!(none_json["events"], serde_json::json!([]));

    // The gate still checks the full log even when --search hides the matching event.
    let gated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--search",
        "processed=3",
        "--fail-on-event",
        "rate_limited",
    ]);
    assert_eq!(gated.status.code(), Some(3));
    let gated_text = String::from_utf8(gated.stdout).unwrap();
    assert!(gated_text.contains("total_events: 4"), "{gated_text}");
    assert!(gated_text.contains("recent (1):"), "{gated_text}");
    assert!(
        gated_text.contains("run_completed processed=3"),
        "{gated_text}"
    );

    assert_eq!(
        fs::read_to_string(state_dir.join(LOG_FILE)).unwrap(),
        log_text
    );
}

#[test]
fn history_filters_recent_events_by_time_window() {
    let temp = TempDir::new("history-since");
    let state_dir = temp.path.join("state");
    fs::create_dir_all(&state_dir).unwrap();
    let log = [
        serde_json::json!({
            "event": "run_started",
            "timestamp": 1700000000u64,
            "source": "fixture:log.json"
        }),
        serde_json::json!({
            "event": "rate_limited",
            "timestamp": 1700001000u64,
            "cycle": 1,
            "status": 403,
            "requested_wait_ms": null,
            "wait_ms": 100,
            "capped": true,
            "message": "slow down"
        }),
        serde_json::json!({
            "event": "run_completed",
            "timestamp": 1700002000u64,
            "processed": 3,
            "reused": 0,
            "duplicates_recomputed": 0,
            "total_issues": 3
        }),
    ];
    let log_text = format!(
        "{}\n",
        log.iter()
            .map(|event| serde_json::to_string(event).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    );
    fs::write(state_dir.join(LOG_FILE), &log_text).unwrap();

    let since = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--since",
        "2023-11-14T22:15:00Z",
        "--json",
    ]);
    assert_eq!(
        since.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&since.stderr)
    );
    let parsed: Value = serde_json::from_slice(&since.stdout).unwrap();
    assert_eq!(parsed["total_events"], Value::from(3));
    assert_eq!(parsed["counts"].as_array().unwrap().len(), 3);
    let events: Vec<&str> = parsed["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["event"].as_str().unwrap())
        .collect();
    assert_eq!(events, vec!["run_completed", "rate_limited"]);

    // --since is inclusive, accepts timezone offsets, and combines with --event/--limit.
    let inclusive = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--since",
        "2023-11-15T00:16:40+02:00",
        "--event",
        "rate_limited",
        "--limit",
        "1",
        "--json",
    ]);
    assert_eq!(inclusive.status.code(), Some(0));
    let inclusive_json: Value = serde_json::from_slice(&inclusive.stdout).unwrap();
    assert_eq!(inclusive_json["total_events"], Value::from(3));
    let inclusive_events = inclusive_json["events"].as_array().unwrap();
    assert_eq!(inclusive_events.len(), 1);
    assert_eq!(inclusive_events[0]["event"], Value::from("rate_limited"));
    assert_eq!(inclusive_events[0]["timestamp"], Value::from(1700001000u64));

    // --until is inclusive and filters newest-first recent rows while preserving counts.
    let until = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--until",
        "2023-11-14T22:30:00Z",
        "--json",
    ]);
    assert_eq!(until.status.code(), Some(0));
    let until_json: Value = serde_json::from_slice(&until.stdout).unwrap();
    assert_eq!(until_json["total_events"], Value::from(3));
    assert_eq!(until_json["counts"].as_array().unwrap().len(), 3);
    let until_events: Vec<&str> = until_json["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["event"].as_str().unwrap())
        .collect();
    assert_eq!(until_events, vec!["rate_limited", "run_started"]);

    // --since and --until form an inclusive window; an inverted window yields no rows.
    let window = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--since",
        "2023-11-14T22:05:00Z",
        "--until",
        "2023-11-14T22:35:00Z",
        "--event",
        "rate_limited",
        "--json",
    ]);
    assert_eq!(window.status.code(), Some(0));
    let window_json: Value = serde_json::from_slice(&window.stdout).unwrap();
    assert_eq!(window_json["total_events"], Value::from(3));
    let window_events = window_json["events"].as_array().unwrap();
    assert_eq!(window_events.len(), 1);
    assert_eq!(window_events[0]["event"], Value::from("rate_limited"));

    let inverted = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--since",
        "2023-11-14T22:40:00Z",
        "--until",
        "2023-11-14T22:20:00Z",
        "--json",
    ]);
    assert_eq!(inverted.status.code(), Some(0));
    let inverted_json: Value = serde_json::from_slice(&inverted.stdout).unwrap();
    assert_eq!(inverted_json["total_events"], Value::from(3));
    assert_eq!(inverted_json["events"], serde_json::json!([]));

    // A cutoff after the newest event yields an empty recent list but full-log counts.
    let future = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--since",
        "2030-01-01T00:00:00Z",
        "--json",
    ]);
    assert_eq!(future.status.code(), Some(0));
    let future_json: Value = serde_json::from_slice(&future.stdout).unwrap();
    assert_eq!(future_json["total_events"], Value::from(3));
    assert_eq!(future_json["events"], serde_json::json!([]));

    // --fail-on-event still inspects the full log independent of --since.
    let gated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--since",
        "2023-11-14T22:40:00Z",
        "--fail-on-event",
        "rate_limited",
    ]);
    assert_eq!(gated.status.code(), Some(3));
    let gated_text = String::from_utf8(gated.stdout).unwrap();
    assert!(gated_text.contains("total_events: 3"), "{gated_text}");
    assert!(gated_text.contains("recent (1):"), "{gated_text}");
    assert!(
        gated_text.contains("run_completed processed=3"),
        "{gated_text}"
    );

    // --fail-on-event still inspects the full log independent of --since/--until.
    let gated_until = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--until",
        "2023-11-14T22:20:00Z",
        "--fail-on-event",
        "run_completed",
    ]);
    assert_eq!(gated_until.status.code(), Some(3));
    let gated_until_text = String::from_utf8(gated_until.stdout).unwrap();
    assert!(
        gated_until_text.contains("recent (1):"),
        "{gated_until_text}"
    );
    assert!(
        gated_until_text.contains("run_started"),
        "{gated_until_text}"
    );

    let invalid = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--since",
        "not-a-timestamp",
    ]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty());

    let invalid_until = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--until",
        "1969-12-31T23:59:59Z",
    ]);
    assert_eq!(invalid_until.status.code(), Some(2));
    assert!(invalid_until.stdout.is_empty());

    // Filtering never mutates the log.
    assert_eq!(
        fs::read_to_string(state_dir.join(LOG_FILE)).unwrap(),
        log_text
    );
}

#[test]
fn history_excludes_summary_text_matches_from_recent_list() {
    let temp = TempDir::new("history-exclude-search");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let log_before = fs::read(state_dir.join(LOG_FILE)).unwrap();

    let excluded = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-search",
        "TOTAL_RECORDS",
        "--limit",
        "30",
        "--json",
    ]);
    assert_eq!(
        excluded.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&excluded.stderr)
    );
    let excluded_json: Value = serde_json::from_slice(&excluded.stdout).unwrap();
    // Full-log totals and counts remain unchanged by recent-list exclusions.
    assert_eq!(excluded_json["total_events"], Value::from(14));
    assert_eq!(excluded_json["counts"].as_array().unwrap().len(), 4);
    let events = excluded_json["events"].as_array().unwrap();
    assert_eq!(events.len(), 8, "{excluded_json}");
    assert!(events.iter().all(|entry| !entry["summary"]
        .as_str()
        .unwrap()
        .to_lowercase()
        .contains("total_records")));

    // Exclude-search matches case-insensitively and wins over --search.
    let both = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--search",
        "number=#103",
        "--exclude-search",
        "number=#103",
        "--json",
    ]);
    assert_eq!(both.status.code(), Some(0));
    let both_json: Value = serde_json::from_slice(&both.stdout).unwrap();
    assert_eq!(both_json["events"], serde_json::json!([]));

    let combined = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--event",
        "checkpoint_saved",
        "--exclude-search",
        "total_records",
        "--json",
    ]);
    assert_eq!(combined.status.code(), Some(0));
    let combined_json: Value = serde_json::from_slice(&combined.stdout).unwrap();
    assert_eq!(combined_json["events"], serde_json::json!([]));

    // Limit applies after exclusions; unmatched text leaves all events visible.
    let limited = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-search",
        "total_records",
        "--limit",
        "2",
        "--json",
    ]);
    assert_eq!(limited.status.code(), Some(0));
    let limited_json: Value = serde_json::from_slice(&limited.stdout).unwrap();
    let limited_events = limited_json["events"].as_array().unwrap();
    assert_eq!(limited_events.len(), 2);
    assert!(limited_events
        .iter()
        .all(|entry| !entry["summary"].as_str().unwrap().contains("total_records")));

    let unmatched = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-search",
        "no-such-summary-text",
        "--limit",
        "30",
        "--json",
    ]);
    assert_eq!(unmatched.status.code(), Some(0));
    let unmatched_json: Value = serde_json::from_slice(&unmatched.stdout).unwrap();
    assert_eq!(unmatched_json["events"].as_array().unwrap().len(), 14);

    // The gate still inspects the full log even when the excluded text is gated.
    let gated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-search",
        "total_records",
        "--fail-on-event",
        "checkpoint_saved",
    ]);
    assert_eq!(gated.status.code(), Some(3));
    let gated_text = String::from_utf8(gated.stdout).unwrap();
    assert!(gated_text.contains("total_events: 14"), "{gated_text}");
    assert!(gated_text.contains("recent (8):"), "{gated_text}");
    let recent_section = gated_text.split("recent (8):").nth(1).unwrap();
    assert!(!recent_section.contains("total_records"), "{gated_text}");

    let missing_value = run_cli(&["history", "--exclude-search"]);
    assert_eq!(missing_value.status.code(), Some(2));
    assert!(missing_value.stdout.is_empty());

    assert_eq!(
        fs::read(state_dir.join(LOG_FILE)).unwrap(),
        log_before,
        "history must not modify the log"
    );
}

#[test]
fn history_excludes_watch_cycle_events_from_recent_list() {
    let temp = TempDir::new("history-exclude-cycle");
    let state_dir = temp.path.join("state");
    fs::create_dir_all(&state_dir).unwrap();
    let log = [
        serde_json::json!({
            "event": "run_started",
            "timestamp": 1700000100u64,
            "source": "fixture:log.json"
        }),
        serde_json::json!({
            "event": "cycle_started",
            "timestamp": 1700000200u64,
            "cycle": 1usize,
            "source": "fixture:log.json"
        }),
        serde_json::json!({
            "event": "cycle_completed",
            "timestamp": 1700000300u64,
            "cycle": 1usize,
            "issues_fetched": 1usize,
            "processed": 1usize,
            "reused": 0usize,
            "duplicates_recomputed": 0usize,
            "not_modified": false
        }),
        serde_json::json!({
            "event": "rate_limited",
            "timestamp": 1700000400u64,
            "cycle": 2usize,
            "status": 403,
            "requested_wait_ms": 5000u64,
            "wait_ms": 1000u64,
            "capped": true,
            "message": "slow down"
        }),
        serde_json::json!({
            "event": "cycle_completed",
            "timestamp": 1700000500u64,
            "cycle": 2usize,
            "issues_fetched": 0usize,
            "processed": 0usize,
            "reused": 0usize,
            "duplicates_recomputed": 0usize,
            "not_modified": true
        }),
    ];
    let log_text = format!(
        "{}\n",
        log.iter()
            .map(|event| serde_json::to_string(event).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    );
    fs::write(state_dir.join(LOG_FILE), &log_text).unwrap();
    let log_before = fs::read(state_dir.join(LOG_FILE)).unwrap();

    let excluded = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-cycle",
        "2",
        "--json",
    ]);
    assert_eq!(
        excluded.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&excluded.stderr)
    );
    let excluded_json: Value = serde_json::from_slice(&excluded.stdout).unwrap();
    // Full-log totals and counts remain unchanged by recent-list exclusions.
    assert_eq!(excluded_json["total_events"], Value::from(5));
    assert_eq!(excluded_json["counts"].as_array().unwrap().len(), 4);
    let events = excluded_json["events"].as_array().unwrap();
    assert_eq!(events.len(), 3, "{excluded_json}");
    assert!(events
        .iter()
        .all(|entry| !entry["summary"].as_str().unwrap().contains("cycle=2")));

    // Exclusion wins over inclusion for the same cycle.
    let both = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--cycle",
        "2",
        "--exclude-cycle",
        "2",
        "--json",
    ]);
    assert_eq!(both.status.code(), Some(0));
    let both_json: Value = serde_json::from_slice(&both.stdout).unwrap();
    assert_eq!(both_json["events"], serde_json::json!([]));

    // Limit applies after exclusions; unrelated exclusions leave all events visible.
    let limited = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-cycle",
        "2",
        "--limit",
        "2",
        "--json",
    ]);
    assert_eq!(limited.status.code(), Some(0));
    let limited_json: Value = serde_json::from_slice(&limited.stdout).unwrap();
    let limited_events = limited_json["events"].as_array().unwrap();
    assert_eq!(limited_events.len(), 2);
    assert!(limited_events
        .iter()
        .all(|entry| !entry["summary"].as_str().unwrap().contains("cycle=2")));

    let unrelated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-cycle",
        "9",
        "--json",
    ]);
    assert_eq!(unrelated.status.code(), Some(0));
    let unrelated_json: Value = serde_json::from_slice(&unrelated.stdout).unwrap();
    assert_eq!(unrelated_json["events"].as_array().unwrap().len(), 5);

    // The gate still inspects the full log even when the excluded cycle is gated.
    let gated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-cycle",
        "2",
        "--fail-on-event",
        "rate_limited",
    ]);
    assert_eq!(gated.status.code(), Some(3));
    let gated_text = String::from_utf8(gated.stdout).unwrap();
    assert!(gated_text.contains("total_events: 5"), "{gated_text}");
    assert!(gated_text.contains("recent (3):"), "{gated_text}");

    let invalid = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-cycle",
        "0",
    ]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty());

    assert_eq!(
        fs::read(state_dir.join(LOG_FILE)).unwrap(),
        log_before,
        "history must not modify the log"
    );
}

#[test]
fn history_excludes_issue_linked_events_from_recent_list() {
    let temp = TempDir::new("history-exclude-issue");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let log_before = fs::read(state_dir.join(LOG_FILE)).unwrap();

    let excluded = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-issue",
        "103",
        "--limit",
        "30",
        "--json",
    ]);
    assert_eq!(
        excluded.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&excluded.stderr)
    );
    let excluded_json: Value = serde_json::from_slice(&excluded.stdout).unwrap();
    // Full-log totals and counts remain unchanged by recent-list exclusions.
    assert_eq!(excluded_json["total_events"], Value::from(14));
    assert_eq!(excluded_json["counts"].as_array().unwrap().len(), 4);
    let events = excluded_json["events"].as_array().unwrap();
    // Both issue_processed and checkpoint_saved events for #103 are omitted.
    assert_eq!(events.len(), 12, "{excluded_json}");
    assert!(events
        .iter()
        .all(|entry| !entry["summary"].as_str().unwrap().contains("#103")));

    // Exclusion wins over inclusion for the same issue.
    let both = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--issue",
        "103",
        "--exclude-issue",
        "103",
        "--json",
    ]);
    assert_eq!(both.status.code(), Some(0));
    let both_json: Value = serde_json::from_slice(&both.stdout).unwrap();
    assert_eq!(both_json["events"], serde_json::json!([]));

    // Limit applies after exclusions; unrelated exclusions leave all events visible.
    let limited = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-issue",
        "103",
        "--limit",
        "3",
        "--json",
    ]);
    assert_eq!(limited.status.code(), Some(0));
    let limited_json: Value = serde_json::from_slice(&limited.stdout).unwrap();
    let limited_events = limited_json["events"].as_array().unwrap();
    assert_eq!(limited_events.len(), 3);
    assert!(limited_events
        .iter()
        .all(|entry| !entry["summary"].as_str().unwrap().contains("#103")));

    let unrelated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-issue",
        "999",
        "--limit",
        "30",
        "--json",
    ]);
    assert_eq!(unrelated.status.code(), Some(0));
    let unrelated_json: Value = serde_json::from_slice(&unrelated.stdout).unwrap();
    assert_eq!(unrelated_json["events"].as_array().unwrap().len(), 14);

    // The gate still inspects the full log even when the issue's events are excluded.
    let gated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-issue",
        "103",
        "--fail-on-event",
        "issue_processed",
        "--limit",
        "30",
    ]);
    assert_eq!(gated.status.code(), Some(3));
    let gated_text = String::from_utf8(gated.stdout).unwrap();
    assert!(gated_text.contains("total_events: 14"), "{gated_text}");
    assert!(gated_text.contains("recent (12):"), "{gated_text}");

    let invalid = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-issue",
        "0",
    ]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty());

    assert_eq!(
        fs::read(state_dir.join(LOG_FILE)).unwrap(),
        log_before,
        "history must not modify the log"
    );
}

#[test]
fn history_excludes_event_types_from_recent_list() {
    let temp = TempDir::new("history-exclude");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let log_before = fs::read(state_dir.join(LOG_FILE)).unwrap();

    let excluded = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-event",
        "checkpoint_saved",
        "--limit",
        "30",
        "--json",
    ]);
    assert_eq!(
        excluded.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&excluded.stderr)
    );
    let excluded_json: Value = serde_json::from_slice(&excluded.stdout).unwrap();
    // Full-log totals and counts remain unchanged by recent-list exclusions.
    assert_eq!(excluded_json["total_events"], Value::from(14));
    assert_eq!(excluded_json["counts"].as_array().unwrap().len(), 4);
    let events = excluded_json["events"].as_array().unwrap();
    assert_eq!(events.len(), 8, "{excluded_json}");
    assert!(events
        .iter()
        .all(|entry| entry["event"] != "checkpoint_saved"));
    assert_eq!(
        events
            .iter()
            .filter(|entry| entry["event"] == "issue_processed")
            .count(),
        6
    );
    assert_eq!(
        events
            .iter()
            .filter(|entry| entry["event"] == "run_completed")
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|entry| entry["event"] == "run_started")
            .count(),
        1
    );

    // Comma-separated and repeated exclusions both work.
    let multiple = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-event",
        "checkpoint_saved,issue_processed",
        "--json",
    ]);
    assert_eq!(multiple.status.code(), Some(0));
    let multiple_json: Value = serde_json::from_slice(&multiple.stdout).unwrap();
    let names: Vec<&str> = multiple_json["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["event"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["run_completed", "run_started"]);

    let repeated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-event",
        "checkpoint_saved",
        "--exclude-event",
        "issue_processed",
        "--json",
    ]);
    assert_eq!(repeated.status.code(), Some(0));
    let repeated_json: Value = serde_json::from_slice(&repeated.stdout).unwrap();
    assert_eq!(repeated_json["events"], multiple_json["events"]);

    // Exclusion wins over inclusion, and --limit applies after exclusions.
    let combined = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--event",
        "issue_processed,checkpoint_saved",
        "--exclude-event",
        "checkpoint_saved",
        "--limit",
        "3",
        "--json",
    ]);
    assert_eq!(combined.status.code(), Some(0));
    let combined_json: Value = serde_json::from_slice(&combined.stdout).unwrap();
    let combined_events = combined_json["events"].as_array().unwrap();
    assert_eq!(combined_events.len(), 3);
    assert!(combined_events
        .iter()
        .all(|entry| entry["event"] == "issue_processed"));

    let limited = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-event",
        "checkpoint_saved",
        "--limit",
        "3",
        "--json",
    ]);
    assert_eq!(limited.status.code(), Some(0));
    let limited_json: Value = serde_json::from_slice(&limited.stdout).unwrap();
    let limited_events = limited_json["events"].as_array().unwrap();
    assert_eq!(limited_events.len(), 3);
    assert!(limited_events
        .iter()
        .all(|entry| entry["event"] != "checkpoint_saved"));

    let none_excluded = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-event",
        "rate_limited",
        "--limit",
        "30",
        "--json",
    ]);
    assert_eq!(none_excluded.status.code(), Some(0));
    let none_json: Value = serde_json::from_slice(&none_excluded.stdout).unwrap();
    assert_eq!(none_json["events"].as_array().unwrap().len(), 14);

    // The gate still inspects the full log even when the excluded type is gated.
    let gated = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-event",
        "run_completed",
        "--fail-on-event",
        "run_completed",
    ]);
    assert_eq!(gated.status.code(), Some(3));
    let gated_text = String::from_utf8(gated.stdout).unwrap();
    assert!(gated_text.contains("total_events: 14"), "{gated_text}");
    let recent_section = gated_text.split("recent (13):").nth(1).unwrap();
    assert!(!recent_section.contains("run_completed"), "{gated_text}");

    let invalid = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--exclude-event",
        "not_an_event",
    ]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty());

    assert_eq!(
        fs::read(state_dir.join(LOG_FILE)).unwrap(),
        log_before,
        "history must not modify the log"
    );
}

#[test]
fn history_fail_on_event_gate_checks_full_log_with_exit_three() {
    let temp = TempDir::new("history-gate");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let clean = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fail-on-event",
        "rate_limited",
    ]);
    assert_eq!(
        clean.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&clean.stderr)
    );
    let clean_text = String::from_utf8(clean.stdout).unwrap();
    assert!(clean_text.contains("total_events: 14"), "{clean_text}");

    let log_path = state_dir.join(LOG_FILE);
    let original_log = fs::read_to_string(&log_path).unwrap();
    let extended_log = format!(
        "{}{}\n",
        original_log,
        serde_json::json!({
            "event": "rate_limited",
            "timestamp": 1700000000u64,
            "cycle": 1,
            "status": 403,
            "requested_wait_ms": 5000,
            "wait_ms": 1000,
            "capped": true,
            "message": "slow down"
        })
    );
    fs::write(&log_path, &extended_log).unwrap();

    let tripped = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fail-on-event",
        "rate_limited",
    ]);
    assert_eq!(tripped.status.code(), Some(3));
    let tripped_text = String::from_utf8(tripped.stdout).unwrap();
    assert!(tripped_text.contains("total_events: 15"), "{tripped_text}");
    assert!(
        tripped_text.contains("count rate_limited: 1"),
        "{tripped_text}"
    );
    assert!(
        tripped_text.contains("rate_limited cycle=1 status=403"),
        "{tripped_text}"
    );

    // Gate checks the full log even when the recent list is filtered and limited.
    let filtered = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--event",
        "run_started",
        "--limit",
        "1",
        "--fail-on-event",
        "rate_limited",
        "--json",
    ]);
    assert_eq!(filtered.status.code(), Some(3));
    let filtered_json: Value = serde_json::from_slice(&filtered.stdout).unwrap();
    assert_eq!(filtered_json["total_events"], Value::from(15));
    let filtered_events = filtered_json["events"].as_array().unwrap();
    assert_eq!(filtered_events.len(), 1);
    assert_eq!(filtered_events[0]["event"], Value::from("run_started"));
    let rate_count = filtered_json["counts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["event"] == "rate_limited")
        .unwrap();
    assert_eq!(rate_count["count"], Value::from(1));

    let comma = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fail-on-event",
        "run_completed,rate_limited",
    ]);
    assert_eq!(comma.status.code(), Some(3));

    let run_completed = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fail-on-event",
        "run_completed",
    ]);
    assert_eq!(run_completed.status.code(), Some(3));

    let invalid = run_cli(&[
        "history",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fail-on-event",
        "not_an_event",
    ]);
    assert_eq!(invalid.status.code(), Some(2));

    // Gate runs never mutate state or the log.
    assert_eq!(fs::read_to_string(&log_path).unwrap(), extended_log);
}

#[test]
fn history_rejects_missing_log_malformed_lines_and_bad_limit() {
    let temp = TempDir::new("history-errors");
    let missing = run_cli(&[
        "history",
        "--state-dir",
        temp.path.join("absent").to_str().unwrap(),
    ]);
    assert_eq!(missing.status.code(), Some(1));
    let missing_stderr = String::from_utf8(missing.stderr).unwrap();
    assert!(
        missing_stderr.contains("no log found at"),
        "{missing_stderr}"
    );

    let bad_dir = temp.path.join("bad");
    fs::create_dir_all(&bad_dir).unwrap();
    fs::write(
        bad_dir.join(LOG_FILE),
        "{\"event\":\"run_started\",\"timestamp\":1,\"source\":\"x\"}\nnot-json\n",
    )
    .unwrap();
    let malformed = run_cli(&["history", "--state-dir", bad_dir.to_str().unwrap()]);
    assert_eq!(malformed.status.code(), Some(1));
    let malformed_stderr = String::from_utf8(malformed.stderr).unwrap();
    assert!(
        malformed_stderr.contains("failed to parse log event at ")
            && malformed_stderr.contains(":2:"),
        "{malformed_stderr}"
    );

    let zero_limit = run_cli(&[
        "history",
        "--state-dir",
        bad_dir.to_str().unwrap(),
        "--limit",
        "0",
    ]);
    assert_eq!(zero_limit.status.code(), Some(2));
}

#[test]
fn verify_state_checks_hashes_payloads_basis_chain_and_errors() {
    let temp = TempDir::new("verify-state");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();
    let log_before = fs::read(state_dir.join(LOG_FILE)).unwrap();

    let valid = run_cli(&["verify-state", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(valid.status.code(), Some(0));
    let text = String::from_utf8(valid.stdout).unwrap();
    for needle in [
        "source: fixture ",
        "schema_version: 1",
        "valid: true",
        "checked: 6",
        "without_payload: 0",
        "errors: 0",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
    }
    assert_eq!(fs::read(state_dir.join(STATE_FILE)).unwrap(), state_before);
    assert_eq!(fs::read(state_dir.join(LOG_FILE)).unwrap(), log_before);

    let valid_json = run_cli(&[
        "verify-state",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(valid_json.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&valid_json.stdout).unwrap();
    assert_eq!(parsed["valid"], Value::from(true));
    assert_eq!(parsed["checked"], Value::from(6));
    assert_eq!(parsed["without_payload"], Value::from(0));
    assert_eq!(parsed["error_count"], Value::from(0));
    assert_eq!(parsed["errors"], serde_json::json!([]));

    // Legacy record without stored payload is counted but not treated as corruption.
    let legacy_dir = temp.path.join("legacy");
    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.get_mut(&106).unwrap().issue = None;
    StateStore::new(&legacy_dir)
        .save_snapshot(&snapshot)
        .unwrap();
    let legacy = run_cli(&[
        "verify-state",
        "--state-dir",
        legacy_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(legacy.status.code(), Some(0));
    let legacy_json: Value = serde_json::from_slice(&legacy.stdout).unwrap();
    assert_eq!(legacy_json["valid"], Value::from(true));
    assert_eq!(legacy_json["without_payload"], Value::from(1));
    assert_eq!(legacy_json["error_count"], Value::from(0));

    // Strict mode reports legacy payload-less records as integrity errors.
    let legacy_strict = run_cli(&[
        "verify-state",
        "--state-dir",
        legacy_dir.to_str().unwrap(),
        "--strict",
        "--json",
    ]);
    assert_eq!(legacy_strict.status.code(), Some(1));
    let strict_json: Value = serde_json::from_slice(&legacy_strict.stdout).unwrap();
    assert_eq!(strict_json["valid"], Value::from(false));
    assert_eq!(strict_json["without_payload"], Value::from(1));
    assert_eq!(strict_json["error_count"], Value::from(1));
    assert_eq!(strict_json["errors"][0]["number"], Value::from(106));
    assert_eq!(
        strict_json["errors"][0]["code"],
        Value::from("missing_payload")
    );
    let strict_text = run_cli(&[
        "verify-state",
        "--state-dir",
        legacy_dir.to_str().unwrap(),
        "--strict",
    ]);
    assert_eq!(strict_text.status.code(), Some(1));
    let strict_text = String::from_utf8(strict_text.stdout).unwrap();
    assert!(strict_text.contains("valid: false"), "{strict_text}");
    assert!(
        strict_text.contains("#106 missing_payload: stored issue payload is missing"),
        "{strict_text}"
    );

    // Strict mode still succeeds for state with complete payloads.
    let strict_ok = run_cli(&[
        "verify-state",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--strict",
    ]);
    assert_eq!(strict_ok.status.code(), Some(0));
    let strict_ok_text = String::from_utf8(strict_ok.stdout).unwrap();
    assert!(strict_ok_text.contains("valid: true"), "{strict_ok_text}");
    assert!(
        strict_ok_text.contains("without_payload: 0"),
        "{strict_ok_text}"
    );

    // Tampered title breaks the stored content hash at that issue.
    let content_dir = temp.path.join("content");
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot
        .issues
        .get_mut(&101)
        .unwrap()
        .issue
        .as_mut()
        .unwrap()
        .title = "Tampered".to_string();
    StateStore::new(&content_dir)
        .save_snapshot(&snapshot)
        .unwrap();
    let content = run_cli(&[
        "verify-state",
        "--state-dir",
        content_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(content.status.code(), Some(1));
    let content_json: Value = serde_json::from_slice(&content.stdout).unwrap();
    assert_eq!(content_json["valid"], Value::from(false));
    assert_eq!(content_json["error_count"], Value::from(1));
    assert_eq!(content_json["errors"][0]["number"], Value::from(101));
    assert_eq!(
        content_json["errors"][0]["code"],
        Value::from("content_hash_mismatch")
    );

    // Tampered basis hash is reported separately.
    let basis_dir = temp.path.join("basis");
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.get_mut(&102).unwrap().basis_hash = "0".repeat(64);
    StateStore::new(&basis_dir)
        .save_snapshot(&snapshot)
        .unwrap();
    let basis = run_cli(&["verify-state", "--state-dir", basis_dir.to_str().unwrap()]);
    assert_eq!(basis.status.code(), Some(1));
    let basis_text = String::from_utf8(basis.stdout).unwrap();
    assert!(basis_text.contains("valid: false"), "{basis_text}");
    assert!(
        basis_text.contains("#102 basis_hash_mismatch"),
        "{basis_text}"
    );
    assert!(basis_text.contains("errors: 1"), "{basis_text}");

    let missing = run_cli(&[
        "verify-state",
        "--state-dir",
        temp.path.join("absent").to_str().unwrap(),
    ]);
    assert_eq!(missing.status.code(), Some(1));
    let missing_stderr = String::from_utf8(missing.stderr).unwrap();
    assert!(
        missing_stderr.contains("no state found at"),
        "{missing_stderr}"
    );

    let bad_dir = temp.path.join("bad-schema");
    let mut bad = StateSnapshot::new("fixture:test.json");
    bad.schema_version = 7;
    StateStore::new(&bad_dir).save_snapshot(&bad).unwrap();
    let bad_out = run_cli(&["verify-state", "--state-dir", bad_dir.to_str().unwrap()]);
    assert_eq!(bad_out.status.code(), Some(1));
    let bad_stderr = String::from_utf8(bad_out.stderr).unwrap();
    assert!(bad_stderr.contains("schema_version"), "{bad_stderr}");
}

#[test]
fn config_show_prints_effective_toml_and_json_and_rejects_invalid() {
    let temp = TempDir::new("config-show");
    let config_path = temp.path.join("custom.toml");
    fs::write(
        &config_path,
        "[classifier]\nmin_confidence = 0.72\n\n[report]\nformats = [\"json\", \"csv\"]\n\n[performance]\njobs = 2\n",
    )
    .unwrap();

    let toml_out = run_cli(&["config", "--config", config_path.to_str().unwrap()]);
    assert_eq!(
        toml_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&toml_out.stderr)
    );
    let toml_text = String::from_utf8(toml_out.stdout).unwrap();
    assert!(toml_text.contains("min_confidence = 0.72"), "{toml_text}");
    assert!(toml_text.contains("jobs = 2"), "{toml_text}");
    assert!(toml_text.contains("json"), "{toml_text}");
    assert!(toml_text.contains("csv"), "{toml_text}");
    let reparsed: Value = toml::from_str(&toml_text).unwrap();
    assert_eq!(reparsed["performance"]["jobs"], Value::from(2));
    assert_eq!(
        reparsed["report"]["formats"],
        serde_json::json!(["json", "csv"])
    );

    let json_out = run_cli(&[
        "config",
        "--config",
        config_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(json_out.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(parsed["classifier"]["min_confidence"], Value::from(0.72));
    assert_eq!(parsed["classifier"]["mode"], Value::from("rules"));
    assert_eq!(parsed["performance"]["jobs"], Value::from(2));
    assert_eq!(
        parsed["report"]["formats"],
        serde_json::json!(["json", "csv"])
    );
    assert_eq!(parsed["duplicates"]["threshold"], Value::from(0.35));

    let missing = run_cli(&[
        "config",
        "--config",
        temp.path.join("absent.toml").to_str().unwrap(),
    ]);
    assert_eq!(missing.status.code(), Some(1));
    let missing_stderr = String::from_utf8(missing.stderr).unwrap();
    assert!(missing_stderr.contains("absent.toml"), "{missing_stderr}");

    let bad_path = temp.path.join("bad.toml");
    fs::write(&bad_path, "[classifier]\nmin_confidence = 2.0\n").unwrap();
    let bad = run_cli(&["config", "--config", bad_path.to_str().unwrap()]);
    assert_eq!(bad.status.code(), Some(1));
    let bad_stderr = String::from_utf8(bad.stderr).unwrap();
    assert!(bad_stderr.contains("min_confidence"), "{bad_stderr}");
}

#[test]
fn stats_gates_exit_three_for_review_or_empty_state() {
    let temp = TempDir::new("stats-gate");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let text = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fail-if-needs-review",
    ]);
    assert_eq!(text.status.code(), Some(3));
    assert!(text.stderr.is_empty());
    let stdout = String::from_utf8(text.stdout).unwrap();
    assert!(
        stdout.contains("decisions: suggested=4 needs_review=1 skipped=1"),
        "{stdout}"
    );

    let json = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
        "--fail-if-needs-review",
    ]);
    assert_eq!(json.status.code(), Some(3));
    let parsed: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(parsed["needs_review"], Value::from(1));

    // A non-empty snapshot passes --fail-if-empty even when review is needed.
    let non_empty = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fail-if-empty",
    ]);
    assert_eq!(non_empty.status.code(), Some(0));
    assert!(non_empty.stderr.is_empty());

    let clean_dir = temp.path.join("clean");
    let clean = StateSnapshot::new("fixture:clean.json");
    StateStore::new(&clean_dir).save_snapshot(&clean).unwrap();
    let clean_out = run_cli(&[
        "stats",
        "--state-dir",
        clean_dir.to_str().unwrap(),
        "--fail-if-needs-review",
    ]);
    assert_eq!(clean_out.status.code(), Some(0));
    let clean_stdout = String::from_utf8(clean_out.stdout).unwrap();
    assert!(
        clean_stdout.contains("decisions: suggested=0 needs_review=0 skipped=0"),
        "{clean_stdout}"
    );

    // Empty snapshot trips --fail-if-empty in both text and JSON modes, printing output first.
    let empty_text = run_cli(&[
        "stats",
        "--state-dir",
        clean_dir.to_str().unwrap(),
        "--fail-if-empty",
    ]);
    assert_eq!(empty_text.status.code(), Some(3));
    assert!(empty_text.stderr.is_empty());
    let empty_stdout = String::from_utf8(empty_text.stdout).unwrap();
    assert!(empty_stdout.contains("issues: 0"), "{empty_stdout}");
    assert!(
        empty_stdout.contains("decisions: suggested=0 needs_review=0 skipped=0"),
        "{empty_stdout}"
    );

    let empty_json = run_cli(&[
        "stats",
        "--state-dir",
        clean_dir.to_str().unwrap(),
        "--json",
        "--fail-if-empty",
    ]);
    assert_eq!(empty_json.status.code(), Some(3));
    let empty_parsed: Value = serde_json::from_slice(&empty_json.stdout).unwrap();
    assert_eq!(empty_parsed["total_issues"], Value::from(0));

    // --fail-if-needs-review still passes on an empty snapshot; combining gates trips on empty.
    let combined_empty = run_cli(&[
        "stats",
        "--state-dir",
        clean_dir.to_str().unwrap(),
        "--fail-if-needs-review",
        "--fail-if-empty",
    ]);
    assert_eq!(combined_empty.status.code(), Some(3));

    let missing = run_cli(&[
        "stats",
        "--state-dir",
        temp.path.join("absent").to_str().unwrap(),
        "--fail-if-needs-review",
    ]);
    assert_eq!(missing.status.code(), Some(1));
}

#[test]
fn stats_gate_fails_when_skipped_issues_present() {
    let temp = TempDir::new("stats-skipped-gate");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    // Fixture #106 is skipped, so the gate fails with output printed first.
    let text = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fail-if-skipped",
    ]);
    assert_eq!(text.status.code(), Some(3));
    assert!(text.stderr.is_empty());
    let stdout = String::from_utf8(text.stdout).unwrap();
    assert!(
        stdout.contains("decisions: suggested=4 needs_review=1 skipped=1"),
        "{stdout}"
    );

    let json = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
        "--fail-if-skipped",
    ]);
    assert_eq!(json.status.code(), Some(3));
    let parsed: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(parsed["skipped"], Value::from(1));

    // Default behavior is unchanged without the gate flag.
    let default = run_cli(&["stats", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(default.status.code(), Some(0));

    // Removing the skipped record lets the gate pass, including with other gates.
    let clean_dir = temp.path.join("no-skipped");
    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.remove(&106);
    StateStore::new(&clean_dir)
        .save_snapshot(&snapshot)
        .unwrap();
    let clean = run_cli(&[
        "stats",
        "--state-dir",
        clean_dir.to_str().unwrap(),
        "--fail-if-skipped",
        "--fail-if-needs-review",
        "--json",
    ]);
    assert_eq!(
        clean.status.code(),
        Some(3),
        "stderr: {}",
        String::from_utf8_lossy(&clean.stderr)
    );
    let clean_parsed: Value = serde_json::from_slice(&clean.stdout).unwrap();
    assert_eq!(clean_parsed["skipped"], Value::from(0));
    assert_eq!(clean_parsed["needs_review"], Value::from(1));

    let only_skipped_gate = run_cli(&[
        "stats",
        "--state-dir",
        clean_dir.to_str().unwrap(),
        "--fail-if-skipped",
        "--json",
    ]);
    assert_eq!(only_skipped_gate.status.code(), Some(0));
    let only_skipped_parsed: Value = serde_json::from_slice(&only_skipped_gate.stdout).unwrap();
    assert_eq!(only_skipped_parsed["skipped"], Value::from(0));

    // An empty snapshot has no skipped issues, so this gate alone passes.
    let empty_dir = temp.path.join("empty");
    StateStore::new(&empty_dir)
        .save_snapshot(&StateSnapshot::new("fixture:empty.json"))
        .unwrap();
    let empty = run_cli(&[
        "stats",
        "--state-dir",
        empty_dir.to_str().unwrap(),
        "--fail-if-skipped",
    ]);
    assert_eq!(empty.status.code(), Some(0));
    let empty_stdout = String::from_utf8(empty.stdout).unwrap();
    assert!(
        empty_stdout.contains("decisions: suggested=0 needs_review=0 skipped=0"),
        "{empty_stdout}"
    );

    let missing = run_cli(&[
        "stats",
        "--state-dir",
        temp.path.join("absent").to_str().unwrap(),
        "--fail-if-skipped",
    ]);
    assert_eq!(missing.status.code(), Some(1));

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "stats must not modify state"
    );
}

#[test]
fn stats_gate_fails_when_review_reasons_present() {
    let temp = TempDir::new("stats-reasons-gate");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    // Fixture #105 and #106 carry review reasons, so the gate fails with output printed first.
    let text = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fail-if-review-reasons",
    ]);
    assert_eq!(text.status.code(), Some(3));
    assert!(text.stderr.is_empty());
    let stdout = String::from_utf8(text.stdout).unwrap();
    assert!(stdout.contains("reviews: with_reasons=2"), "{stdout}");

    let json = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
        "--fail-if-review-reasons",
    ]);
    assert_eq!(json.status.code(), Some(3));
    let parsed: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(parsed["with_review_reasons"], Value::from(2));

    // Default behavior is unchanged without the gate flag.
    let default = run_cli(&["stats", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(default.status.code(), Some(0));

    // Clearing all stored reasons lets the gate pass, including with other gates.
    let clean_dir = temp.path.join("no-reasons");
    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.remove(&102);
    for record in snapshot.issues.values_mut() {
        record.verified.reasons.clear();
    }
    StateStore::new(&clean_dir)
        .save_snapshot(&snapshot)
        .unwrap();
    let clean = run_cli(&[
        "stats",
        "--state-dir",
        clean_dir.to_str().unwrap(),
        "--fail-if-review-reasons",
        "--fail-if-duplicates",
        "--json",
    ]);
    assert_eq!(
        clean.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&clean.stderr)
    );
    let clean_parsed: Value = serde_json::from_slice(&clean.stdout).unwrap();
    assert_eq!(clean_parsed["with_review_reasons"], Value::from(0));
    assert_eq!(clean_parsed["with_duplicate_suggestions"], Value::from(0));

    // An empty snapshot has no review reasons, so this gate alone passes.
    let empty_dir = temp.path.join("empty");
    StateStore::new(&empty_dir)
        .save_snapshot(&StateSnapshot::new("fixture:empty.json"))
        .unwrap();
    let empty = run_cli(&[
        "stats",
        "--state-dir",
        empty_dir.to_str().unwrap(),
        "--fail-if-review-reasons",
    ]);
    assert_eq!(empty.status.code(), Some(0));
    let empty_stdout = String::from_utf8(empty.stdout).unwrap();
    assert!(
        empty_stdout.contains("reviews: with_reasons=0"),
        "{empty_stdout}"
    );

    let missing = run_cli(&[
        "stats",
        "--state-dir",
        temp.path.join("absent").to_str().unwrap(),
        "--fail-if-review-reasons",
    ]);
    assert_eq!(missing.status.code(), Some(1));

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "stats must not modify state"
    );
}

#[test]
fn stats_gate_fails_when_duplicate_suggestions_present() {
    let temp = TempDir::new("stats-duplicates-gate");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    // Fixture #102 carries the only verified duplicate suggestion, so the gate fails.
    let text = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fail-if-duplicates",
    ]);
    assert_eq!(text.status.code(), Some(3));
    assert!(text.stderr.is_empty());
    let stdout = String::from_utf8(text.stdout).unwrap();
    assert!(stdout.contains("duplicates: with_duplicates=1"), "{stdout}");

    let json = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
        "--fail-if-duplicates",
    ]);
    assert_eq!(json.status.code(), Some(3));
    let parsed: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(parsed["with_duplicate_suggestions"], Value::from(1));

    // Default behavior is unchanged without the gate flag.
    let default = run_cli(&["stats", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(default.status.code(), Some(0));

    // Removing the duplicated issue leaves zero duplicate suggestions and passes this gate.
    let clean_dir = temp.path.join("no-duplicates");
    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.remove(&102);
    StateStore::new(&clean_dir)
        .save_snapshot(&snapshot)
        .unwrap();
    let clean = run_cli(&[
        "stats",
        "--state-dir",
        clean_dir.to_str().unwrap(),
        "--fail-if-duplicates",
    ]);
    assert_eq!(
        clean.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&clean.stderr)
    );
    let clean_stdout = String::from_utf8(clean.stdout).unwrap();
    assert!(
        clean_stdout.contains("duplicates: with_duplicates=0"),
        "{clean_stdout}"
    );
    assert!(clean_stdout.contains("issues: 5"), "{clean_stdout}");

    // Clearing the remaining review/evidence gaps lets all gates pass together.
    let all_clean_dir = temp.path.join("all-clean");
    snapshot.issues.remove(&105);
    StateStore::new(&all_clean_dir)
        .save_snapshot(&snapshot)
        .unwrap();
    let all_clean = run_cli(&[
        "stats",
        "--state-dir",
        all_clean_dir.to_str().unwrap(),
        "--fail-if-duplicates",
        "--fail-if-needs-review",
        "--fail-if-missing-evidence",
        "--json",
    ]);
    assert_eq!(
        all_clean.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&all_clean.stderr)
    );
    let all_clean_parsed: Value = serde_json::from_slice(&all_clean.stdout).unwrap();
    assert_eq!(
        all_clean_parsed["with_duplicate_suggestions"],
        Value::from(0)
    );
    assert_eq!(all_clean_parsed["without_evidence"], Value::from(0));
    assert_eq!(all_clean_parsed["needs_review"], Value::from(0));

    // An empty snapshot has no duplicate suggestions, so this gate alone passes.
    let empty_dir = temp.path.join("empty");
    StateStore::new(&empty_dir)
        .save_snapshot(&StateSnapshot::new("fixture:empty.json"))
        .unwrap();
    let empty = run_cli(&[
        "stats",
        "--state-dir",
        empty_dir.to_str().unwrap(),
        "--fail-if-duplicates",
    ]);
    assert_eq!(empty.status.code(), Some(0));
    let empty_stdout = String::from_utf8(empty.stdout).unwrap();
    assert!(
        empty_stdout.contains("duplicates: with_duplicates=0"),
        "{empty_stdout}"
    );

    let missing = run_cli(&[
        "stats",
        "--state-dir",
        temp.path.join("absent").to_str().unwrap(),
        "--fail-if-duplicates",
    ]);
    assert_eq!(missing.status.code(), Some(1));

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "stats must not modify state"
    );
}

#[test]
fn stats_gate_fails_only_when_issues_lack_evidence() {
    let temp = TempDir::new("stats-evidence-gate");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);
    let state_before = fs::read(state_dir.join(STATE_FILE)).unwrap();

    // Fixture #105 has no classification evidence, so the gate fails with output printed first.
    let text = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--fail-if-missing-evidence",
    ]);
    assert_eq!(text.status.code(), Some(3));
    assert!(text.stderr.is_empty());
    let stdout = String::from_utf8(text.stdout).unwrap();
    assert!(
        stdout.contains("evidence: with_evidence=5 without_evidence=1"),
        "{stdout}"
    );

    let json = run_cli(&[
        "stats",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
        "--fail-if-missing-evidence",
    ]);
    assert_eq!(json.status.code(), Some(3));
    let parsed: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(parsed["without_evidence"], Value::from(1));
    assert_eq!(parsed["with_evidence"], Value::from(5));

    // Default behavior is unchanged without the gate flag.
    let default = run_cli(&["stats", "--state-dir", state_dir.to_str().unwrap()]);
    assert_eq!(default.status.code(), Some(0));

    // Removing the only evidence-less issue makes the gate pass, including with other gates.
    let clean_dir = temp.path.join("all-evidence");
    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.remove(&105);
    StateStore::new(&clean_dir)
        .save_snapshot(&snapshot)
        .unwrap();
    let clean = run_cli(&[
        "stats",
        "--state-dir",
        clean_dir.to_str().unwrap(),
        "--fail-if-missing-evidence",
        "--fail-if-needs-review",
        "--json",
    ]);
    assert_eq!(clean.status.code(), Some(0));
    assert!(clean.stderr.is_empty());
    let clean_parsed: Value = serde_json::from_slice(&clean.stdout).unwrap();
    assert_eq!(clean_parsed["without_evidence"], Value::from(0));
    assert_eq!(clean_parsed["with_evidence"], Value::from(5));
    assert_eq!(clean_parsed["needs_review"], Value::from(0));

    // An empty snapshot has no issue missing evidence, so this gate alone passes.
    let empty_dir = temp.path.join("empty");
    StateStore::new(&empty_dir)
        .save_snapshot(&StateSnapshot::new("fixture:empty.json"))
        .unwrap();
    let empty = run_cli(&[
        "stats",
        "--state-dir",
        empty_dir.to_str().unwrap(),
        "--fail-if-missing-evidence",
    ]);
    assert_eq!(empty.status.code(), Some(0));
    let empty_stdout = String::from_utf8(empty.stdout).unwrap();
    assert!(
        empty_stdout.contains("evidence: with_evidence=0 without_evidence=0"),
        "{empty_stdout}"
    );
    let empty_combined = run_cli(&[
        "stats",
        "--state-dir",
        empty_dir.to_str().unwrap(),
        "--fail-if-missing-evidence",
        "--fail-if-empty",
    ]);
    assert_eq!(empty_combined.status.code(), Some(3));

    let missing = run_cli(&[
        "stats",
        "--state-dir",
        temp.path.join("absent").to_str().unwrap(),
        "--fail-if-missing-evidence",
    ]);
    assert_eq!(missing.status.code(), Some(1));

    assert_eq!(
        fs::read(state_dir.join(STATE_FILE)).unwrap(),
        state_before,
        "stats must not modify state"
    );
}

#[test]
fn list_csv_export_escapes_cells_and_respects_filters() {
    let temp = TempDir::new("list-csv");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    run_fixture_triage(&state_dir, &out_dir);

    let store = StateStore::new(&state_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot
        .issues
        .get_mut(&101)
        .unwrap()
        .issue
        .as_mut()
        .unwrap()
        .title = "=2+2".to_string();
    snapshot.issues.get_mut(&106).unwrap().issue = None;
    store.save_snapshot(&snapshot).unwrap();

    let bug_csv = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--category",
        "bug",
        "--csv",
    ]);
    assert_eq!(bug_csv.status.code(), Some(0));
    let csv = String::from_utf8(bug_csv.stdout).unwrap();
    assert!(
        csv.starts_with("number,decision,category,confidence,duplicate_count,title\n"),
        "{csv}"
    );
    assert!(!csv.contains('\r'), "{csv}");
    assert!(csv.lines().count() == 3, "{csv}");
    assert!(
        csv.contains("101,suggested,bug,0.83,0,'=2+2"),
        "formula-leading title must be neutralized:\n{csv}"
    );
    assert!(csv.contains("102,suggested,bug,0.83,1,"), "{csv}");

    let skipped_csv = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--decision",
        "skipped",
        "--csv",
    ]);
    assert_eq!(skipped_csv.status.code(), Some(0));
    let skipped = String::from_utf8(skipped_csv.stdout).unwrap();
    let row = skipped.lines().nth(1).unwrap();
    assert_eq!(row, "106,skipped,performance,0.78,0,", "{skipped}");

    let conflict = run_cli(&[
        "list",
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--json",
        "--csv",
    ]);
    assert_eq!(conflict.status.code(), Some(2));
}

#[test]
fn diff_change_filter_limits_changes_and_gate() {
    let temp = TempDir::new("diff-change-filter");
    let from_dir = temp.path.join("from");
    let from_out = temp.path.join("from-out");
    run_fixture_triage(&from_dir, &from_out);
    let to_dir = temp.path.join("to");
    let to_out = temp.path.join("to-out");
    run_fixture_triage(&to_dir, &to_out);

    let store = StateStore::new(&to_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.remove(&104);
    let mut added = snapshot.issues[&103].clone();
    added.number = 107;
    if let Some(issue) = added.issue.as_mut() {
        issue.number = 107;
        issue.title = "New feature request".to_string();
        issue.html_url = "https://github.com/example/night-shift/issues/107".to_string();
    }
    snapshot.issues.insert(107, added);
    store.save_snapshot(&snapshot).unwrap();

    let added_only = run_cli(&[
        "diff",
        "--from",
        from_dir.to_str().unwrap(),
        "--to",
        to_dir.to_str().unwrap(),
        "--change",
        "added",
    ]);
    assert_eq!(added_only.status.code(), Some(0));
    let text = String::from_utf8(added_only.stdout).unwrap();
    assert!(
        text.contains("summary: added=1 removed=1 changed=0 unchanged=5"),
        "{text}"
    );
    assert!(text.contains("+ #107 added"), "{text}");
    assert!(!text.contains("- #104 removed"), "{text}");

    let added_json = run_cli(&[
        "diff",
        "--from",
        from_dir.to_str().unwrap(),
        "--to",
        to_dir.to_str().unwrap(),
        "--change",
        "added",
        "--json",
    ]);
    assert_eq!(added_json.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&added_json.stdout).unwrap();
    assert_eq!(parsed["added"], Value::from(1));
    assert_eq!(parsed["removed"], Value::from(1));
    let changes = parsed["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["number"], Value::from(107));
    assert_eq!(changes[0]["change"], Value::from("added"));

    let removed_gate = run_cli(&[
        "diff",
        "--from",
        from_dir.to_str().unwrap(),
        "--to",
        to_dir.to_str().unwrap(),
        "--change",
        "removed",
        "--fail-on-change",
    ]);
    assert_eq!(removed_gate.status.code(), Some(3));

    let changed_gate = run_cli(&[
        "diff",
        "--from",
        from_dir.to_str().unwrap(),
        "--to",
        to_dir.to_str().unwrap(),
        "--change",
        "changed",
        "--fail-on-change",
    ]);
    assert_eq!(changed_gate.status.code(), Some(0));
    let changed_text = String::from_utf8(changed_gate.stdout).unwrap();
    assert!(
        changed_text.contains("summary: added=1 removed=1 changed=0 unchanged=5"),
        "{changed_text}"
    );
    assert!(!changed_text.contains("+ #107 added"), "{changed_text}");

    let invalid = run_cli(&[
        "diff",
        "--from",
        from_dir.to_str().unwrap(),
        "--to",
        to_dir.to_str().unwrap(),
        "--change",
        "bogus",
    ]);
    assert_eq!(invalid.status.code(), Some(2));
}

#[test]
fn diff_gate_exits_three_when_snapshots_differ() {
    let temp = TempDir::new("diff-gate");
    let from_dir = temp.path.join("from");
    let from_out = temp.path.join("from-out");
    run_fixture_triage(&from_dir, &from_out);
    let to_dir = temp.path.join("to");
    let to_out = temp.path.join("to-out");
    run_fixture_triage(&to_dir, &to_out);

    let identical = run_cli(&[
        "diff",
        "--from",
        from_dir.to_str().unwrap(),
        "--to",
        from_dir.to_str().unwrap(),
        "--fail-on-change",
    ]);
    assert_eq!(identical.status.code(), Some(0));
    assert!(String::from_utf8(identical.stdout)
        .unwrap()
        .contains("summary: added=0 removed=0 changed=0 unchanged=6"));

    let store = StateStore::new(&to_dir);
    let mut snapshot = store.load_raw_if_exists().unwrap().unwrap();
    snapshot.issues.remove(&106);
    store.save_snapshot(&snapshot).unwrap();

    let changed = run_cli(&[
        "diff",
        "--from",
        from_dir.to_str().unwrap(),
        "--to",
        to_dir.to_str().unwrap(),
        "--fail-on-change",
    ]);
    assert_eq!(changed.status.code(), Some(3));
    assert!(changed.stderr.is_empty());
    let stdout = String::from_utf8(changed.stdout).unwrap();
    assert!(
        stdout.contains("summary: added=0 removed=1 changed=0 unchanged=5"),
        "{stdout}"
    );
    assert!(stdout.contains("- #106 removed"), "{stdout}");

    let changed_json = run_cli(&[
        "diff",
        "--from",
        from_dir.to_str().unwrap(),
        "--to",
        to_dir.to_str().unwrap(),
        "--fail-on-change",
        "--json",
    ]);
    assert_eq!(changed_json.status.code(), Some(3));
    let parsed: Value = serde_json::from_slice(&changed_json.stdout).unwrap();
    assert_eq!(parsed["removed"], Value::from(1));
    assert_eq!(parsed["to_issues"], Value::from(5));
}
