use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use night_shift::classify::RuleClassifier;
use night_shift::config::Config;
use night_shift::intake::fixture::FixtureSource;
use night_shift::intake::{FetchRequest, IssueSource};
use night_shift::model::Category;
use night_shift::pipeline::{
    run_pipeline_with_policy, PipelineConfig, PipelineOutcome, PipelinePolicy,
};
use night_shift::report::{
    MorningReport, CSV_REPORT_FILE, HTML_REPORT_FILE, JSON_REPORT_FILE, MARKDOWN_REPORT_FILE,
};
use night_shift::verify::Status;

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
            "night-shift-config-it-{label}-{}-{nanos}-{seq}",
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

#[test]
fn cli_config_custom_keyword_reclassifies_issue_105_as_bug() {
    let temp = TempDir::new("custom-keyword");
    let config_path = temp.path.join("custom.toml");
    fs::write(
        &config_path,
        r#"
[classifier.extra_keywords]
bug = ["again"]
"#,
    )
    .expect("write config");

    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let fixture = fixture_path();

    let output = run_cli(&[
        "triage",
        "--config",
        config_path.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--dry-run",
    ]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("suggested=5 needs_review=0 skipped=1 duplicate_suggestions=1"),
        "stdout: {stdout}"
    );

    let report_json = fs::read_to_string(out_dir.join(JSON_REPORT_FILE)).unwrap();
    let report: MorningReport = serde_json::from_str(&report_json).unwrap();
    let issue_105 = report
        .suggestions
        .iter()
        .find(|item| item.issue.number == 105)
        .expect("issue #105 promoted to suggestions");
    assert_eq!(issue_105.status, Status::Suggested);
    assert_eq!(issue_105.classification.category, Category::Bug);
    assert!(issue_105
        .classification
        .evidence
        .iter()
        .any(|e| e.quote == "again"));
}

