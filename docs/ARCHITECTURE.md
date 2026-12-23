# Architecture

This document describes the design, module boundaries, data flow, invariants,
checkpointing model, concurrency semantics, and security boundaries of
`night-shift` (`0.2.0`).

## Goals and non-goals

### Goals

- **Strictly read-only triage**: fetch issues from a local fixture or the GitHub REST API without any write endpoints or side effects on GitHub.
- **Deterministic, reproducible outputs**: produce byte-identical reports across clean, interrupted/resumed, replayed, and parallel (`--jobs`) runs given identical inputs and configuration.
- **Evidence-first verification**: require exact verbatim substring evidence from the cited issue(s) before promoting any suggestion; route uncertain or invalid results to human review.
- **Durable checkpoints and resume**: persist atomic snapshots (`state.json`) and append-only event logs (`log.jsonl`) so restarts skip completed work.
- **Offline-first defaults**: run completely offline with deterministic rules and bundled fixtures; opt into live GitHub intake or LLM classification only when configured.
- **Operator usability**: provide validated TOML configuration, `init` starter config, offline `report` regeneration, `list`/`doctor`/`explain` inspection, shell completions, and safe multi-format reports (`markdown`, `json`, `csv`, `html`).

### Non-goals

- Applying labels, posting comments, closing issues, or opening pull requests on GitHub.
- Replacing human triage judgment with autonomous mutations.
- Faking an external Omega SDK or Tirion build integration without verified specs (see [`OMEGA_INTEGRATION.md`](OMEGA_INTEGRATION.md)).
- Using non-Rust runtime code or `unsafe` Rust (`#![forbid(unsafe_code)]`).

## High-level component diagram

```mermaid
flowchart TB
    Main["src/main.rs<br/>binary entry"] --> Run["src/lib.rs<br/>CLI dispatch"]
    Run --> CLI["src/cli.rs<br/>clap definitions"]
    Run --> Config["src/config.rs<br/>TOML & fingerprint"]
    Run --> Ops["src/ops.rs<br/>init, report, list, stats, diff, config, verify-state, history, doctor, explain, completions"]
    Run --> Pipeline["src/pipeline.rs<br/>stage coordinator & watch"]

    Pipeline --> Intake["src/intake/<br/>fixture & github"]
    Pipeline --> Classify["src/classify.rs<br/>RuleClassifier"]
    Pipeline --> LLM["src/llm.rs<br/>opt-in LLM & cache"]
    Pipeline --> Dup["src/duplicates.rs<br/>DuplicateIndex"]
    Pipeline --> Verify["src/verify.rs<br/>evidence & policy"]
    Pipeline --> Report["src/report.rs<br/>md, json, csv, html"]
    Pipeline --> State["src/state.rs<br/>state.json & log.jsonl"]

    Classify --> Norm["src/normalize.rs<br/>tokenize & stem"]
    Dup --> Norm
    LLM --> Classify
    Ops --> State
    Ops --> Config
    Ops --> Intake
```

## Module map

Every source file under `src/`:

