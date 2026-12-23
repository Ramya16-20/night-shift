//! Night Shift Triage library and CLI runner.
//!
//! Issue 02 provides read-only issue intake from offline JSON fixtures and the
//! GitHub REST API (with pagination, conditional requests, and rate-limit
//! reporting). Issue 03 adds deterministic text normalization, rule-based
//! classification with confidence and verbatim evidence, and duplicate
//! suggestion detection. Issue 04 adds evidence/policy verification,
//! human-review routing, closed-issue skipping, and deterministic Markdown/JSON
//! morning report generation. Issue 05 adds native Rust durable checkpoints
//! (`state.json`), append-only run logging (`log.jsonl`), explicit pipeline
//! stages (`intake -> classify -> duplicates -> verify -> report`),
//! restart/resume without duplicate work, idempotent replay, and demo/test
//! `--fail-after` fault injection.

#![forbid(unsafe_code)]

pub mod classify;
pub mod cli;
pub mod config;
pub mod duplicates;
pub mod error;
pub mod intake;
pub mod llm;
pub mod model;
pub mod normalize;
pub mod ops;
pub mod pipeline;
pub mod report;
pub mod state;
pub mod verify;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::process::ExitCode;

use clap::{CommandFactory, Parser};
use serde::{Deserialize, Serialize};

use crate::classify::Classifier;
use crate::cli::{Cli, Command, TriageArgs, DEFAULT_FIXTURE_PATH};
use crate::config::{resolve_jobs, Config};
use crate::duplicates::suggest_duplicates;
use crate::error::{ReportError, TriageError};
use crate::intake::fixture::FixtureSource;
use crate::intake::github::GitHubSource;
use crate::intake::FetchRequest;
use crate::intake::IssueSource;
use crate::llm::ConfiguredClassifier;
use crate::model::{Category, Classification, DuplicateSuggestion, Issue};
use crate::ops::{
    run_completions, run_config, run_diff, run_doctor, run_explain, run_history, run_init,
    run_list, run_report, run_stats, run_verify_state, GATE_EXIT_CODE,
};
use crate::pipeline::{
    run_pipeline_with_policy_parallel, run_watch_with_policy_parallel, stage_intake,
    PipelineConfig, PipelineOutcome, PipelinePolicy, WatchConfig, WatchOutcome,
    INTERRUPT_EXIT_CODE,
};
use crate::report::{parse_report_formats, WrittenReports, ALL_REPORT_FORMATS};
use crate::state::{fixture_source_fingerprint, github_source_fingerprint_with_base};

/// Binary name used in CLI output.
pub const BIN_NAME: &str = "night-shift";

/// Structured triage analysis produced for a single issue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IssueAnalysis {
    pub classification: Classification,
    pub duplicates: Vec<DuplicateSuggestion>,
}

/// Classify issues and compute duplicate suggestions deterministically.
///
/// Results are sorted by ascending `issue.number` regardless of input order.
pub fn analyze_issues(issues: &[Issue], classifier: &impl Classifier) -> Vec<IssueAnalysis> {
    let mut ordered: Vec<&Issue> = issues.iter().collect();
    ordered.sort_by_key(|issue| issue.number);

    let all_duplicates = suggest_duplicates(issues);
    let mut by_issue: BTreeMap<u64, Vec<DuplicateSuggestion>> = BTreeMap::new();
    for suggestion in all_duplicates {
        by_issue
            .entry(suggestion.issue_number)
            .or_default()
            .push(suggestion);
    }

    ordered
        .into_iter()
        .map(|issue| IssueAnalysis {
            classification: classifier.classify(issue),
            duplicates: by_issue.remove(&issue.number).unwrap_or_default(),
        })
        .collect()
}

