//! Durable checkpoint state (`state.json`) and append-only run log (`log.jsonl`).
//!
//! Snapshots are written atomically (serialize -> write temp file in the same
//! directory -> flush -> `sync_all` -> rename over `state.json`) so a crash or
//! simulated interruption never leaves a partial or corrupt snapshot.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::StateError;
use crate::model::{Classification, DuplicateSuggestion, Issue};
use crate::verify::{Status, VerifiedIssue};

/// Schema version embedded in `state.json`.
pub const STATE_SCHEMA_VERSION: u32 = 1;

/// Version identifier for classification rules and duplicate-similarity formula.
///
/// Any change to classification weights, normalization rules, or duplicate
/// scoring should bump this constant so incompatible checkpoints are rejected.
pub const PIPELINE_VERSION: &str = "rules-v1/dup-weighted-jaccard-v1";

/// Filename for the atomic state snapshot inside `--state-dir`.
pub const STATE_FILE: &str = "state.json";

/// Filename for the append-only JSON Lines run log inside `--state-dir`.
pub const LOG_FILE: &str = "log.jsonl";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Build a canonical source fingerprint for a local fixture file.
pub fn fixture_source_fingerprint(path: &Path) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    format!("fixture:{}", canonical.display())
}

/// Build a canonical source fingerprint for a GitHub repository (`owner/name`).
pub fn github_source_fingerprint(repo: &str) -> String {
    format!("github:{repo}")
}

/// Build a canonical source fingerprint for a GitHub repository and API base URL.
///
/// Preserves `github:{repo}` for the default `https://api.github.com` endpoint.
pub fn github_source_fingerprint_with_base(repo: &str, api_base: &str) -> String {
    let trimmed = api_base.trim_end_matches('/');
    if crate::intake::github::is_default_api_base(trimmed) {
        github_source_fingerprint(repo)
    } else {
        format!("github:{trimmed}:{repo}")
    }
}

/// Convert a stored source fingerprint into the human-readable source label
/// used in morning reports and operator listings.
///
/// Fixture fingerprints contain canonicalized paths; Windows verbatim prefixes
/// (`\\?\` and `\\?\UNC\`) are removed so regenerated reports match original
/// `fixture <path>` labels. GitHub Enterprise fingerprints include the custom
/// API base before the repository; only `github <owner/name>` is displayed.
pub fn display_source_label(fingerprint: &str) -> String {
    if let Some(path) = fingerprint.strip_prefix("fixture:") {
        return format!("fixture {}", strip_verbatim_prefix(path));
    }
    if let Some(rest) = fingerprint.strip_prefix("github:") {
        let repo = if rest.starts_with("https://") || rest.starts_with("http://") {
            rest.rsplit_once(':').map(|(_, repo)| repo).unwrap_or(rest)
        } else {
            rest
        };
        return format!("github {repo}");
    }
    fingerprint.to_string()
}

fn strip_verbatim_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

/// Compute the deterministic SHA-256 hex hash of an issue's canonical content.
///
/// Covers `number`, `title`, `body`, `state`, `author`, `labels`, `created_at`,
/// `updated_at`, and `html_url` using length-prefixed framing.
pub fn compute_content_hash(issue: &Issue) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"night-shift:issue-content:v1\0");
    hasher.update(issue.number.to_le_bytes());
    update_str(&mut hasher, &issue.title);
    update_str(&mut hasher, &issue.body);
    update_str(&mut hasher, &issue.state);
    update_str(&mut hasher, &issue.author);
    hasher.update((issue.labels.len() as u64).to_le_bytes());
    for label in &issue.labels {
        update_str(&mut hasher, label);
    }
    update_str(&mut hasher, &issue.created_at);
    update_str(&mut hasher, &issue.updated_at);
    update_str(&mut hasher, &issue.html_url);
    bytes_to_hex(&hasher.finalize())
}

