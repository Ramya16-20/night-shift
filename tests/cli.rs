use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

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
fn triage_fixture_fetches_all_six_issues_without_network() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path is UTF-8");
    let temp = unique_temp_dir("fixture");
    let state_dir = temp.join("state");
    let out_dir = temp.join("out");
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
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines.len(),
        8,
        "expected fetched line + 6 issue lines + summary line, got:\n{stdout}"
    );
    assert_eq!(
        lines[0],
        format!("fetched 6 issue(s) from fixture {fixture_str}")
    );
    assert!(
        lines[1].starts_with("#101 bug confidence=") && lines[1].ends_with("duplicate_of=none")
    );
    assert!(
        lines[2].starts_with("#102 bug confidence=")
            && lines[2].contains("duplicate_of=#101 similarity="),
        "unexpected #102 line: {}",
        lines[2]
    );
    assert!(
        lines[3].starts_with("#103 enhancement confidence=")
            && lines[3].ends_with("duplicate_of=none")
    );
    assert!(
        lines[4].starts_with("#104 documentation confidence=")
            && lines[4].ends_with("duplicate_of=none")
    );
    assert!(
        lines[5].starts_with("#105 unknown confidence=") && lines[5].ends_with("duplicate_of=none")
    );
    assert!(
        lines[6].starts_with("#106 performance confidence=")
            && lines[6].ends_with("duplicate_of=none")
    );
    assert_eq!(
        lines[7],
        "classified 6 issue(s): bug=2 enhancement=1 documentation=1 performance=1 unknown=1; duplicate suggestions=1"
    );
    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    assert!(stderr.contains("dry-run performs no GitHub writes"));
    assert!(!temp.exists(), "triage should not write state/out yet");
}

#[test]
fn triage_defaults_to_bundled_fixture() {
    let output = Command::new(env!("CARGO_BIN_EXE_night-shift"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["triage"])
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
    assert_eq!(
        lines.last().copied(),
        Some("classified 6 issue(s): bug=2 enhancement=1 documentation=1 performance=1 unknown=1; duplicate suggestions=1")
    );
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

    let output = run_cli(&["triage", "--fixture", fixture_str, "--max-issues", "2"]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[0],
        format!("fetched 2 issue(s) from fixture {fixture_str}")
    );
    assert!(lines[1].starts_with("#101 bug "));
    assert!(lines[2].starts_with("#102 bug ") && lines[2].contains("duplicate_of=#101"));
    assert_eq!(
        lines[3],
        "classified 2 issue(s): bug=2 enhancement=0 documentation=0 performance=0 unknown=0; duplicate suggestions=1"
    );
}

#[test]
fn triage_since_filters_fixture_issues() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path is UTF-8");

    let output = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--since",
        "2026-01-15T05:30:00Z",
    ]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[0],
        format!("fetched 3 issue(s) from fixture {fixture_str}")
    );
    assert!(lines[1].starts_with("#104 documentation "));
    assert!(lines[2].starts_with("#105 unknown "));
    assert!(lines[3].starts_with("#106 performance "));
    assert_eq!(
        lines[4],
        "classified 3 issue(s): bug=0 enhancement=0 documentation=1 performance=1 unknown=1; duplicate suggestions=0"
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