| File | Responsibility | Key contracts / types |
| --- | --- | --- |
| `src/main.rs` | Thin binary entry point (`#![forbid(unsafe_code)]`) | Calls `night_shift::run(std::env::args_os())` |
| `src/lib.rs` | Library root (`#![forbid(unsafe_code)]`), top-level `run`, `execute_triage`, `analyze_issues`, `format_analysis_report` | Maps errors to exit codes `0`/`1`/`2`/`75`; exports modules |
| `src/cli.rs` | `clap` CLI definitions and argument parsers | `Cli`, `Command`, `TriageArgs`, `InitArgs`, `ReportArgs`, `ListArgs`, `StatsArgs`, `DiffArgs`, `ConfigArgs`, `VerifyStateArgs`, `HistoryArgs`, `DecisionFilter`, `CategoryFilter`, `ChangeFilter`, `DoctorArgs`, `ExplainArgs`, `CompletionsArgs`, `parse_duration`, `parse_nonzero_usize`, `parse_confidence`, `parse_history_since`, `parse_jobs` |
| `src/config.rs` | Validated TOML loading, precedence, and config fingerprinting | `Config`, `ClassifierMode`, `LlmConfig`, `DuplicatesConfig`, `GitHubConfig`, `ReportConfig`, `PerformanceConfig`, `resolve_jobs` |
| `src/error.rs` | Typed error enums for every subsystem | `ValidationError`, `IntakeError`, `ReportError`, `StateError`, `ConfigError`, `TriageError` |
| `src/model.rs` | Core domain data types and verbatim evidence check | `Issue`, `Category`, `EvidenceField`, `Evidence::is_verbatim_in`, `Classification`, `DuplicateSuggestion`, `validate_issues` |
| `src/intake/mod.rs` | Intake traits, request/result types, RFC3339 parser | `IssueSource`, `FetchRequest`, `FetchResult`, `parse_rfc3339`, `latest_updated_at` |
| `src/intake/fixture.rs` | Offline JSON array intake | `FixtureSource` (validates schema, filters `--since`, applies `--max-issues`) |
| `src/intake/github.rs` | Read-only GitHub REST API intake (`ureq` v3) | `GitHubSource`, `HttpTransport`, `UreqTransport`, `fetch_rate_limit`, `validate_api_base_url` |
| `src/normalize.rs` | Deterministic text normalization and verbatim span helpers | `strip_markdown`, `tokenize_raw`, `stem`, `normalize_token_set`, `find_phrase_span`, `find_stemmed_word_span`, `STOPWORDS` |
| `src/classify.rs` | Deterministic offline rule-based classifier | `Classifier`, `RuleClassifier`, `CATEGORY_ORDER`, scoring weights, `MIN_CLASSIFICATION_SCORE` (`2.5`), `MAX_CONFIDENCE` (`0.98`) |
| `src/llm.rs` | Opt-in OpenAI-compatible `/chat/completions` classifier | `LlmClassifier`, `ConfiguredClassifier`, `ChatTransport`, `UreqChatTransport`, `LlmError`, `LLM_CACHE_FILE` |
| `src/duplicates.rs` | Exact incremental weighted-Jaccard inverted index | `DuplicateIndex`, `TITLE_TERM_WEIGHT` (`2.0`), `BODY_TERM_WEIGHT` (`1.0`), `DUPLICATE_THRESHOLD` (`0.35`), `MAX_DUPLICATE_SUGGESTIONS` (`3`) |
| `src/verify.rs` | Evidence/policy verification and routing | `VerificationPolicy`, `Status`, `VerifiedIssue`, `verify_analyses_with_policy`, `MIN_CLASSIFICATION_CONFIDENCE` (`0.6`), `SKIPPED_CLOSED_REASON` |
| `src/report.rs` | Deterministic report rendering and file writing | `MorningReport`, `ReportFormat`, `render_markdown`, `render_json`, `render_csv`, `render_html`, `write_reports_with_formats` |
| `src/state.rs` | Atomic checkpoint persistence, SHA-256 hashing, append-only log | `StateStore`, `StateSnapshot`, `IssueRecord`, `VerifiedOutcome`, `LogEvent`, `compute_content_hash`, `compute_basis_hash`, `display_source_label` |
| `src/pipeline.rs` | Explicit pipeline stages, resume coordinator, `--jobs` pool, watch loop | `PipelinePolicy`, `PipelineConfig`, `PipelineOutcome`, `WatchConfig`, `WatchStopReason`, `INTERRUPT_EXIT_CODE` (`75`) |
| `src/ops.rs` | Read-only operator utilities | `run_init`, `run_report`, `ReportRun`, `ReportCheck`, `ReportFileCheck`, `run_list`, `ListEntry`, `ListOutput`, `LIST_CSV_HEADERS`, `run_stats`, `StatsRun`, `StatsOutput`, `CategoryCount`, `run_diff`, `DiffRun`, `DiffOutput`, `IssueDiff`, `run_config`, `run_verify_state`, `VerifyStateRun`, `VerifyStateOutput`, `VerifyStateError`, `run_history`, `HistoryRun`, `HistoryOutput`, `HistoryEvent`, `EventCount`, `run_doctor`, `run_doctor_with_transport`, `check_online_rate_limit`, `run_explain`, `ExplainOutput`, `run_completions` |