/// Format deterministic per-issue triage lines and a final summary line.
pub fn format_analysis_report(fetched_line: &str, analyses: &[IssueAnalysis]) -> String {
    let mut out = String::from(fetched_line);
    let mut bug = 0usize;
    let mut enhancement = 0usize;
    let mut documentation = 0usize;
    let mut performance = 0usize;
    let mut unknown = 0usize;
    let mut duplicate_count = 0usize;

    for analysis in analyses {
        let c = &analysis.classification;
        match c.category {
            Category::Bug => bug += 1,
            Category::Enhancement => enhancement += 1,
            Category::Documentation => documentation += 1,
            Category::Performance => performance += 1,
            Category::Unknown => unknown += 1,
        }
        duplicate_count += analysis.duplicates.len();

        let _ = write!(
            out,
            "\n#{} {} confidence={:.2} evidence={}",
            c.issue_number,
            c.category,
            c.confidence,
            c.evidence.len()
        );
        if let Some(top) = analysis.duplicates.first() {
            let _ = write!(
                out,
                " duplicate_of=#{} similarity={:.2}",
                top.candidate_number, top.similarity
            );
        } else {
            out.push_str(" duplicate_of=none");
        }
    }

    let _ = write!(
        out,
        "\nclassified {} issue(s): bug={} enhancement={} documentation={} performance={} unknown={}; duplicate suggestions={}",
        analyses.len(),
        bug,
        enhancement,
        documentation,
        performance,
        unknown,
        duplicate_count
    );

    out
}

