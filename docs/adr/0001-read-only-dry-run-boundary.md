# 0001. Read-only dry-run boundary

- **Status:** Accepted
- **Date:** 2026-12-23

## Context

Night Shift is designed to triage GitHub issues overnight without supervision.
Automatically mutating repository state (applying labels, posting comments, or
closing issues) carries high blast radius when classifications or duplicate
suggestions are wrong, especially on ambiguous or adversarial issue text.

## Decision

Night Shift contains **no GitHub write code anywhere in the repository**.
`src/intake/github.rs` exposes only read-only `GET` requests through
`HttpTransport`, and every run produces local morning reports for human review.
Even when `--dry-run` is omitted, no writes occur against GitHub.

Credentials are optional, read strictly from environment variables (default
`GITHUB_TOKEN`), restricted to the matching HTTPS API origin, and never
forwarded across redirects (`RedirectAuthHeaders::Never`).

## Consequences

- Operators can safely run Night Shift against live repositories and overnight
  schedules without risking unintended repository changes.
- Every suggested label or duplicate must be reviewed and applied by a human
  using the generated report.
- Future write automation, if ever requested, would require a new ADR with
  explicit opt-in guards, scopes, and approval workflows.