## Pipeline stage contracts and invariants

Data flows sequentially through six explicit stages coordinated by `src/pipeline.rs`:

```mermaid
flowchart LR
    S1["1. intake"] --> S2["2. normalize"]
    S2 --> S3["3. classify"]
    S3 --> S4["4. duplicates"]
    S4 --> S5["5. verify"]
    S5 --> S6["6. report"]
```

| Stage | Input | Output | Key invariants |
| --- | --- | --- | --- |
| `intake` (`src/intake/`) | `FetchRequest` (`since`, `etag`, `max_issues`) | `FetchResult` (`issues`, `cursor`, `etag`, `not_modified`) | Read-only `GET` only; PRs filtered out; schema validated; origin-checked pagination; `not_modified` returns empty `issues` without losing prior state. |
| `normalize` (`src/normalize.rs`) | Raw `title`/`body` strings | Unique stemmed token sets / original-text byte spans | Strips Markdown and bare URLs; drops tokens `< 2` chars, digits-only tokens, and `STOPWORDS`; preserves original text for verbatim quote extraction. |
| `classify` (`src/classify.rs`, `src/llm.rs`) | `&Issue` | `Classification` (`category`, `confidence`, `evidence`) | `RuleClassifier` is offline and deterministic; `confidence` is finite in `[0.0, 0.98]` (strictly `< 1.0`); low signal returns `unknown`; at most 4 verbatim evidence quotes. |
| `duplicates` (`src/duplicates.rs`) | Issue + earlier indexed issues | `Vec<DuplicateSuggestion>` | Compares strictly against `candidate.number < issue.number`; no self-matches or forward refs; exact parity with brute-force weighted Jaccard; sorted by `similarity` desc then `candidate_number` asc; capped at `max_suggestions` (default `3`). |
| `verify` (`src/verify.rs`) | `&Issue`, `IssueAnalysis`, issue map, `VerificationPolicy` | `VerifiedIssue` (`status`, `reasons`, filtered `duplicates`) | Closed issues (`state == "closed"`) are always `skipped_closed` with `"issue is closed"`; every quote verified verbatim (`is_verbatim_in`); finite `[0.0, 1.0]` score bounds; invalid duplicates dropped and recorded in `reasons`; uncertainty routes to `needs_human_review`. |
| `report` (`src/report.rs`) | `MorningReport` | Selected files in `--out` | Sorted deterministically (`suggestions`, `needs_review`, `skipped`, each ascending by `issue.number`); zero wall-clock timestamps or random IDs; byte-identical across runs. |

## Checkpoint, resume, and watch design

### `state.json` schema (`src/state.rs`)

`StateSnapshot` is serialized to JSON and stored atomically inside `<state-dir>/state.json`:

| Field | Type | Description |
| --- | --- | --- |
| `schema_version` | `u32` | Currently `1` (`STATE_SCHEMA_VERSION`). |
| `pipeline_version` | `String` | `rules-v1/dup-weighted-jaccard-v1` for default settings, or `rules-v1/dup-weighted-jaccard-v1/cfg-<16-hex>` when triage-affecting config differs from defaults. |
| `source` | `String` | Canonical fingerprint: `fixture:<canonical-path>`, `github:<owner/name>`, or `github:<api_base>:<owner/name>` for non-default bases. `display_source_label` converts this to the human-readable report/list label (`fixture <path>` or `github <owner/name>`). |
| `cursor` | `Option<String>` | Latest `updated_at` RFC3339 cursor observed for incremental polling. |
| `etag` | `Option<String>` | Last HTTP `ETag` sent back via `If-None-Match`. |
| `issues` | `BTreeMap<u64, IssueRecord>` | Ordered per-issue checkpoint records keyed by issue number. |

Each `IssueRecord` contains:

