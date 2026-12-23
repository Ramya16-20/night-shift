//! Checkpointed triage pipeline with explicit stages.
//!
//! Stages: `intake -> classify -> duplicates -> verify -> report`.
//!
//! This module implements native Rust checkpoint/resume and idempotent replay
//! backed by [`StateStore`]. An external orchestrator or adapter can either
//! drive the individual stage functions directly or call [`run_pipeline`].

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::classify::Classifier;
use crate::config::{resolve_jobs, Config};
use crate::duplicates::{
    suggest_duplicates_for_issue, suggest_duplicates_for_issue_with_threshold, DuplicateIndex,
    DUPLICATE_THRESHOLD, MAX_DUPLICATE_SUGGESTIONS,
};
use crate::error::{IntakeError, ReportError, TriageError};
use crate::intake::{FetchRequest, FetchResult, IssueSource};
use crate::model::{Classification, DuplicateSuggestion, Issue};
use crate::report::{
    write_reports_with_formats, MorningReport, ReportFormat, WrittenReports, DEFAULT_REPORT_FORMATS,
};
use crate::state::{
    compute_basis_hash, compute_content_hash, IssueRecord, LogEvent, StateSnapshot, StateStore,
    VerifiedOutcome, PIPELINE_VERSION,
};
use crate::verify::{verify_issue, verify_issue_with_policy, VerificationPolicy, VerifiedIssue};
use crate::IssueAnalysis;

/// Configurable policy thresholds and pipeline version applied during execution.
#[derive(Debug, Clone, PartialEq)]
pub struct PipelinePolicy {
    /// Pipeline/config version string stored in and checked against `state.json`.
    pub pipeline_version: String,
    /// Minimum weighted-Jaccard similarity score required to emit duplicate suggestions.
    pub duplicate_threshold: f64,
    /// Maximum duplicate suggestions emitted per issue.
    pub max_duplicate_suggestions: usize,
    /// Thresholds applied during verification and human-review routing.
    pub verification: VerificationPolicy,
    /// Output formats generated during the report stage.
    pub report_formats: Vec<ReportFormat>,
    /// Worker thread count for classification (`1` = sequential, `0` = auto up to 64).
    pub jobs: usize,
}

impl Default for PipelinePolicy {
    fn default() -> Self {
        Self {
            pipeline_version: PIPELINE_VERSION.to_string(),
            duplicate_threshold: DUPLICATE_THRESHOLD,
            max_duplicate_suggestions: MAX_DUPLICATE_SUGGESTIONS,
            verification: VerificationPolicy::default(),
            report_formats: DEFAULT_REPORT_FORMATS.to_vec(),
            jobs: 1,
        }
    }
}

impl PipelinePolicy {
    /// Build a [`PipelinePolicy`] from loaded configuration.
    pub fn from_config(config: &Config) -> Self {
        let report_formats = config
            .report
            .resolved_formats()
            .unwrap_or_else(|_| DEFAULT_REPORT_FORMATS.to_vec());
        Self {
            pipeline_version: config.pipeline_version(),
            duplicate_threshold: config.duplicates.threshold,
            max_duplicate_suggestions: config.duplicates.max_suggestions,
            verification: VerificationPolicy::from_config(config),
            report_formats,
            jobs: resolve_jobs(config.performance.jobs),
        }
    }
}

/// Exit code returned when a run stops early due to `--fail-after`.
pub const INTERRUPT_EXIT_CODE: u8 = 75;

/// Default wait duration when a rate-limit response omits `Retry-After` and `X-RateLimit-Reset`.
pub const DEFAULT_RATE_LIMIT_FALLBACK_WAIT: Duration = Duration::from_secs(60);

/// Maximum duration for any single rate-limit sleep in watch mode.
pub const MAX_RATE_LIMIT_WAIT: Duration = Duration::from_secs(15 * 60);

/// Sleep slice used by [`SystemClock`] so cooperative stop flags are observed promptly.
const SYSTEM_SLEEP_SLICE: Duration = Duration::from_millis(200);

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
// Preserve unboxed `MorningReport`/`WrittenReports` fields for public API compatibility.
#[allow(clippy::large_enum_variant)]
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

/// Configuration for [`run_watch`] / [`run_watch_with_clock`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchConfig {
    /// Delay between completed cycles.
    pub interval: Duration,
    /// Optional total duration bound for the watch session.
    pub duration: Option<Duration>,
    /// Optional maximum number of completed cycles.
    pub cycles: Option<usize>,
    /// Fallback wait when a rate-limit error does not specify a retry duration.
    pub rate_limit_fallback_wait: Duration,
    /// Upper bound on any single rate-limit sleep.
    pub max_rate_limit_wait: Duration,
}

impl WatchConfig {
    /// Build a watch configuration with default rate-limit retry bounds.
    pub fn new(interval: Duration, duration: Option<Duration>, cycles: Option<usize>) -> Self {
        Self {
            interval,
            duration,
            cycles,
            rate_limit_fallback_wait: DEFAULT_RATE_LIMIT_FALLBACK_WAIT,
            max_rate_limit_wait: MAX_RATE_LIMIT_WAIT,
        }
    }
}

/// Reason a watch loop terminated normally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchStopReason {
    /// Reached the configured `--cycles` bound.
    CyclesCompleted,
    /// Reached or exceeded the configured `--duration` bound.
    DurationReached,
    /// Cooperative stop signal (e.g. Ctrl+C) requested shutdown.
    Cancelled,
}

