use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use night_shift::report::{JSON_REPORT_FILE, MARKDOWN_REPORT_FILE};
use night_shift::state::{LogEvent, StateStore};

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
            "night-shift-watch-test-{label}-{}-{nanos}",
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
fn watch_mode_two_cycles_logs_cycle_events_reuses_all_and_matches_oneshot_reports() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path UTF-8");
    let temp = TempDir::new("two-cycles");

    let oneshot_state = temp.path.join("oneshot-state");
    let oneshot_out = temp.path.join("oneshot-out");
    let oneshot = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        oneshot_state.to_str().unwrap(),
        "--out",
        oneshot_out.to_str().unwrap(),
        "--dry-run",
    ]);
    assert!(
        oneshot.status.success(),
        "oneshot stderr: {}",
        String::from_utf8_lossy(&oneshot.stderr)
    );

    let watch_state = temp.path.join("watch-state");
    let watch_out = temp.path.join("watch-out");
    let watch = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        watch_state.to_str().unwrap(),
        "--out",
        watch_out.to_str().unwrap(),
        "--watch",
        "--interval",
        "1ms",
        "--cycles",
        "2",
        "--dry-run",
    ]);
    assert!(
        watch.status.success(),
        "watch stderr: {}",
        String::from_utf8_lossy(&watch.stderr)
    );

    let stdout = String::from_utf8(watch.stdout).unwrap();
    assert!(
        stdout.contains("watch completed (cycles_completed)"),
        "{stdout}"
    );
    assert!(stdout.contains("cycles=2"), "{stdout}");
    assert!(stdout.contains("processed=6 reused=6"), "{stdout}");
    assert!(stdout.contains("duplicates_recomputed=0"), "{stdout}");

    assert!(watch_out.join(MARKDOWN_REPORT_FILE).is_file());
    assert!(watch_out.join(JSON_REPORT_FILE).is_file());
    assert_eq!(
        fs::read(oneshot_out.join(MARKDOWN_REPORT_FILE)).unwrap(),
        fs::read(watch_out.join(MARKDOWN_REPORT_FILE)).unwrap(),
        "watch report.md must match one-shot report.md byte-for-byte"
    );
    assert_eq!(
        fs::read(oneshot_out.join(JSON_REPORT_FILE)).unwrap(),
        fs::read(watch_out.join(JSON_REPORT_FILE)).unwrap(),
        "watch report.json must match one-shot report.json byte-for-byte"
    );

    let events = StateStore::new(&watch_state).read_log().unwrap();
    let cycle1_start = events
        .iter()
        .position(|e| matches!(e, LogEvent::CycleStarted { cycle: 1, .. }))
        .expect("cycle 1 started");
    let cycle1_end = events
        .iter()
        .position(|e| matches!(e, LogEvent::CycleCompleted { cycle: 1, .. }))
        .expect("cycle 1 completed");
    let cycle2_start = events
        .iter()
        .position(|e| matches!(e, LogEvent::CycleStarted { cycle: 2, .. }))
        .expect("cycle 2 started");
    let cycle2_end = events
        .iter()
        .position(|e| matches!(e, LogEvent::CycleCompleted { cycle: 2, .. }))
        .expect("cycle 2 completed");

    assert!(cycle1_start < cycle1_end && cycle1_end < cycle2_start && cycle2_start < cycle2_end);

    assert!(matches!(
        events[cycle1_end],
        LogEvent::CycleCompleted {
            cycle: 1,
            issues_fetched: 6,
            processed: 6,
            reused: 0,
            duplicates_recomputed: 0,
            not_modified: false,
            ..
        }
    ));
    assert!(matches!(
        events[cycle2_end],
        LogEvent::CycleCompleted {
            cycle: 2,
            issues_fetched: 6,
            processed: 0,
            reused: 6,
            duplicates_recomputed: 0,
            not_modified: false,
            ..
        }
    ));

    let cycle2_issue_events: Vec<&LogEvent> = events[cycle2_start..cycle2_end]
        .iter()
        .filter(|e| {
            matches!(
                e,
                LogEvent::IssueProcessed { .. } | LogEvent::CheckpointSaved { .. }
            )
        })
        .collect();
    assert!(
        cycle2_issue_events.is_empty(),
        "cycle 2 must not reclassify or checkpoint unchanged issues: {cycle2_issue_events:?}"
    );
}

#[test]
fn watch_mode_restart_preserves_full_reports_with_persisted_cursor() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path UTF-8");
    let temp = TempDir::new("restart");
    let state_dir = temp.path.join("state");
    let out_dir = temp.path.join("out");

    let first = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--watch",
        "--interval",
        "1ms",
        "--cycles",
        "1",
        "--dry-run",
    ]);
    assert!(first.status.success());
    let first_md = fs::read(out_dir.join(MARKDOWN_REPORT_FILE)).unwrap();
    let first_json = fs::read(out_dir.join(JSON_REPORT_FILE)).unwrap();

    let second = run_cli(&[
        "triage",
        "--fixture",
        fixture_str,
        "--state-dir",
        state_dir.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--watch",
        "--interval",
        "1ms",
        "--cycles",
        "1",
        "--dry-run",
    ]);
    assert!(second.status.success());
    let second_stdout = String::from_utf8(second.stdout).unwrap();
    assert!(
        second_stdout.contains("processed=0 reused=6"),
        "{second_stdout}"
    );
    assert!(
        second_stdout.contains("last_issues_fetched=6"),
        "{second_stdout}"
    );
    assert_eq!(
        first_md,
        fs::read(out_dir.join(MARKDOWN_REPORT_FILE)).unwrap()
    );
    assert_eq!(
        first_json,
        fs::read(out_dir.join(JSON_REPORT_FILE)).unwrap()
    );
}

#[test]
fn watch_mode_stops_on_duration_flag() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path UTF-8");
    let temp = TempDir::new("duration");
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
        "--watch",
        "--interval",
        "50ms",
        "--duration",
        "1ms",
        "--dry-run",
    ]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("watch completed (duration_reached)"),
        "{stdout}"
    );
    assert!(stdout.contains("cycles=1"), "{stdout}");
    assert!(out_dir.join(MARKDOWN_REPORT_FILE).is_file());
    assert!(out_dir.join(JSON_REPORT_FILE).is_file());
}

#[test]
fn invalid_watch_durations_and_cycles_exit_two() {
    let fixture = fixture_path();
    let fixture_str = fixture.to_str().expect("fixture path UTF-8");

    for bad_duration in ["0s", "0ms", "0", "5d", "abc", "-1s"] {
        let out_dur = run_cli(&[
            "triage",
            "--fixture",
            fixture_str,
            "--watch",
            "--duration",
            bad_duration,
        ]);
        assert_eq!(
            out_dur.status.code(),
            Some(2),
            "expected exit 2 for --duration {bad_duration}"
        );

        let out_int = run_cli(&[
            "triage",
            "--fixture",
            fixture_str,
            "--watch",
            "--interval",
            bad_duration,
        ]);
        assert_eq!(
            out_int.status.code(),
            Some(2),
            "expected exit 2 for --interval {bad_duration}"
        );
    }

    for bad_cycles in ["0", "-1", "abc"] {
        let out = run_cli(&[
            "triage",
            "--fixture",
            fixture_str,
            "--watch",
            "--cycles",
            bad_cycles,
        ]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for --cycles {bad_cycles}"
        );
    }
}