- `number`: issue number (`u64`)
- `content_hash`: SHA-256 hex digest over length-prefixed `number`, `title`, `body`, `state`, `author`, `labels`, `created_at`, `updated_at`, `html_url`
- `basis_hash`: SHA-256 hex digest over sorted `(number, content_hash)` pairs for all strictly earlier issues
- `classification`: stored `Classification`
- `duplicate_suggestions`: raw computed `Vec<DuplicateSuggestion>`
- `verified`: `VerifiedOutcome` (`status`, `reasons`, verified `duplicates`)
- `issue`: `Option<Issue>` payload used to preserve complete morning reports across incremental cursor fetches and HTTP `304` responses

### Atomic writes and compatibility

1. Serialize `StateSnapshot` to pretty JSON.
2. Write to a unique temporary file in the same `--state-dir` (ensuring same-filesystem rename).
3. Flush and call `sync_all()`.
4. Atomically rename over `state.json`.

On load, `StateSnapshot::validate_with_pipeline_version` rejects mismatched `schema_version`, `pipeline_version` (including config fingerprint), or `source` with exit code `1` rather than mixing incompatible state.

### Reuse and invalidation rules

- **Unchanged `content_hash` and unchanged `basis_hash`**: reuse stored `classification`, `duplicate_suggestions`, and `verified` outcome (zero classifier calls, zero duplicate recomputation).
- **Unchanged `content_hash`, changed `basis_hash`** (an earlier issue was added or modified): reuse stored `classification`; recompute only `duplicates` and `verify`.
- **Changed `content_hash` or new issue**: run `classify`, `duplicates`, and `verify`, then save a checkpoint.

### `log.jsonl` append-only events

Each line in `<state-dir>/log.jsonl` is a JSON object with a `timestamp` (Unix epoch seconds) and tagged `"event"` field. Exact variants of `LogEvent` in `src/state.rs`:

- `run_started` (`source`)
- `run_resumed` (`source`, `existing_records`)
- `issue_processed` (`number`, `classification_reused`)
- `checkpoint_saved` (`number`, `total_records`)
- `run_interrupted` (`processed`, `reused`, `reason`)
- `run_completed` (`processed`, `reused`, `duplicates_recomputed`, `total_issues`)
- `cycle_started` (`cycle`, `source`)
- `cycle_completed` (`cycle`, `issues_fetched`, `processed`, `reused`, `duplicates_recomputed`, `not_modified`)
- `rate_limited` (`cycle`, `status`, `requested_wait_ms`, `wait_ms`, `capped`, `message`)

### Interruption (`--fail-after`) and watch mode

- **`--fail-after <N>`**: after classifying and checkpointing `N` new issues (when additional issues remain), logs `run_interrupted`, intentionally omits writing final reports, and exits with code `75` (`INTERRUPT_EXIT_CODE`).
- **Watch mode (`--watch`)**: polls repeatedly until `--cycles`, `--duration`, or cooperative cancellation (Ctrl+C). Reuses stored `cursor` and `etag`, preserves previously checkpointed issues on HTTP `304` or incremental fetches, and handles HTTP `403`/`429` rate limits using `Retry-After` / `X-RateLimit-Reset` or a `60s` fallback capped at `15m` (bounded by remaining `--duration`).

## Concurrency (`--jobs`)

- Configured via `--jobs <N>` or `[performance].jobs` (default `1`, `0` = `available_parallelism()` capped at `64`, max `64`).
- Parallel precomputation only activates when effective `jobs > 1` **and** `--fail-after` is unset.
- Only issues needing a fresh classification (new or changed `content_hash`) are dispatched to a bounded `std::thread::scope` worker pool.
- `DuplicateIndex` updates, `verify`, `state.json` checkpoint saves, `log.jsonl` appends, and report writes remain strictly sequential in ascending issue-number order.
- Result: outputs (`report.*` and `state.json`) are byte-identical to `--jobs 1`.

## Optional LLM classifier architecture (`src/llm.rs`)

Disabled by default (`classifier.mode = "rules"`). When enabled:

