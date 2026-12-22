//! Offline JSON fixture issue source.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::IntakeError;
use crate::intake::{latest_updated_at, parse_rfc3339, FetchRequest, FetchResult, IssueSource};
use crate::model::{validate_issues, Issue};

/// Reads issues from a local JSON array file without network or credentials.
#[derive(Debug, Clone)]
pub struct FixtureSource {
    path: PathBuf,
}

impl FixtureSource {
    /// Construct a fixture source pointing at `path`.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Path to the fixture file.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl IssueSource for FixtureSource {
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResult, IntakeError> {
        let since_ts = match request.since.as_deref() {
            Some(raw) => Some(
                parse_rfc3339(raw).map_err(|reason| IntakeError::InvalidSince {
                    value: raw.to_string(),
                    reason,
                })?,
            ),
            None => None,
        };

        let raw = fs::read_to_string(&self.path).map_err(|source| IntakeError::Io {
            path: self.path.clone(),
            source,
        })?;

        let mut issues: Vec<Issue> =
            serde_json::from_str(&raw).map_err(|source| IntakeError::Json {
                context: format!("fixture '{}'", self.path.display()),
                source,
            })?;

        validate_issues(&issues)?;

        if let Some(since) = since_ts {
            issues.retain(|issue| match parse_rfc3339(&issue.updated_at) {
                Ok(updated) => updated >= since,
                Err(_) => false,
            });
        }

        if let Some(limit) = request.max_issues {
            issues.truncate(limit);
        }

        let cursor = latest_updated_at(&issues, request.since.as_deref());

        Ok(FetchResult {
            issues,
            cursor,
            etag: None,
            not_modified: false,
        })
    }
}