#[test]
fn cli_config_invalid_file_exits_one_with_path_in_error() {
    let temp = TempDir::new("invalid-cfg");
    let bad_path = temp.path.join("bad.toml");
    fs::write(
        &bad_path,
        r#"
[classifier]
min_confidence = 1.5
"#,
    )
    .expect("write invalid config");

    let output = run_cli(&[
        "triage",
        "--config",
        bad_path.to_str().unwrap(),
        "--fixture",
        fixture_path().to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("error: "), "stderr: {stderr}");
    assert!(stderr.contains("bad.toml"), "stderr: {stderr}");
    assert!(stderr.contains("min_confidence"), "stderr: {stderr}");

    let unknown_path = temp.path.join("unknown.toml");
    fs::write(
        &unknown_path,
        "[classifier.extra_labels]\nunknown = [\"x\"]\n",
    )
    .unwrap();
    let unknown_out = run_cli(&[
        "triage",
        "--config",
        unknown_path.to_str().unwrap(),
        "--fixture",
        fixture_path().to_str().unwrap(),
    ]);
    assert_eq!(unknown_out.status.code(), Some(1));
    let unknown_stderr = String::from_utf8(unknown_out.stderr).unwrap();
    assert!(unknown_stderr.contains("unknown.toml"), "{unknown_stderr}");
    assert!(unknown_stderr.contains("unknown"), "{unknown_stderr}");
}

#[test]
fn cli_default_config_matches_explicit_default_toml_bytes() {
    let temp = TempDir::new("default-bytes");
    let fixture = fixture_path();

    let default_state = temp.path.join("default-state");
    let default_out = temp.path.join("default-out");
    let default_run = run_cli(&[
        "triage",
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        default_state.to_str().unwrap(),
        "--out",
        default_out.to_str().unwrap(),
    ]);
    assert!(default_run.status.success());

    let explicit_cfg = temp.path.join("defaults.toml");
    fs::write(
        &explicit_cfg,
        r#"
[classifier]
min_confidence = 0.6

[duplicates]
threshold = 0.35
max_suggestions = 3

[github]
api_base = "https://api.github.com"
token_env = "GITHUB_TOKEN"
"#,
    )
    .unwrap();

    let explicit_state = temp.path.join("explicit-state");
    let explicit_out = temp.path.join("explicit-out");
    let explicit_run = run_cli(&[
        "triage",
        "--config",
        explicit_cfg.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        explicit_state.to_str().unwrap(),
        "--out",
        explicit_out.to_str().unwrap(),
    ]);
    assert!(explicit_run.status.success());

    assert_eq!(
        fs::read(default_out.join(MARKDOWN_REPORT_FILE)).unwrap(),
        fs::read(explicit_out.join(MARKDOWN_REPORT_FILE)).unwrap()
    );
    assert_eq!(
        fs::read(default_out.join(JSON_REPORT_FILE)).unwrap(),
        fs::read(explicit_out.join(JSON_REPORT_FILE)).unwrap()
    );
}

#[test]
fn cli_rejects_state_created_with_different_config_fingerprint() {
    let temp = TempDir::new("state-cfg-mismatch");
    let fixture = fixture_path();
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");

    let first = run_cli(&[
        "triage",
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert!(first.status.success());

    let custom_cfg = temp.path.join("changed.toml");
    fs::write(&custom_cfg, "[duplicates]\nthreshold = 0.5\n").unwrap();

    let second = run_cli(&[
        "triage",
        "--config",
        custom_cfg.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_eq!(second.status.code(), Some(1));
    let stderr = String::from_utf8(second.stderr).unwrap();
    assert!(stderr.contains("pipeline_version"), "stderr: {stderr}");
    assert!(stderr.contains("fresh --state-dir"), "stderr: {stderr}");
}

#[test]
fn pipeline_policy_duplicate_threshold_changes_suggestions() {
    let temp = TempDir::new("dup-threshold");
    let fetch = FixtureSource::new(fixture_path())
        .fetch(&FetchRequest::default())
        .expect("fixture loads");

    let mut strict_cfg = Config::default();
    strict_cfg.duplicates.threshold = 0.99;
    let strict_policy = PipelinePolicy::from_config(&strict_cfg);
    let strict_state = temp.path.join("strict-state");
    let strict_out = temp.path.join("strict-out");
    let strict_res = run_pipeline_with_policy(
        &PipelineConfig {
            source_label: "fixture issues.json",
            source_fingerprint: "fixture:issues.json",
            state_dir: &strict_state,
            out_dir: &strict_out,
            fail_after: None,
        },
        &fetch,
        &RuleClassifier::from_config(&strict_cfg.classifier),
        &strict_policy,
    )
    .expect("strict pipeline succeeds");

    match strict_res {
        PipelineOutcome::Completed { report, .. } => {
            assert_eq!(report.summary.duplicate_suggestions, 0);
        }
        PipelineOutcome::Interrupted { .. } => panic!("expected completion"),
    }

    let mut permissive_cfg = Config::default();
    permissive_cfg.duplicates.threshold = 0.35;
    let permissive_policy = PipelinePolicy::from_config(&permissive_cfg);
    let permissive_state = temp.path.join("perm-state");
    let permissive_out = temp.path.join("perm-out");
    let permissive_res = run_pipeline_with_policy(
        &PipelineConfig {
            source_label: "fixture issues.json",
            source_fingerprint: "fixture:issues.json",
            state_dir: &permissive_state,
            out_dir: &permissive_out,
            fail_after: None,
        },
        &fetch,
        &RuleClassifier::from_config(&permissive_cfg.classifier),
        &permissive_policy,
    )
    .expect("permissive pipeline succeeds");

    match permissive_res {
        PipelineOutcome::Completed { report, .. } => {
            assert_eq!(report.summary.duplicate_suggestions, 1);
        }
        PipelineOutcome::Interrupted { .. } => panic!("expected completion"),
    }
}

#[test]
fn cli_report_config_and_cli_override_precedence() {
    let temp = TempDir::new("report-cfg");
    let cfg_path = temp.path.join("formats.toml");
    fs::write(&cfg_path, "[report]\nformats = [\"csv\", \"html\"]\n").unwrap();

    let cfg_state = temp.path.join("cfg-state");
    let cfg_out = temp.path.join("cfg-out");
    let fixture = fixture_path();
    let from_cfg = run_cli(&[
        "triage",
        "--config",
        cfg_path.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        cfg_state.to_str().unwrap(),
        "--out",
        cfg_out.to_str().unwrap(),
    ]);
    assert!(
        from_cfg.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&from_cfg.stderr)
    );
    assert!(!cfg_out.join(MARKDOWN_REPORT_FILE).exists());
    assert!(!cfg_out.join(JSON_REPORT_FILE).exists());
    assert!(cfg_out.join(CSV_REPORT_FILE).is_file());
    assert!(cfg_out.join(HTML_REPORT_FILE).is_file());

    // CLI --format overrides config [report].formats.
    let cli_state = temp.path.join("cli-state");
    let cli_out = temp.path.join("cli-out");
    let from_cli = run_cli(&[
        "triage",
        "--config",
        cfg_path.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
        "--state-dir",
        cli_state.to_str().unwrap(),
        "--out",
        cli_out.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(
        from_cli.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&from_cli.stderr)
    );
    assert!(!cli_out.join(MARKDOWN_REPORT_FILE).exists());
    assert!(cli_out.join(JSON_REPORT_FILE).is_file());
    assert!(!cli_out.join(CSV_REPORT_FILE).exists());
    assert!(!cli_out.join(HTML_REPORT_FILE).exists());

    // Invalid [report].formats exits 1 naming the config file and allowed values.
    let bad_path = temp.path.join("bad-report.toml");
    fs::write(&bad_path, "[report]\nformats = [\"yaml\"]\n").unwrap();
    let bad = run_cli(&[
        "triage",
        "--config",
        bad_path.to_str().unwrap(),
        "--fixture",
        fixture.to_str().unwrap(),
    ]);
    assert_eq!(bad.status.code(), Some(1));
    let stderr = String::from_utf8(bad.stderr).unwrap();
    assert!(stderr.contains("bad-report.toml"), "{stderr}");
    assert!(stderr.contains("yaml"), "{stderr}");
    assert!(stderr.contains("markdown, json, csv, html"), "{stderr}");
}
