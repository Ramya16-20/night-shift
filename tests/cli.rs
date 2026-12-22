use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use night_shift::report::{
    MorningReport, CSV_REPORT_FILE, HTML_REPORT_FILE, JSON_REPORT_FILE, MARKDOWN_REPORT_FILE,
};
use night_shift::state::{LOG_FILE, STATE_FILE};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        Self {
            path: unique_temp_dir(label),
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_night-shift"))
        .args(args)
        .output()
        .expect("night-shift binary runs")
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("issues.json")
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock is after epoch")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "night-shift-cli-test-{label}-{}-{nanos}",
        std::process::id()
    ))
}

#[test]
fn help_flag_prints_usage_and_succeeds() {
    let output = run_cli(&["--help"]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    assert!(stdout.contains("Usage:"));
    assert!(stdout.contains("triage"));
    assert!(stdout.contains("--version"));
    assert!(output.stderr.is_empty());
}

#[test]
fn short_help_flag_prints_usage_and_succeeds() {
    let output = run_cli(&["-h"]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    assert!(stdout.contains("Usage:"));
    assert!(stdout.contains("triage"));
}

#[test]
fn no_arguments_prints_help_and_exits_zero() {
    let output = run_cli(&[]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    assert!(stdout.contains("Usage:"));
    assert!(stdout.contains("triage"));
    assert!(output.stderr.is_empty());
}

#[test]
fn version_flag_prints_package_version() {
    let output = run_cli(&["--version"]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    assert_eq!(
        stdout,
        format!("night-shift {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn short_version_flag_prints_package_version() {
    let output = run_cli(&["-V"]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    assert_eq!(
        stdout,
        format!("night-shift {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn unknown_argument_exits_with_code_two() {
    let output = run_cli(&["--unknown-flag"]);

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    assert!(stderr.contains("unexpected argument '--unknown-flag'"));
}

#[test]
fn triage_fixture_fetches_verifies_and_writes_reports_without_network() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path is UTF-8");
    let temp = TempDir::new("fixture");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let state_str = state_dir.to_str().expect("state path is UTF-8");
    let out_str = out_dir.to_str().expect("out path is UTF-8");

    let output = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        state_str,
        "--out",
        out_str,
        "--dry-run",
    ]);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let md_path = out_dir.join(MARKDOWN_REPORT_FILE);
    let json_path = out_dir.join(JSON_REPORT_FILE);
    assert!(
        md_path.is_file(),
        "expected report.md at {}",
        md_path.display()
    );
    assert!(
        json_path.is_file(),
        "expected report.json at {}",
        json_path.display()
    );
    assert!(
        state_dir.join(STATE_FILE).is_file(),
        "expected state.json in {}",
        state_dir.display()
    );
    assert!(
        state_dir.join(LOG_FILE).is_file(),
        "expected log.jsonl in {}",
        state_dir.display()
    );

    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines.len(),
        5,
        "expected fetched line + processed/reused line + summary + 2 report path lines, got:\n{stdout}"
    );
    assert_eq!(
        lines[0],
        format!("fetched 6 issue(s) from fixture {fixture_str}")
    );
    assert_eq!(lines[1], "processed=6 reused=0 duplicates_recomputed=0");
    assert_eq!(
        lines[2],
        "suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1"
    );
    assert!(
        lines[3].contains(md_path.to_str().expect("md path UTF-8")),
        "stdout missing report.md path: {}",
        lines[3]
    );
    assert!(
        lines[4].contains(json_path.to_str().expect("json path UTF-8")),
        "stdout missing report.json path: {}",
        lines[4]
    );

    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    assert!(stderr.contains("dry-run performs no GitHub writes"));

    let json_raw = fs::read_to_string(&json_path).expect("read report.json");
    let report: MorningReport = serde_json::from_str(&json_raw).expect("valid report.json");
    assert_eq!(report.summary.issues_fetched, 6);
    assert_eq!(report.summary.suggested, 4);
    assert_eq!(report.summary.needs_review, 1);
    assert_eq!(report.summary.skipped, 1);
    assert_eq!(report.summary.duplicate_suggestions, 1);

    let md_raw = fs::read_to_string(&md_path).expect("read report.md");
    assert!(md_raw.contains("Dry-run: no GitHub changes were made"));
}

#[test]
fn triage_defaults_to_bundled_fixture() {
    let temp = TempDir::new("default-fixture");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let state_str = state_dir.to_str().expect("state path is UTF-8");
    let out_str = out_dir.to_str().expect("temp path is UTF-8");
    let output = Command::new(env!("CARGO_BIN_EXE_night-shift"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["triage", "--state-dir", state_str, "--out", out_str])
        .output()
        .expect("night-shift binary runs");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[0],
        "fetched 6 issue(s) from fixture fixtures/issues.json"
    );
    assert_eq!(lines[1], "processed=6 reused=0 duplicates_recomputed=0");
    assert_eq!(
        lines[2],
        "suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1"
    );
    assert!(out_dir.join(MARKDOWN_REPORT_FILE).is_file());
    assert!(out_dir.join(JSON_REPORT_FILE).is_file());
    assert!(state_dir.join(STATE_FILE).is_file());
    assert!(state_dir.join(LOG_FILE).is_file());
}

#[test]
fn triage_fixture_and_repo_are_mutually_exclusive() {
    let output = run_cli(&[
        "triage",
        "--fixture",
        "fixtures/issues.json",
        "--repo",
        "owner/name",
    ]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    assert!(stderr.contains("cannot be used with"));
}

#[test]
fn triage_max_issues_limits_fetched_count() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path is UTF-8");
    let temp = TempDir::new("max-issues");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let state_str = state_dir.to_str().expect("state path is UTF-8");
    let out_str = out_dir.to_str().expect("temp path is UTF-8");

    let output = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--max-issues",
        "2",
        "--state-dir",
        state_str,
        "--out",
        out_str,
    ]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[0],
        format!("fetched 2 issue(s) from fixture {fixture_str}")
    );
    assert_eq!(lines[1], "processed=2 reused=0 duplicates_recomputed=0");
    assert_eq!(
        lines[2],
        "suggested=2 needs_review=0 skipped=0 duplicate_suggestions=1"
    );
}

#[test]
fn triage_since_filters_fixture_issues() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path is UTF-8");
    let temp = TempDir::new("since");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let state_str = state_dir.to_str().expect("state path is UTF-8");
    let out_str = out_dir.to_str().expect("temp path is UTF-8");

    let output = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--since",
        "2026-01-15T05:30:00Z",
        "--state-dir",
        state_str,
        "--out",
        out_str,
    ]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[0],
        format!("fetched 3 issue(s) from fixture {fixture_str}")
    );
    assert_eq!(lines[1], "processed=3 reused=0 duplicates_recomputed=0");
    assert_eq!(
        lines[2],
        "suggested=1 needs_review=1 skipped=1 duplicate_suggestions=0"
    );
}

