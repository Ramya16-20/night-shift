use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use night_shift::error::IntakeError;
use night_shift::intake::fixture::FixtureSource;
use night_shift::intake::github::{
    parse_next_link, parse_repo, GitHubSource, HttpResponse, HttpTransport,
};
use night_shift::intake::{FetchRequest, IssueSource};
use night_shift::model::{validate_issues, Issue};

#[derive(Debug, Clone)]
struct RecordedRequest {
    url: String,
    headers: Vec<(String, String)>,
}

impl RecordedRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone)]
struct FakeTransport {
    responses: Rc<RefCell<VecDeque<Result<HttpResponse, IntakeError>>>>,
    requests: Rc<RefCell<Vec<RecordedRequest>>>,
}

impl FakeTransport {
    fn new(responses: Vec<Result<HttpResponse, IntakeError>>) -> Self {
        Self {
            responses: Rc::new(RefCell::new(responses.into())),
            requests: Rc::new(RefCell::new(Vec::new())),
        }
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.borrow().clone()
    }
}

impl HttpTransport for FakeTransport {
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<HttpResponse, IntakeError> {
        self.requests.borrow_mut().push(RecordedRequest {
            url: url.to_string(),
            headers: headers.to_vec(),
        });
        self.responses
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| panic!("unexpected extra request to {url}"))
    }
}

fn http_response(status: u16, headers: &[(&str, &str)], body: &str) -> HttpResponse {
    let mut map = BTreeMap::new();
    for (k, v) in headers {
        map.insert(k.to_ascii_lowercase(), (*v).to_string());
    }
    HttpResponse {
        status,
        headers: map,
        body: body.to_string(),
    }
}

fn valid_issue(number: u64) -> Issue {
    Issue {
        number,
        title: format!("Issue {number}"),
        body: "Some reproducible body".to_string(),
        state: "open".to_string(),
        author: "alice".to_string(),
        labels: vec!["bug".to_string()],
        created_at: "2026-01-15T01:00:00Z".to_string(),
        updated_at: "2026-01-15T02:00:00Z".to_string(),
        comments: 1,
        html_url: format!("https://github.com/example/repo/issues/{number}"),
    }
}

fn write_temp_fixture(name: &str, contents: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock is after epoch")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "night-shift-intake-test-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join(name);
    fs::write(&path, contents).expect("write temp fixture");
    path
}

fn cleanup_temp_file(path: &PathBuf) {
    let _ = fs::remove_file(path);
    if let Some(parent) = path.parent() {
        let _ = fs::remove_dir(parent);
    }
}

#[test]
fn fixture_source_loads_and_sets_cursor() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("issues.json");
    let source = FixtureSource::new(path);
    let result = source
        .fetch(&FetchRequest::default())
        .expect("bundled fixture loads");

    assert_eq!(result.issues.len(), 6);
    assert_eq!(result.cursor.as_deref(), Some("2026-01-15T06:00:00Z"));
    assert!(!result.not_modified);
    assert!(result.etag.is_none());
}

#[test]
fn fixture_source_filters_by_since_and_offset() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("issues.json");
    let source = FixtureSource::new(path);

    // 2026-01-15T05:30:00Z == 2026-01-15T07:30:00+02:00
    let result = source
        .fetch(&FetchRequest {
            since: Some("2026-01-15T07:30:00+02:00".to_string()),
            etag: None,
            max_issues: None,
        })
        .expect("since filter succeeds");

    let numbers: Vec<u64> = result.issues.iter().map(|i| i.number).collect();
    assert_eq!(numbers, vec![104, 105, 106]);
    assert_eq!(result.cursor.as_deref(), Some("2026-01-15T06:00:00Z"));
}

