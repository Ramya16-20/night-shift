# Night Shift Triage

Overnight triage for new GitHub issues: classify incoming issues, suggest
possible duplicates, and produce a morning report. The project starts in
dry-run mode so a human reviews any suggested changes.

## Current status

Issues 01–05 of [`PLAN.md`](PLAN.md) are implemented, and the watch harness,
expanded test suite, and interrupted-run demo for issue 06 are complete (a real
six-hour wall-clock run log is still pending):

- Rust CLI built with `clap` (`--help`, `--version`, and `triage`)
- Issue, classification, evidence, and duplicate-suggestion data models (`snake_case` JSON) with verbatim evidence validation
- Offline fixture intake (`fixtures/issues.json` by default; no network or credentials needed)
- Read-only GitHub REST API intake (`ureq` v3) with pagination (`Link: rel="next"`), pull-request filtering, `since` filtering, conditional requests (`ETag` / `If-None-Match` / `304`), and rate-limit error reporting (`403`/`429`)
- Optional `GITHUB_TOKEN` environment variable support (sent only to `https://api.github.com` and never printed or logged)
- Deterministic offline text normalization (markdown/URL stripping, stopword removal, light English suffix stemming; no external NLP crates)
- Deterministic rule-based classification (`RuleClassifier`) with confidence bounded strictly below `1.0` and verbatim `title`/`body`/`labels` evidence citations
- Deterministic duplicate suggestion detection using weighted Jaccard similarity (titles weighted higher than bodies) comparing each issue only against earlier issue numbers
- Verification and routing (`src/verify.rs`) checking verbatim evidence, score bounds, policy thresholds, duplicate candidate validity, and closed-issue skipping
- Deterministic morning report generation (`src/report.rs`) writing `report.md` and `report.json` to `--out` with no timestamps or random values
- Native Rust durable checkpoints (`state.json`), append-only run log (`log.jsonl`), explicit pipeline stages (`src/pipeline.rs`), restart/resume without duplicate work, idempotent replay, and demo/test `--fail-after` fault injection
- Watch mode for `triage` (`--watch`, `--interval`, `--duration`, `--cycles`) with cursor/ETag reuse, rate-limit backoff/retry (capped and bounded by remaining duration), cycle logging, and deterministic repeated-cycle reports
- Unit and integration tests using a scripted fake HTTP transport and a fake clock/sleeper (no network access or real sleeping in unit tests)
- Captured interrupted-run, resume, idempotent replay, and short watch-mode demo outputs in [`docs/DEMOS.md`](docs/DEMOS.md)

An external Omega SDK adapter and Tirion build integration remain **pending**
because no verified Omega SDK or Tirion specification is available in this
environment (see [`docs/OMEGA_INTEGRATION.md`](docs/OMEGA_INTEGRATION.md)).
A real six-hour wall-clock watch log (and live-repository credentials) and
SonarQube checks remain **pending**.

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
  at this stage; closed issues are skipped during verification (issue 04).
  Weighted Jaccard similarity weights title terms at `2.0` and body-only terms
  at `1.0`, emitting up to `3` suggestions per issue with similarity `>= 0.35`,
  sorted normalized `shared_terms`, and verbatim evidence quotes from both
  issues.

## Verification, routing, and morning reports

Issue 04 verifies analysis outputs before emitting reports:

- **Evidence checks (`src/verify.rs`)**: every classification and duplicate
  evidence citation must reference an existing issue and quote a non-empty
  verbatim substring of the cited field (`title`, `body`, or an exact entry in
  `labels`).
- **Bounds and policy constants**:
  - `MIN_CLASSIFICATION_CONFIDENCE = 0.6`: confidence must be finite in
    `0.0..=1.0` and at least `0.6`.
  - `MIN_DUPLICATE_SIMILARITY = 0.35` (matches `DUPLICATE_THRESHOLD`): duplicate
    similarity must be finite in `0.0..=1.0` and at least `0.35`, referencing an
    existing strictly earlier issue (`candidate_number < issue_number`), with
    sorted unique `shared_terms` and verbatim evidence from both issues.
  - Automatic suggestions require a non-`unknown` category and at least one
    valid evidence citation.
  - Invalid duplicate suggestions are dropped and add a human-review reason so
    problems are never silently hidden.
  - Closed issues (`state == "closed"`) are routed to `skipped_closed` with
    reason `"issue is closed"` and excluded from suggestions and human review.
- **Outputs (`src/report.rs`)**: `triage` creates `--out` (default
  `.night-shift/out`) and writes two deterministic files containing no
  wall-clock timestamps or random values:
  - `report.md`: title, source metadata, summary counts, `Suggested`,
    `Needs human review`, and `Skipped` sections with issue URLs and verbatim
    evidence quotes, plus a dry-run footer.
  - `report.json`: pretty-printed JSON (`schema_version: 1`, `source`,
    `dry_run: true`, `summary`, `suggestions`, `needs_review`, `skipped`) sorted
    by ascending issue number.
