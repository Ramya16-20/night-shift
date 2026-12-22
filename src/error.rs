//! Error types for issue validation and intake.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// Error returned when validating an issue or dataset against fixture rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    message: String,
}

impl ValidationError {
    /// Create a validation error with a descriptive message.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Human-readable validation error message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ValidationError {}

/// Error returned by issue intake sources.
#[derive(Debug)]
pub enum IntakeError {
    /// Failed to read a local fixture file.
    Io { path: PathBuf, source: io::Error },
    /// Failed to deserialize JSON issue data.
    Json {
        context: String,
        source: serde_json::Error,
    },
    /// Issue dataset failed validation rules.
    Validation(ValidationError),
    /// Repository argument was not in safe `owner/name` format.
    InvalidRepo { repo: String, reason: &'static str },
    /// `since` timestamp was not valid RFC3339.
    InvalidSince { value: String, reason: &'static str },
    /// Rejected an unsafe URL (for example non-HTTPS or unexpected host).
    UnsafeUrl { url: String, reason: &'static str },
    /// Underlying HTTP transport error.
    Transport { message: String },
    /// HTTP 401 authentication failure.
    Unauthorized { message: String },
    /// HTTP 404 repository or resource not found.
    NotFound { message: String },
    /// GitHub rate limit reached (HTTP 403/429).
    RateLimited {
        status: u16,
        wait: Option<Duration>,
        retry_after_secs: Option<u64>,
        reset_at_epoch: Option<u64>,
        message: String,
    },
    /// Unexpected non-success HTTP status code.
    HttpStatus { status: u16, message: String },
    /// Pagination exceeded the configured maximum page count.
    PaginationLimit { max_pages: usize },
}

impl IntakeError {
    /// Wait duration exposed by a rate-limit error, if available.
    pub fn retry_wait(&self) -> Option<Duration> {
        match self {
            Self::RateLimited { wait, .. } => *wait,
            _ => None,
        }
    }
}

impl fmt::Display for IntakeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(formatter, "failed to read '{}': {source}", path.display())
            }
            Self::Json { context, source } => {
                write!(formatter, "failed to parse JSON from {context}: {source}")
            }
            Self::Validation(err) => write!(formatter, "invalid issue data: {err}"),
            Self::InvalidRepo { repo, reason } => {
                write!(formatter, "invalid repository '{repo}': {reason}")
            }
            Self::InvalidSince { value, reason } => {
                write!(formatter, "invalid --since timestamp '{value}': {reason}")
            }
            Self::UnsafeUrl { url, reason } => {
                write!(formatter, "rejected unsafe URL '{url}': {reason}")
            }
            Self::Transport { message } => write!(formatter, "HTTP transport error: {message}"),
            Self::Unauthorized { message } => {
                write!(
                    formatter,
                    "GitHub authentication failed (HTTP 401): {message}"
                )
            }
            Self::NotFound { message } => {
                write!(formatter, "GitHub resource not found (HTTP 404): {message}")
            }
            Self::RateLimited {
                status,
                wait,
                message,
                ..
            } => {
                write!(
                    formatter,
                    "GitHub rate limit exceeded (HTTP {status}): {message}"
                )?;
                if let Some(duration) = wait {
                    write!(formatter, " (retry after {}s)", duration.as_secs())?;
                }
                Ok(())
            }
            Self::HttpStatus { status, message } => {
                write!(formatter, "GitHub API returned HTTP {status}: {message}")
            }
            Self::PaginationLimit { max_pages } => {
                write!(
                    formatter,
                    "pagination exceeded maximum of {max_pages} page(s); aborting to avoid an infinite loop"
                )
            }
        }
    }
}

impl std::error::Error for IntakeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Json { source, .. } => Some(source),
            Self::Validation(err) => Some(err),
            _ => None,
        }
    }
}

impl From<ValidationError> for IntakeError {
    fn from(value: ValidationError) -> Self {
        Self::Validation(value)
    }
}

/// Error returned while rendering or writing triage reports.
#[derive(Debug)]
pub enum ReportError {
    /// Failed to create the output directory or write a report file.
    Io { path: PathBuf, source: io::Error },
    /// Failed to serialize the JSON report.
    Json { source: serde_json::Error },
    /// Failed to serialize the CSV report.
    Csv { source: csv::Error },
    /// Invalid or empty report format selection.
    InvalidFormat { message: String },
}

impl fmt::Display for ReportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(formatter, "failed to write '{}': {source}", path.display())
            }
            Self::Json { source } => {
                write!(formatter, "failed to serialize JSON report: {source}")
            }
            Self::Csv { source } => {
                write!(formatter, "failed to serialize CSV report: {source}")
            }
            Self::InvalidFormat { message } => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ReportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Json { source } => Some(source),
            Self::Csv { source } => Some(source),
            Self::InvalidFormat { .. } => None,
        }
    }
}