/// Compute the deterministic SHA-256 hex hash over all earlier issues'
/// `(number, content_hash)` pairs used as duplicate-comparison basis.
///
/// Pairs are sorted by `(number, content_hash)` before hashing so the result is
/// independent of input slice order.
pub fn compute_basis_hash(earlier: &[(u64, String)]) -> String {
    let mut sorted: Vec<(u64, &str)> = earlier
        .iter()
        .map(|(number, hash)| (*number, hash.as_str()))
        .collect();
    sorted.sort_unstable();

    let mut hasher = Sha256::new();
    hasher.update(b"night-shift:basis:v1\0");
    hasher.update((sorted.len() as u64).to_le_bytes());
    for (number, hash) in sorted {
        hasher.update(number.to_le_bytes());
        update_str(&mut hasher, hash);
    }
    bytes_to_hex(&hasher.finalize())
}

fn update_str(hasher: &mut Sha256, value: &str) {
    hasher.update((value.len() as u64).to_le_bytes());
    hasher.update(value.as_bytes());
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

/// Return current wall-clock time as Unix epoch seconds.
pub fn current_timestamp_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Stored verification outcome needed to regenerate reports without reclassifying.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerifiedOutcome {
    pub status: Status,
    pub reasons: Vec<String>,
    pub duplicates: Vec<DuplicateSuggestion>,
}

impl VerifiedOutcome {
    /// Extract the storable outcome from a [`VerifiedIssue`].
    pub fn from_verified(verified: &VerifiedIssue) -> Self {
        Self {
            status: verified.status,
            reasons: verified.reasons.clone(),
            duplicates: verified.duplicates.clone(),
        }
    }

    /// Reconstruct a [`VerifiedIssue`] from current intake data and stored classification.
    pub fn into_verified_issue(
        &self,
        issue: &Issue,
        classification: &Classification,
    ) -> VerifiedIssue {
        VerifiedIssue {
            issue: issue.clone(),
            status: self.status,
            classification: classification.clone(),
            duplicates: self.duplicates.clone(),
            reasons: self.reasons.clone(),
        }
    }
}

/// Per-issue checkpoint record stored inside `state.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IssueRecord {
    pub number: u64,
    pub content_hash: String,
    pub basis_hash: String,
    pub classification: Classification,
    pub duplicate_suggestions: Vec<DuplicateSuggestion>,
    pub verified: VerifiedOutcome,
    /// Last-seen normalized issue payload, used to preserve full reports across
    /// incremental cursor fetches and HTTP 304 responses in watch mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<Issue>,
}

/// Durable checkpoint snapshot persisted to `state.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateSnapshot {
    pub schema_version: u32,
    pub pipeline_version: String,
    pub source: String,
    pub cursor: Option<String>,
    pub etag: Option<String>,
    pub issues: BTreeMap<u64, IssueRecord>,
}

impl StateSnapshot {
    /// Create an empty snapshot matching the current schema and default pipeline version.
    pub fn new(source: impl Into<String>) -> Self {
        Self::new_with_pipeline_version(source, PIPELINE_VERSION)
    }

    /// Create an empty snapshot matching the current schema and explicit `pipeline_version`.
    pub fn new_with_pipeline_version(
        source: impl Into<String>,
        pipeline_version: impl Into<String>,
    ) -> Self {
        Self {
            schema_version: STATE_SCHEMA_VERSION,
            pipeline_version: pipeline_version.into(),
            source: source.into(),
            cursor: None,
            etag: None,
            issues: BTreeMap::new(),
        }
    }

    /// Verify that `self` is compatible with the current binary, default pipeline version,
    /// and `expected_source`.
    pub fn validate(&self, path: &Path, expected_source: &str) -> Result<(), StateError> {
        self.validate_with_pipeline_version(path, expected_source, PIPELINE_VERSION)
    }

    /// Verify that `self` is compatible with the current schema version,
    /// `expected_pipeline_version`, and `expected_source`.
    pub fn validate_with_pipeline_version(
        &self,
        path: &Path,
        expected_source: &str,
        expected_pipeline_version: &str,
    ) -> Result<(), StateError> {
        if self.schema_version != STATE_SCHEMA_VERSION {
            return Err(StateError::IncompatibleSchemaVersion {
                path: path.to_path_buf(),
                found: self.schema_version,
                expected: STATE_SCHEMA_VERSION,
            });
        }
        if self.pipeline_version != expected_pipeline_version {
            return Err(StateError::IncompatiblePipelineVersion {
                path: path.to_path_buf(),
                found: self.pipeline_version.clone(),
                expected: expected_pipeline_version.to_string(),
            });
        }
        if self.source != expected_source {
            return Err(StateError::SourceMismatch {
                path: path.to_path_buf(),
                found: self.source.clone(),
                expected: expected_source.to_string(),
            });
        }
        Ok(())
    }
}

