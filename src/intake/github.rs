//! Read-only GitHub REST API issue intake source.

use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::Value;

use crate::error::IntakeError;
use crate::intake::{latest_updated_at, parse_rfc3339, FetchRequest, FetchResult, IssueSource};
use crate::model::Issue;

/// Default GitHub REST API base URL. Only this host receives the `Authorization` header.
pub const DEFAULT_API_BASE: &str = "https://api.github.com";

/// Default upper bound on pagination requests per fetch.
pub const DEFAULT_MAX_PAGES: usize = 100;

/// Issues requested per page (GitHub REST API maximum).
const PER_PAGE: usize = 100;

/// Response returned by an [`HttpTransport`] GET request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// HTTP status code.
    pub status: u16,
    /// Response headers with lowercase ASCII keys.
    pub headers: BTreeMap<String, String>,
    /// Response body text.
    pub body: String,
}

impl HttpResponse {
    /// Look up a response header by lowercase name.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

/// Read-only HTTP transport abstraction for testability.
pub trait HttpTransport {
    /// Execute an HTTP GET request with the provided headers.
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<HttpResponse, IntakeError>;
}

/// Real HTTP transport backed by `ureq`.
#[derive(Debug, Clone)]
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl UreqTransport {
    /// Create a transport with standard read-only timeouts and no automatic error status throw.
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .redirect_auth_headers(ureq::config::RedirectAuthHeaders::Never)
            .timeout_global(Some(Duration::from_secs(30)))
            .build();
        Self {
            agent: config.new_agent(),
        }
    }
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpTransport for UreqTransport {
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<HttpResponse, IntakeError> {
        let mut request = self.agent.get(url);
        for (name, value) in headers {
            request = request.header(name.as_str(), value.as_str());
        }

        let mut response = request.call().map_err(|err| IntakeError::Transport {
            message: err.to_string(),
        })?;

        let status = response.status().as_u16();
        let mut response_headers = BTreeMap::new();
        for (name, value) in response.headers() {
            let key = name.as_str().to_ascii_lowercase();
            let val = value.to_str().unwrap_or("").to_string();
            if key == "link" {
                response_headers
                    .entry(key)
                    .and_modify(|existing: &mut String| {
                        existing.push_str(", ");
                        existing.push_str(&val);
                    })
                    .or_insert(val);
            } else {
                response_headers.insert(key, val);
            }
        }

        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|err| IntakeError::Transport {
                message: err.to_string(),
            })?;

        Ok(HttpResponse {
            status,
            headers: response_headers,
            body,
        })
    }
}

/// Read-only GitHub issues source supporting pagination, conditional requests, and rate limits.
pub struct GitHubSource<T = UreqTransport> {
    owner: String,
    name: String,
    token: Option<String>,
    base_url: String,
    max_pages: usize,
    transport: T,
}

impl<T: fmt::Debug> fmt::Debug for GitHubSource<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHubSource")
            .field("repo", &format!("{}/{}", self.owner, self.name))
            .field("has_token", &self.token.is_some())
            .field("base_url", &self.base_url)
            .field("max_pages", &self.max_pages)
            .field("transport", &self.transport)
            .finish()
    }
}

impl GitHubSource<UreqTransport> {
    /// Construct a GitHub source using the real `ureq` transport and default API host.
    pub fn new(repo: &str, token: Option<String>) -> Result<Self, IntakeError> {
        Self::with_transport(repo, token, UreqTransport::new())
    }
}

impl<T: HttpTransport> GitHubSource<T> {
    /// Construct a GitHub source with a custom transport (for tests).
    pub fn with_transport(
        repo: &str,
        token: Option<String>,
        transport: T,
    ) -> Result<Self, IntakeError> {
        let (owner, name) = parse_repo(repo)?;
        let token = token.filter(|t| !t.trim().is_empty());
        Ok(Self {
            owner,
            name,
            token,
            base_url: DEFAULT_API_BASE.to_string(),
            max_pages: DEFAULT_MAX_PAGES,
            transport,
        })
    }