/// Error returned while loading, validating, or persisting checkpoint state and run logs.
#[derive(Debug)]
pub enum StateError {
    /// Failed to create the state directory or read/write/sync/rename a state file.
    Io { path: PathBuf, source: io::Error },
    /// Failed to deserialize an existing `state.json` file.
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    /// Failed to serialize a state snapshot or log event.
    Serialize { source: serde_json::Error },
    /// Existing `state.json` uses an unsupported `schema_version`.
    IncompatibleSchemaVersion {
        path: PathBuf,
        found: u32,
        expected: u32,
    },
    /// Existing `state.json` was produced by a different `pipeline_version`.
    IncompatiblePipelineVersion {
        path: PathBuf,
        found: String,
        expected: String,
    },
    /// Existing `state.json` belongs to a different source than the current run.
    SourceMismatch {
        path: PathBuf,
        found: String,
        expected: String,
    },
    /// Failed to parse a line from `log.jsonl`.
    CorruptLog {
        path: PathBuf,
        line: usize,
        message: String,
    },
}

impl fmt::Display for StateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(
                    formatter,
                    "state I/O error for '{}': {source}",
                    path.display()
                )
            }
            Self::Json { path, source } => {
                write!(
                    formatter,
                    "failed to parse state file '{}': {source}; use a fresh --state-dir or restore a valid snapshot",
                    path.display()
                )
            }
            Self::Serialize { source } => {
                write!(formatter, "failed to serialize state data: {source}")
            }
            Self::IncompatibleSchemaVersion {
                path,
                found,
                expected,
            } => {
                write!(
                    formatter,
                    "incompatible state schema_version {found} in '{}' (expected {expected}); use a fresh --state-dir or keep the existing directory untouched",
                    path.display()
                )
            }
            Self::IncompatiblePipelineVersion {
                path,
                found,
                expected,
            } => {
                write!(
                    formatter,
                    "incompatible state pipeline_version '{found}' in '{}' (expected '{expected}'); use a fresh --state-dir or keep the existing directory untouched",
                    path.display()
                )
            }
            Self::SourceMismatch {
                path,
                found,
                expected,
            } => {
                write!(
                    formatter,
                    "state source mismatch in '{}': state belongs to '{found}', current run is '{expected}'; use a fresh --state-dir or keep the existing directory untouched",
                    path.display()
                )
            }
            Self::CorruptLog {
                path,
                line,
                message,
            } => {
                write!(
                    formatter,
                    "corrupt run log '{}' at line {line}: {message}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for StateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Json { source, .. } => Some(source),
            Self::Serialize { source } => Some(source),
            _ => None,
        }
    }
}

/// Error returned when loading, parsing, or validating configuration.
#[derive(Debug)]
pub enum ConfigError {
    /// Failed to read a configuration file.
    Io { path: PathBuf, source: io::Error },
    /// Failed to parse TOML configuration syntax or schema.
    Parse { path: PathBuf, message: String },
    /// Configuration value failed validation rules.
    Validation {
        path: Option<PathBuf>,
        message: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(
                    formatter,
                    "failed to read config file '{}': {source}",
                    path.display()
                )
            }
            Self::Parse { path, message } => {
                write!(
                    formatter,
                    "failed to parse config file '{}': {message}",
                    path.display()
                )
            }
            Self::Validation {
                path: Some(path),
                message,
            } => {
                write!(
                    formatter,
                    "invalid configuration in '{}': {message}",
                    path.display()
                )
            }
            Self::Validation {
                path: None,
                message,
            } => {
                write!(formatter, "invalid configuration: {message}")
            }
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Top-level error returned by the `triage` command.
#[derive(Debug)]
pub enum TriageError {
    /// Error loading, parsing, or validating configuration.
    Config(ConfigError),
    /// Error during issue intake or validation.
    Intake(IntakeError),
    /// Error while rendering or writing reports.
    Report(ReportError),
    /// Error while loading, validating, or saving checkpoint state or run logs.
    State(StateError),
}

impl fmt::Display for TriageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(err) => fmt::Display::fmt(err, formatter),
            Self::Intake(err) => fmt::Display::fmt(err, formatter),
            Self::Report(err) => fmt::Display::fmt(err, formatter),
            Self::State(err) => fmt::Display::fmt(err, formatter),
        }
    }
}

impl std::error::Error for TriageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Config(err) => Some(err),
            Self::Intake(err) => Some(err),
            Self::Report(err) => Some(err),
            Self::State(err) => Some(err),
        }
    }
}

impl From<ConfigError> for TriageError {
    fn from(value: ConfigError) -> Self {
        Self::Config(value)
    }
}

impl From<IntakeError> for TriageError {
    fn from(value: IntakeError) -> Self {
        Self::Intake(value)
    }
}

impl From<ReportError> for TriageError {
    fn from(value: ReportError) -> Self {
        Self::Report(value)
    }
}

impl From<StateError> for TriageError {
    fn from(value: StateError) -> Self {
        Self::State(value)
    }
}