/// Structured event appended as a single JSON line to `log.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum LogEvent {
    RunStarted {
        timestamp: u64,
        source: String,
    },
    RunResumed {
        timestamp: u64,
        source: String,
        existing_records: usize,
    },
    IssueProcessed {
        timestamp: u64,
        number: u64,
        classification_reused: bool,
    },
    CheckpointSaved {
        timestamp: u64,
        number: u64,
        total_records: usize,
    },
    RunInterrupted {
        timestamp: u64,
        processed: usize,
        reused: usize,
        reason: String,
    },
    RunCompleted {
        timestamp: u64,
        processed: usize,
        reused: usize,
        duplicates_recomputed: usize,
        total_issues: usize,
    },
    CycleStarted {
        timestamp: u64,
        cycle: usize,
        source: String,
    },
    CycleCompleted {
        timestamp: u64,
        cycle: usize,
        issues_fetched: usize,
        processed: usize,
        reused: usize,
        duplicates_recomputed: usize,
        not_modified: bool,
    },
    RateLimited {
        timestamp: u64,
        cycle: usize,
        status: u16,
        requested_wait_ms: Option<u64>,
        wait_ms: u64,
        capped: bool,
        message: String,
    },
}

impl LogEvent {
    pub fn run_started(source: impl Into<String>) -> Self {
        Self::RunStarted {
            timestamp: current_timestamp_secs(),
            source: source.into(),
        }
    }

    pub fn run_resumed(source: impl Into<String>, existing_records: usize) -> Self {
        Self::RunResumed {
            timestamp: current_timestamp_secs(),
            source: source.into(),
            existing_records,
        }
    }

    pub fn issue_processed(number: u64, classification_reused: bool) -> Self {
        Self::IssueProcessed {
            timestamp: current_timestamp_secs(),
            number,
            classification_reused,
        }
    }

    pub fn checkpoint_saved(number: u64, total_records: usize) -> Self {
        Self::CheckpointSaved {
            timestamp: current_timestamp_secs(),
            number,
            total_records,
        }
    }

    pub fn run_interrupted(processed: usize, reused: usize, reason: impl Into<String>) -> Self {
        Self::RunInterrupted {
            timestamp: current_timestamp_secs(),
            processed,
            reused,
            reason: reason.into(),
        }
    }

    pub fn run_completed(
        processed: usize,
        reused: usize,
        duplicates_recomputed: usize,
        total_issues: usize,
    ) -> Self {
        Self::RunCompleted {
            timestamp: current_timestamp_secs(),
            processed,
            reused,
            duplicates_recomputed,
            total_issues,
        }
    }

    pub fn cycle_started(cycle: usize, source: impl Into<String>) -> Self {
        Self::CycleStarted {
            timestamp: current_timestamp_secs(),
            cycle,
            source: source.into(),
        }
    }

    pub fn cycle_completed(
        cycle: usize,
        issues_fetched: usize,
        processed: usize,
        reused: usize,
        duplicates_recomputed: usize,
        not_modified: bool,
    ) -> Self {
        Self::CycleCompleted {
            timestamp: current_timestamp_secs(),
            cycle,
            issues_fetched,
            processed,
            reused,
            duplicates_recomputed,
            not_modified,
        }
    }

    pub fn rate_limited(
        cycle: usize,
        status: u16,
        requested_wait_ms: Option<u64>,
        wait_ms: u64,
        capped: bool,
        message: impl Into<String>,
    ) -> Self {
        Self::RateLimited {
            timestamp: current_timestamp_secs(),
            cycle,
            status,
            requested_wait_ms,
            wait_ms,
            capped,
            message: message.into(),
        }
    }

    /// Return the snake_case event name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::RunStarted { .. } => "run_started",
            Self::RunResumed { .. } => "run_resumed",
            Self::IssueProcessed { .. } => "issue_processed",
            Self::CheckpointSaved { .. } => "checkpoint_saved",
            Self::RunInterrupted { .. } => "run_interrupted",
            Self::RunCompleted { .. } => "run_completed",
            Self::CycleStarted { .. } => "cycle_started",
            Self::CycleCompleted { .. } => "cycle_completed",
            Self::RateLimited { .. } => "rate_limited",
        }
    }
}