    /// Override the API base URL (validated to be HTTPS without query/fragment).
    ///
    /// The `Authorization` header is sent only when the request URL origin matches
    /// the configured `base_url` origin.
    pub fn with_base_url(mut self, base_url: &str) -> Result<Self, IntakeError> {
        let trimmed = base_url.trim_end_matches('/');
        validate_api_base_url(trimmed)?;
        self.base_url = trimmed.to_string();
        Ok(self)
    }

    /// Override the maximum number of pages fetched before returning an error.
    pub fn with_max_pages(mut self, max_pages: usize) -> Self {
        self.max_pages = max_pages.max(1);
        self
    }

    /// Repository identifier in `owner/name` form.
    pub fn repo(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    fn first_page_url(&self, since: Option<&str>) -> String {
        let mut url = format!(
            "{}/repos/{}/{}/issues?state=all&per_page={PER_PAGE}&sort=updated&direction=asc&page=1",
            self.base_url, self.owner, self.name
        );
        if let Some(since_value) = since {
            url.push_str("&since=");
            url.push_str(&percent_encode_query(since_value));
        }
        url
    }

    fn build_headers(&self, url: &str, etag: Option<&str>) -> Vec<(String, String)> {
        build_request_headers(url, &self.base_url, self.token.as_deref(), etag)
    }
}

/// Core REST API rate-limit status returned by `GET <api_base>/rate_limit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimitInfo {
    /// Maximum core requests permitted in the current window.
    pub limit: u64,
    /// Remaining core requests available in the current window.
    pub remaining: u64,
    /// Unix epoch timestamp (seconds) when the core window resets.
    pub reset: u64,
}

/// Perform a read-only `GET <api_base>/rate_limit` request using the same
/// HTTPS validation and origin-restricted `Authorization` header rules as
/// [`GitHubSource`].
pub fn fetch_rate_limit<T: HttpTransport>(
    api_base: &str,
    token: Option<&str>,
    transport: &T,
) -> Result<RateLimitInfo, IntakeError> {
    let trimmed = api_base.trim_end_matches('/');
    validate_api_base_url(trimmed)?;
    let url = format!("{trimmed}/rate_limit");
    validate_https_url(&url)?;
    if !origins_match(&url, trimmed) {
        return Err(IntakeError::UnsafeUrl {
            url,
            reason: "rate_limit URL changed origin",
        });
    }

    let token = token.filter(|t| !t.trim().is_empty());
    let headers = build_request_headers(&url, trimmed, token, None);
    let response = transport.get(&url, &headers)?;

    match response.status {
        200 => parse_rate_limit_response(&response.body, &url),
        401 => Err(IntakeError::Unauthorized {
            message: extract_api_message(&response.body),
        }),
        404 => Err(IntakeError::NotFound {
            message: extract_api_message(&response.body),
        }),
        403 | 429 => Err(map_rate_limit_or_status(&response)),
        status => Err(IntakeError::HttpStatus {
            status,
            message: extract_api_message(&response.body),
        }),
    }
}

fn build_request_headers(
    url: &str,
    base_url: &str,
    token: Option<&str>,
    etag: Option<&str>,
) -> Vec<(String, String)> {
    let mut headers = vec![
        (
            "Accept".to_string(),
            "application/vnd.github+json".to_string(),
        ),
        (
            "User-Agent".to_string(),
            format!("night-shift/{}", env!("CARGO_PKG_VERSION")),
        ),
        ("X-GitHub-Api-Version".to_string(), "2022-11-28".to_string()),
    ];

    if let Some(token) = token {
        if origins_match(url, base_url) {
            headers.push(("Authorization".to_string(), format!("Bearer {token}")));
        }
    }

    if let Some(etag_value) = etag {
        if !etag_value.contains('\r') && !etag_value.contains('\n') {
            headers.push(("If-None-Match".to_string(), etag_value.to_string()));
        }
    }

    headers
}