/// Run the CLI using the provided argument iterator (including `argv[0]`).
pub fn run<I, S>(args: I) -> ExitCode
where
    I: IntoIterator<Item = S>,
    S: Into<OsString> + Clone,
{
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    if args.len() <= 1 {
        let mut stdout = io::stdout().lock();
        let mut cmd = Cli::command();
        if cmd.write_help(&mut stdout).is_ok() {
            let _ = writeln!(stdout);
        }
        return ExitCode::SUCCESS;
    }

    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(err) => {
            let _ = err.print();
            let code = u8::try_from(err.exit_code()).unwrap_or(2);
            return ExitCode::from(code);
        }
    };

    match cli.command {
        None => {
            let mut stdout = io::stdout().lock();
            let mut cmd = Cli::command();
            if cmd.write_help(&mut stdout).is_ok() {
                let _ = writeln!(stdout);
            }
            ExitCode::SUCCESS
        }
        Some(Command::Triage(triage_args)) => match execute_triage(&triage_args) {
            Ok(TriageRun::Completed(summary)) => {
                if triage_args.dry_run {
                    eprintln!("note: dry-run performs no GitHub writes");
                }
                println!("{summary}");
                ExitCode::SUCCESS
            }
            Ok(TriageRun::Interrupted(message)) => {
                eprintln!("interrupted: {message}");
                ExitCode::from(INTERRUPT_EXIT_CODE)
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        Some(Command::Init(init_args)) => match run_init(&init_args) {
            Ok(message) => {
                println!("{message}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        Some(Command::Report(report_args)) => match run_report(&report_args) {
            Ok(run) => {
                if let Some(check) = &run.check {
                    if report_args.json {
                        match serde_json::to_string_pretty(check) {
                            Ok(mut json) => {
                                json.push('\n');
                                print!("{json}");
                            }
                            Err(err) => {
                                eprintln!("error: failed to serialize report check JSON: {err}");
                                return ExitCode::from(1);
                            }
                        }
                        return if check.all_match {
                            ExitCode::SUCCESS
                        } else {
                            ExitCode::from(GATE_EXIT_CODE)
                        };
                    }
                    let match_count = check
                        .files
                        .iter()
                        .filter(|file| file.status == "match")
                        .count();
                    let missing_count = check
                        .files
                        .iter()
                        .filter(|file| file.status == "missing")
                        .count();
                    let drift_count = check
                        .files
                        .iter()
                        .filter(|file| file.status == "drift")
                        .count();
                    println!(
                        "checked report files in '{}' (source: {})\nfiles={} match={} missing={} drift={}",
                        check.out_dir.display(),
                        run.report.source,
                        check.files.len(),
                        match_count,
                        missing_count,
                        drift_count
                    );
                    for file in &check.files {
                        println!(
                            "  {}: {} ({})",
                            file.format,
                            file.status,
                            file.path.display()
                        );
                    }
                    if check.all_match {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(GATE_EXIT_CODE)
                    }
                } else {
                    let mut summary = format!(
                        "regenerated report from '{}' (source: {})\nissues={} suggested={} needs_review={} skipped={} duplicate_suggestions={}",
                        run.state_path.display(),
                        run.report.source,
                        run.report.summary.issues_fetched,
                        run.report.summary.suggested,
                        run.report.summary.needs_review,
                        run.report.summary.skipped,
                        run.report.summary.duplicate_suggestions,
                    );
                    append_written_report_lines(&mut summary, &run.written);
                    println!("{summary}");
                    ExitCode::SUCCESS
                }
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        Some(Command::List(list_args)) => match run_list(&list_args) {
            Ok(output) => {
                print!("{output}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        Some(Command::Stats(stats_args)) => match run_stats(&stats_args) {
            Ok(run) => {
                print!("{}", run.output);
                if run.gate_failed {
                    ExitCode::from(GATE_EXIT_CODE)
                } else {
                    ExitCode::SUCCESS
                }
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        Some(Command::Diff(diff_args)) => match run_diff(&diff_args) {
            Ok(run) => {
                print!("{}", run.output);
                if run.gate_failed {
                    ExitCode::from(GATE_EXIT_CODE)
                } else {
                    ExitCode::SUCCESS
                }
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        Some(Command::Config(config_args)) => match run_config(&config_args) {
            Ok(output) => {
                print!("{output}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        Some(Command::VerifyState(verify_args)) => match run_verify_state(&verify_args) {
            Ok(run) => {
                print!("{}", run.output);
                if run.valid {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                }
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        Some(Command::History(history_args)) => match run_history(&history_args) {
            Ok(run) => {
                print!("{}", run.output);
                if run.gate_failed {
                    ExitCode::from(GATE_EXIT_CODE)
                } else {
                    ExitCode::SUCCESS
                }
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        Some(Command::Doctor(doctor_args)) => {
            let report = run_doctor(&doctor_args);
            if doctor_args.json {
                match report.render_json() {
                    Ok(json) => print!("{json}"),
                    Err(err) => {
                        eprintln!("error: failed to serialize doctor report JSON: {err}");
                        return ExitCode::from(1);
                    }
                }
            } else {
                print!("{}", report.render_text());
            }
            if !report.ok {
                ExitCode::from(1)
            } else if doctor_args.fail_on_warn && report.has_warnings() {
                ExitCode::from(GATE_EXIT_CODE)
            } else {
                ExitCode::SUCCESS
            }
        }
        Some(Command::Explain(explain_args)) => match run_explain(&explain_args) {
            Ok(output) => {
                print!("{output}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        Some(Command::Completions(completions_args)) => match run_completions(&completions_args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: failed to generate shell completions: {err}");
                ExitCode::from(1)
            }
        },
    }
}

enum TriageRun {
    Completed(String),
    Interrupted(String),
}

fn execute_triage(args: &TriageArgs) -> Result<TriageRun, TriageError> {
    let app_config = Config::load(args.config.as_deref())?;
    let classifier = ConfiguredClassifier::from_config(&app_config.classifier, &args.state_dir);
    let mut policy = PipelinePolicy::from_config(&app_config);
    policy.jobs = resolve_jobs(args.jobs.unwrap_or(app_config.performance.jobs));
    if let Some(cli_formats) = &args.format {
        policy.report_formats = parse_report_formats(cli_formats)
            .map_err(|message| ReportError::InvalidFormat { message })?;
    }

    let request = FetchRequest {
        since: args.since.clone(),
        etag: None,
        max_issues: args.max_issues,
    };

    let (source_label, source_fingerprint, source): (String, String, Box<dyn IssueSource>) =
        if let Some(repo) = &args.repo {
            let token = std::env::var(&app_config.github.token_env)
                .ok()
                .filter(|value| !value.trim().is_empty());
            let github =
                GitHubSource::new(repo, token)?.with_base_url(&app_config.github.api_base)?;
            let canonical_repo = github.repo();
            (
                format!("github {canonical_repo}"),
                github_source_fingerprint_with_base(&canonical_repo, &app_config.github.api_base),
                Box::new(github),
            )
        } else {
            let path = args
                .fixture
                .clone()
                .unwrap_or_else(|| DEFAULT_FIXTURE_PATH.into());
            let fixture = FixtureSource::new(&path);
            (
                format!("fixture {}", path.display()),
                fixture_source_fingerprint(&path),
                Box::new(fixture),
            )
        };

    let config = PipelineConfig {
        source_label: &source_label,
        source_fingerprint: &source_fingerprint,
        state_dir: &args.state_dir,
        out_dir: &args.out,
        fail_after: args.fail_after,
    };

    if args.watch {
        let watch = WatchConfig::new(args.interval, args.duration, args.cycles);
        return match run_watch_with_policy_parallel(
            &config,
            source.as_ref(),
            &request,
            &watch,
            &classifier,
            &policy,
        )? {
            WatchOutcome::Completed {
                reason,
                stats,
                last_written,
                ..
            } => {
                let mut summary = format!(
                    "watch completed ({}) for {}\ncycles={} processed={} reused={} duplicates_recomputed={} rate_limit_retries={} elapsed_ms={}\nlast_issues_fetched={} suggested={} needs_review={} skipped={} duplicate_suggestions={}",
                    reason.as_str(),
                    source_label,
                    stats.cycles_completed,
                    stats.total_processed,
                    stats.total_reused,
                    stats.total_duplicates_recomputed,
                    stats.rate_limit_retries,
                    stats.elapsed.as_millis(),
                    stats.last_issues_fetched,
                    stats.last_suggested,
                    stats.last_needs_review,
                    stats.last_skipped,
                    stats.last_duplicate_suggestions,
                );
                if let Some(written) = last_written {
                    append_written_report_lines(&mut summary, &written);
                }
                Ok(TriageRun::Completed(summary))
            }
            WatchOutcome::Interrupted {
                cycle,
                stats,
                watch_stats,
                reason,
            } => Ok(TriageRun::Interrupted(format!(
                "{reason} (cycle={cycle} processed={} reused={} duplicates_recomputed={} completed_cycles={}; state saved in '{}')",
                stats.processed,
                stats.reused,
                stats.duplicates_recomputed,
                watch_stats.cycles_completed,
                args.state_dir.display()
            ))),
        };
    }

    let fetch_result = stage_intake(source.as_ref(), &request)?;
    match run_pipeline_with_policy_parallel(&config, &fetch_result, &classifier, &policy)? {
        PipelineOutcome::Completed {
            stats,
            report,
            written,
        } => {
            let mut summary = format!(
                "fetched {} issue(s) from {}\nprocessed={} reused={} duplicates_recomputed={}\nsuggested={} needs_review={} skipped={} duplicate_suggestions={}",
                report.summary.issues_fetched,
                source_label,
                stats.processed,
                stats.reused,
                stats.duplicates_recomputed,
                report.summary.suggested,
                report.summary.needs_review,
                report.summary.skipped,
                report.summary.duplicate_suggestions,
            );
            append_written_report_lines(&mut summary, &written);
            Ok(TriageRun::Completed(summary))
        }
        PipelineOutcome::Interrupted { stats, reason } => Ok(TriageRun::Interrupted(format!(
            "{reason} (processed={} reused={} duplicates_recomputed={}; state saved in '{}')",
            stats.processed,
            stats.reused,
            stats.duplicates_recomputed,
            args.state_dir.display()
        ))),
    }
}

fn append_written_report_lines(summary: &mut String, written: &WrittenReports) {
    for format in ALL_REPORT_FORMATS {
        if let Some(path) = written.path_for(format) {
            let _ = write!(summary, "\nreport {}: {}", format.as_str(), path.display());
        }
    }
}
