//! Core issue, classification, and duplicate-suggestion models and validation rules.

use std::collections::HashSet;
use std::fmt;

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

/// Triage category assigned to an issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Bug,
    Enhancement,
    Documentation,
    Performance,
    Unknown,
}

impl Category {
    /// Stable lowercase snake_case name matching JSON serialization.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bug => "bug",
            Self::Enhancement => "enhancement",
            Self::Documentation => "documentation",
            Self::Performance => "performance",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for Category {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Field of an [`Issue`] cited by an [`Evidence`] quote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceField {
    Title,
    Body,
    Labels,
}

impl EvidenceField {
    /// Stable lowercase snake_case name matching JSON serialization.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Body => "body",
            Self::Labels => "labels",
        }
    }
}

impl fmt::Display for EvidenceField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Verbatim evidence quote citing a specific field of an issue.
///
/// `quote` must be an exact, non-empty substring of the cited field of the
/// cited issue (or equal to one of its label strings for [`EvidenceField::Labels`]).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Evidence {
    pub issue_number: u64,
    pub field: EvidenceField,
    pub quote: String,
}

impl Evidence {
    /// Construct a new evidence citation.
    pub fn new(issue_number: u64, field: EvidenceField, quote: impl Into<String>) -> Self {
        Self {
            issue_number,
            field,
            quote: quote.into(),
        }
    }

    /// Return `true` when this citation refers to `issue` and `quote` matches
    /// the cited field verbatim (exact characters).
    pub fn is_verbatim_in(&self, issue: &Issue) -> bool {
        if self.issue_number != issue.number || self.quote.is_empty() {
            return false;
        }
        match self.field {
            EvidenceField::Title => issue.title.contains(&self.quote),
            EvidenceField::Body => issue.body.contains(&self.quote),
            EvidenceField::Labels => issue.labels.iter().any(|label| label == &self.quote),
        }
    }
}

/// Deterministic classification result for a single issue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Classification {
    pub issue_number: u64,
    pub category: Category,
    pub confidence: f64,
    pub evidence: Vec<Evidence>,
}

impl Classification {
    /// Validate that `confidence` is finite in `0.0..=1.0`, `issue_number`
    /// matches `issue`, and every evidence quote is verbatim in `issue`.
    pub fn validate_against(&self, issue: &Issue) -> Result<(), ValidationError> {
        if self.issue_number != issue.number {
            return Err(ValidationError::new(format!(
                "classification issue_number #{} does not match issue #{}",
                self.issue_number, issue.number
            )));
        }
        if !self.confidence.is_finite() || !(0.0..=1.0).contains(&self.confidence) {
            return Err(ValidationError::new(format!(
                "classification confidence {} for issue #{} must be finite in 0.0..=1.0",
                self.confidence, self.issue_number
            )));
        }
        for item in &self.evidence {
            if !item.is_verbatim_in(issue) {
                return Err(ValidationError::new(format!(
                    "classification evidence quote {:?} for issue #{} field '{}' is not verbatim",
                    item.quote, item.issue_number, item.field
                )));
            }
        }
        Ok(())
    }
}

/// Suggested duplicate relationship between a later issue and an earlier candidate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DuplicateSuggestion {
    /// Number of the newer (later) issue being triaged.
    pub issue_number: u64,
    /// Number of the older (earlier) candidate issue.
    pub candidate_number: u64,
    /// Deterministic similarity score in `0.0..=1.0`.
    pub similarity: f64,
    /// Sorted unique normalized terms shared by both issues.
    pub shared_terms: Vec<String>,
    /// Verbatim quotes citing both the issue and the candidate.
    pub evidence: Vec<Evidence>,
}

impl DuplicateSuggestion {
    /// Validate ordering, score bounds, term determinism, and verbatim evidence
    /// from both `issue` and `candidate`.
    pub fn validate_against(
        &self,
        issue: &Issue,
        candidate: &Issue,
    ) -> Result<(), ValidationError> {
        if self.issue_number != issue.number {
            return Err(ValidationError::new(format!(
                "duplicate suggestion issue_number #{} does not match issue #{}",
                self.issue_number, issue.number
            )));
        }
        if self.candidate_number != candidate.number {
            return Err(ValidationError::new(format!(
                "duplicate suggestion candidate_number #{} does not match candidate #{}",
                self.candidate_number, candidate.number
            )));
        }
        if self.issue_number <= self.candidate_number {
            return Err(ValidationError::new(format!(
                "duplicate suggestion #{} -> #{} must reference an earlier candidate",
                self.issue_number, self.candidate_number
            )));
        }
        if !self.similarity.is_finite() || !(0.0..=1.0).contains(&self.similarity) {
            return Err(ValidationError::new(format!(
                "duplicate similarity {} for #{} -> #{} must be finite in 0.0..=1.0",
                self.similarity, self.issue_number, self.candidate_number
            )));
        }
        if self.shared_terms.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(ValidationError::new(format!(
                "duplicate shared_terms for #{} -> #{} must be sorted and unique",
                self.issue_number, self.candidate_number
            )));
        }

        let mut cited_issue = false;
        let mut cited_candidate = false;
        for item in &self.evidence {
            if item.issue_number == issue.number {
                if !item.is_verbatim_in(issue) {
                    return Err(ValidationError::new(format!(
                        "duplicate evidence quote {:?} for issue #{} field '{}' is not verbatim",
                        item.quote, item.issue_number, item.field
                    )));
                }
                cited_issue = true;
            } else if item.issue_number == candidate.number {
                if !item.is_verbatim_in(candidate) {
                    return Err(ValidationError::new(format!(
                        "duplicate evidence quote {:?} for candidate #{} field '{}' is not verbatim",
                        item.quote, item.issue_number, item.field
                    )));
                }
                cited_candidate = true;
            } else {
                return Err(ValidationError::new(format!(
                    "duplicate evidence cites unrelated issue #{} for #{} -> #{}",
                    item.issue_number, self.issue_number, self.candidate_number
                )));
            }
        }
        if !cited_issue || !cited_candidate {
            return Err(ValidationError::new(format!(
                "duplicate suggestion #{} -> #{} must cite verbatim evidence from both issues",
                self.issue_number, self.candidate_number
            )));
        }
        Ok(())
    }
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