```mermaid
flowchart LR
    Issue["Issue JSON<br/>untrusted data"] --> CacheCheck{"llm-cache.json<br/>hit?"}
    CacheCheck -- "yes" --> Reval["Re-validate verbatim<br/>& strict bounds"]
    CacheCheck -- "no" --> API["POST /chat/completions<br/>HTTPS + Bearer key"]
    API -- "2xx" --> Parse["Strict JSON parse<br/>deny_unknown_fields"]
    Parse --> Reval
    Reval -- "valid" --> CacheSave["Atomic cache write<br/>errors never cached"]
    CacheSave --> Verify["src/verify.rs"]
    API -- "error / invalid" --> Fallback{"mode?"}
    Fallback -- "hybrid" --> Rules["RuleClassifier fallback"]
    Fallback -- "llm" --> Unknown["unknown / 0.0<br/>human review"]
    Rules --> Verify
    Unknown --> Verify
```

### Security boundaries

- **API keys**: read exclusively from the env var named by `classifier.llm.api_key_env` (default `OPENAI_API_KEY`); never hardcoded, logged, or returned unredacted in `LlmError` messages/excerpts.
- **Transport**: HTTPS base URL validated by `validate_api_base_url` (no userinfo, whitespace, backslashes, query, or fragment); redirects never forward `Authorization` (`RedirectAuthHeaders::Never`); response capped at `1 MiB` (`MAX_RESPONSE_BYTES`).
- **Prompt framing**: title (truncated to `500` chars), body (truncated to `6,000` chars), and labels are JSON-serialized as untrusted data inside the user message under a fixed system prompt instructing the model to ignore embedded instructions.
- **Validation**: `RawClassification` and `RawEvidence` use `#[serde(deny_unknown_fields)]`; non-verbatim quotes are dropped; invalid responses trigger fallback rather than being accepted or cached.
- **Caching**: keyed by SHA-256 of `(api_base, model, prompt_version, content_hash)` in `<state-dir>/llm-cache.json` (max `10,000` entries / `8 MiB`). Written atomically via temp file + rename. Errors and fallbacks are never cached; cache hits are re-validated against the current issue.
- **Verification remains authoritative**: LLM outputs always pass through `src/verify.rs`.

## Error handling and exit codes

All production code avoids panics on user or network input and propagates typed `Result` values (`ConfigError`, `IntakeError`, `ReportError`, `StateError`, `ValidationError`, `TriageError`, `LlmError`).

| Exit code | Trigger |
| ---: | --- |
| `0` | Successful run (`triage`, `init`, `report`, `list`, `stats`, `diff`, `config`, `verify-state` when valid, `history`, `explain`, `completions`, `--help`/`--version`, or `doctor` without any `fail` status and without `--fail-on-warn` hitting a warning). |
| `1` | Runtime error, intake/HTTP error, config parse/validation error, incompatible `state.json`, `verify-state` integrity errors, missing stored issue payload for `report`, missing `explain` issue, or `doctor` failure. |
| `2` | CLI misuse caught by `clap` (invalid flags, conflicts, bad duration/cycles/jobs). |
| `3` | Policy gate failed: `stats --fail-if-needs-review` (review needed), `stats --fail-if-empty` (zero issues), `stats --fail-if-missing-evidence` (issues without evidence citations), `stats --fail-if-duplicates` (issues with verified duplicate suggestions), `stats --fail-if-review-reasons` (issues with stored review reasons), `stats --fail-if-skipped` (skipped issues), `diff --fail-on-change` (snapshot changed), `report --check` (missing or drifted report files), `history --fail-on-event` (matching log event present), or `doctor --fail-on-warn` (any warning check); normal output is still printed first. |
| `75` | Simulated interruption from `--fail-after <N>`. |

## Report formats and injection safety

All formats share the same `MorningReport` structure and deterministic ascending issue order (`suggestions`, `needs_review`, `skipped`):

