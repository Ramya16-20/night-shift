# Night Shift Triage

Overnight triage for new GitHub issues: classify incoming issues, suggest
possible duplicates, and produce a morning report. The project starts in
dry-run mode so a human reviews any suggested changes.

## Current status

Issues 01 and 02 of [`PLAN.md`](PLAN.md) are implemented:

- Rust CLI built with `clap` (`--help`, `--version`, and `triage`)
- Issue data model (`Issue`) and fixture schema validation
- Offline fixture intake (`fixtures/issues.json` by default; no network or credentials needed)
- Read-only GitHub REST API intake (`ureq` v3) with pagination (`Link: rel="next"`), pull-request filtering, `since` filtering, conditional requests (`ETag` / `If-None-Match` / `304`), and rate-limit error reporting (`403`/`429`)
- Optional `GITHUB_TOKEN` environment variable support (sent only to `https://api.github.com` and never printed or logged)
- Unit and integration tests using a scripted fake HTTP transport (no network access in tests)

Classification, duplicate suggestions, verification and morning reports,
Omega checkpoints/restart-resume, and SonarQube checks are **not implemented yet**.
For now, `triage` performs intake only, prints a single summary line, and does
not write to `--state-dir` or `--out`.

## Quick start

Offline fixture mode requires no credentials or network access:

```sh
# Show help text (same output when run with no arguments)
cargo run -- --help

# Show the CLI version
cargo run -- --version

# Fetch issues from the bundled offline fixture (fixtures/issues.json)
cargo run -- triage

# Fetch from an explicit fixture with dry-run, limit, and timestamp filter
cargo run -- triage --fixture fixtures/issues.json --dry-run --max-issues 3 --since 2026-01-15T04:00:00Z

# Fetch issues read-only from GitHub (GITHUB_TOKEN is optional)
cargo run -- triage --repo owner/name --dry-run

# Run the test suite (offline, never hits the network)
cargo test
```

Passing no arguments prints help text and exits with status code `0`.
Unrecognized arguments or conflicting flags (such as specifying both
`--fixture` and `--repo`) exit with status code `2`.

## Fixture data

`fixtures/issues.json` is a synthetic GitHub-style issue dataset with six
issues. It powers offline fixture mode and includes:

- two similar crash reports for duplicate-suggestion tests
- a feature request and a documentation bug
- a vague, unlabeled issue that should route to human review
- a closed performance issue

Each issue has the fields expected from read-only intake: `number`, `title`,
`body`, `state`, `author`, `labels`, `created_at`, `updated_at`, `comments`,
and `html_url`. All data is fictional and safe to commit.

## Project layout

```text
.
├── .gitignore               # Build artifacts and local secret ignores
├── PLAN.md                  # Ordered implementation plan
├── Cargo.toml               # Rust package metadata and dependencies
├── fixtures/
│   └── issues.json          # Synthetic offline issue fixture
├── src/
│   ├── cli.rs               # clap CLI definition
│   ├── error.rs             # Validation and intake error types
│   ├── intake/
│   │   ├── mod.rs           # IssueSource trait, FetchRequest/Result, RFC3339 helper
│   │   ├── fixture.rs       # Offline JSON fixture source
│   │   └── github.rs        # Read-only GitHub REST API source and HttpTransport
│   ├── lib.rs               # Library entry point and CLI runner
│   ├── main.rs              # Thin binary wrapper
│   └── model.rs             # Issue model and validation rules
└── tests/
    ├── cli.rs               # CLI and end-to-end fixture triage tests
    ├── fixtures.rs          # Fixture JSON and schema checks
    └── intake.rs            # Validation and mocked GitHub intake tests
```

## Roadmap

- [x] 01. Scaffold the Rust CLI, fixtures, and README.
- [x] 02. Add read-only GitHub intake, pagination, rate limits, and fixture mode.
- [ ] 03. Produce structured classifications, confidence, evidence, and duplicate suggestions.
- [ ] 04. Verify results and generate a morning report; route uncertain cases to human review.
- [ ] 05. Integrate Omega checkpoints, restart/resume, and idempotent replay.
- [ ] 06. Add tests, an interrupted-run demo, and a six-hour run log.
- [ ] 07. Add SonarQube checks, documentation, and demo evidence.
