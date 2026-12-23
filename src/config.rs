//! Validated TOML configuration (`night-shift.toml`) for Night Shift triage.
//!
//! Precedence: CLI flags > configuration file (`--config <PATH>`, or
//! `night-shift.toml` in the current working directory when present) > built-in
//! defaults.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::classify::CATEGORY_ORDER;
use crate::duplicates::{DUPLICATE_THRESHOLD, MAX_DUPLICATE_SUGGESTIONS};
use crate::error::ConfigError;
use crate::intake::github::{validate_api_base_url, DEFAULT_API_BASE};
use crate::model::Category;
use crate::normalize::stem;
use crate::report::{parse_report_formats, ReportFormat, DEFAULT_REPORT_FORMATS};
use crate::state::PIPELINE_VERSION;
use crate::verify::MIN_CLASSIFICATION_CONFIDENCE;

/// Default configuration filename auto-loaded from the current directory if present.
pub const DEFAULT_CONFIG_FILE: &str = "night-shift.toml";

/// Default environment variable name read for the optional GitHub API token.
pub const DEFAULT_TOKEN_ENV: &str = "GITHUB_TOKEN";

/// Minimum allowed value for `duplicates.max_suggestions`.
pub const MIN_MAX_SUGGESTIONS: usize = 1;

/// Maximum allowed value for `duplicates.max_suggestions`.
pub const MAX_MAX_SUGGESTIONS: usize = 100;

/// Maximum allowed value for `performance.jobs` and `--jobs`.
pub const MAX_JOBS: usize = 64;

/// Number of hex characters included from the SHA-256 config fingerprint.
const FINGERPRINT_HEX_LEN: usize = 16;

/// Top-level configuration loaded from `night-shift.toml` or `--config <PATH>`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Classification thresholds and additive label/keyword rules.
    pub classifier: ClassifierConfig,
    /// Duplicate suggestion threshold and cap.
    pub duplicates: DuplicatesConfig,
    /// GitHub REST API base URL and token environment variable name.
    pub github: GitHubConfig,
    /// Report output format selection.
    pub report: ReportConfig,
    /// Performance and concurrency settings.
    pub performance: PerformanceConfig,
}

/// Configuration for optional parallel classification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PerformanceConfig {
    /// Worker thread count for classification (`1` = sequential, `0` = auto up to `64`).
    pub jobs: usize,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self { jobs: 1 }
    }
}

/// Resolve a configured `jobs` value (`0..=64`) to a concrete worker count (`1..=64`).
///
/// `0` selects `std::thread::available_parallelism()`, falling back to `1` and
/// capping at [`MAX_JOBS`]. Values above [`MAX_JOBS`] are clamped.
pub fn resolve_jobs(configured: usize) -> usize {
    let capped = configured.min(MAX_JOBS);
    if capped == 0 {
        std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(1)
            .clamp(1, MAX_JOBS)
    } else {
        capped
    }
}

/// Configuration for generated morning report formats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReportConfig {
    /// Output formats to generate (`markdown`, `json`, `csv`, `html`).
    pub formats: Vec<String>,
}

impl Default for ReportConfig {
    fn default() -> Self {
        Self {
            formats: DEFAULT_REPORT_FORMATS
                .iter()
                .map(|fmt| fmt.as_str().to_string())
                .collect(),
        }
    }
}

impl ReportConfig {
    /// Validate, parse case-insensitively, and deduplicate configured report formats.
    pub fn resolved_formats(&self) -> Result<Vec<ReportFormat>, String> {
        parse_report_formats(&self.formats)
    }
}

/// Configuration for classification rules and verification confidence threshold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClassifierConfig {
    /// Minimum confidence required for an automatic suggestion (`0.0..=1.0`).
    pub min_confidence: f64,
    /// Additional category labels (matched trimmed and case-insensitively).
    pub extra_labels: CategoryExtras,
    /// Additional strong keywords or multi-word phrases per category.
    pub extra_keywords: CategoryExtras,
}