#[test]
fn fixture_validation_rejects_invalid_issues() {
    let mut zero_number = valid_issue(1);
    zero_number.number = 0;
    assert!(validate_issues(&[zero_number])
        .unwrap_err()
        .message()
        .contains("greater than 0"));

    let dup_a = valid_issue(7);
    let dup_b = valid_issue(7);
    assert!(validate_issues(&[dup_a, dup_b])
        .unwrap_err()
        .message()
        .contains("duplicate issue number #7"));

    let mut empty_title = valid_issue(2);
    empty_title.title = "   ".to_string();
    assert!(validate_issues(&[empty_title])
        .unwrap_err()
        .message()
        .contains("title"));

    let mut empty_body = valid_issue(3);
    empty_body.body = String::new();
    assert!(validate_issues(&[empty_body])
        .unwrap_err()
        .message()
        .contains("body"));

    let mut empty_author = valid_issue(4);
    empty_author.author = String::new();
    assert!(validate_issues(&[empty_author])
        .unwrap_err()
        .message()
        .contains("author"));

    let mut bad_state = valid_issue(5);
    bad_state.state = "triaged".to_string();
    assert!(validate_issues(&[bad_state])
        .unwrap_err()
        .message()
        .contains("open"));

    let mut empty_label = valid_issue(6);
    empty_label.labels = vec!["bug".to_string(), " ".to_string()];
    assert!(validate_issues(&[empty_label])
        .unwrap_err()
        .message()
        .contains("label"));

    let mut insecure_url = valid_issue(8);
    insecure_url.html_url = "http://github.com/example/repo/issues/8".to_string();
    assert!(validate_issues(&[insecure_url])
        .unwrap_err()
        .message()
        .contains("https://"));

    let invalid_json = write_temp_fixture("bad.json", "[{\"number\": 1}]");
    let err = FixtureSource::new(&invalid_json)
        .fetch(&FetchRequest::default())
        .unwrap_err();
    cleanup_temp_file(&invalid_json);
    assert!(matches!(err, IntakeError::Json { .. }));
}

#[test]
fn github_source_paginates_filters_prs_and_maps_fields() {
    let page1 = r#"[
        {
            "number": 10,
            "title": "First issue",
            "body": null,
            "state": "open",
            "user": null,
            "labels": [{"name": "bug"}, {"name": "triage"}],
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-02T00:00:00Z",
            "comments": 2,
            "html_url": "https://github.com/acme/widget/issues/10"
        },
        {
            "number": 11,
            "title": "A pull request",
            "body": "PR body",
            "state": "open",
            "user": {"login": "pr-author"},
            "labels": [],
            "created_at": "2026-01-02T00:00:00Z",
            "updated_at": "2026-01-02T01:00:00Z",
            "comments": 0,
            "html_url": "https://github.com/acme/widget/pull/11",
            "pull_request": {"url": "https://api.github.com/repos/acme/widget/pulls/11"}
        }
    ]"#;
    let page2 = r#"[
        {
            "number": 12,
            "title": "Second issue",
            "body": "Details here",
            "state": "closed",
            "user": {"login": "bob"},
            "labels": [{"name": "docs"}],
            "created_at": "2026-01-03T00:00:00Z",
            "updated_at": "2026-01-04T05:06:07Z",
            "comments": 5,
            "html_url": "https://github.com/acme/widget/issues/12"
        }
    ]"#;

    let transport = FakeTransport::new(vec![
        Ok(http_response(
            200,
            &[
                ("ETag", "\"etag-page-1\""),
                (
                    "Link",
                    "<https://api.github.com/repos/acme/widget/issues?state=all&per_page=100&sort=updated&direction=asc&page=2>; rel=\"next\", <https://api.github.com/repos/acme/widget/issues?page=2>; rel=\"last\"",
                ),
            ],
            page1,
        )),
        Ok(http_response(
            200,
            &[(
                "Link",
                "<https://api.github.com/repos/acme/widget/issues?page=1>; rel=\"prev\"",
            )],
            page2,
        )),
    ]);

    let source =
        GitHubSource::with_transport("acme/widget", None, transport.clone()).expect("valid repo");
    let result = source
        .fetch(&FetchRequest {
            since: Some("2026-01-01T00:00:00Z".to_string()),
            etag: Some("\"old-etag\"".to_string()),
            max_issues: None,
        })
        .expect("fetch succeeds");

    assert_eq!(result.issues.len(), 2);
    assert!(!result.not_modified);
    assert_eq!(result.etag.as_deref(), Some("\"etag-page-1\""));
    assert_eq!(result.cursor.as_deref(), Some("2026-01-04T05:06:07Z"));

    let first = &result.issues[0];
    assert_eq!(first.number, 10);
    assert_eq!(first.body, "");
    assert_eq!(first.author, "ghost");
    assert_eq!(first.labels, vec!["bug", "triage"]);

    let second = &result.issues[1];
    assert_eq!(second.number, 12);
    assert_eq!(second.body, "Details here");
    assert_eq!(second.author, "bob");
    assert_eq!(second.labels, vec!["docs"]);
    assert_eq!(second.state, "closed");
    assert_eq!(second.comments, 5);

    let requests = transport.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].url.contains("state=all"));
    assert!(requests[0].url.contains("per_page=100"));
    assert!(requests[0].url.contains("sort=updated"));
    assert!(requests[0].url.contains("direction=asc"));
    assert!(requests[0].url.contains("since=2026-01-01T00%3A00%3A00Z"));
    assert_eq!(requests[0].header("If-None-Match"), Some("\"old-etag\""));
    assert_eq!(requests[0].header("Authorization"), None);
    assert_eq!(requests[1].header("If-None-Match"), None);
    assert_eq!(requests[1].header("Authorization"), None);
}