impl WatchStopReason {
    /// Short human-readable description for summaries.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CyclesCompleted => "cycles_completed",
            Self::DurationReached => "duration_reached",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Aggregate statistics across a watch session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WatchStats {
    pub cycles_completed: usize,
    pub total_processed: usize,
    pub total_reused: usize,
    pub total_duplicates_recomputed: usize,
    pub rate_limit_retries: usize,
    pub last_issues_fetched: usize,
    pub last_suggested: usize,
    pub last_needs_review: usize,
    pub last_skipped: usize,
    pub last_duplicate_suggestions: usize,
    pub elapsed: Duration,
}

/// Result of executing a watch session.
#[derive(Debug, Clone)]
// Preserve unboxed `MorningReport`/`WrittenReports` fields for public API compatibility.
#[allow(clippy::large_enum_variant)]
pub enum WatchOutcome {
    /// Watch loop stopped cleanly due to `--cycles`, `--duration`, or cancellation.
    Completed {
        reason: WatchStopReason,
        stats: WatchStats,
        last_report: Option<MorningReport>,
        last_written: Option<WrittenReports>,
    },
    /// A cycle stopped early due to `--fail-after` after checkpointing completed work.
    Interrupted {
        cycle: usize,
        stats: RunStats,
        watch_stats: WatchStats,
        reason: String,
    },
}

/// Monotonic clock and sleep abstraction for deterministic watch-loop testing.
pub trait WatchClock {
    /// Return monotonic elapsed duration from an arbitrary origin.
    fn now(&self) -> Duration;

    /// Sleep for `duration`, returning `true` if interrupted early by a stop request.
    fn sleep(&mut self, duration: Duration) -> bool;

    /// Return `true` if a cooperative stop signal was requested.
    fn should_stop(&self) -> bool {
        false
    }
}

/// Production [`WatchClock`] backed by [`Instant`] and [`thread::sleep`].
#[derive(Debug, Clone)]
pub struct SystemClock {
    origin: Instant,
    stop_flag: Option<Arc<AtomicBool>>,
}

impl SystemClock {
    /// Create a system clock with no external stop flag.
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
            stop_flag: None,
        }
    }

    /// Create a system clock that checks `stop_flag` during loops and sleeps.
    pub fn with_stop_flag(stop_flag: Arc<AtomicBool>) -> Self {
        Self {
            origin: Instant::now(),
            stop_flag: Some(stop_flag),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl WatchClock for SystemClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    fn sleep(&mut self, duration: Duration) -> bool {
        let mut remaining = duration;
        while !remaining.is_zero() {
            if self.should_stop() {
                return true;
            }
            let slice = remaining.min(SYSTEM_SLEEP_SLICE);
            thread::sleep(slice);
            remaining = remaining.saturating_sub(slice);
        }
        self.should_stop()
    }

    fn should_stop(&self) -> bool {
        self.stop_flag
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }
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

/// Stage 3 (configured): Compute duplicate suggestions with explicit threshold and cap.
pub fn stage_duplicates_with_threshold(
    issue: &Issue,
    earlier_issues: &[&Issue],
    threshold: f64,
    max_per_issue: usize,
) -> Vec<DuplicateSuggestion> {
    suggest_duplicates_for_issue_with_threshold(issue, earlier_issues, threshold, max_per_issue)
}

/// Stage 3 (indexed): Compute duplicate suggestions using an incremental [`DuplicateIndex`].
pub fn stage_duplicates_indexed(
    issue: &Issue,
    index: &DuplicateIndex,
    threshold: f64,
    max_per_issue: usize,
) -> Vec<DuplicateSuggestion> {
    index.suggest(issue, threshold, max_per_issue)
}

/// Stage 4: Verify classification and duplicate suggestions for a single issue.
pub fn stage_verify(
    issue: &Issue,
    analysis: &IssueAnalysis,
    issues_by_number: &BTreeMap<u64, &Issue>,
) -> VerifiedIssue {
    verify_issue(issue, analysis, issues_by_number)
}

/// Stage 4 (configured): Verify classification and duplicate suggestions using `policy`.
pub fn stage_verify_with_policy(
    issue: &Issue,
    analysis: &IssueAnalysis,
    issues_by_number: &BTreeMap<u64, &Issue>,
    policy: &VerificationPolicy,
) -> VerifiedIssue {
    verify_issue_with_policy(issue, analysis, issues_by_number, policy)
}

/// Stage 5: Build and write deterministic morning reports to `out_dir` using the default formats.
pub fn stage_report(
    source_label: &str,
    verified: &[VerifiedIssue],
    out_dir: &Path,
) -> Result<(MorningReport, WrittenReports), ReportError> {
    stage_report_with_formats(source_label, verified, out_dir, &DEFAULT_REPORT_FORMATS)
}

/// Stage 5 (configured): Build and write deterministic morning reports in the selected `formats`.
pub fn stage_report_with_formats(
    source_label: &str,
    verified: &[VerifiedIssue],
    out_dir: &Path,
    formats: &[ReportFormat],
) -> Result<(MorningReport, WrittenReports), ReportError> {
    let report = MorningReport::from_verified(source_label, verified);
    let written = write_reports_with_formats(out_dir, &report, formats)?;
    Ok((report, written))
}

/// Execute intake followed by the checkpointed `classify -> duplicates -> verify -> report` stages.
pub fn run_with_source<C: Classifier + ?Sized>(
    config: &PipelineConfig<'_>,
    source: &dyn IssueSource,
    request: &FetchRequest,
    classifier: &C,
) -> Result<PipelineOutcome, TriageError> {
    run_with_source_and_policy(
        config,
        source,
        request,
        classifier,
        &PipelinePolicy::default(),
    )
}

/// Execute intake followed by the checkpointed pipeline using an explicit [`PipelinePolicy`].
pub fn run_with_source_and_policy<C: Classifier + ?Sized>(
    config: &PipelineConfig<'_>,
    source: &dyn IssueSource,
    request: &FetchRequest,
    classifier: &C,
    policy: &PipelinePolicy,
) -> Result<PipelineOutcome, TriageError> {
    let fetch_result = stage_intake(source, request)?;
    run_pipeline_with_policy(config, &fetch_result, classifier, policy)
}

/// Execute the checkpointed `classify -> duplicates -> verify -> report` pipeline
/// over an already-fetched [`FetchResult`] using default policy thresholds.
pub fn run_pipeline<C: Classifier + ?Sized>(
    config: &PipelineConfig<'_>,
    fetch_result: &FetchResult,
    classifier: &C,
) -> Result<PipelineOutcome, TriageError> {
    run_pipeline_with_policy(config, fetch_result, classifier, &PipelinePolicy::default())
}

/// Execute the checkpointed `classify -> duplicates -> verify -> report` pipeline
/// over an already-fetched [`FetchResult`] using an explicit [`PipelinePolicy`].
pub fn run_pipeline_with_policy<C: Classifier + ?Sized>(
    config: &PipelineConfig<'_>,
    fetch_result: &FetchResult,
    classifier: &C,
    policy: &PipelinePolicy,
) -> Result<PipelineOutcome, TriageError> {
    let store = StateStore::new(config.state_dir);
    let prepared = prepare_pipeline_run(&store, config, fetch_result, policy)?;
    finish_pipeline_run(&store, config, prepared, classifier, policy, None)
}

/// Execute the checkpointed pipeline with optional parallel classification.
///
/// When `resolve_jobs(policy.jobs) > 1` and `config.fail_after` is `None`,
/// issues requiring a fresh classification (new issues or changed `content_hash`)
/// are classified concurrently using a bounded `std::thread::scope` worker pool.
/// Checkpoint writes, duplicate indexing, verification, and report generation
/// still execute sequentially in ascending issue-number order, producing output
/// byte-identical to [`run_pipeline_with_policy`].
pub fn run_pipeline_with_policy_parallel<C: Classifier + Sync + ?Sized>(
    config: &PipelineConfig<'_>,
    fetch_result: &FetchResult,
    classifier: &C,
    policy: &PipelinePolicy,
) -> Result<PipelineOutcome, TriageError> {
    let store = StateStore::new(config.state_dir);
    let prepared = prepare_pipeline_run(&store, config, fetch_result, policy)?;
    let effective_jobs = resolve_jobs(policy.jobs);
    let preclassified = if effective_jobs > 1 && config.fail_after.is_none() {
        Some(preclassify_parallel(
            &prepared.ordered,
            &prepared.content_hashes,
            &prepared.snapshot,
            classifier,
            effective_jobs,
        ))
    } else {
        None
    };
    finish_pipeline_run(&store, config, prepared, classifier, policy, preclassified)
}

struct PreparedRun<'a> {
    snapshot: StateSnapshot,
    resumed: bool,
    metadata_changed: bool,
    ordered: Vec<&'a Issue>,
    content_hashes: Vec<String>,
}

fn prepare_pipeline_run<'a>(
    store: &StateStore,
    config: &PipelineConfig<'_>,
    fetch_result: &'a FetchResult,
    policy: &PipelinePolicy,
) -> Result<PreparedRun<'a>, TriageError> {
    let (mut snapshot, resumed) = match store
        .load_if_exists_with_pipeline_version(config.source_fingerprint, &policy.pipeline_version)?
    {
        Some(existing) => (existing, true),
        None => (
            StateSnapshot::new_with_pipeline_version(
                config.source_fingerprint,
                &policy.pipeline_version,
            ),
            false,
        ),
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

    let content_hashes: Vec<String> = ordered
        .iter()
        .map(|issue| compute_content_hash(issue))
        .collect();

    Ok(PreparedRun {
        snapshot,
        resumed,
        metadata_changed,
        ordered,
        content_hashes,
    })
}