impl Default for ClassifierConfig {
    fn default() -> Self {
        Self {
            min_confidence: MIN_CLASSIFICATION_CONFIDENCE,
            extra_labels: CategoryExtras::default(),
            extra_keywords: CategoryExtras::default(),
        }
    }
}

/// Per-category additive lists for labels or keywords/phrases.
///
/// Only the four classifiable categories are accepted; unknown keys are rejected.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CategoryExtras {
    /// Additional entries for [`Category::Bug`].
    pub bug: Vec<String>,
    /// Additional entries for [`Category::Enhancement`].
    pub enhancement: Vec<String>,
    /// Additional entries for [`Category::Documentation`].
    pub documentation: Vec<String>,
    /// Additional entries for [`Category::Performance`].
    pub performance: Vec<String>,
}

impl CategoryExtras {
    /// Return `true` when all category lists are empty.
    pub fn is_empty(&self) -> bool {
        self.bug.is_empty()
            && self.enhancement.is_empty()
            && self.documentation.is_empty()
            && self.performance.is_empty()
    }

    /// Return the configured entries for `category` (empty for [`Category::Unknown`]).
    pub fn for_category(&self, category: Category) -> &[String] {
        match category {
            Category::Bug => &self.bug,
            Category::Enhancement => &self.enhancement,
            Category::Documentation => &self.documentation,
            Category::Performance => &self.performance,
            Category::Unknown => &[],
        }
    }
}

/// Configuration for duplicate suggestion detection and verification threshold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DuplicatesConfig {
    /// Minimum weighted-Jaccard similarity score (`0.0..=1.0`).
    pub threshold: f64,
    /// Maximum duplicate suggestions emitted per issue (`1..=100`).
    pub max_suggestions: usize,
}

impl Default for DuplicatesConfig {
    fn default() -> Self {
        Self {
            threshold: DUPLICATE_THRESHOLD,
            max_suggestions: MAX_DUPLICATE_SUGGESTIONS,
        }
    }
}

/// Configuration for read-only GitHub REST API intake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GitHubConfig {
    /// HTTPS GitHub REST API base URL (supports GitHub Enterprise).
    pub api_base: String,
    /// Environment variable name holding the optional API token.
    pub token_env: String,
}

impl Default for GitHubConfig {
    fn default() -> Self {
        Self {
            api_base: DEFAULT_API_BASE.to_string(),
            token_env: DEFAULT_TOKEN_ENV.to_string(),
        }
    }
}

impl Config {
    /// Load configuration using the current working directory for auto-discovery.
    ///
    /// - If `explicit` is `Some(path)`, that file must exist, parse, and validate.
    /// - If `explicit` is `None`, loads `night-shift.toml` when present in the
    ///   current directory; otherwise returns [`Config::default`].
    pub fn load(explicit: Option<&Path>) -> Result<Self, ConfigError> {
        Self::load_with_source(explicit).map(|(config, _)| config)
    }

    /// Load configuration and return the path loaded, or `None` when built-in defaults were used.
    pub fn load_with_source(
        explicit: Option<&Path>,
    ) -> Result<(Self, Option<PathBuf>), ConfigError> {
        let candidate = match explicit {
            Some(path) => path.to_path_buf(),
            None => Path::new(DEFAULT_CONFIG_FILE).to_path_buf(),
        };
        let (config, loaded) = Self::load_path(&candidate, explicit.is_some())?;
        Ok((config, loaded.then_some(candidate)))
    }