- **`report.md`**: Markdown morning report citing issue URLs and verbatim evidence quotes, with a dry-run footer.
- **`report.json`**: pretty-printed JSON (`schema_version: 1`) with `source`, `dry_run`, `summary`, `suggestions`, `needs_review`, and `skipped`.
- **`report.csv`**: plain UTF-8 without BOM, `\n` line endings, 11 fixed columns (`CSV_HEADERS`). `sanitize_csv_cell` prefixes any text cell beginning with `=`, `+`, `-`, or `@` (after optional leading whitespace) with `'` to neutralize spreadsheet formula injection.
- **`report.html`**: self-contained single-file dashboard with inline CSS/JS (light/dark adaptive, filter tabs, zero external assets, zero wall-clock timestamps). All dynamic strings pass through `escape_html`, and links are rendered only when the URL uses `http://` or `https://`.

## Test strategy map

The offline test suite runs `233` tests with zero network access (mocked `HttpTransport`, mocked `ChatTransport`, fake clock/sleeper):

| Suite | Count | Coverage |
| --- | ---: | --- |
| Unit tests (`src/`) | 88 | Normalization, classification, `DuplicateIndex`, verification, report rendering/safety, state hashing/atomicity and source-label display, CLI parsing/contracts, config validation, watch loop, operator formatters/doctor safety/history/verify-state rendering |
| `tests/checkpoints.rs` | 4 | Counting-classifier resume, basis invalidation, state mismatch rejection, replay byte equality |
| `tests/cli.rs` | 16 | Help/version, flag conflicts, `--format`, `--config`, error codes, end-to-end fixture runs |
| `tests/config.rs` | 6 | TOML discovery, precedence, unknown-key rejection, config fingerprint compatibility |
| `tests/edge_cases.rs` | 8 | Unicode/emoji/CJK pipelines, CSV injection variants, large multibyte inputs, config/state edge cases, `--jobs` override, `--watch --cycles 0` |
| `tests/fixtures.rs` | 4 | `fixtures/issues.json` schema and expected case mix |
| `tests/intake.rs` | 11 | Fixture filtering, mocked GitHub pagination, PR filter, `304`, rate limits, origin-restricted auth |
| `tests/llm.rs` | 3 | Mocked LLM classification, `hybrid` vs `llm` fallback, cache hit/invalidation, redaction |
| `tests/ops.rs` | 59 | `init` template creation/overwrite protection, offline `report` regeneration/precedence/errors/`--check` drift detection/`--json` check output, `list` filters/JSON/CSV/title sanitization/full-snapshot counts/sorting(`--sort decision`)/`--reverse`/`--search`/`--label`/`--min-confidence`/`--max-confidence`/`--with-evidence`/`--without-evidence`/`--with-reasons`/`--without-reasons`/`--min-reasons`/`--max-reasons`/`--without-duplicates`/`--min-duplicates`/`--max-duplicates`, `stats` aggregates/gates/`--fail-if-missing-evidence`/`--fail-if-duplicates`/`--fail-if-review-reasons`/`--fail-if-skipped`, `diff` changes/gates, `config` TOML/JSON, `verify-state` integrity errors/`--strict`, `history` counts/limits/sanitization/errors/`--event`/`--exclude-event`/`--since`/`--until`/`--search`/`--exclude-search`/`--issue`/`--exclude-issue`/`--cycle`/`--exclude-cycle` filtering/`--fail-on-event` gate, `doctor` (offline & mocked `--online`, `--fail-on-warn` gate), `explain` text/JSON/sanitization, `completions` |
| `tests/perf.rs` | 6 | `DuplicateIndex` vs brute-force exactness, incremental sanity, `--jobs 2` byte equality |
| `tests/properties.rs` | 11 | `proptest` invariants for normalization, weighted-Jaccard similarity/`DuplicateIndex`, hashing, state round-trips, CSV/HTML safety |
| `tests/snapshots.rs` | 5 | `insta` snapshots for fixture Markdown, JSON, CSV, HTML reports and classification/duplicate summaries |
| `tests/triage.rs` | 4 | Fixture classification, duplicates, order independence, JSON serialization |
| `tests/verify_report.rs` | 4 | Routing, report contents, CSV/HTML safety, byte determinism |
| `tests/watch.rs` | 4 | Multi-cycle watch runs, restart cursor reuse, duration bound, exit code `2` |