- **Dry-run guarantee**: Night Shift only performs read-only intake and local
  report generation. No GitHub writes are implemented or executed, even when
  `--dry-run` is omitted, and every suggestion requires human approval.

Example `cargo run -- triage --dry-run` output:

```text
fetched 6 issue(s) from fixture fixtures/issues.json
processed=6 reused=0 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: .night-shift/out/report.md
report json: .night-shift/out/report.json
```

## Checkpoints, resume, and idempotent replay

Issue 05 persists durable native Rust checkpoints inside `--state-dir` (default
`.night-shift`), creating the directory as needed:

- **`state.json`**: atomic snapshot written via temporary file in the same
  directory -> flush -> `sync_all` -> rename. Records:
  - `schema_version` (`1`) and `pipeline_version` (`rules-v1/dup-weighted-jaccard-v1`)
  - canonical `source` fingerprint (`fixture:<canonical path>` or `github:<owner>/<name>`)
  - intake `cursor` (latest `updated_at`) and optional GitHub `etag`
  - per-issue records keyed by issue number with `content_hash` (SHA-256 of
    `number`, `title`, `body`, `state`, `author`, `labels`, `created_at`,
    `updated_at`, `html_url`), `basis_hash` (SHA-256 of sorted earlier
    `(number, content_hash)` pairs), stored `classification`, stored
    `duplicate_suggestions`, and verified outcome (`status`, `reasons`,
    `duplicates`)
- **Compatibility validation**: loading an existing `state.json` with a
  different `schema_version`, `pipeline_version`, or `source` fingerprint fails
  with exit code `1` and instructs you to use a fresh `--state-dir` rather than
  silently mixing incompatible state.
- **Resume rules** (ascending issue number order):
  - Same `content_hash` and same `basis_hash`: full reuse (zero classifier
    calls, zero duplicate recomputation, no `issue_processed` log event).
  - Same `content_hash` and changed `basis_hash` (an earlier issue was added or
    modified): reuse stored classification, recompute duplicates and
    verification.
  - New issue or changed `content_hash`: recompute classification, duplicates,
    and verification, and checkpoint immediately.
  - Closed issues are recorded too so they are not re-evaluated on resume.
- **Idempotent replay**: final `report.md` and `report.json` are always
  regenerated from the current run's verified records (reused or recomputed).
  Replaying identical inputs performs zero new classifier calls and produces
  byte-identical reports.
- **`log.jsonl`**: append-only JSON Lines log with Unix epoch `timestamp` and
  `event` field:
  - `run_started` — emitted at the start of every run
  - `run_resumed` — emitted when an existing compatible `state.json` was loaded
  - `issue_processed` — emitted only when an issue is classified or has its
    duplicates recomputed (includes `number` and `classification_reused`)
  - `checkpoint_saved` — emitted after each atomic snapshot save
  - `run_interrupted` — emitted when `--fail-after` triggers early exit
  - `run_completed` — emitted after final reports are written
  - `cycle_started` — emitted at the start of each `--watch` cycle (includes `cycle`)
  - `cycle_completed` — emitted after each completed `--watch` cycle (includes `cycle`, `issues_fetched`, `processed`, `reused`, `duplicates_recomputed`, `not_modified`)
  - `rate_limited` — emitted in `--watch` mode when intake returns a rate-limit error (includes `cycle`, `status`, `requested_wait_ms`, `wait_ms`, `capped`, `message`)
- **Interruption simulation (`--fail-after <N>`)**: demo/test-only fault
  injection flag. Stops cleanly with exit code **`75`** after classifying and
  checkpointing `N` new issues when additional issues remain to classify,
  without writing final reports. Resume by rerunning the same command without
  `--fail-after`. (If `N` is greater than or equal to the number of issues to
  process, the run finishes normally with exit code `0`.)

Exit codes: `0` on success (or `--help` / `--version`), `1` on runtime or state
errors, `2` on CLI argument misuse, and `75` on simulated `--fail-after`
interruption.

## Watch mode and overnight harness

`triage` supports continuous polling without changing one-shot behavior:

- `--watch`: loop repeatedly until `--cycles`, `--duration`, or Ctrl+C.
- `--interval <DURATION>`: delay between completed cycles (default: `60s`).
- `--duration <DURATION>`: optional total run time (e.g. `6h`).
- `--cycles <N>`: optional maximum number of completed cycles (`>= 1`).

Duration values accept positive integers with units `ms`, `s`, `m`, `h`, or plain
seconds (e.g. `100ms`, `5s`, `15m`, `6h`, `30`). Zero, negative, fractional,
unknown-unit, and overflowing values are rejected with exit code `2`.

