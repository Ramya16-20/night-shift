# Night Shift Triage

Overnight triage for new GitHub issues: classify incoming issues, suggest
possible duplicates, and produce a morning report. The project starts in
dry-run mode so a human reviews any suggested changes.

## Current status

Only issue 1 of [`PLAN.md`](PLAN.md) is drafted: a minimal Rust CLI
scaffold, a fixture issue dataset, tests for both, this README, and
`.gitignore`.

Issue intake, classification, duplicate suggestions, verification and
reporting, Omega integration, and SonarQube checks are **not implemented yet**.
The CLI intentionally rejects commands beyond `--help` and `--version`.

## Quick start

No credentials are needed. Cargo may need network access to fetch dependencies on the first build.
Tests have not yet been run in this environment; run them with Cargo once Rust is available.

```sh
# Show the scaffold help text
cargo run -- --help

# Show the CLI version
cargo run -- --version

# Run the scaffold test suite
cargo test
```

Passing no arguments prints the same help text as `--help`. Unrecognized
arguments exit with status code `2` and print an error to stderr.

## Fixture data

`fixtures/issues.json` is a synthetic GitHub-style issue dataset with six
issues. It is designed for later offline fixture-mode work and includes:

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
├── .gitignore           # Build artifacts and local secret ignores
├── PLAN.md              # Ordered implementation plan
├── Cargo.toml           # Rust package metadata and dependencies
├── fixtures/
│   └── issues.json      # Synthetic offline issue fixture
├── src/
│   ├── lib.rs           # Argument parser and usage text
│   └── main.rs          # CLI entry point
└── tests/
    ├── cli.rs           # Help, version, and error-path tests
    └── fixtures.rs      # Fixture JSON and schema checks
```

## Roadmap

- [x] 01. Scaffold the Rust CLI, fixtures, and README.
- [ ] 02. Add read-only GitHub intake, pagination, rate limits, and fixture mode.
- [ ] 03. Produce structured classifications, confidence, evidence, and duplicate suggestions.
- [ ] 04. Verify results and generate a morning report; route uncertain cases to human review.
- [ ] 05. Integrate Omega checkpoints, restart/resume, and idempotent replay.
- [ ] 06. Add tests, an interrupted-run demo, and a six-hour run log.
- [ ] 07. Add SonarQube checks, documentation, and demo evidence.
