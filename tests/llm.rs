use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use night_shift::report::{MorningReport, JSON_REPORT_FILE, MARKDOWN_REPORT_FILE};
use night_shift::state::STATE_FILE;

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
            "night-shift-llm-it-{label}-{}-{nanos}-{seq}",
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

fn run_cli(args: &[&str], remove_env: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_night-shift"))
        .args(args)
        .env_remove(remove_env)
        .output()
        .expect("night-shift binary runs")
}

#[test]
fn cli_hybrid_mode_with_missing_key_falls_back_to_rules_with_identical_reports() {
    let temp = TempDir::new("hybrid-missing-key");
    let fixture = fixture_path();
    let missing_env = "NIGHT_SHIFT_IT_UNSET_LLM_KEY_HYBRID";

    let default_state = temp.path.join("default-state");
    let default_out = temp.path.join("default-out");
    let default_out_proc = run_cli(
        &[
            "triage",
            "--fixture",
            fixture.to_str().unwrap(),
            "--state-dir",
            default_state.to_str().unwrap(),
            "--out",
            default_out.to_str().unwrap(),
        ],
        missing_env,
    );
    assert!(
        default_out_proc.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&default_out_proc.stderr)
    );

    let cfg_path = temp.path.join("hybrid.toml");
    fs::write(
        &cfg_path,
        format!(
            r#"
[classifier]
mode = "hybrid"

[classifier.llm]
api_key_env = "{missing_env}"
"#
        ),
    )
    .unwrap();

    let hybrid_state = temp.path.join("hybrid-state");
    let hybrid_out = temp.path.join("hybrid-out");
    let hybrid_proc = run_cli(
        &[
            "triage",
            "--config",
            cfg_path.to_str().unwrap(),
            "--fixture",
            fixture.to_str().unwrap(),
            "--state-dir",
            hybrid_state.to_str().unwrap(),
            "--out",
            hybrid_out.to_str().unwrap(),
        ],
        missing_env,
    );
    assert!(
        hybrid_proc.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&hybrid_proc.stderr)
    );

    assert_eq!(
        fs::read(default_out.join(MARKDOWN_REPORT_FILE)).unwrap(),
        fs::read(hybrid_out.join(MARKDOWN_REPORT_FILE)).unwrap()
    );
    assert_eq!(
        fs::read(default_out.join(JSON_REPORT_FILE)).unwrap(),
        fs::read(hybrid_out.join(JSON_REPORT_FILE)).unwrap()
    );
    assert!(!hybrid_state.join("llm-cache.json").exists());

    // State fingerprint differs from default rules mode.
    let default_state_json = fs::read_to_string(default_state.join(STATE_FILE)).unwrap();
    let hybrid_state_json = fs::read_to_string(hybrid_state.join(STATE_FILE)).unwrap();
    let d_ver = serde_json::from_str::<serde_json::Value>(&default_state_json).unwrap()
        ["pipeline_version"]
        .as_str()
        .unwrap()
        .to_string();
    let h_ver = serde_json::from_str::<serde_json::Value>(&hybrid_state_json).unwrap()
        ["pipeline_version"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(d_ver, h_ver);
}

#[test]
fn cli_llm_mode_with_missing_key_routes_open_issues_to_human_review() {
    let temp = TempDir::new("llm-missing-key");
    let fixture = fixture_path();
    let missing_env = "NIGHT_SHIFT_IT_UNSET_LLM_KEY_ONLY";

    let cfg_path = temp.path.join("llm.toml");
    fs::write(
        &cfg_path,
        format!(
            r#"
[classifier]
mode = "llm"

[classifier.llm]
api_key_env = "{missing_env}"
"#
        ),
    )
    .unwrap();

    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let output = run_cli(
        &[
            "triage",
            "--config",
            cfg_path.to_str().unwrap(),
            "--fixture",
            fixture.to_str().unwrap(),
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
        ],
        missing_env,
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report_json = fs::read_to_string(out_dir.join(JSON_REPORT_FILE)).unwrap();
    let report: MorningReport = serde_json::from_str(&report_json).unwrap();
    assert_eq!(report.summary.suggested, 0);
    assert_eq!(report.summary.needs_review, 5);
    assert_eq!(report.summary.skipped, 1);
    assert!(report
        .needs_review
        .iter()
        .all(|item| item.classification.category.as_str() == "unknown"
            && item.classification.confidence == 0.0));
    assert!(!state_dir.join("llm-cache.json").exists());
}

#[test]
fn cli_rejects_invalid_llm_config_fields_with_file_path() {
    let temp = TempDir::new("invalid-llm-cfg");
    let fixture = fixture_path();
    let cases = [
        ("bad-mode.toml", "[classifier]\nmode = \"bogus\"\n", "mode"),
        (
            "bad-base.toml",
            "[classifier.llm]\napi_base = \"http://api.openai.com/v1\"\n",
            "classifier.llm.api_base",
        ),
        (
            "bad-model.toml",
            "[classifier.llm]\nmodel = \"  \"\n",
            "classifier.llm.model",
        ),
        (
            "bad-env.toml",
            "[classifier.llm]\napi_key_env = \"1BAD\"\n",
            "classifier.llm.api_key_env",
        ),
        (
            "bad-timeout.toml",
            "[classifier.llm]\ntimeout_secs = 0\n",
            "classifier.llm.timeout_secs",
        ),
    ];

    for (name, body, expected_key) in cases {
        let path = temp.path.join(name);
        fs::write(&path, body).unwrap();
        let output = run_cli(
            &[
                "triage",
                "--config",
                path.to_str().unwrap(),
                "--fixture",
                fixture.to_str().unwrap(),
            ],
            "NIGHT_SHIFT_IT_UNUSED",
        );
        assert_eq!(output.status.code(), Some(1), "{name}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(name), "{name}: {stderr}");
        assert!(stderr.contains(expected_key), "{name}: {stderr}");
    }
}