#[test]
fn github_source_sends_auth_only_for_matching_api_origin_and_redacts_debug() {
    let secret = "ghp_super_secret_token_value";
    let transport = FakeTransport::new(vec![Ok(http_response(200, &[], "[]"))]);
    let source =
        GitHubSource::with_transport("acme/widget", Some(secret.to_string()), transport.clone())
            .expect("valid repo");

    let debug_text = format!("{source:?}");
    assert!(!debug_text.contains(secret));
    assert!(debug_text.contains("has_token: true"));

    source.fetch(&FetchRequest::default()).expect("ok");
    let requests = transport.requests();
    assert_eq!(
        requests[0].header("Authorization"),
        Some("Bearer ghp_super_secret_token_value")
    );

    // Custom GitHub Enterprise api_base receives the token when origin matches.
    let ghe_transport = FakeTransport::new(vec![Ok(http_response(200, &[], "[]"))]);
    let ghe_source = GitHubSource::with_transport(
        "acme/widget",
        Some(secret.to_string()),
        ghe_transport.clone(),
    )
    .expect("valid repo")
    .with_base_url("https://github.example.com/api/v3")
    .expect("valid base url");

    ghe_source.fetch(&FetchRequest::default()).expect("ok");
    assert_eq!(
        ghe_transport.requests()[0].header("Authorization"),
        Some("Bearer ghp_super_secret_token_value")
    );

    // Pagination link to a different origin (including api.github.com or another port)
    // must be rejected before sending a request or leaking Authorization.
    let cross_origin_transport = FakeTransport::new(vec![Ok(http_response(
        200,
        &[(
            "Link",
            "<https://api.github.com/repos/acme/widget/issues?page=2>; rel=\"next\"",
        )],
        "[]",
    ))]);
    let cross_origin_source = GitHubSource::with_transport(
        "acme/widget",
        Some(secret.to_string()),
        cross_origin_transport.clone(),
    )
    .expect("valid repo")
    .with_base_url("https://github.example.com/api/v3")
    .expect("valid base url");

    let err = cross_origin_source
        .fetch(&FetchRequest::default())
        .unwrap_err();
    assert!(matches!(err, IntakeError::UnsafeUrl { .. }));
    assert_eq!(cross_origin_transport.requests().len(), 1);

    let different_port_transport = FakeTransport::new(vec![Ok(http_response(
        200,
        &[(
            "Link",
            "<https://github.example.com:8443/api/v3/repos/acme/widget/issues?page=2>; rel=\"next\"",
        )],
        "[]",
    ))]);
    let different_port_source = GitHubSource::with_transport(
        "acme/widget",
        Some(secret.to_string()),
        different_port_transport.clone(),
    )
    .expect("valid repo")
    .with_base_url("https://github.example.com/api/v3")
    .expect("valid base url");

    let port_err = different_port_source
        .fetch(&FetchRequest::default())
        .unwrap_err();
    assert!(matches!(port_err, IntakeError::UnsafeUrl { .. }));
    assert_eq!(different_port_transport.requests().len(), 1);

    // Blank/whitespace tokens are treated as absent.
    let blank_transport = FakeTransport::new(vec![Ok(http_response(200, &[], "[]"))]);
    let blank_source = GitHubSource::with_transport(
        "acme/widget",
        Some("   ".to_string()),
        blank_transport.clone(),
    )
    .expect("valid repo");
    blank_source.fetch(&FetchRequest::default()).expect("ok");
    assert_eq!(blank_transport.requests()[0].header("Authorization"), None);
}