fn map_rate_limit_or_status(response: &HttpResponse) -> IntakeError {
    let remaining = response.header("x-ratelimit-remaining").map(str::trim);
    let retry_after_secs = response
        .header("retry-after")
        .and_then(|v| v.trim().parse::<u64>().ok());
    let reset_at_epoch = response
        .header("x-ratelimit-reset")
        .and_then(|v| v.trim().parse::<u64>().ok());
    let message = extract_api_message(&response.body);

    if response.status == 429 || remaining == Some("0") || retry_after_secs.is_some() {
        let wait = retry_after_secs.map(Duration::from_secs).or_else(|| {
            reset_at_epoch.map(|reset| {
                let now = current_epoch_secs();
                Duration::from_secs(reset.saturating_sub(now))
            })
        });
        return IntakeError::RateLimited {
            status: response.status,
            wait,
            retry_after_secs,
            reset_at_epoch,
            message,
        };
    }

    IntakeError::HttpStatus {
        status: response.status,
        message,
    }
}

#[derive(Debug, Deserialize)]
struct RawRateLimitResponse {
    #[serde(default)]
    resources: Option<RawRateLimitResources>,
    #[serde(default)]
    rate: Option<RawRateLimitBucket>,
}

#[derive(Debug, Deserialize)]
struct RawRateLimitResources {
    #[serde(default)]
    core: Option<RawRateLimitBucket>,
}

#[derive(Debug, Deserialize)]
struct RawRateLimitBucket {
    limit: u64,
    remaining: u64,
    reset: u64,
}

fn parse_rate_limit_response(body: &str, url: &str) -> Result<RateLimitInfo, IntakeError> {
    let parsed: RawRateLimitResponse =
        serde_json::from_str(body).map_err(|source| IntakeError::Json {
            context: format!("GitHub rate_limit response '{url}'"),
            source,
        })?;
    let bucket = parsed
        .resources
        .and_then(|resources| resources.core)
        .or(parsed.rate)
        .ok_or_else(|| IntakeError::HttpStatus {
            status: 200,
            message: "rate_limit response is missing resources.core".to_string(),
        })?;
    Ok(RateLimitInfo {
        limit: bucket.limit,
        remaining: bucket.remaining,
        reset: bucket.reset,
    })
}

impl<T: HttpTransport> IssueSource for GitHubSource<T> {
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResult, IntakeError> {
        if let Some(raw_since) = request.since.as_deref() {
            parse_rfc3339(raw_since).map_err(|reason| IntakeError::InvalidSince {
                value: raw_since.to_string(),
                reason,
            })?;
        }

        if request.max_issues == Some(0) {
            return Ok(FetchResult {
                issues: Vec::new(),
                cursor: request.since.clone(),
                etag: request.etag.clone(),
                not_modified: false,
            });
        }

        extract_https_origin(&self.base_url).ok_or_else(|| IntakeError::UnsafeUrl {
            url: self.base_url.clone(),
            reason: "base URL must be a valid https:// origin",
        })?;

        let mut next_url = Some(self.first_page_url(request.since.as_deref()));
        let mut issues = Vec::new();
        let mut response_etag = None;
        let mut pages_fetched = 0usize;

        while let Some(url) = next_url.take() {
            validate_https_url(&url)?;
            if !origins_match(&url, &self.base_url) {
                return Err(IntakeError::UnsafeUrl {
                    url,
                    reason: "pagination URL changed origin",
                });
            }

            if pages_fetched >= self.max_pages {
                return Err(IntakeError::PaginationLimit {
                    max_pages: self.max_pages,
                });
            }

            let conditional_etag = if pages_fetched == 0 {
                request.etag.as_deref()
            } else {
                None
            };
            let headers = self.build_headers(&url, conditional_etag);
            let response = self.transport.get(&url, &headers)?;
            pages_fetched += 1;

            if pages_fetched == 1 {
                response_etag = response.header("etag").map(str::to_string);
            }

            match response.status {
                200 => {
                    let page_issues = parse_github_issues(&response.body, &url)?;
                    issues.extend(page_issues);

                    if let Some(limit) = request.max_issues {
                        if issues.len() >= limit {
                            issues.truncate(limit);
                            break;
                        }
                    }

                    next_url = response.header("link").and_then(parse_next_link);
                }
                304 if pages_fetched == 1 => {
                    return Ok(FetchResult {
                        issues: Vec::new(),
                        cursor: request.since.clone(),
                        etag: response_etag.or_else(|| request.etag.clone()),
                        not_modified: true,
                    });
                }
                401 => {
                    return Err(IntakeError::Unauthorized {
                        message: extract_api_message(&response.body),
                    });
                }
                404 => {
                    return Err(IntakeError::NotFound {
                        message: extract_api_message(&response.body),
                    });
                }
                403 | 429 => {
                    return Err(map_rate_limit_or_status(&response));
                }
                status => {
                    return Err(IntakeError::HttpStatus {
                        status,
                        message: extract_api_message(&response.body),
                    });
                }
            }
        }

        let cursor = latest_updated_at(&issues, request.since.as_deref());

        Ok(FetchResult {
            issues,
            cursor,
            etag: response_etag,
            not_modified: false,
        })
    }
}

