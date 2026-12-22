//! Checkpointed triage pipeline with explicit stages.
//!
//! Stages: `intake -> classify -> duplicates -> verify -> report`.
//!
//! This module implements native Rust checkpoint/resume and idempotent replay
//! backed by [`StateStore`]. An external orchestrator or adapter can either
//! drive the individual stage functions directly or call [`run_pipeline`].

use std::collections::BTreeMap;
use std::path::Path;

use crate::classify::Classifier;
use crate::duplicates::suggest_duplicates_for_issue;
use crate::error::{IntakeError, ReportError, TriageError};
use crate::intake::{FetchRequest, FetchResult, IssueSource};
use crate::model::{Classification, DuplicateSuggestion, Issue};
use crate::report::{write_reports, MorningReport, WrittenReports};
use crate::state::{
    compute_basis_hash, compute_content_hash, IssueRecord, LogEvent, StateSnapshot, StateStore,
    VerifiedOutcome,
};
use crate::verify::{verify_issue, VerifiedIssue};
use crate::IssueAnalysis;

/// Exit code returned when a run stops early due to `--fail-after`.
pub const INTERRUPT_EXIT_CODE: u8 = 75;

/// Runtime configuration for a checkpointed triage run.
#[derive(Debug, Clone)]
pub struct PipelineConfig<'a> {
    /// Human-readable source label emitted in reports and CLI summaries.
    pub source_label: &'a str,
    /// Canonical source fingerprint persisted in `state.json`.
    pub source_fingerprint: &'a str,
    /// Directory containing `state.json` and `log.jsonl`.
    pub state_dir: &'a Path,
    /// Directory where `report.md` and `report.json` are written on completion.
    pub out_dir: &'a Path,
    /// Optional demo/test fault injection: stop with exit 75 after classifying N new issues
    /// (only when additional issues still require classification).
    pub fail_after: Option<usize>,
}

/// Counts describing work done during a pipeline run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunStats {
    pub issues_fetched: usize,
    pub processed: usize,
    pub reused: usize,
    pub duplicates_recomputed: usize,
    pub resumed: bool,
}

/// Result of executing the checkpointed triage pipeline.
#[derive(Debug, Clone)]
pub enum PipelineOutcome {
    /// All issues were processed (or reused) and final reports were written.
    Completed {
        stats: RunStats,
        report: MorningReport,
        written: WrittenReports,
    },
    /// Run stopped early due to `--fail-after` after checkpointing completed work.
    /// Final reports were intentionally not written.
    Interrupted { stats: RunStats, reason: String },
}

/// Stage 1: Fetch normalized issues from the configured read-only source.
pub fn stage_intake(
    source: &dyn IssueSource,
    request: &FetchRequest,
) -> Result<FetchResult, IntakeError> {
    source.fetch(request)
}

/// Stage 2: Classify a single issue using the configured [`Classifier`].
pub fn stage_classify<C: Classifier + ?Sized>(issue: &Issue, classifier: &C) -> Classification {
    classifier.classify(issue)
}

/// Stage 3: Compute duplicate suggestions for `issue` against strictly earlier issues.
pub fn stage_duplicates(issue: &Issue, earlier_issues: &[&Issue]) -> Vec<DuplicateSuggestion> {
    suggest_duplicates_for_issue(issue, earlier_issues)
}

/// Stage 4: Verify classification and duplicate suggestions for a single issue.
pub fn stage_verify(
    issue: &Issue,
    analysis: &IssueAnalysis,
    issues_by_number: &BTreeMap<u64, &Issue>,
) -> VerifiedIssue {
    verify_issue(issue, analysis, issues_by_number)
}

/// Stage 5: Build and write deterministic morning reports to `out_dir`.
pub fn stage_report(
    source_label: &str,
    verified: &[VerifiedIssue],
    out_dir: &Path,
) -> Result<(MorningReport, WrittenReports), ReportError> {
    let report = MorningReport::from_verified(source_label, verified);
    let written = write_reports(out_dir, &report)?;
    Ok((report, written))
}

/// Execute intake followed by the checkpointed `classify -> duplicates -> verify -> report` stages.
pub fn run_with_source<C: Classifier + ?Sized>(
    config: &PipelineConfig<'_>,
    source: &dyn IssueSource,
    request: &FetchRequest,
    classifier: &C,
) -> Result<PipelineOutcome, TriageError> {
    let fetch_result = stage_intake(source, request)?;
    run_pipeline(config, &fetch_result, classifier)
}