#[test]
fn github_source_handles_304_not_modified() {
    let transport = FakeTransport::new(vec![Ok(http_response(
        304,
        &[("ETag", "\"etag-same\"")],
        "",
    ))]);
    let source =
        GitHubSource::with_transport("acme/widget", None, transport.clone()).expect("valid repo");

    let result = source
        .fetch(&FetchRequest {
            since: Some("2026-01-05T00:00:00Z".to_string()),
            etag: Some("\"etag-same\"".to_string()),
            max_issues: None,
        })
        .expect("304 is not an error");

    assert!(result.not_modified);
    assert!(result.issues.is_empty());
    assert_eq!(result.etag.as_deref(), Some("\"etag-same\""));
    assert_eq!(result.cursor.as_deref(), Some("2026-01-05T00:00:00Z"));
    assert_eq!(
        transport.requests()[0].header("If-None-Match"),
        Some("\"etag-same\"")
    );
}

#[test]
fn github_source_reports_rate_limit_403_and_429() {
    let future_reset = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock ok")
        .as_secs()
        + 120;
    let reset_str = future_reset.to_string();

    let transport_403 = FakeTransport::new(vec![Ok(http_response(
        403,
        &[
            ("X-RateLimit-Remaining", "0"),
            ("X-RateLimit-Reset", &reset_str),
        ],
        r#"{"message": "API rate limit exceeded"}"#,
    ))]);
    let source_403 =
        GitHubSource::with_transport("acme/widget", None, transport_403).expect("valid repo");
    let err_403 = source_403.fetch(&FetchRequest::default()).unwrap_err();

    match &err_403 {
        IntakeError::RateLimited {
            status,
            wait,
            reset_at_epoch,
            ..
        } => {
            assert_eq!(*status, 403);
            assert_eq!(*reset_at_epoch, Some(future_reset));
            let duration = wait.expect("wait duration should be exposed");
            assert!(duration > Duration::from_secs(0) && duration <= Duration::from_secs(125));
        }
        other => panic!("expected RateLimited, got {other:?}"),
    }

    let transport_429 = FakeTransport::new(vec![Ok(http_response(
        429,
        &[("Retry-After", "45")],
        r#"{"message": "secondary rate limit"}"#,
    ))]);
    let source_429 =
        GitHubSource::with_transport("acme/widget", None, transport_429).expect("valid repo");
    let err_429 = source_429.fetch(&FetchRequest::default()).unwrap_err();

    match &err_429 {
        IntakeError::RateLimited {
            status,
            wait,
            retry_after_secs,
            ..
        } => {
            assert_eq!(*status, 429);
            assert_eq!(*retry_after_secs, Some(45));
            assert_eq!(*wait, Some(Duration::from_secs(45)));
        }
        other => panic!("expected RateLimited, got {other:?}"),
    }
    assert_eq!(err_429.retry_wait(), Some(Duration::from_secs(45)));
}

#[test]
fn github_source_reports_401_404_and_non_ratelimit_403() {
    let t401 = FakeTransport::new(vec![Ok(http_response(
        401,
        &[],
        r#"{"message": "Bad credentials"}"#,
    ))]);
    let e401 = GitHubSource::with_transport("acme/widget", None, t401)
        .unwrap()
        .fetch(&FetchRequest::default())
        .unwrap_err();
    assert!(matches!(e401, IntakeError::Unauthorized { .. }));
    assert!(e401.to_string().contains("Bad credentials"));

    let t404 = FakeTransport::new(vec![Ok(http_response(
        404,
        &[],
        r#"{"message": "Not Found"}"#,
    ))]);
    let e404 = GitHubSource::with_transport("acme/widget", None, t404)
        .unwrap()
        .fetch(&FetchRequest::default())
        .unwrap_err();
    assert!(matches!(e404, IntakeError::NotFound { .. }));
    assert!(e404.to_string().contains("Not Found"));

    let t403 = FakeTransport::new(vec![Ok(http_response(
        403,
        &[("X-RateLimit-Remaining", "50")],
        r#"{"message": "Forbidden"}"#,
    ))]);
    let e403 = GitHubSource::with_transport("acme/widget", None, t403)
        .unwrap()
        .fetch(&FetchRequest::default())
        .unwrap_err();
    assert!(matches!(e403, IntakeError::HttpStatus { status: 403, .. }));
}

