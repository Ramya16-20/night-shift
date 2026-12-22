use std::process::{Command, Output};

use night_shift::{parse_args, Action, USAGE};

fn run_cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_night-shift"))
        .args(args)
        .output()
        .expect("night-shift binary runs")
}

#[test]
fn help_flag_prints_usage_and_succeeds() {
    let output = run_cli(&["--help"]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    assert_eq!(stdout, USAGE);
    assert!(stdout.contains("Usage:"));
    assert!(stdout.contains("--version"));
    assert!(output.stderr.is_empty());
}

#[test]
fn short_help_flag_prints_usage_and_succeeds() {
    let output = run_cli(&["-h"]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    assert_eq!(stdout, USAGE);
}

#[test]
fn no_arguments_prints_usage_and_succeeds() {
    let output = run_cli(&[]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    assert_eq!(stdout, USAGE);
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
fn unknown_argument_fails_with_exit_code_two() {
    let output = run_cli(&["--triage"]);

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    assert!(stderr.contains("unrecognized argument '--triage'"));
    assert!(stderr.contains("Try 'night-shift --help' for usage."));
}

#[test]
fn extra_argument_after_flag_is_rejected() {
    let output = run_cli(&["--version", "extra"]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    assert!(stderr.contains("unexpected argument 'extra'"));
}

#[test]
fn parse_args_excludes_later_issue_commands() {
    assert_eq!(parse_args(["--help"]), Ok(Action::Help));
    assert_eq!(parse_args(["--version"]), Ok(Action::Version));
    assert_eq!(parse_args(Vec::<String>::new()), Ok(Action::Help));
    assert!(parse_args(["triage"]).is_err());
}
