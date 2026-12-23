# Night Shift Triage

Overnight triage for new GitHub issues: classify incoming issues, suggest
possible duplicates, and produce a morning report. Night Shift runs in
read-only dry-run mode so a human reviews every suggested change.

## Current status

Issues 01-04 are complete. The native Rust parts of issue 05, the watch harness,
tests, and demos for issue 06, and local quality checks, CI workflow, and
documentation for issue 07 are complete:

- Rust CLI built with `clap` (`--help`, `--version`, and `triage`)
- `#![forbid(unsafe_code)]` enforced in both crate roots and `Cargo.toml`
- Read-only issue intake from bundled offline fixtures (`fixtures/issues.json`)
  and the GitHub REST API (`ureq` v3, pagination, PR filtering, `since`
  filtering, `ETag`/`304`, rate-limit errors, optional `GITHUB_TOKEN` sent only
  to `https://api.github.com`)
- Deterministic offline normalization, rule-based classification
  (`RuleClassifier`, confidence `< 1.0`, verbatim evidence citations), and
  weighted-Jaccard duplicate suggestions comparing only against strictly earlier
  issues
- Verification and routing (`src/verify.rs`) validating verbatim evidence, score
  bounds, policy thresholds, duplicate candidates, and closed-issue skipping
- Deterministic morning report generation (`report.md`, `report.json`) with no
  timestamps or random values
- Native Rust durable checkpoints (`state.json`, atomic temp-file + `sync_all` +
  rename), append-only run log (`log.jsonl`), explicit pipeline stages,
  restart/resume without duplicate work, idempotent replay, and demo/test
  `--fail-after` fault injection (exit code `75`)
- Watch mode (`--watch`, `--interval`, `--duration`, `--cycles`) with cursor/ETag
  reuse, bounded rate-limit retry/backoff, and cycle logging
- Offline test suite (`82 passed; 0 failed; 0 ignored`) using a fake HTTP
  transport and fake clock/sleeper
