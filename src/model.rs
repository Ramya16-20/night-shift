//! Core issue model and validation rules.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::error::ValidationError;

/// Normalized issue record shared across intake sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub number: u64,
    pub title: String,
    pub body: String,
    pub state: String,
    pub author: String,
    pub labels: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    pub comments: u64,
    pub html_url: String,
}

/// Validate a single issue against the fixture schema rules.
pub fn validate_issue(issue: &Issue) -> Result<(), ValidationError> {
    if issue.number == 0 {
        return Err(ValidationError::new("issue number must be greater than 0"));
    }

    let number = issue.number;

    for (field, value) in [
        ("title", issue.title.as_str()),
        ("body", issue.body.as_str()),
        ("author", issue.author.as_str()),
        ("created_at", issue.created_at.as_str()),
        ("updated_at", issue.updated_at.as_str()),
        ("html_url", issue.html_url.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(ValidationError::new(format!(
                "issue #{number} field '{field}' must not be empty"
            )));
        }
    }

    if !matches!(issue.state.as_str(), "open" | "closed") {
        return Err(ValidationError::new(format!(
            "issue #{number} state '{}' must be 'open' or 'closed'",
            issue.state
        )));
    }

    for (index, label) in issue.labels.iter().enumerate() {
        if label.trim().is_empty() {
            return Err(ValidationError::new(format!(
                "issue #{number} label at index {index} must not be empty"
            )));
        }
    }

    if !issue.html_url.starts_with("https://") {
        return Err(ValidationError::new(format!(
            "issue #{number} html_url '{}' must start with 'https://'",
            issue.html_url
        )));
    }

    Ok(())
}

/// Validate a slice of issues against the fixture schema rules, including uniqueness.
pub fn validate_issues(issues: &[Issue]) -> Result<(), ValidationError> {
    let mut seen = HashSet::with_capacity(issues.len());

    for issue in issues {
        validate_issue(issue)?;
        if !seen.insert(issue.number) {
            return Err(ValidationError::new(format!(
                "duplicate issue number #{} in dataset",
                issue.number
            )));
        }
    }

    Ok(())
}