/// Validate a GitHub repository identifier in strict `owner/name` form.
pub fn parse_repo(repo: &str) -> Result<(String, String), IntakeError> {
    let mut parts = repo.split('/');
    let owner = parts.next().unwrap_or("");
    let name = parts.next().unwrap_or("");
    if parts.next().is_some() {
        return Err(IntakeError::InvalidRepo {
            repo: repo.to_string(),
            reason: "must contain exactly one '/' separating owner and repository name",
        });
    }

    if !is_safe_repo_segment(owner) || !is_safe_repo_segment(name) {
        return Err(IntakeError::InvalidRepo {
            repo: repo.to_string(),
            reason: "owner and repository name must be non-empty and contain only ASCII letters, digits, '-', '_', or '.'",
        });
    }

    Ok((owner.to_string(), name.to_string()))
}

fn is_safe_repo_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub(crate) fn validate_https_url(url: &str) -> Result<(), IntakeError> {
    if !url.starts_with("https://") {
        return Err(IntakeError::UnsafeUrl {
            url: url.to_string(),
            reason: "only https:// URLs are permitted",
        });
    }
    if url
        .bytes()
        .any(|b| b.is_ascii_control() || b.is_ascii_whitespace() || b == b'\\')
    {
        return Err(IntakeError::UnsafeUrl {
            url: url.to_string(),
            reason: "URL contains unsafe whitespace, control, or backslash characters",
        });
    }
    let Some(origin) = extract_https_origin(url) else {
        return Err(IntakeError::UnsafeUrl {
            url: url.to_string(),
            reason: "URL must include a valid host without userinfo",
        });
    };
    if origin.is_empty() {
        return Err(IntakeError::UnsafeUrl {
            url: url.to_string(),
            reason: "URL host must not be empty",
        });
    }
    Ok(())
}

pub(crate) fn validate_api_base_url(url: &str) -> Result<(), IntakeError> {
    validate_https_url(url)?;
    if url.contains(['?', '#']) {
        return Err(IntakeError::UnsafeUrl {
            url: url.to_string(),
            reason: "API base URL must not contain query parameters or fragments",
        });
    }
    Ok(())
}

pub(crate) fn extract_https_origin(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    Some(authority)
}

fn normalize_https_origin(origin: &str) -> (&str, &str) {
    if let Some(rest) = origin.strip_prefix('[') {
        if let Some(close) = rest.find(']') {
            let host = &origin[..=close + 1];
            let after = &rest[close + 1..];
            let port = after.strip_prefix(':').unwrap_or("443");
            return (host, port);
        }
        return (origin, "443");
    }
    match origin.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
            (host, port)
        }
        _ => (origin, "443"),
    }
}