- Local quality baseline (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo doc --no-deps` with `-D warnings`, `cargo test`) and GitHub Actions
  workflow (`.github/workflows/ci.yml`)
- Documentation and captured demo/check evidence in [`docs/DEMOS.md`](docs/DEMOS.md),
  [`docs/QUALITY.md`](docs/QUALITY.md), and [`docs/EVIDENCE.md`](docs/EVIDENCE.md)
- Live read-only GitHub smoke check against `octocat/Hello-World` (3 issues
  fetched without a token, exit `0`; recorded in [`docs/EVIDENCE.md`](docs/EVIDENCE.md))

Still **pending** (not available or not executed in this environment):

- External **Omega SDK adapter** and **Tirion build** integration (see [`docs/OMEGA_INTEGRATION.md`](docs/OMEGA_INTEGRATION.md))
- Real **six-hour wall-clock** watch run log
- **SonarQube** scan (scanner/server unavailable; Rust analyzer support unverified)
- Executing [`.github/workflows/ci.yml`](.github/workflows/ci.yml) on GitHub (no remote configured)

## Quick start

If Cargo is not on `PATH` in Windows PowerShell:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
```

```sh
# Build and run the offline test suite (never hits the network)
cargo build
cargo test

# Show help (same output when run with no arguments) or version
cargo run -- --help
cargo run -- --version

# Run offline triage using the bundled fixture (fixtures/issues.json)
cargo run -- triage --dry-run

# Simulate an interruption after 2 issues (exits 75), then resume, then replay
cargo run -- triage --fixture fixtures/issues.json --state-dir .night-shift --out .night-shift/out --fail-after 2 --dry-run
cargo run -- triage --fixture fixtures/issues.json --state-dir .night-shift --out .night-shift/out --dry-run
cargo run -- triage --fixture fixtures/issues.json --state-dir .night-shift --out .night-shift/out --dry-run

# Run a short 2-cycle watch smoke test on the offline fixture
cargo run -- triage --fixture fixtures/issues.json --watch --interval 10ms --cycles 2 --state-dir .night-shift --out .night-shift/out --dry-run

# Six-hour overnight fixture command (not yet executed end-to-end here)
cargo run -- triage --fixture fixtures/issues.json --watch --interval 60s --duration 6h --state-dir .night-shift

# Read-only live GitHub intake (GITHUB_TOKEN is optional)
cargo run -- triage --repo owner/name --dry-run
```

## CLI flags summary

Top-level options: `--help` (`-h`), `--version` (`-V`), or no arguments (prints
help and exits `0`).

Subcommand: `night-shift triage [OPTIONS]`

| Flag | Default | Description |
| --- | --- | --- |
| `--config <PATH>` | auto-load `night-shift.toml` | Optional TOML config file (see [`docs/CONFIGURATION.md`](docs/CONFIGURATION.md)) |
| `--fixture <PATH>` | `fixtures/issues.json` | Offline JSON fixture path (conflicts with `--repo`) |
| `--repo <OWNER/NAME>` | none | Read-only GitHub repository (conflicts with `--fixture`) |
| `--state-dir <DIR>` | `.night-shift` | Directory for `state.json` and `log.jsonl` |
| `--out <DIR>` | `.night-shift/out` | Directory for generated report files |
| `--format <FORMAT>` | `markdown,json` (or `[report].formats`) | Output format(s): `markdown`, `json`, `csv`, `html` (comma-separated or repeated) |
| `--jobs <N>` | `1` (or `[performance].jobs`) | Classification worker threads (`0` = auto up to `64`, max `64`; sequential when `1` or with `--fail-after`) |
| `--dry-run` | off (behavior is always read-only) | Prints dry-run confirmation note |
| `--max-issues <N>` | none | Maximum number of issues to fetch |
| `--since <RFC3339>` | none | Only fetch issues updated at or after this RFC3339 timestamp |
| `--fail-after <N>` | none | Demo/test fault injection: exit `75` after classifying `N` new issues |
| `--watch` | off | Poll repeatedly until `--cycles`, `--duration`, or Ctrl+C |
| `--interval <DURATION>` | `60s` | Delay between watch cycles (`ms`, `s`, `m`, `h`, or plain seconds) |
| `--duration <DURATION>` | none | Optional total duration bound for `--watch` |
| `--cycles <N>` | none | Optional maximum number of completed cycles (`>= 1`) |

Exit codes: `0` success (or `--help`/`--version`), `1` runtime/state/intake
error, `2` CLI misuse (invalid flags, durations, or cycle counts), and `75`
simulated `--fail-after` interruption.

## Operator commands

In addition to `triage`, Night Shift provides read-only operator utilities:

- `night-shift doctor [--config PATH] [--state-dir DIR] [--fixture PATH | --repo OWNER/NAME] [--online] [--json]` —
  offline by default. Validates configuration, report formats, state directory
  writability (warning without creating it if missing), `state.json`
  schema/pipeline/source compatibility, `log.jsonl` parseability, and whether
  the configured token env var is set (never printing its value). Pass
  `--online` to perform a read-only `GET <api_base>/rate_limit` check using the
  configured origin-restricted auth rules. Exits `0` when no checks fail
  (`warn` still exits `0`), `1` on any failure, and `2` on CLI misuse.
- `night-shift explain <NUMBER> [--state-dir DIR] [--json]` — inspects a stored
  issue record in `<state-dir>/state.json` and prints its decision
  (`suggested`, `needs_review`, or `skipped`), category/confidence, verbatim
  evidence citations, duplicate suggestions, review reasons, and short content
  and basis hashes.
- `night-shift completions <SHELL>` — generates shell completion scripts for
  `bash`, `zsh`, `fish`, `powershell`, or `elvish` to stdout.

```sh
night-shift doctor
night-shift doctor --fixture fixtures/issues.json --state-dir .night-shift --json
night-shift doctor --online
night-shift explain 101 --state-dir .night-shift
night-shift explain 105 --state-dir .night-shift --json
night-shift completions bash > ~/.local/share/bash-completion/completions/night-shift
```

## Configuration

Night Shift supports an optional validated TOML config file (`night-shift.toml` in the
current directory, or passed explicitly via `--config <PATH>`). Precedence is
CLI flags > config file > built-in defaults. Configure classifier mode (`rules`
default, optional OpenAI-compatible `hybrid` or `llm`), thresholds and extra
labels/keywords, duplicate threshold/cap, report formats, parallel jobs, and
GitHub Enterprise `api_base` / `token_env` settings. See
[`docs/CONFIGURATION.md`](docs/CONFIGURATION.md) and
[`night-shift.example.toml`](night-shift.example.toml).

### Optional LLM classification

By default (`classifier.mode = "rules"`), Night Shift runs completely offline with
deterministic rules. To opt into any OpenAI-compatible `/chat/completions` API,
set `mode = "hybrid"` (falls back to rules on failure) or `mode = "llm"` (returns
`unknown`/`0.0` on failure so verification routes the issue to human review) and
export the API key in the environment variable named by
`classifier.llm.api_key_env` (default `OPENAI_API_KEY`). Successful LLM responses
are schema-validated, evidence-checked verbatim, redacted on error, and cached
by content hash in `<state-dir>/llm-cache.json`. The LLM path is tested offline
with a scripted fake transport; no live LLM API call has been executed here.

## Output files

Runtime directories `.night-shift/` and `.night-shift-demo/` are listed in
`.gitignore` and should not be committed.

- `<state-dir>/state.json` - atomic checkpoint snapshot recording
  `schema_version` (`1`), `pipeline_version` (`rules-v1/dup-weighted-jaccard-v1`),
  canonical `source` fingerprint, `cursor`, optional `etag`, and per-issue
  records (`content_hash`, `basis_hash`, `classification`,
  `duplicate_suggestions`, `verified`, and last-seen `issue` payload).
  Incompatible `schema_version`, `pipeline_version`, or `source` fails with exit
  code `1` rather than mixing state.
- `<state-dir>/log.jsonl` - append-only JSON Lines event log with Unix epoch
  `timestamp` and `event` (`run_started`, `run_resumed`, `issue_processed`,
  `checkpoint_saved`, `run_interrupted`, `run_completed`, `cycle_started`,
  `cycle_completed`, `rate_limited`).
- `<out>/report.md` - deterministic Markdown morning report with summary counts,
  `Suggested`, `Needs human review`, `Skipped`, issue URLs, verbatim evidence
  quotes, and dry-run footer.
- `<out>/report.json` - deterministic pretty-printed JSON report
  (`schema_version: 1`, `source`, `dry_run: true`, `summary`, `suggestions`,
  `needs_review`, `skipped`) sorted by ascending issue number.
- `<out>/report.csv` - optional deterministic UTF-8 CSV (no BOM, `\n` endings)
  with columns `number,title,url,state,decision,category,confidence,duplicate_of,duplicate_similarity,review_reasons,evidence_count`.
  Cells starting with `=`, `+`, `-`, or `@` (after optional leading whitespace)
  are prefixed with `'` to prevent spreadsheet formula injection.
- `<out>/report.html` - optional self-contained single-file HTML dashboard with
  inline CSS/JS (no external assets), summary cards, client-side filter tabs
  (`All`, `Suggested`, `Needs review`, `Skipped`, `Duplicates`), escaped dynamic
  text, `http://`/`https://`-only links, and no wall-clock timestamps.

## Architecture overview

Pipeline stages live explicitly in `src/pipeline.rs`:

```text
intake -> normalize -> classify -> duplicates -> verify -> report
   |                                 |             |
   +----------- state.json (atomic checkpoints) ---+
   +----------- log.jsonl (append-only events) ----+
```

1. **Intake (`src/intake/`)**: `FixtureSource` (offline JSON) or `GitHubSource`
   (read-only GitHub REST API with `Link: rel="next"` pagination, PR filtering,
   `since`, `ETag`/`304`, and `403`/`429` rate-limit detection).
2. **Normalize (`src/normalize.rs`)**: strips markdown syntax and bare URLs,
   lowercases, drops single-character/numeric tokens and stopwords, and applies
   light English suffix stemming.
3. **Classify (`src/classify.rs`)**: deterministic `RuleClassifier` scoring
   `bug`, `performance`, `documentation`, and `enhancement` via named weights on
   labels, title, and body; confidence `< 1.0`; low scores become `unknown`; up
   to 4 verbatim evidence quotes.
4. **Duplicates (`src/duplicates.rs`)**: exact incremental inverted index
   (`DuplicateIndex`) for weighted Jaccard similarity (title terms `2.0`,
   body-only `1.0`), pruning unreachable candidates with weight-ratio and
   numerator bounds while comparing each issue only against strictly earlier
   issue numbers; emits up to 3 suggestions at `>= 0.35` with verbatim evidence
   from both sides. See [`docs/PERFORMANCE.md`](docs/PERFORMANCE.md).
5. **Verify (`src/verify.rs`)**: checks verbatim evidence, finite bounds,
   `MIN_CLASSIFICATION_CONFIDENCE = 0.6`, `MIN_DUPLICATE_SIMILARITY = 0.35`,
   drops invalid duplicates with review reasons, and skips closed issues with
   `"issue is closed"`.
6. **Report (`src/report.rs`)**: writes deterministic `report.md` and
   `report.json` with no timestamps or random identifiers.
7. **State & Watch (`src/state.rs`, `src/pipeline.rs`)**: content-hash and
   earlier-issue basis-hash resume rules ensure unchanged issues are reused with
   zero classifier calls, while earlier-issue edits reuse stored classifications
   and recompute only duplicates and verification. Watch mode retries rate
   limits (fallback `60s`, cap `15m`, bounded by remaining `--duration`) and
   preserves full reports across incremental cursor fetches and HTTP `304`.

## Testing

Run `cargo test` (offline; never accesses the network). The current suite runs
**82 passing tests** (0 failed, 0 ignored):

- `src/lib.rs` unit tests (38): normalization, classification, duplicates,
  verification, report rendering, state hashing/atomicity, CLI duration parsing,
  and watch-loop behavior using a fake clock/sleeper
- `tests/checkpoints.rs` (4): counting-classifier resume, basis invalidation,
  mismatched state rejection, and CLI replay byte equality
- `tests/cli.rs` (14): help/version flags, mutually exclusive flags, errors, and
  end-to-end fixture triage
- `tests/fixtures.rs` (4): schema and case-mix validation of `fixtures/issues.json`
- `tests/intake.rs` (11): fixture filtering and mocked GitHub intake
  (pagination, PR filtering, `304`, rate limits, host-restricted auth header)
- `tests/triage.rs` (4): fixture classification, duplicate detection, order
  independence, and JSON serialization
- `tests/verify_report.rs` (3): routing, report contents, and byte determinism
- `tests/watch.rs` (4): multi-cycle watch mode, restart cursor reuse, duration
  bound, and exit code `2` validation

See [`docs/QUALITY.md`](docs/QUALITY.md) for lint/doc/SonarQube status and
[`docs/EVIDENCE.md`](docs/EVIDENCE.md) for captured run evidence.

## Performance and jobs

Duplicate detection uses an exact incremental inverted index (`DuplicateIndex`)
with conservative weight-ratio and numerator pruning, avoiding unnecessary
all-pairs comparisons while producing results identical to brute-force scanning.
Optional parallel classification is available via `--jobs <N>` (or
`[performance].jobs` in config; default `1`, `0` for auto up to `64`, max `64`).
Parallel workers classify only issues needing a fresh classification using
`std::thread::scope`, while checkpoints and reports stay strictly sequential
and byte-identical to `--jobs 1`. Parallel preclassification is disabled when
`--fail-after` is set. See [`docs/PERFORMANCE.md`](docs/PERFORMANCE.md) for
synthetic benchmark measurements and [`docs/CONFIGURATION.md`](docs/CONFIGURATION.md)
for precedence rules.

## Limitations

- **Dry-run only**: no GitHub write code exists anywhere in the repository; all
  suggestions require human approval.
- **Rule-based analysis**: no LLM, embeddings, or ML model is used.
- **Pending external/long-running items**: Omega SDK/Tirion specs, SonarQube
  with Rust analyzer support, a real six-hour wall-clock run, and remote GitHub
  Actions CI execution. A live read-only GitHub smoke check was performed
  against `octocat/Hello-World` (see [`docs/EVIDENCE.md`](docs/EVIDENCE.md)).

## Project layout

```text
.
├── .github/workflows/ci.yml # GitHub Actions CI (fmt, clippy, test; not yet run remotely)
├── .gitignore               # Build artifacts, secrets, and runtime state ignores
├── Cargo.toml               # Rust package metadata, dependencies, and lint settings
├── PLAN.md                  # Ordered implementation plan
├── README.md                # Project overview and usage
├── docs/
│   ├── DEMOS.md             # Captured interrupted-run, resume, and watch smoke outputs
│   ├── EVIDENCE.md          # Verification command results and fresh demo evidence
│   ├── OMEGA_INTEGRATION.md # Native checkpoints vs pending Omega/Tirion specs
│   └── QUALITY.md           # Quality checks, SonarQube status, and limitations
├── fixtures/
│   └── issues.json          # Synthetic offline issue fixture (6 issues)
├── src/
│   ├── classify.rs          # Classifier trait and deterministic RuleClassifier
│   ├── cli.rs               # clap CLI definition and duration parsing
│   ├── duplicates.rs        # Weighted-Jaccard duplicate detection
│   ├── error.rs             # Validation, intake, report, state, and triage errors
│   ├── intake/
│   │   ├── mod.rs           # IssueSource trait, FetchRequest/Result, RFC3339 parser
│   │   ├── fixture.rs       # Offline JSON fixture source
│   │   └── github.rs        # Read-only GitHub REST API source and HttpTransport
│   ├── lib.rs               # Library entry point (#![forbid(unsafe_code)]) and CLI runner
│   ├── main.rs              # Thin binary wrapper (#![forbid(unsafe_code)])
│   ├── model.rs             # Issue, Classification, Evidence, and DuplicateSuggestion
│   ├── normalize.rs         # Markdown stripping, stopwords, stemming, span helpers
│   ├── pipeline.rs          # Explicit checkpointed stages and watch loop
│   ├── report.rs            # Deterministic Markdown and JSON morning reports
│   ├── state.rs             # Atomic state.json snapshot, SHA-256 hashing, log.jsonl
│   └── verify.rs            # Evidence/policy verification and human-review routing
└── tests/
    ├── checkpoints.rs       # Resume, basis invalidation, and CLI replay tests
    ├── cli.rs               # CLI and end-to-end fixture triage tests
    ├── fixtures.rs          # Fixture JSON and schema checks
    ├── intake.rs            # Validation and mocked GitHub intake tests
    ├── triage.rs            # Classification, duplicate, and JSON tests
    ├── verify_report.rs     # Verification, report structure, and determinism tests
    └── watch.rs             # Watch-mode CLI cycles, restart cursor reuse, and exit-2 tests
```

## Roadmap

- [x] 01. Scaffold the Rust CLI, fixtures, and README.
- [x] 02. Add read-only GitHub intake, pagination, rate limits, and fixture mode.
- [x] 03. Produce structured classifications, confidence, evidence, and duplicate suggestions.
- [x] 04. Verify results and generate a morning report; route uncertain cases to human review.
- [x] 05. Native Rust checkpoints, restart/resume, and idempotent replay (external Omega adapter and Tirion build pending verified specs).
- [ ] 06. Add tests, an interrupted-run demo, and a six-hour run log (watch harness, tests, and `docs/DEMOS.md` done; real six-hour run log pending).
- [ ] 07. Add SonarQube checks, documentation, and demo evidence (local fmt/clippy/doc/test checks, CI workflow, docs, and fresh demo evidence done; SonarQube pending).

## Contributing / Security

- Contributions are welcome — see [`CONTRIBUTING.md`](CONTRIBUTING.md) for prerequisites, offline test rules, and local checks.
- Please follow our [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md).
- To report a security vulnerability privately, see [`SECURITY.md`](SECURITY.md).
- Release notes live in [`CHANGELOG.md`](CHANGELOG.md).

## License

Licensed under the MIT License. See [`LICENSE`](LICENSE) for details.