    /// Load configuration relative to `base` without mutating process cwd.
    ///
    /// - If `explicit` is `Some(path)`, resolves relative paths against `base`
    ///   and requires the file to exist.
    /// - If `explicit` is `None`, checks `base.join(DEFAULT_CONFIG_FILE)` and
    ///   returns defaults when absent.
    pub fn load_from_dir(base: &Path, explicit: Option<&Path>) -> Result<Self, ConfigError> {
        let candidate = match explicit {
            Some(path) if path.is_absolute() => path.to_path_buf(),
            Some(path) => base.join(path),
            None => base.join(DEFAULT_CONFIG_FILE),
        };
        Self::load_path(&candidate, explicit.is_some()).map(|(config, _)| config)
    }

    fn load_path(path: &Path, required: bool) -> Result<(Self, bool), ConfigError> {
        let raw = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(err) if !required && err.kind() == io::ErrorKind::NotFound => {
                return Ok((Self::default(), false));
            }
            Err(source) => {
                return Err(ConfigError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };

        let config: Self = toml::from_str(&raw).map_err(|err| ConfigError::Parse {
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;

        config.validate_with_path(Some(path))?;
        Ok((config, true))
    }

    /// Validate all configuration fields and return a descriptive error on failure.
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.validate_with_path(None)
    }

    fn validate_with_path(&self, path: Option<&Path>) -> Result<(), ConfigError> {
        let fail = |message: String| ConfigError::Validation {
            path: path.map(Path::to_path_buf),
            message,
        };

        validate_unit_interval("classifier.min_confidence", self.classifier.min_confidence)
            .map_err(fail)?;
        validate_extras("classifier.extra_labels", &self.classifier.extra_labels).map_err(fail)?;
        validate_extras("classifier.extra_keywords", &self.classifier.extra_keywords)
            .map_err(fail)?;

        validate_unit_interval("duplicates.threshold", self.duplicates.threshold).map_err(fail)?;
        if !(MIN_MAX_SUGGESTIONS..=MAX_MAX_SUGGESTIONS).contains(&self.duplicates.max_suggestions) {
            return Err(fail(format!(
                "duplicates.max_suggestions must be between {MIN_MAX_SUGGESTIONS} and {MAX_MAX_SUGGESTIONS}, got {}",
                self.duplicates.max_suggestions
            )));
        }

        let trimmed_base = self.github.api_base.trim_end_matches('/');
        if let Err(err) = validate_api_base_url(trimmed_base) {
            return Err(fail(format!("github.api_base is invalid: {err}")));
        }

        if !is_valid_env_var_name(&self.github.token_env) {
            return Err(fail(format!(
                "github.token_env '{}' must be a non-empty valid environment variable name (ASCII letters, digits, or '_', not starting with a digit)",
                self.github.token_env
            )));
        }

        if let Err(err) = self.report.resolved_formats() {
            return Err(fail(format!("report.formats is invalid: {err}")));
        }

        if self.performance.jobs > MAX_JOBS {
            return Err(fail(format!(
                "performance.jobs must be between 0 and {MAX_JOBS}, got {}",
                self.performance.jobs
            )));
        }

        Ok(())
    }

    /// Return `true` when classifier and duplicate settings match built-in defaults.
    pub fn has_default_triage_settings(&self) -> bool {
        self.classifier.min_confidence == MIN_CLASSIFICATION_CONFIDENCE
            && self.classifier.extra_labels.is_empty()
            && self.classifier.extra_keywords.is_empty()
            && self.duplicates.threshold == DUPLICATE_THRESHOLD
            && self.duplicates.max_suggestions == MAX_DUPLICATE_SUGGESTIONS
    }

    /// Return a deterministic SHA-256 prefix covering triage-affecting config fields
    /// (classifier rules/threshold and duplicate threshold/cap).
    pub fn triage_fingerprint(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"night-shift:config-triage:v1\0");
        update_f64(&mut hasher, self.classifier.min_confidence);

        for category in CATEGORY_ORDER {
            let labels: BTreeSet<String> = self
                .classifier
                .extra_labels
                .for_category(category)
                .iter()
                .map(|label| normalize_label(label))
                .filter(|label| !label.is_empty())
                .collect();
            hasher.update((labels.len() as u64).to_le_bytes());
            for label in labels {
                update_str(&mut hasher, &label);
            }

            let mut phrases = BTreeSet::new();
            let mut terms = BTreeSet::new();
            for keyword in self.classifier.extra_keywords.for_category(category) {
                let trimmed = keyword.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if trimmed.chars().any(char::is_whitespace) {
                    phrases.insert(normalize_phrase(trimmed));
                } else {
                    terms.insert(stem(&trimmed.to_lowercase()));
                }
            }
            hasher.update((phrases.len() as u64).to_le_bytes());
            for phrase in phrases {
                update_str(&mut hasher, &phrase);
            }
            hasher.update((terms.len() as u64).to_le_bytes());
            for term in terms {
                update_str(&mut hasher, &term);
            }
        }

        update_f64(&mut hasher, self.duplicates.threshold);
        hasher.update((self.duplicates.max_suggestions as u64).to_le_bytes());

        let digest = hasher.finalize();
        bytes_to_hex_prefix(&digest, FINGERPRINT_HEX_LEN)
    }

    /// Pipeline version string stored in `state.json` for this configuration.
    ///
    /// Keeps the exact default [`PIPELINE_VERSION`] when triage settings match
    /// built-in defaults, and appends `/cfg-<fingerprint>` otherwise so stale
    /// checkpoints from different rules or thresholds are rejected cleanly.
    pub fn pipeline_version(&self) -> String {
        if self.has_default_triage_settings() {
            PIPELINE_VERSION.to_string()
        } else {
            format!("{PIPELINE_VERSION}/cfg-{}", self.triage_fingerprint())
        }
    }
}

/// Normalize a configured label for case-insensitive trimmed matching.
pub(crate) fn normalize_label(label: &str) -> String {
    label.trim().to_ascii_lowercase()
}

fn normalize_phrase(phrase: &str) -> String {
    phrase
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn validate_unit_interval(name: &str, value: f64) -> Result<(), String> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(format!(
            "{name} must be finite and within 0.0..=1.0, got {value}"
        ));
    }
    Ok(())
}