fn preclassify_parallel<C: Classifier + Sync + ?Sized>(
    ordered: &[&Issue],
    content_hashes: &[String],
    snapshot: &StateSnapshot,
    classifier: &C,
    jobs: usize,
) -> Vec<Option<Classification>> {
    let mut collected: Vec<Option<Classification>> = vec![None; ordered.len()];
    let mut seen_hashes: HashMap<u64, &str> = HashMap::with_capacity(ordered.len());
    let mut needed: Vec<usize> = Vec::new();

    for (idx, &issue) in ordered.iter().enumerate() {
        let hash = content_hashes[idx].as_str();
        let matches_existing = seen_hashes.get(&issue.number).map_or_else(
            || {
                snapshot
                    .issues
                    .get(&issue.number)
                    .is_some_and(|rec| rec.content_hash == hash)
            },
            |&prev_hash| prev_hash == hash,
        );
        if !matches_existing {
            needed.push(idx);
        }
        seen_hashes.insert(issue.number, hash);
    }

    if needed.is_empty() {
        return collected;
    }
    if needed.len() == 1 || jobs <= 1 {
        for &idx in &needed {
            collected[idx] = Some(stage_classify(ordered[idx], classifier));
        }
        return collected;
    }

    let worker_count = jobs.min(needed.len());
    let next_task = AtomicUsize::new(0);
    let mut worker_results: Vec<Vec<(usize, Classification)>> = Vec::with_capacity(worker_count);

    thread::scope(|scope| {
        let handles: Vec<_> = (0..worker_count)
            .map(|_| {
                let next_task = &next_task;
                let needed = &needed;
                scope.spawn(move || {
                    let mut local = Vec::new();
                    loop {
                        let pos = next_task.fetch_add(1, Ordering::Relaxed);
                        if pos >= needed.len() {
                            break;
                        }
                        let idx = needed[pos];
                        local.push((idx, stage_classify(ordered[idx], classifier)));
                    }
                    local
                })
            })
            .collect();

        for handle in handles {
            match handle.join() {
                Ok(local) => worker_results.push(local),
                Err(payload) => std::panic::resume_unwind(payload),
            }
        }
    });

    for local in worker_results {
        for (idx, classification) in local {
            collected[idx] = Some(classification);
        }
    }

    collected
}

