# Night Shift Triage

Overnight triage for new GitHub issues: classify incoming issues, suggest
possible duplicates, and produce a morning report. The project starts in
dry-run mode so a human reviews any suggested changes.

## Current status

Issues 01, 02, and 03 of [`PLAN.md`](PLAN.md) are implemented:

- Rust CLI built with `clap` (`--help`, `--version`, and `triage`)
- Issue, classification, evidence, and duplicate-suggestion data models (`snake_case` JSON) with verbatim evidence validation
- Offline fixture intake (`fixtures/issues.json` by default; no network or credentials needed)
- Read-only GitHub REST API intake (`ureq` v3) with pagination (`Link: rel="next"`), pull-request filtering, `since` filtering, conditional requests (`ETag` / `If-None-Match` / `304`), and rate-limit error reporting (`403`/`429`)
- Optional `GITHUB_TOKEN` environment variable support (sent only to `https://api.github.com` and never printed or logged)
- Deterministic offline text normalization (markdown/URL stripping, stopword removal, light English suffix stemming; no external NLP crates)
- Deterministic rule-based classification (`RuleClassifier`) with confidence bounded strictly below `1.0` and verbatim `title`/`body`/`labels` evidence citations
- Deterministic duplicate suggestion detection using weighted Jaccard similarity (titles weighted higher than bodies) comparing each issue only against earlier issue numbers
- Unit and integration tests using a scripted fake HTTP transport (no network access in tests)

Verification and morning reports, human-review routing, Omega
checkpoints/restart-resume, and SonarQube checks are **not implemented yet**.
`triage` prints the fetched summary, one line per issue sorted by number, and a
final count summary; it does not write to `--state-dir` or `--out`.

## Classification and duplicate suggestions

Issue 03 intentionally uses transparent, deterministic offline rules — **not**
machine learning, embeddings, or an LLM:

- **Normalization (`src/normalize.rs`)**: strips common markdown syntax and bare
  URLs (keeping `[link text](url)` text), lowercases, extracts alphanumeric tokens
  (skipping single characters and pure numbers), removes a small stopword list,
  and applies light suffix rules so forms like `crash`/`crashes`/`crashed`,
  `report`/`reports`/`reported`, and `save`/`saving` match.
- **Classification (`src/classify.rs`)**: `RuleClassifier` scores `bug`,
  `performance`, `documentation`, and `enhancement` using explicit named weights
  for labels (`5.0`), strong/weak title keywords and phrases (`2.5` / `1.0`), and
  strong/weak body keywords and phrases (`1.5` / `0.75`). Ties break in fixed
  order (`bug`, `performance`, `documentation`, `enhancement`). Confidence is
  computed via `score / (score + 2.5)` with a runner-up penalty and capped at
  `0.98`. Issues scoring below `2.5` become `unknown` with confidence `<= 0.25`.
  Up to `4` verbatim substrings are cited as evidence.
- **Duplicate suggestions (`src/duplicates.rs`)**: issues are sorted by ascending
  `number`, and each issue is compared only against strictly earlier issues
  (never itself or a later issue). Both `open` and `closed` issues may participate
  at this stage; routing closed candidates is deferred to issue 04. Weighted
  Jaccard similarity weights title terms at `2.0` and body-only terms at `1.0`,
  emitting up to `3` suggestions per issue with similarity `>= 0.35`, sorted
  normalized `shared_terms`, and verbatim evidence quotes from both issues.

Example `cargo run -- triage` output:

```text
fetched 6 issue(s) from fixture fixtures/issues.json
#101 bug confidence=0.83 evidence=4 duplicate_of=none
#102 bug confidence=0.83 evidence=4 duplicate_of=#101 similarity=0.50
#103 enhancement confidence=0.84 evidence=4 duplicate_of=none
#104 documentation confidence=0.79 evidence=4 duplicate_of=none
#105 unknown confidence=0.17 evidence=0 duplicate_of=none
#106 performance confidence=0.78 evidence=3 duplicate_of=none
classified 6 issue(s): bug=2 enhancement=1 documentation=1 performance=1 unknown=1; duplicate suggestions=1
```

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
│   ├── classify.rs          # Classifier trait and deterministic RuleClassifier
│   ├── cli.rs               # clap CLI definition
│   ├── duplicates.rs        # Deterministic weighted-Jaccard duplicate detection
│   ├── error.rs             # Validation and intake error types
│   ├── intake/
│   │   ├── mod.rs           # IssueSource trait, FetchRequest/Result, RFC3339 helper
│   │   ├── fixture.rs       # Offline JSON fixture source
│   │   └── github.rs        # Read-only GitHub REST API source and HttpTransport
│   ├── lib.rs               # Library entry point, analyze_issues, and CLI runner
│   ├── main.rs              # Thin binary wrapper
│   ├── model.rs             # Issue, Classification, Evidence, and DuplicateSuggestion models
│   └── normalize.rs         # Markdown stripping, stopwords, stemming, and span helpers
└── tests/
    ├── cli.rs               # CLI and end-to-end fixture triage tests
    ├── fixtures.rs          # Fixture JSON and schema checks
    ├── intake.rs            # Validation and mocked GitHub intake tests
    └── triage.rs            # Fixture classification, evidence, duplicate, and JSON tests
```

## Roadmap

- [x] 01. Scaffold the Rust CLI, fixtures, and README.
- [x] 02. Add read-only GitHub intake, pagination, rate limits, and fixture mode.
- [x] 03. Produce structured classifications, confidence, evidence, and duplicate suggestions.
- [ ] 04. Verify results and generate a morning report; route uncertain cases to human review.
- [ ] 05. Integrate Omega checkpoints, restart/resume, and idempotent replay.
- [ ] 06. Add tests, an interrupted-run demo, and a six-hour run log.
- [ ] 07. Add SonarQube checks, documentation, and demo evidence.