/// Execute the checkpointed `classify -> duplicates -> verify -> report` pipeline
/// over an already-fetched [`FetchResult`].
pub fn run_pipeline<C: Classifier + ?Sized>(
    config: &PipelineConfig<'_>,
    fetch_result: &FetchResult,
    classifier: &C,
) -> Result<PipelineOutcome, TriageError> {
    let store = StateStore::new(config.state_dir);
    let (mut snapshot, resumed) = match store.load_if_exists(config.source_fingerprint)? {
        Some(existing) => (existing, true),
        None => (StateSnapshot::new(config.source_fingerprint), false),
    };

    store.append_log(&LogEvent::run_started(config.source_fingerprint))?;
    if resumed {
        store.append_log(&LogEvent::run_resumed(
            config.source_fingerprint,
            snapshot.issues.len(),
        ))?;
    }

    let mut metadata_changed = false;
    if fetch_result.cursor.is_some() && snapshot.cursor != fetch_result.cursor {
        snapshot.cursor = fetch_result.cursor.clone();
        metadata_changed = true;
    }
    if fetch_result.etag.is_some() && snapshot.etag != fetch_result.etag {
        snapshot.etag = fetch_result.etag.clone();
        metadata_changed = true;
    }

    let mut ordered: Vec<&Issue> = fetch_result.issues.iter().collect();
    ordered.sort_by_key(|issue| issue.number);

    let issues_by_number: BTreeMap<u64, &Issue> =
        ordered.iter().map(|issue| (issue.number, *issue)).collect();
    let content_hashes: Vec<String> = ordered
        .iter()
        .map(|issue| compute_content_hash(issue))
        .collect();

    let mut earlier_issues: Vec<&Issue> = Vec::with_capacity(ordered.len());
    let mut earlier_hashes: Vec<(u64, String)> = Vec::with_capacity(ordered.len());
    let mut verified_results: Vec<VerifiedIssue> = Vec::with_capacity(ordered.len());

    let mut processed = 0usize;
    let mut reused = 0usize;
    let mut duplicates_recomputed = 0usize;

    for (idx, &issue) in ordered.iter().enumerate() {
        let content_hash = &content_hashes[idx];
        let basis_hash = compute_basis_hash(&earlier_hashes);

        let existing = snapshot.issues.get(&issue.number).cloned();
        let verified_issue = match existing {
            Some(record)
                if record.content_hash == *content_hash && record.basis_hash == basis_hash =>
            {
                // Full reuse: unchanged content and unchanged earlier-issue basis.
                reused += 1;
                record
                    .verified
                    .into_verified_issue(issue, &record.classification)
            }
            Some(record) if record.content_hash == *content_hash => {
                // Content unchanged, earlier issue changed/added: reuse classification,
                // recompute duplicates and verification.
                duplicates_recomputed += 1;
                let duplicate_suggestions = stage_duplicates(issue, &earlier_issues);
                let analysis = IssueAnalysis {
                    classification: record.classification.clone(),
                    duplicates: duplicate_suggestions.clone(),
                };
                let verified = stage_verify(issue, &analysis, &issues_by_number);

                let updated_record = IssueRecord {
                    number: issue.number,
                    content_hash: content_hash.clone(),
                    basis_hash,
                    classification: record.classification,
                    duplicate_suggestions,
                    verified: VerifiedOutcome::from_verified(&verified),
                };
                snapshot.issues.insert(issue.number, updated_record);
                store.save_snapshot(&snapshot)?;
                store.append_log(&LogEvent::issue_processed(issue.number, true))?;
                store.append_log(&LogEvent::checkpoint_saved(
                    issue.number,
                    snapshot.issues.len(),
                ))?;
                verified
            }
            _ => {
                // New or modified issue: check fault injection before classifying another issue.
                // Checking here ensures `--fail-after N` finishes normally when N >= issues to process.
                if let Some(limit) = config.fail_after {
                    if processed >= limit {
                        let reason = format!(
                            "simulated interruption after classifying {processed} issue(s) (--fail-after {limit})"
                        );
                        store.append_log(&LogEvent::run_interrupted(
                            processed,
                            reused,
                            reason.clone(),
                        ))?;
                        return Ok(PipelineOutcome::Interrupted {
                            stats: RunStats {
                                issues_fetched: ordered.len(),
                                processed,
                                reused,
                                duplicates_recomputed,
                                resumed,
                            },
                            reason,
                        });
                    }
                }

                let classification = stage_classify(issue, classifier);
                let duplicate_suggestions = stage_duplicates(issue, &earlier_issues);
                let analysis = IssueAnalysis {
                    classification: classification.clone(),
                    duplicates: duplicate_suggestions.clone(),
                };
                let verified = stage_verify(issue, &analysis, &issues_by_number);

                let new_record = IssueRecord {
                    number: issue.number,
                    content_hash: content_hash.clone(),
                    basis_hash,
                    classification,
                    duplicate_suggestions,
                    verified: VerifiedOutcome::from_verified(&verified),
                };
                snapshot.issues.insert(issue.number, new_record);
                processed += 1;
                store.save_snapshot(&snapshot)?;
                store.append_log(&LogEvent::issue_processed(issue.number, false))?;
                store.append_log(&LogEvent::checkpoint_saved(
                    issue.number,
                    snapshot.issues.len(),
                ))?;
                verified
            }
        };

        verified_results.push(verified_issue);
        earlier_issues.push(issue);
        earlier_hashes.push((issue.number, content_hash.clone()));
    }

    if !resumed || metadata_changed {
        store.save_snapshot(&snapshot)?;
    }

    let (report, written) = stage_report(config.source_label, &verified_results, config.out_dir)?;
    store.append_log(&LogEvent::run_completed(
        processed,
        reused,
        duplicates_recomputed,
        ordered.len(),
    ))?;

    Ok(PipelineOutcome::Completed {
        stats: RunStats {
            issues_fetched: ordered.len(),
            processed,
            reused,
            duplicates_recomputed,
            resumed,
        },
        report,
        written,
    })
}