/// Manages `state.json` and `log.jsonl` inside a state directory.
#[derive(Debug, Clone)]
pub struct StateStore {
    dir: PathBuf,
}

impl StateStore {
    /// Create a store rooted at `dir`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Path to the state directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Path to `state.json`.
    pub fn state_path(&self) -> PathBuf {
        self.dir.join(STATE_FILE)
    }

    /// Path to `log.jsonl`.
    pub fn log_path(&self) -> PathBuf {
        self.dir.join(LOG_FILE)
    }

    /// Ensure the state directory exists.
    pub fn ensure_dir(&self) -> Result<(), StateError> {
        fs::create_dir_all(&self.dir).map_err(|source| StateError::Io {
            path: self.dir.clone(),
            source,
        })
    }

    /// Load and parse `state.json` if it exists, without checking source or
    /// pipeline version compatibility. Returns `Ok(None)` when absent.
    pub fn load_raw_if_exists(&self) -> Result<Option<StateSnapshot>, StateError> {
        let path = self.state_path();
        let raw = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(StateError::Io { path, source }),
        };

        let snapshot: StateSnapshot =
            serde_json::from_str(&raw).map_err(|source| StateError::Json {
                path: path.clone(),
                source,
            })?;
        Ok(Some(snapshot))
    }

    /// Load and validate `state.json` if it exists; return `Ok(None)` when absent.
    pub fn load_if_exists(
        &self,
        expected_source: &str,
    ) -> Result<Option<StateSnapshot>, StateError> {
        self.load_if_exists_with_pipeline_version(expected_source, PIPELINE_VERSION)
    }

    /// Load and validate `state.json` against `expected_source` and
    /// `expected_pipeline_version` if it exists; return `Ok(None)` when absent.
    pub fn load_if_exists_with_pipeline_version(
        &self,
        expected_source: &str,
        expected_pipeline_version: &str,
    ) -> Result<Option<StateSnapshot>, StateError> {
        let Some(snapshot) = self.load_raw_if_exists()? else {
            return Ok(None);
        };
        let path = self.state_path();
        snapshot.validate_with_pipeline_version(
            &path,
            expected_source,
            expected_pipeline_version,
        )?;
        Ok(Some(snapshot))
    }

    /// Atomically persist `snapshot` to `state.json`.
    ///
    /// Writes to a temporary file in the same directory, flushes and calls
    /// `sync_all`, closes the file handle, then renames it over `state.json`.
    pub fn save_snapshot(&self, snapshot: &StateSnapshot) -> Result<(), StateError> {
        self.ensure_dir()?;

        let mut json = serde_json::to_string_pretty(snapshot)
            .map_err(|source| StateError::Serialize { source })?;
        json.push('\n');

        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(".{STATE_FILE}.{}.{seq}.tmp", std::process::id());
        let tmp_path = self.dir.join(tmp_name);
        let target_path = self.state_path();

        let write_result = (|| -> io::Result<()> {
            let mut file = File::create(&tmp_path)?;
            file.write_all(json.as_bytes())?;
            file.flush()?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp_path, &target_path)?;
            Ok(())
        })();

        if let Err(source) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(StateError::Io {
                path: target_path,
                source,
            });
        }

        Ok(())
    }

    /// Append a single JSON line event to `log.jsonl`.
    pub fn append_log(&self, event: &LogEvent) -> Result<(), StateError> {
        self.ensure_dir()?;
        let mut line =
            serde_json::to_string(event).map_err(|source| StateError::Serialize { source })?;
        line.push('\n');

        let path = self.log_path();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|source| StateError::Io {
                path: path.clone(),
                source,
            })?;
        file.write_all(line.as_bytes())
            .and_then(|()| file.flush())
            .map_err(|source| StateError::Io { path, source })?;
        Ok(())
    }

    /// Read and parse all events from `log.jsonl`. Returns an empty list if absent.
    pub fn read_log(&self) -> Result<Vec<LogEvent>, StateError> {
        let path = self.log_path();
        let raw = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(StateError::Io { path, source }),
        };

        let mut events = Vec::new();
        for (idx, line) in raw.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let event: LogEvent =
                serde_json::from_str(line).map_err(|err| StateError::CorruptLog {
                    path: path.clone(),
                    line: idx + 1,
                    message: err.to_string(),
                })?;
            events.push(event);
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Category, Evidence, EvidenceField};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock ok")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "night-shift-state-test-{label}-{}-{nanos}-{seq}",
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

    fn sample_issue(number: u64, title: &str) -> Issue {
        Issue {
            number,
            title: title.to_string(),
            body: "Repro steps".to_string(),
            state: "open".to_string(),
            author: "alice".to_string(),
            labels: vec!["bug".to_string()],
            created_at: "2026-01-15T00:00:00Z".to_string(),
            updated_at: "2026-01-15T01:00:00Z".to_string(),
            comments: 0,
            html_url: format!("https://github.com/example/repo/issues/{number}"),
        }
    }

    fn sample_record(issue: &Issue, basis_hash: &str) -> IssueRecord {
        IssueRecord {
            number: issue.number,
            content_hash: compute_content_hash(issue),
            basis_hash: basis_hash.to_string(),
            classification: Classification {
                issue_number: issue.number,
                category: Category::Bug,
                confidence: 0.8,
                evidence: vec![Evidence::new(issue.number, EvidenceField::Labels, "bug")],
            },
            duplicate_suggestions: Vec::new(),
            verified: VerifiedOutcome {
                status: Status::Suggested,
                reasons: Vec::new(),
                duplicates: Vec::new(),
            },
            issue: Some(issue.clone()),
        }
    }

    #[test]
    fn snapshot_roundtrip_and_atomic_replace_leaves_no_temp_files() {
        let temp = TempDir::new("roundtrip");
        let store = StateStore::new(&temp.path);

        let mut snap = StateSnapshot::new("fixture:test.json");
        snap.cursor = Some("2026-01-15T01:00:00Z".to_string());
        snap.etag = Some("\"etag-1\"".to_string());
        let i1 = sample_issue(1, "First crash");
        let basis = compute_basis_hash(&[]);
        snap.issues.insert(1, sample_record(&i1, &basis));

        store.save_snapshot(&snap).expect("initial save succeeds");

        // Overwrite existing state.json atomically with updated content.
        let i2 = sample_issue(2, "Second crash");
        let basis2 = compute_basis_hash(&[(1, compute_content_hash(&i1))]);
        snap.issues.insert(2, sample_record(&i2, &basis2));
        snap.cursor = Some("2026-01-15T02:00:00Z".to_string());
        store.save_snapshot(&snap).expect("replace save succeeds");

        let loaded = store
            .load_if_exists("fixture:test.json")
            .expect("load succeeds")
            .expect("snapshot exists");
        assert_eq!(loaded, snap);

        let entries: Vec<String> = fs::read_dir(&temp.path)
            .expect("read dir")
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec![STATE_FILE]);
    }

    #[test]
    fn content_hash_tracks_canonical_fields_and_ignores_comments() {
        let mut issue = sample_issue(10, "Crash");
        let base_hash = compute_content_hash(&issue);

        issue.comments = 99;
        assert_eq!(compute_content_hash(&issue), base_hash);

        issue.title = "Crash updated".to_string();
        assert_ne!(compute_content_hash(&issue), base_hash);
    }

    #[test]
    fn basis_hash_is_order_independent() {
        let h1 = compute_basis_hash(&[(1, "aaa".to_string()), (2, "bbb".to_string())]);
        let h2 = compute_basis_hash(&[(2, "bbb".to_string()), (1, "aaa".to_string())]);
        let h3 = compute_basis_hash(&[(1, "aaa".to_string()), (2, "ccc".to_string())]);
        assert_eq!(h1, h2);
        assert_ne!(h1, h3);
    }

    #[test]
    fn incompatible_schema_pipeline_and_source_return_clear_errors() {
        let temp = TempDir::new("compat");
        let store = StateStore::new(&temp.path);

        let mut bad_schema = StateSnapshot::new("fixture:a.json");
        bad_schema.schema_version = 999;
        store.save_snapshot(&bad_schema).expect("write");
        let err = store.load_if_exists("fixture:a.json").unwrap_err();
        assert!(matches!(err, StateError::IncompatibleSchemaVersion { .. }));
        assert!(err.to_string().contains("fresh --state-dir"));

        let mut bad_pipeline = StateSnapshot::new("fixture:a.json");
        bad_pipeline.pipeline_version = "old-rules-v0".to_string();
        store.save_snapshot(&bad_pipeline).expect("write");
        let err = store.load_if_exists("fixture:a.json").unwrap_err();
        assert!(matches!(
            err,
            StateError::IncompatiblePipelineVersion { .. }
        ));
        assert!(err.to_string().contains("fresh --state-dir"));

        let wrong_source = StateSnapshot::new("github:other/repo");
        store.save_snapshot(&wrong_source).expect("write");
        let err = store.load_if_exists("fixture:a.json").unwrap_err();
        assert!(matches!(err, StateError::SourceMismatch { .. }));
        assert!(err.to_string().contains("fresh --state-dir"));
    }

    #[test]
    fn log_events_append_and_roundtrip_in_order() {
        let temp = TempDir::new("log");
        let store = StateStore::new(&temp.path);

        store
            .append_log(&LogEvent::run_started("fixture:a.json"))
            .expect("log 1");
        store
            .append_log(&LogEvent::issue_processed(101, false))
            .expect("log 2");
        store
            .append_log(&LogEvent::checkpoint_saved(101, 1))
            .expect("log 3");
        store
            .append_log(&LogEvent::run_completed(1, 0, 0, 1))
            .expect("log 4");

        let events = store.read_log().expect("read log");
        let names: Vec<&str> = events.iter().map(LogEvent::name).collect();
        assert_eq!(
            names,
            vec![
                "run_started",
                "issue_processed",
                "checkpoint_saved",
                "run_completed"
            ]
        );
    }

    #[test]
    fn watch_and_rate_limit_log_events_roundtrip() {
        let temp = TempDir::new("watch-log");
        let store = StateStore::new(&temp.path);

        store
            .append_log(&LogEvent::cycle_started(1, "fixture:a.json"))
            .expect("cycle_started");
        store
            .append_log(&LogEvent::rate_limited(
                1,
                429,
                Some(30_000),
                30_000,
                false,
                "secondary rate limit",
            ))
            .expect("rate_limited");
        store
            .append_log(&LogEvent::cycle_completed(1, 6, 6, 0, 0, false))
            .expect("cycle_completed");

        let events = store.read_log().expect("read log");
        let names: Vec<&str> = events.iter().map(LogEvent::name).collect();
        assert_eq!(
            names,
            vec!["cycle_started", "rate_limited", "cycle_completed"]
        );
        assert!(matches!(
            &events[1],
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
    fn legacy_issue_record_without_issue_field_deserializes() {
        let raw = r#"{
            "schema_version": 1,
            "pipeline_version": "rules-v1/dup-weighted-jaccard-v1",
            "source": "fixture:a.json",
            "cursor": null,
            "etag": null,
            "issues": {
                "1": {
                    "number": 1,
                    "content_hash": "abc",
                    "basis_hash": "def",
                    "classification": {
                        "issue_number": 1,
                        "category": "bug",
                        "confidence": 0.8,
                        "evidence": []
                    },
                    "duplicate_suggestions": [],
                    "verified": {
                        "status": "suggested",
                        "reasons": [],
                        "duplicates": []
                    }
                }
            }
        }"#;
        let parsed: StateSnapshot = serde_json::from_str(raw).expect("deserializes legacy state");
        assert!(parsed.issues[&1].issue.is_none());
    }

    #[test]
    fn display_source_label_unwraps_fixture_and_github_fingerprints() {
        assert_eq!(
            display_source_label("fixture:fixtures/issues.json"),
            "fixture fixtures/issues.json"
        );
        assert_eq!(
            display_source_label(r"fixture:\\?\C:\work\issues.json"),
            r"fixture C:\work\issues.json"
        );
        assert_eq!(
            display_source_label(r"fixture:\\?\UNC\server\share\issues.json"),
            r"fixture \\server\share\issues.json"
        );
        assert_eq!(
            display_source_label("github:acme/widget"),
            "github acme/widget"
        );
        assert_eq!(
            display_source_label("github:https://github.example.com/api/v3:acme/widget"),
            "github acme/widget"
        );
        assert_eq!(display_source_label("custom-source"), "custom-source");
    }
}