fn finish_pipeline_run<C: Classifier + ?Sized>(
    store: &StateStore,
    config: &PipelineConfig<'_>,
    prepared: PreparedRun<'_>,
    classifier: &C,
    policy: &PipelinePolicy,
    mut preclassified: Option<Vec<Option<Classification>>>,
) -> Result<PipelineOutcome, TriageError> {
    let PreparedRun {
        mut snapshot,
        resumed,
        metadata_changed,
        ordered,
        content_hashes,
    } = prepared;

    let issues_by_number: BTreeMap<u64, &Issue> =
        ordered.iter().map(|issue| (issue.number, *issue)).collect();

    let mut duplicate_index = DuplicateIndex::new();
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
                let duplicate_suggestions = stage_duplicates_indexed(
                    issue,
                    &duplicate_index,
                    policy.duplicate_threshold,
                    policy.max_duplicate_suggestions,
                );
                let analysis = IssueAnalysis {
                    classification: record.classification.clone(),
                    duplicates: duplicate_suggestions.clone(),
                };
                let verified = stage_verify_with_policy(
                    issue,
                    &analysis,
                    &issues_by_number,
                    &policy.verification,
                );

                let updated_record = IssueRecord {
                    number: issue.number,
                    content_hash: content_hash.clone(),
                    basis_hash,
                    classification: record.classification,
                    duplicate_suggestions,
                    verified: VerifiedOutcome::from_verified(&verified),
                    issue: Some(issue.clone()),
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

                let classification = preclassified
                    .as_mut()
                    .and_then(|slots| slots[idx].take())
                    .unwrap_or_else(|| stage_classify(issue, classifier));
                let duplicate_suggestions = stage_duplicates_indexed(
                    issue,
                    &duplicate_index,
                    policy.duplicate_threshold,
                    policy.max_duplicate_suggestions,
                );
                let analysis = IssueAnalysis {
                    classification: classification.clone(),
                    duplicates: duplicate_suggestions.clone(),
                };
                let verified = stage_verify_with_policy(
                    issue,
                    &analysis,
                    &issues_by_number,
                    &policy.verification,
                );

                let new_record = IssueRecord {
                    number: issue.number,
                    content_hash: content_hash.clone(),
                    basis_hash,
                    classification,
                    duplicate_suggestions,
                    verified: VerifiedOutcome::from_verified(&verified),
                    issue: Some(issue.clone()),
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
        duplicate_index.add(issue);
        earlier_hashes.push((issue.number, content_hash.clone()));
    }

    if !resumed || metadata_changed {
        store.save_snapshot(&snapshot)?;
    }

    let (report, written) = stage_report_with_formats(
        config.source_label,
        &verified_results,
        config.out_dir,
        &policy.report_formats,
    )?;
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

/// Run the checkpointed triage pipeline repeatedly using [`SystemClock`] and default policy.
pub fn run_watch<C: Classifier + ?Sized>(
    config: &PipelineConfig<'_>,
    source: &dyn IssueSource,
    base_request: &FetchRequest,
    watch: &WatchConfig,
    classifier: &C,
) -> Result<WatchOutcome, TriageError> {
    run_watch_with_policy(
        config,
        source,
        base_request,
        watch,
        classifier,
        &PipelinePolicy::default(),
    )
}

/// Run the checkpointed triage pipeline repeatedly using [`SystemClock`] and `policy`.
pub fn run_watch_with_policy<C: Classifier + ?Sized>(
    config: &PipelineConfig<'_>,
    source: &dyn IssueSource,
    base_request: &FetchRequest,
    watch: &WatchConfig,
    classifier: &C,
    policy: &PipelinePolicy,
) -> Result<WatchOutcome, TriageError> {
    let mut clock = SystemClock::new();
    run_watch_with_policy_and_clock(
        config,
        source,
        base_request,
        watch,
        classifier,
        policy,
        &mut clock,
    )
}

/// Run the checkpointed triage pipeline repeatedly using [`SystemClock`], `policy`,
/// and optional parallel classification when `policy.jobs > 1`.
pub fn run_watch_with_policy_parallel<C: Classifier + Sync + ?Sized>(
    config: &PipelineConfig<'_>,
    source: &dyn IssueSource,
    base_request: &FetchRequest,
    watch: &WatchConfig,
    classifier: &C,
    policy: &PipelinePolicy,
) -> Result<WatchOutcome, TriageError> {
    let mut clock = SystemClock::new();
    run_watch_with_policy_and_clock_parallel(
        config,
        source,
        base_request,
        watch,
        classifier,
        policy,
        &mut clock,
    )
}

/// Run the checkpointed triage pipeline repeatedly using a caller-supplied [`WatchClock`]
/// and default policy.
pub fn run_watch_with_clock<C: Classifier + ?Sized, K: WatchClock + ?Sized>(
    config: &PipelineConfig<'_>,
    source: &dyn IssueSource,
    base_request: &FetchRequest,
    watch: &WatchConfig,
    classifier: &C,
    clock: &mut K,
) -> Result<WatchOutcome, TriageError> {
    run_watch_with_policy_and_clock(
        config,
        source,
        base_request,
        watch,
        classifier,
        &PipelinePolicy::default(),
        clock,
    )
}

/// Run the checkpointed triage pipeline repeatedly using a caller-supplied [`WatchClock`]
/// and explicit [`PipelinePolicy`].
///
/// Each cycle reloads the persisted `cursor` (used as `since`) and `etag` from
/// `state.json`, merges returned issues into the known issue map so incremental
/// cursor queries and HTTP 304 responses never drop previously seen issues from
/// reports or duplicate checks, runs the checkpointed pipeline, and appends
/// `cycle_started` / `cycle_completed` events to `log.jsonl`.
///
/// Rate-limit errors from intake are logged as `rate_limited` events, slept for
/// at most `max_rate_limit_wait` and the remaining `--duration`, and retried.
pub fn run_watch_with_policy_and_clock<C: Classifier + ?Sized, K: WatchClock + ?Sized>(
    config: &PipelineConfig<'_>,
    source: &dyn IssueSource,
    base_request: &FetchRequest,
    watch: &WatchConfig,
    classifier: &C,
    policy: &PipelinePolicy,
    clock: &mut K,
) -> Result<WatchOutcome, TriageError> {
    run_watch_inner(
        config,
        source,
        base_request,
        watch,
        classifier,
        policy,
        clock,
        run_pipeline_with_policy,
    )
}

/// Parallel-classification variant of [`run_watch_with_policy_and_clock`].
pub fn run_watch_with_policy_and_clock_parallel<
    C: Classifier + Sync + ?Sized,
    K: WatchClock + ?Sized,
>(
    config: &PipelineConfig<'_>,
    source: &dyn IssueSource,
    base_request: &FetchRequest,
    watch: &WatchConfig,
    classifier: &C,
    policy: &PipelinePolicy,
    clock: &mut K,
) -> Result<WatchOutcome, TriageError> {
    run_watch_inner(
        config,
        source,
        base_request,
        watch,
        classifier,
        policy,
        clock,
        run_pipeline_with_policy_parallel,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_watch_inner<C, K, F>(
    config: &PipelineConfig<'_>,
    source: &dyn IssueSource,
    base_request: &FetchRequest,
    watch: &WatchConfig,
    classifier: &C,
    policy: &PipelinePolicy,
    clock: &mut K,
    run_once: F,
) -> Result<WatchOutcome, TriageError>
where
    C: Classifier + ?Sized,
    K: WatchClock + ?Sized,
    F: Fn(
        &PipelineConfig<'_>,
        &FetchResult,
        &C,
        &PipelinePolicy,
    ) -> Result<PipelineOutcome, TriageError>,
{
    let store = StateStore::new(config.state_dir);
    let started = clock.now();
    let mut known_issues: BTreeMap<u64, Issue> = BTreeMap::new();
    let mut seed_loaded = false;
    let mut watch_stats = WatchStats::default();
    let mut last_report: Option<MorningReport> = None;
    let mut last_written: Option<WrittenReports> = None;
    let mut cycle = 0usize;

    let stop_reason = loop {
        if clock.should_stop() {
            break WatchStopReason::Cancelled;
        }
        if let Some(limit) = watch.cycles {
            if watch_stats.cycles_completed >= limit {
                break WatchStopReason::CyclesCompleted;
            }
        }
        if let Some(total_duration) = watch.duration {
            if watch_stats.cycles_completed > 0
                && clock.now().saturating_sub(started) >= total_duration
            {
                break WatchStopReason::DurationReached;
            }
        }

        cycle += 1;
        let existing_snapshot = store.load_if_exists_with_pipeline_version(
            config.source_fingerprint,
            &policy.pipeline_version,
        )?;
        let can_use_cursor = if let Some(snapshot) = existing_snapshot.as_ref() {
            if !seed_loaded {
                for (&number, record) in &snapshot.issues {
                    if let Some(issue) = &record.issue {
                        known_issues.insert(number, issue.clone());
                    }
                }
                seed_loaded = true;
            }
            // Only narrow with persisted cursor when every stored record retains its issue
            // payload, otherwise a legacy state file would drop earlier issues from reports.
            snapshot
                .issues
                .values()
                .all(|record| record.issue.is_some())
        } else {
            seed_loaded = true;
            false
        };

        let persisted_cursor = existing_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.cursor.clone());
        let persisted_etag = existing_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.etag.clone());

        let cycle_request = FetchRequest {
            since: if can_use_cursor {
                persisted_cursor
                    .clone()
                    .or_else(|| base_request.since.clone())
            } else {
                base_request.since.clone()
            },
            etag: if can_use_cursor {
                persisted_etag.clone()
            } else {
                base_request.etag.clone()
            },
            max_issues: base_request.max_issues,
        };

        store.append_log(&LogEvent::cycle_started(cycle, config.source_fingerprint))?;

        let fetch_result = loop {
            match stage_intake(source, &cycle_request) {
                Ok(result) => break Some(result),
                Err(IntakeError::RateLimited {
                    status,
                    wait,
                    message,
                    ..
                }) => {
                    let requested = wait.unwrap_or(watch.rate_limit_fallback_wait);
                    let mut capped = false;
                    let mut effective = if requested > watch.max_rate_limit_wait {
                        capped = true;
                        watch.max_rate_limit_wait
                    } else {
                        requested
                    };

                    let mut out_of_time = false;
                    if let Some(total_duration) = watch.duration {
                        let elapsed = clock.now().saturating_sub(started);
                        let remaining = total_duration.saturating_sub(elapsed);
                        if remaining.is_zero() {
                            effective = Duration::ZERO;
                            capped = true;
                            out_of_time = true;
                        } else if effective > remaining {
                            effective = remaining;
                            capped = true;
                        }
                    }

                    store.append_log(&LogEvent::rate_limited(
                        cycle,
                        status,
                        wait.map(duration_to_ms_u64),
                        duration_to_ms_u64(effective),
                        capped,
                        message,
                    ))?;

                    if out_of_time {
                        break None;
                    }

                    watch_stats.rate_limit_retries += 1;
                    if clock.sleep(effective) {
                        watch_stats.elapsed = clock.now().saturating_sub(started);
                        return Ok(WatchOutcome::Completed {
                            reason: WatchStopReason::Cancelled,
                            stats: watch_stats,
                            last_report,
                            last_written,
                        });
                    }
                    if let Some(total_duration) = watch.duration {
                        if clock.now().saturating_sub(started) >= total_duration {
                            break None;
                        }
                    }
                }
                Err(err) => return Err(TriageError::Intake(err)),
            }
        };

        let Some(fetch_result) = fetch_result else {
            break WatchStopReason::DurationReached;
        };

        if !fetch_result.not_modified {
            for issue in &fetch_result.issues {
                known_issues.insert(issue.number, issue.clone());
            }
        }

        let merged_fetch = FetchResult {
            issues: known_issues.values().cloned().collect(),
            cursor: fetch_result.cursor.clone().or(persisted_cursor),
            etag: fetch_result.etag.clone().or(persisted_etag),
            not_modified: fetch_result.not_modified,
        };

        match run_once(config, &merged_fetch, classifier, policy)? {
            PipelineOutcome::Completed {
                stats,
                report,
                written,
            } => {
                watch_stats.cycles_completed += 1;
                watch_stats.total_processed += stats.processed;
                watch_stats.total_reused += stats.reused;
                watch_stats.total_duplicates_recomputed += stats.duplicates_recomputed;
                watch_stats.last_issues_fetched = report.summary.issues_fetched;
                watch_stats.last_suggested = report.summary.suggested;
                watch_stats.last_needs_review = report.summary.needs_review;
                watch_stats.last_skipped = report.summary.skipped;
                watch_stats.last_duplicate_suggestions = report.summary.duplicate_suggestions;

                store.append_log(&LogEvent::cycle_completed(
                    cycle,
                    stats.issues_fetched,
                    stats.processed,
                    stats.reused,
                    stats.duplicates_recomputed,
                    fetch_result.not_modified,
                ))?;

                last_report = Some(report);
                last_written = Some(written);
            }
            PipelineOutcome::Interrupted { stats, reason } => {
                watch_stats.elapsed = clock.now().saturating_sub(started);
                return Ok(WatchOutcome::Interrupted {
                    cycle,
                    stats,
                    watch_stats,
                    reason,
                });
            }
        }

        if let Some(limit) = watch.cycles {
            if watch_stats.cycles_completed >= limit {
                break WatchStopReason::CyclesCompleted;
            }
        }
        if clock.should_stop() {
            break WatchStopReason::Cancelled;
        }
        if let Some(total_duration) = watch.duration {
            let elapsed = clock.now().saturating_sub(started);
            let remaining = total_duration.saturating_sub(elapsed);
            if remaining <= watch.interval {
                break WatchStopReason::DurationReached;
            }
        }

        if clock.sleep(watch.interval) {
            break WatchStopReason::Cancelled;
        }
    };

    watch_stats.elapsed = clock.now().saturating_sub(started);
    Ok(WatchOutcome::Completed {
        reason: stop_reason,
        stats: watch_stats,
        last_report,
        last_written,
    })
}

fn duration_to_ms_u64(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::classify::RuleClassifier;
    use crate::intake::fixture::FixtureSource;
    use crate::state::STATE_FILE;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock ok")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "night-shift-pipeline-test-{label}-{}-{nanos}-{seq}",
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

    struct FakeClock {
        now: Duration,
        sleeps: Vec<Duration>,
        stop_after_sleeps: Option<usize>,
        stopped: bool,
    }

    impl FakeClock {
        fn new() -> Self {
            Self {
                now: Duration::ZERO,
                sleeps: Vec::new(),
                stop_after_sleeps: None,
                stopped: false,
            }
        }
    }

    impl WatchClock for FakeClock {
        fn now(&self) -> Duration {
            self.now
        }

        fn sleep(&mut self, duration: Duration) -> bool {
            self.sleeps.push(duration);
            self.now += duration;
            if let Some(limit) = self.stop_after_sleeps {
                if self.sleeps.len() >= limit {
                    self.stopped = true;
                    return true;
                }
            }
            false
        }

        fn should_stop(&self) -> bool {
            self.stopped
        }
    }

    struct ScriptedSource {
        responses: RefCell<VecDeque<Result<FetchResult, IntakeError>>>,
        requests: RefCell<Vec<FetchRequest>>,
    }

    impl ScriptedSource {
        fn new(responses: Vec<Result<FetchResult, IntakeError>>) -> Self {
            Self {
                responses: RefCell::new(responses.into()),
                requests: RefCell::new(Vec::new()),
            }
        }

        fn requests(&self) -> Vec<FetchRequest> {
            self.requests.borrow().clone()
        }
    }

    impl IssueSource for ScriptedSource {
        fn fetch(&self, request: &FetchRequest) -> Result<FetchResult, IntakeError> {
            self.requests.borrow_mut().push(request.clone());
            self.responses
                .borrow_mut()
                .pop_front()
                .expect("scripted source has a response")
        }
    }

    fn sample_issue(number: u64, title: &str, updated_at: &str) -> Issue {
        Issue {
            number,
            title: title.to_string(),
            body: "Crash happens when saving report.".to_string(),
            state: "open".to_string(),
            author: "tester".to_string(),
            labels: vec!["bug".to_string()],
            created_at: "2026-01-15T01:00:00Z".to_string(),
            updated_at: updated_at.to_string(),
            comments: 0,
            html_url: format!("https://github.com/example/repo/issues/{number}"),
        }
    }

    #[test]
    fn watch_stops_after_configured_cycles_without_trailing_sleep() {
        let temp = TempDir::new("watch-cycles");
        let state_dir = temp.path.join("state");
        let out_dir = temp.path.join("out");
        let config = PipelineConfig {
            source_label: "scripted example/repo",
            source_fingerprint: "github:example/repo",
            state_dir: &state_dir,
            out_dir: &out_dir,
            fail_after: None,
        };
        let watch = WatchConfig::new(Duration::from_secs(30), None, Some(2));
        let source = ScriptedSource::new(vec![
            Ok(FetchResult {
                issues: vec![sample_issue(1, "Crash on save", "2026-01-15T02:00:00Z")],
                cursor: Some("2026-01-15T02:00:00Z".to_string()),
                etag: Some("\"etag-1\"".to_string()),
                not_modified: false,
            }),
            Ok(FetchResult {
                issues: Vec::new(),
                cursor: Some("2026-01-15T02:00:00Z".to_string()),
                etag: Some("\"etag-1\"".to_string()),
                not_modified: true,
            }),
        ]);
        let mut clock = FakeClock::new();

        let outcome = run_watch_with_clock(
            &config,
            &source,
            &FetchRequest::default(),
            &watch,
            &RuleClassifier::new(),
            &mut clock,
        )
        .expect("watch succeeds");

        match outcome {
            WatchOutcome::Completed { reason, stats, .. } => {
                assert_eq!(reason, WatchStopReason::CyclesCompleted);
                assert_eq!(stats.cycles_completed, 2);
                assert_eq!(stats.total_processed, 1);
                assert_eq!(stats.total_reused, 1);
                assert_eq!(stats.last_issues_fetched, 1);
                assert_eq!(stats.elapsed, Duration::from_secs(30));
            }
            WatchOutcome::Interrupted { .. } => panic!("expected completion"),
        }

        // Only one sleep between cycle 1 and cycle 2; no trailing sleep after cycle 2.
        assert_eq!(clock.sleeps, vec![Duration::from_secs(30)]);

        // Cycle 2 must send persisted cursor and ETag from state.json.
        let reqs = source.requests();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].since, None);
        assert_eq!(reqs[0].etag, None);
        assert_eq!(reqs[1].since.as_deref(), Some("2026-01-15T02:00:00Z"));
        assert_eq!(reqs[1].etag.as_deref(), Some("\"etag-1\""));
    }

    #[test]
    fn watch_stops_when_duration_bound_is_reached() {
        let temp = TempDir::new("watch-duration");
        let state_dir = temp.path.join("state");
        let out_dir = temp.path.join("out");
        let config = PipelineConfig {
            source_label: "scripted example/repo",
            source_fingerprint: "github:example/repo",
            state_dir: &state_dir,
            out_dir: &out_dir,
            fail_after: None,
        };
        let watch = WatchConfig::new(
            Duration::from_secs(40),
            Some(Duration::from_secs(100)),
            None,
        );
        let source = ScriptedSource::new(vec![
            Ok(FetchResult {
                issues: vec![sample_issue(1, "Crash 1", "2026-01-15T02:00:00Z")],
                cursor: Some("2026-01-15T02:00:00Z".to_string()),
                etag: None,
                not_modified: false,
            }),
            Ok(FetchResult {
                issues: Vec::new(),
                cursor: Some("2026-01-15T02:00:00Z".to_string()),
                etag: None,
                not_modified: true,
            }),
            Ok(FetchResult {
                issues: Vec::new(),
                cursor: Some("2026-01-15T02:00:00Z".to_string()),
                etag: None,
                not_modified: true,
            }),
        ]);
        let mut clock = FakeClock::new();

        let outcome = run_watch_with_clock(
            &config,
            &source,
            &FetchRequest::default(),
            &watch,
            &RuleClassifier::new(),
            &mut clock,
        )
        .expect("watch succeeds");

        match outcome {
            WatchOutcome::Completed { reason, stats, .. } => {
                assert_eq!(reason, WatchStopReason::DurationReached);
                // Runs at t=0s, t=40s, t=80s; stops before sleeping past 100s.
                assert_eq!(stats.cycles_completed, 3);
                assert_eq!(stats.total_processed, 1);
                assert_eq!(stats.total_reused, 2);
                assert_eq!(stats.elapsed, Duration::from_secs(80));
            }
            WatchOutcome::Interrupted { .. } => panic!("expected completion"),
        }
        assert_eq!(
            clock.sleeps,
            vec![Duration::from_secs(40), Duration::from_secs(40)]
        );
    }

    #[test]
    fn watch_retries_after_rate_limit_and_logs_wait() {
        let temp = TempDir::new("watch-ratelimit");
        let state_dir = temp.path.join("state");
        let out_dir = temp.path.join("out");
        let config = PipelineConfig {
            source_label: "scripted example/repo",
            source_fingerprint: "github:example/repo",
            state_dir: &state_dir,
            out_dir: &out_dir,
            fail_after: None,
        };
        let watch = WatchConfig::new(
            Duration::from_secs(60),
            Some(Duration::from_secs(120)),
            Some(1),
        );
        let source = ScriptedSource::new(vec![
            Err(IntakeError::RateLimited {
                status: 429,
                wait: Some(Duration::from_secs(30)),
                retry_after_secs: Some(30),
                reset_at_epoch: None,
                message: "secondary rate limit".to_string(),
            }),
            Ok(FetchResult {
                issues: vec![sample_issue(
                    10,
                    "Crash after retry",
                    "2026-01-15T03:00:00Z",
                )],
                cursor: Some("2026-01-15T03:00:00Z".to_string()),
                etag: None,
                not_modified: false,
            }),
        ]);
        let mut clock = FakeClock::new();

        let outcome = run_watch_with_clock(
            &config,
            &source,
            &FetchRequest::default(),
            &watch,
            &RuleClassifier::new(),
            &mut clock,
        )
        .expect("watch recovers from rate limit");

        match outcome {
            WatchOutcome::Completed { reason, stats, .. } => {
                assert_eq!(reason, WatchStopReason::CyclesCompleted);
                assert_eq!(stats.cycles_completed, 1);
                assert_eq!(stats.rate_limit_retries, 1);
                assert_eq!(stats.total_processed, 1);
                assert_eq!(stats.elapsed, Duration::from_secs(30));
            }
            WatchOutcome::Interrupted { .. } => panic!("expected completion"),
        }
        assert_eq!(clock.sleeps, vec![Duration::from_secs(30)]);

        let events = StateStore::new(&state_dir).read_log().expect("read log");
        let rate_event = events
            .iter()
            .find(|ev| matches!(ev, LogEvent::RateLimited { .. }))
            .expect("rate_limited event logged");
        assert!(matches!(
            rate_event,
            LogEvent::RateLimited {
                cycle: 1,
                status: 429,
                requested_wait_ms: Some(30_000),
                wait_ms: 30_000,
                capped: false,
                ..
            }
        ));
    }

    #[test]
    fn watch_caps_rate_limit_wait_by_max_and_remaining_duration() {
        // Case 1: No duration limit, server requests 2h -> capped to MAX_RATE_LIMIT_WAIT (15m).
        let temp_cap = TempDir::new("watch-rl-cap");
        let state_cap = temp_cap.path.join("state");
        let out_cap = temp_cap.path.join("out");
        let config_cap = PipelineConfig {
            source_label: "scripted example/repo",
            source_fingerprint: "github:example/repo",
            state_dir: &state_cap,
            out_dir: &out_cap,
            fail_after: None,
        };
        let watch_cap = WatchConfig::new(Duration::from_secs(60), None, Some(1));
        let source_cap = ScriptedSource::new(vec![
            Err(IntakeError::RateLimited {
                status: 403,
                wait: Some(Duration::from_secs(7200)),
                retry_after_secs: None,
                reset_at_epoch: None,
                message: "primary rate limit".to_string(),
            }),
            Ok(FetchResult {
                issues: vec![sample_issue(1, "Recovered", "2026-01-15T03:00:00Z")],
                cursor: Some("2026-01-15T03:00:00Z".to_string()),
                etag: None,
                not_modified: false,
            }),
        ]);
        let mut clock_cap = FakeClock::new();
        run_watch_with_clock(
            &config_cap,
            &source_cap,
            &FetchRequest::default(),
            &watch_cap,
            &RuleClassifier::new(),
            &mut clock_cap,
        )
        .expect("watch succeeds");
        assert_eq!(clock_cap.sleeps, vec![MAX_RATE_LIMIT_WAIT]);
        let events_cap = StateStore::new(&state_cap).read_log().unwrap();
        assert!(events_cap.iter().any(|ev| matches!(
            ev,
            LogEvent::RateLimited {
                requested_wait_ms: Some(7_200_000),
                wait_ms: 900_000,
                capped: true,
                ..
            }
        )));

        // Case 2: Duration is 20s, server asks for 60s -> bounded to 20s and exits cleanly.
        let temp_rem = TempDir::new("watch-rl-rem");
        let state_rem = temp_rem.path.join("state");
        let out_rem = temp_rem.path.join("out");
        let config_rem = PipelineConfig {
            source_label: "scripted example/repo",
            source_fingerprint: "github:example/repo",
            state_dir: &state_rem,
            out_dir: &out_rem,
            fail_after: None,
        };
        let watch_rem =
            WatchConfig::new(Duration::from_secs(5), Some(Duration::from_secs(20)), None);
        let source_rem = ScriptedSource::new(vec![Err(IntakeError::RateLimited {
            status: 429,
            wait: Some(Duration::from_secs(60)),
            retry_after_secs: Some(60),
            reset_at_epoch: None,
            message: "rate limited".to_string(),
        })]);
        let mut clock_rem = FakeClock::new();
        let outcome = run_watch_with_clock(
            &config_rem,
            &source_rem,
            &FetchRequest::default(),
            &watch_rem,
            &RuleClassifier::new(),
            &mut clock_rem,
        )
        .expect("watch exits cleanly at duration");
        assert!(matches!(
            outcome,
            WatchOutcome::Completed {
                reason: WatchStopReason::DurationReached,
                ..
            }
        ));
        assert_eq!(clock_rem.sleeps, vec![Duration::from_secs(20)]);
        assert_eq!(source_rem.requests().len(), 1);
        let events_rem = StateStore::new(&state_rem).read_log().unwrap();
        assert!(events_rem.iter().any(|ev| matches!(
            ev,
            LogEvent::RateLimited {
                requested_wait_ms: Some(60_000),
                wait_ms: 20_000,
                capped: true,
                ..
            }
        )));
    }

    #[test]
    fn watch_respects_cooperative_stop_signal_during_sleep() {
        let temp = TempDir::new("watch-cancel");
        let state_dir = temp.path.join("state");
        let out_dir = temp.path.join("out");
        let config = PipelineConfig {
            source_label: "scripted example/repo",
            source_fingerprint: "github:example/repo",
            state_dir: &state_dir,
            out_dir: &out_dir,
            fail_after: None,
        };
        let watch = WatchConfig::new(Duration::from_secs(60), None, Some(5));
        let source = ScriptedSource::new(vec![Ok(FetchResult {
            issues: vec![sample_issue(1, "Crash 1", "2026-01-15T02:00:00Z")],
            cursor: Some("2026-01-15T02:00:00Z".to_string()),
            etag: None,
            not_modified: false,
        })]);
        let mut clock = FakeClock::new();
        clock.stop_after_sleeps = Some(1);

        let outcome = run_watch_with_clock(
            &config,
            &source,
            &FetchRequest::default(),
            &watch,
            &RuleClassifier::new(),
            &mut clock,
        )
        .expect("watch cancels cleanly");
        assert!(matches!(
            outcome,
            WatchOutcome::Completed {
                reason: WatchStopReason::Cancelled,
                stats,
                ..
            } if stats.cycles_completed == 1
        ));
    }

    #[test]
    fn watch_reuses_unchanged_fixture_across_cycles_and_keeps_identical_reports() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("issues.json");
        let source = FixtureSource::new(&fixture);
        let temp = TempDir::new("watch-fixture");
        let state_dir = temp.path.join("state");
        let out_dir = temp.path.join("out");
        let config = PipelineConfig {
            source_label: "fixture fixtures/issues.json",
            source_fingerprint: "fixture:fixtures/issues.json",
            state_dir: &state_dir,
            out_dir: &out_dir,
            fail_after: None,
        };
        let watch = WatchConfig::new(Duration::from_secs(10), None, Some(3));
        let mut clock = FakeClock::new();

        let outcome = run_watch_with_clock(
            &config,
            &source,
            &FetchRequest::default(),
            &watch,
            &RuleClassifier::new(),
            &mut clock,
        )
        .expect("watch fixture succeeds");

        match outcome {
            WatchOutcome::Completed { reason, stats, .. } => {
                assert_eq!(reason, WatchStopReason::CyclesCompleted);
                assert_eq!(stats.cycles_completed, 3);
                assert_eq!(stats.total_processed, 6);
                assert_eq!(stats.total_reused, 12);
                assert_eq!(stats.total_duplicates_recomputed, 0);
                assert_eq!(stats.last_issues_fetched, 6);
            }
            WatchOutcome::Interrupted { .. } => panic!("expected completion"),
        }
        assert!(state_dir.join(STATE_FILE).is_file());
    }
}