On each cycle, watch mode reloads the persisted `cursor` (sent as `since`) and
`etag` from `state.json`, merges returned issues into the known issue map
(persisted per record in `state.json` so incremental queries and HTTP `304`
responses never drop earlier issues from reports or duplicate checks), runs the
checkpointed pipeline, regenerates `report.md` and `report.json`, and appends
`cycle_started` / `cycle_completed` events to `log.jsonl`. Unchanged fixture
cycles reuse every issue (`processed=0 reused=6`) and produce byte-identical
reports.

If GitHub intake returns a rate-limit error (`403`/`429`) during watch mode,
Night Shift logs a `rate_limited` event, sleeps until reset (using
`DEFAULT_RATE_LIMIT_FALLBACK_WAIT = 60s` when no wait header is provided, capped
at `MAX_RATE_LIMIT_WAIT = 15m`, and bounded by remaining `--duration`), and
retries honestly logging whether the wait was capped. One-shot mode continues to
return the rate-limit error directly. Because `state.json` is written atomically
and `log.jsonl` is flushed per append, interrupting with Ctrl+C leaves durable
state intact (no external signal-handling crate is used).

Six-hour overnight fixture command (log written to `.night-shift/log.jsonl`,
state to `.night-shift/state.json`, reports to `.night-shift/out/`):

```sh
night-shift triage --fixture fixtures/issues.json --watch --interval 60s --duration 6h --state-dir .night-shift
```

For a real repository, replace `--fixture fixtures/issues.json` with
`--repo owner/name` (with optional `GITHUB_TOKEN`). Note: a real six-hour
wall-clock run and live-repository overnight log have **not** been executed in
this environment yet.

See [`docs/DEMOS.md`](docs/DEMOS.md) for captured PowerShell output from clean
triage, `--fail-after 2` interruption (exit `75`), resume, idempotent rerun,
byte-for-byte SHA-256 verification, report inspection, and a short 2-cycle watch
smoke run.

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
├── docs/
│   ├── DEMOS.md             # Captured interrupted-run, resume, and watch smoke demo outputs
│   └── OMEGA_INTEGRATION.md # Status of native checkpoints vs pending Omega/Tirion specs
├── fixtures/
│   └── issues.json          # Synthetic offline issue fixture
├── src/
│   ├── classify.rs          # Classifier trait and deterministic RuleClassifier
│   ├── cli.rs               # clap CLI definition
│   ├── duplicates.rs        # Deterministic weighted-Jaccard duplicate detection
│   ├── error.rs             # Validation, intake, state, and report error types
│   ├── intake/
│   │   ├── mod.rs           # IssueSource trait, FetchRequest/Result, RFC3339 helper
│   │   ├── fixture.rs       # Offline JSON fixture source
│   │   └── github.rs        # Read-only GitHub REST API source and HttpTransport
│   ├── lib.rs               # Library entry point, analyze_issues, and CLI runner
│   ├── main.rs              # Thin binary wrapper
│   ├── model.rs             # Issue, Classification, Evidence, and DuplicateSuggestion models
│   ├── normalize.rs         # Markdown stripping, stopwords, stemming, and span helpers
│   ├── pipeline.rs          # Explicit checkpointed stages (intake->classify->duplicates->verify->report)
│   ├── report.rs            # Deterministic Markdown and JSON morning report generator
│   ├── state.rs             # Atomic state.json snapshot, SHA-256 hashing, and log.jsonl writer
│   └── verify.rs            # Evidence/policy verification and human-review routing
└── tests/
    ├── checkpoints.rs       # Counting-classifier resume, basis invalidation, and CLI replay tests
    ├── cli.rs               # CLI and end-to-end fixture triage tests
    ├── fixtures.rs          # Fixture JSON and schema checks
    ├── intake.rs            # Validation and mocked GitHub intake tests
    ├── triage.rs            # Fixture classification, evidence, duplicate, and JSON tests
    ├── verify_report.rs     # Fixture verification, report structure, and determinism tests
    └── watch.rs             # Watch-mode CLI cycles, restart cursor reuse, duration, and exit-2 tests
```

## Roadmap

- [x] 01. Scaffold the Rust CLI, fixtures, and README.
- [x] 02. Add read-only GitHub intake, pagination, rate limits, and fixture mode.
- [x] 03. Produce structured classifications, confidence, evidence, and duplicate suggestions.
- [x] 04. Verify results and generate a morning report; route uncertain cases to human review.
- [x] 05. Native Rust checkpoints, restart/resume, and idempotent replay (external Omega adapter/Tirion build pending verified specs).
- [ ] 06. Add tests, an interrupted-run demo, and a six-hour run log (tests, `docs/DEMOS.md`, and watch harness complete; actual 6-hour run log pending).
- [ ] 07. Add SonarQube checks, documentation, and demo evidence.