#[test]
fn triage_missing_fixture_exits_one_with_error() {
    let missing = unique_temp_dir("missing").join("does-not-exist.json");
    let missing_str = missing.to_str().expect("path is UTF-8");

    let output = run_cli(&["triage", "--fixture", missing_str]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    assert!(stderr.starts_with("error: "));
}

#[test]
fn triage_invalid_repo_exits_one_without_network() {
    let output = run_cli(&["triage", "--repo", "not-a-valid-repo"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    assert!(stderr.starts_with("error: invalid repository"));
}

#[test]
fn triage_invalid_since_exits_one() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path is UTF-8");

    let output = run_cli(&["triage", "--fixture", fixture_str, "--since", "yesterday"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    assert!(stderr.starts_with("error: invalid --since timestamp"));
}

#[test]
fn triage_format_flag_supports_csv_html_and_repeated_values() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path is UTF-8");

    // Comma-separated list writes only csv + html and prints only those lines.
    let temp = TempDir::new("format-comma");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");
    let output = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--format",
        "csv,html",
    ]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!out_dir.join(MARKDOWN_REPORT_FILE).exists());
    assert!(!out_dir.join(JSON_REPORT_FILE).exists());
    assert!(out_dir.join(CSV_REPORT_FILE).is_file());
    assert!(out_dir.join(HTML_REPORT_FILE).is_file());

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains("report markdown:"), "{stdout}");
    assert!(!stdout.contains("report json:"), "{stdout}");
    assert!(stdout.contains("report csv:"), "{stdout}");
    assert!(stdout.contains("report html:"), "{stdout}");

    // Repeated --format flags also work.
    let temp_rep = TempDir::new("format-repeat");
    let rep_state = temp_rep.path.join("state");
    let rep_out = temp_rep.path.join("out");
    let rep = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        rep_state.to_str().unwrap(),
        "--out",
        rep_out.to_str().unwrap(),
        "--format",
        "csv",
        "--format",
        "html",
    ]);
    assert!(
        rep.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&rep.stderr)
    );
    assert!(!rep_out.join(MARKDOWN_REPORT_FILE).exists());
    assert!(!rep_out.join(JSON_REPORT_FILE).exists());
    assert_eq!(
        fs::read(out_dir.join(CSV_REPORT_FILE)).unwrap(),
        fs::read(rep_out.join(CSV_REPORT_FILE)).unwrap()
    );
    assert_eq!(
        fs::read(out_dir.join(HTML_REPORT_FILE)).unwrap(),
        fs::read(rep_out.join(HTML_REPORT_FILE)).unwrap()
    );
}

#[test]
fn triage_invalid_format_exits_one_with_allowed_values() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path is UTF-8");

    let output = run_cli(&["triage", "--fixture", fixture_str, "--format", "bogus"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    assert!(stderr.contains("bogus"), "{stderr}");
    assert!(stderr.contains("markdown, json, csv, html"), "{stderr}");
}