#[test]
fn github_source_enforces_pagination_bound() {
    let next_link = "<https://api.github.com/repos/acme/widget/issues?page=2>; rel=\"next\"";
    let transport = FakeTransport::new(vec![
        Ok(http_response(200, &[("Link", next_link)], "[]")),
        Ok(http_response(200, &[("Link", next_link)], "[]")),
    ]);
    let source = GitHubSource::with_transport("acme/widget", None, transport.clone())
        .expect("valid repo")
        .with_max_pages(2);

    let err = source.fetch(&FetchRequest::default()).unwrap_err();
    assert!(matches!(err, IntakeError::PaginationLimit { max_pages: 2 }));
    assert_eq!(transport.requests().len(), 2);
}

#[test]
fn github_source_max_issues_stops_pagination_early() {
    let page1 = r#"[
        {
            "number": 1,
            "title": "One",
            "body": "b",
            "state": "open",
            "user": {"login": "u1"},
            "labels": [],
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "comments": 0,
            "html_url": "https://github.com/acme/widget/issues/1"
        },
        {
            "number": 2,
            "title": "Two",
            "body": "b",
            "state": "open",
            "user": {"login": "u2"},
            "labels": [],
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T01:00:00Z",
            "comments": 0,
            "html_url": "https://github.com/acme/widget/issues/2"
        }
    ]"#;
    let transport = FakeTransport::new(vec![Ok(http_response(
        200,
        &[(
            "Link",
            "<https://api.github.com/repos/acme/widget/issues?page=2>; rel=\"next\"",
        )],
        page1,
    ))]);
    let source =
        GitHubSource::with_transport("acme/widget", None, transport.clone()).expect("valid repo");

    let result = source
        .fetch(&FetchRequest {
            since: None,
            etag: None,
            max_issues: Some(1),
        })
        .expect("ok");

    assert_eq!(result.issues.len(), 1);
    assert_eq!(result.issues[0].number, 1);
    assert_eq!(transport.requests().len(), 1);
}

#[test]
fn github_source_rejects_unsafe_repo_and_pagination_urls() {
    for bad in [
        "",
        "owner",
        "owner/",
        "/repo",
        "owner/repo/extra",
        "owner/repo?x=1",
        "../repo",
        "owner/..",
        "owner/repo#frag",
        "owner/repo name",
    ] {
        assert!(
            parse_repo(bad).is_err(),
            "expected repo '{bad}' to be rejected"
        );
    }

    assert_eq!(
        parse_next_link("<https://api.github.com/next>; rel=next"),
        Some("https://api.github.com/next".to_string())
    );
    assert_eq!(
        parse_next_link("<https://api.github.com/prev>; rel=\"prev\""),
        None
    );

    let bad_origin = FakeTransport::new(vec![Ok(http_response(
        200,
        &[("Link", "<https://evil.example/issues?page=2>; rel=\"next\"")],
        "[]",
    ))]);
    let err = GitHubSource::with_transport("acme/widget", None, bad_origin)
        .unwrap()
        .fetch(&FetchRequest::default())
        .unwrap_err();
    assert!(matches!(err, IntakeError::UnsafeUrl { .. }));

    let insecure_link = FakeTransport::new(vec![Ok(http_response(
        200,
        &[(
            "Link",
            "<http://api.github.com/repos/acme/widget/issues?page=2>; rel=\"next\"",
        )],
        "[]",
    ))]);
    let err = GitHubSource::with_transport("acme/widget", None, insecure_link)
        .unwrap()
        .fetch(&FetchRequest::default())
        .unwrap_err();
    assert!(matches!(err, IntakeError::UnsafeUrl { .. }));
}