fn validate_extras(section: &str, extras: &CategoryExtras) -> Result<(), String> {
    for (category, entries) in [
        ("bug", &extras.bug),
        ("enhancement", &extras.enhancement),
        ("documentation", &extras.documentation),
        ("performance", &extras.performance),
    ] {
        for (idx, value) in entries.iter().enumerate() {
            if value.trim().is_empty() {
                return Err(format!(
                    "{section}.{category}[{idx}] must not be empty or whitespace-only"
                ));
            }
        }
    }
    Ok(())
}

fn is_valid_env_var_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn update_f64(hasher: &mut Sha256, value: f64) {
    let canonical = if value == 0.0 { 0.0 } else { value };
    hasher.update(canonical.to_le_bytes());
}

fn update_str(hasher: &mut Sha256, value: &str) {
    hasher.update((value.len() as u64).to_le_bytes());
    hasher.update(value.as_bytes());
}

fn bytes_to_hex_prefix(bytes: &[u8], hex_len: usize) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(hex_len);
    for &byte in bytes {
        if out.len() >= hex_len {
            break;
        }
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        if out.len() < hex_len {
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: std::path::PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock ok")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "night-shift-config-test-{label}-{}-{nanos}-{seq}",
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

    #[test]
    fn defaults_are_valid_and_preserve_default_pipeline_version() {
        let cfg = Config::default();
        cfg.validate().expect("defaults valid");
        assert_eq!(cfg.classifier.min_confidence, 0.6);
        assert!(cfg.classifier.extra_labels.is_empty());
        assert!(cfg.classifier.extra_keywords.is_empty());
        assert_eq!(cfg.duplicates.threshold, 0.35);
        assert_eq!(cfg.duplicates.max_suggestions, 3);
        assert_eq!(cfg.github.api_base, "https://api.github.com");
        assert_eq!(cfg.github.token_env, "GITHUB_TOKEN");
        assert_eq!(cfg.report.formats, vec!["markdown", "json"]);
        assert_eq!(cfg.performance.jobs, 1);
        assert_eq!(
            cfg.report.resolved_formats().unwrap(),
            vec![ReportFormat::Markdown, ReportFormat::Json]
        );
        assert!(cfg.has_default_triage_settings());
        assert_eq!(cfg.pipeline_version(), PIPELINE_VERSION);
    }

    #[test]
    fn performance_config_validates_bounds_unknown_keys_and_preserves_pipeline_version() {
        let temp = TempDir::new("performance-jobs");

        let ok_auto = temp.path.join("auto.toml");
        fs::write(&ok_auto, "[performance]\njobs = 0\n").unwrap();
        let loaded = Config::load_from_dir(&temp.path, Some(Path::new("auto.toml"))).unwrap();
        assert_eq!(loaded.performance.jobs, 0);
        assert!((1..=MAX_JOBS).contains(&resolve_jobs(loaded.performance.jobs)));
        assert!(loaded.has_default_triage_settings());
        assert_eq!(loaded.pipeline_version(), PIPELINE_VERSION);

        let ok_max = temp.path.join("max.toml");
        fs::write(&ok_max, "[performance]\njobs = 64\n").unwrap();
        let loaded = Config::load_from_dir(&temp.path, Some(Path::new("max.toml"))).unwrap();
        assert_eq!(loaded.performance.jobs, 64);
        assert_eq!(resolve_jobs(64), 64);

        let too_high = temp.path.join("too-high.toml");
        fs::write(&too_high, "[performance]\njobs = 65\n").unwrap();
        let err = Config::load_from_dir(&temp.path, Some(Path::new("too-high.toml"))).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("too-high.toml"), "{msg}");
        assert!(msg.contains("performance.jobs"), "{msg}");
        assert!(msg.contains("64"), "{msg}");

        let unknown = temp.path.join("unknown-perf.toml");
        fs::write(&unknown, "[performance]\nthreads = 2\n").unwrap();
        let err =
            Config::load_from_dir(&temp.path, Some(Path::new("unknown-perf.toml"))).unwrap_err();
        assert!(matches!(err, ConfigError::Parse { .. }));
        assert!(err.to_string().contains("unknown-perf.toml"));
    }

    #[test]
    fn report_config_validates_and_dedupes_and_reports_file_path() {
        let temp = TempDir::new("report-formats");

        let ok_path = temp.path.join("ok.toml");
        fs::write(
            &ok_path,
            "[report]\nformats = [\"CSV\", \"html\", \"csv\"]\n",
        )
        .unwrap();
        let loaded = Config::load_from_dir(&temp.path, Some(Path::new("ok.toml"))).unwrap();
        assert_eq!(
            loaded.report.resolved_formats().unwrap(),
            vec![ReportFormat::Csv, ReportFormat::Html]
        );
        // Report formats do not alter triage pipeline_version.
        assert!(loaded.has_default_triage_settings());
        assert_eq!(loaded.pipeline_version(), PIPELINE_VERSION);

        let empty_path = temp.path.join("empty.toml");
        fs::write(&empty_path, "[report]\nformats = []\n").unwrap();
        let err = Config::load_from_dir(&temp.path, Some(Path::new("empty.toml"))).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("empty.toml"), "{msg}");
        assert!(msg.contains("markdown, json, csv, html"), "{msg}");

        let bad_path = temp.path.join("bad-fmt.toml");
        fs::write(&bad_path, "[report]\nformats = [\"xml\"]\n").unwrap();
        let err = Config::load_from_dir(&temp.path, Some(Path::new("bad-fmt.toml"))).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("bad-fmt.toml"), "{msg}");
        assert!(msg.contains("xml"), "{msg}");
        assert!(msg.contains("markdown, json, csv, html"), "{msg}");

        let unknown_path = temp.path.join("unknown-report-key.toml");
        fs::write(&unknown_path, "[report]\nformat = \"csv\"\n").unwrap();
        let err = Config::load_from_dir(&temp.path, Some(Path::new("unknown-report-key.toml")))
            .unwrap_err();
        assert!(matches!(err, ConfigError::Parse { .. }));
        assert!(err.to_string().contains("unknown-report-key.toml"));
    }

    #[test]
    fn load_from_dir_returns_defaults_when_auto_file_absent() {
        let temp = TempDir::new("absent");
        let loaded = Config::load_from_dir(&temp.path, None).expect("defaults when absent");
        assert_eq!(loaded, Config::default());
    }

    #[test]
    fn load_from_dir_auto_discovers_night_shift_toml() {
        let temp = TempDir::new("autodiscover");
        let cfg_path = temp.path.join(DEFAULT_CONFIG_FILE);
        fs::write(
            &cfg_path,
            r#"
[classifier]
min_confidence = 0.72

[classifier.extra_labels]
bug = ["severity:high"]

[classifier.extra_keywords]
performance = ["sluggish", "memory leak"]

[duplicates]
threshold = 0.45
max_suggestions = 5

[github]
api_base = "https://github.example.com/api/v3"
token_env = "GHE_TOKEN"
"#,
        )
        .expect("write config");

        let loaded = Config::load_from_dir(&temp.path, None).expect("auto-load succeeds");
        assert_eq!(loaded.classifier.min_confidence, 0.72);
        assert_eq!(loaded.classifier.extra_labels.bug, vec!["severity:high"]);
        assert_eq!(
            loaded.classifier.extra_keywords.performance,
            vec!["sluggish", "memory leak"]
        );
        assert_eq!(loaded.duplicates.threshold, 0.45);
        assert_eq!(loaded.duplicates.max_suggestions, 5);
        assert_eq!(loaded.github.api_base, "https://github.example.com/api/v3");
        assert_eq!(loaded.github.token_env, "GHE_TOKEN");
        assert!(!loaded.has_default_triage_settings());
        assert!(loaded
            .pipeline_version()
            .starts_with(&format!("{PIPELINE_VERSION}/cfg-")));
    }

    #[test]
    fn load_from_dir_requires_explicit_file_and_reports_path() {
        let temp = TempDir::new("missing-explicit");
        let missing = Path::new("does-not-exist.toml");
        let err = Config::load_from_dir(&temp.path, Some(missing)).unwrap_err();
        assert!(matches!(err, ConfigError::Io { .. }));
        assert!(
            err.to_string().contains("does-not-exist.toml"),
            "error should include path: {err}"
        );
    }

    #[test]
    fn rejects_unknown_keys_and_malformed_toml_with_path() {
        let temp = TempDir::new("unknown-keys");

        let cases = [
            ("top.toml", "bogus_key = true\n", "bogus_key"),
            (
                "classifier.toml",
                "[classifier]\nunknown_field = 1\n",
                "unknown_field",
            ),
            (
                "extra_cat.toml",
                "[classifier.extra_labels]\nunknown = [\"x\"]\n",
                "unknown",
            ),
            (
                "extra_kw_cat.toml",
                "[classifier.extra_keywords]\nother = [\"y\"]\n",
                "other",
            ),
            ("duplicates.toml", "[duplicates]\nlimit = 4\n", "limit"),
            ("github.toml", "[github]\ntoken = \"never\"\n", "token"),
            ("malformed.toml", "[classifier\nmin_confidence = ", ""),
        ];

        for (name, content, expected) in cases {
            let path = temp.path.join(name);
            fs::write(&path, content).expect("write bad config");
            let err = Config::load_from_dir(&temp.path, Some(Path::new(name))).unwrap_err();
            let msg = err.to_string();
            assert!(matches!(err, ConfigError::Parse { .. }), "{name}: {msg}");
            assert!(msg.contains(name), "{name}: missing filename in {msg}");
            if !expected.is_empty() {
                assert!(
                    msg.contains(expected),
                    "{name}: missing key '{expected}' in {msg}"
                );
            }
        }
    }

    #[test]
    fn validation_rejects_invalid_thresholds_caps_extras_urls_and_env_names() {
        let mut bad_min = Config::default();
        bad_min.classifier.min_confidence = 1.01;
        assert!(bad_min.validate().is_err());
        bad_min.classifier.min_confidence = -0.1;
        assert!(bad_min.validate().is_err());
        bad_min.classifier.min_confidence = f64::NAN;
        assert!(bad_min.validate().is_err());

        let mut bad_dup = Config::default();
        bad_dup.duplicates.threshold = f64::INFINITY;
        assert!(bad_dup.validate().is_err());
        bad_dup.duplicates.threshold = -0.01;
        assert!(bad_dup.validate().is_err());
        bad_dup.duplicates.threshold = 1.5;
        assert!(bad_dup.validate().is_err());

        let mut bad_max = Config::default();
        bad_max.duplicates.max_suggestions = 0;
        assert!(bad_max.validate().is_err());
        bad_max.duplicates.max_suggestions = 101;
        assert!(bad_max.validate().is_err());

        let mut bad_label = Config::default();
        bad_label.classifier.extra_labels.bug = vec!["   ".to_string()];
        assert!(bad_label.validate().is_err());

        let mut bad_kw = Config::default();
        bad_kw.classifier.extra_keywords.enhancement = vec!["".to_string()];
        assert!(bad_kw.validate().is_err());

        for bad_url in [
            "",
            "http://api.github.com",
            "https://",
            "https://user:pass@api.github.com",
            "https://api.github.com/api v3",
            "https://api.github.com/api\nv3",
            "https://api.github.com/api?foo=bar",
            "https://api.github.com/api#frag",
        ] {
            let mut cfg = Config::default();
            cfg.github.api_base = bad_url.to_string();
            assert!(cfg.validate().is_err(), "expected URL '{bad_url}' to fail");
        }

        for bad_env in ["", "1TOKEN", "GH-TOKEN", "GH TOKEN", "GH.TOKEN", "TÜKEN"] {
            let mut cfg = Config::default();
            cfg.github.token_env = bad_env.to_string();
            assert!(
                cfg.validate().is_err(),
                "expected env name '{bad_env}' to fail"
            );
        }

        let mut ok_env = Config::default();
        ok_env.github.token_env = "_GHE_TOKEN_2".to_string();
        assert!(ok_env.validate().is_ok());
    }

    #[test]
    fn fingerprint_is_deterministic_across_order_case_and_github_token_env() {
        let mut a = Config::default();
        a.classifier.extra_labels.bug = vec!["Sev:1".to_string(), "p0".to_string()];
        a.classifier.extra_keywords.bug =
            vec!["Stack   Overflow".to_string(), "Crashing".to_string()];

        let mut b = Config::default();
        b.classifier.extra_labels.bug = vec!["p0".to_string(), " sev:1 ".to_string()];
        b.classifier.extra_keywords.bug = vec!["crash".to_string(), "stack overflow".to_string()];
        b.github.token_env = "OTHER_TOKEN".to_string();

        assert_eq!(a.triage_fingerprint(), b.triage_fingerprint());

        let mut c = b.clone();
        c.classifier.min_confidence = 0.7;
        assert_ne!(a.triage_fingerprint(), c.triage_fingerprint());

        let mut d = b.clone();
        d.duplicates.threshold = 0.4;
        assert_ne!(a.triage_fingerprint(), d.triage_fingerprint());

        let mut e = b.clone();
        e.duplicates.max_suggestions = 4;
        assert_ne!(a.triage_fingerprint(), e.triage_fingerprint());
    }
}