pub(crate) fn origins_match(left_url: &str, right_url: &str) -> bool {
    let (Some(left), Some(right)) = (
        extract_https_origin(left_url),
        extract_https_origin(right_url),
    ) else {
        return false;
    };
    let (lh, lp) = normalize_https_origin(left);
    let (rh, rp) = normalize_https_origin(right);
    lh.eq_ignore_ascii_case(rh) && lp == rp
}

/// Return `true` if `base_url` refers to the default `https://api.github.com` endpoint.
pub(crate) fn is_default_api_base(base_url: &str) -> bool {
    let trimmed = base_url.trim_end_matches('/');
    origins_match(trimmed, DEFAULT_API_BASE)
        && trimmed
            .strip_prefix("https://")
            .and_then(|rest| rest.find('/'))
            .is_none()
}

/// Extract the URL for `rel="next"` from an HTTP `Link` header.
pub fn parse_next_link(header: &str) -> Option<String> {
    for part in header.split(',') {
        let mut segments = part.split(';');
        let Some(url_part) = segments.next() else {
            continue;
        };
        let url_trimmed = url_part.trim();
        let Some(url) = url_trimmed
            .strip_prefix('<')
            .and_then(|s| s.strip_suffix('>'))
        else {
            continue;
        };

        for param in segments {
            let param = param.trim();
            if let Some(value) = param.strip_prefix("rel=") {
                let value = value.trim().trim_matches('"');
                if value == "next" {
                    return Some(url.to_string());
                }
            }
        }
    }
    None
}

fn percent_encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(hex_upper(byte >> 4));
            out.push(hex_upper(byte & 0x0F));
        }
    }
    out
}

fn hex_upper(nibble: u8) -> char {
    match nibble {
        0..=9 => char::from(b'0' + nibble),
        10..=15 => char::from(b'A' + (nibble - 10)),
        _ => '0',
    }
}

#[derive(Debug, Deserialize)]
struct RawGitHubIssue {
    number: u64,
    title: String,
    #[serde(default)]
    body: Option<String>,
    state: String,
    #[serde(default)]
    user: Option<RawGitHubUser>,
    #[serde(default)]
    labels: Vec<RawGitHubLabel>,
    created_at: String,
    updated_at: String,
    comments: u64,
    html_url: String,
}

#[derive(Debug, Deserialize)]
struct RawGitHubUser {
    login: String,
}

#[derive(Debug, Deserialize)]
struct RawGitHubLabel {
    name: String,
}

fn parse_github_issues(body: &str, url: &str) -> Result<Vec<Issue>, IntakeError> {
    let items: Vec<Value> = serde_json::from_str(body).map_err(|source| IntakeError::Json {
        context: format!("GitHub response '{url}'"),
        source,
    })?;

    let mut issues = Vec::with_capacity(items.len());
    for item in items {
        let is_pr = item
            .as_object()
            .is_some_and(|obj| obj.contains_key("pull_request"));
        if is_pr {
            continue;
        }

        let raw: RawGitHubIssue =
            serde_json::from_value(item).map_err(|source| IntakeError::Json {
                context: format!("GitHub issue object from '{url}'"),
                source,
            })?;

        issues.push(Issue {
            number: raw.number,
            title: raw.title,
            body: raw.body.unwrap_or_default(),
            state: raw.state,
            author: raw
                .user
                .map(|u| u.login)
                .unwrap_or_else(|| "ghost".to_string()),
            labels: raw.labels.into_iter().map(|l| l.name).collect(),
            created_at: raw.created_at,
            updated_at: raw.updated_at,
            comments: raw.comments,
            html_url: raw.html_url,
        });
    }

    Ok(issues)
}

fn extract_api_message(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        if let Some(msg) = value.get("message").and_then(Value::as_str) {
            let trimmed = msg.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        "no response body".to_string()
    } else if trimmed.chars().count() > 200 {
        let truncated: String = trimmed.chars().take(200).collect();
        format!("{truncated}...")
    } else {
        trimmed.to_string()
    }
}

fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
