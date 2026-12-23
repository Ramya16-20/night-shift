# Night Shift Triage

Overnight read-only GitHub issue triage CLI that classifies issues, suggests duplicates, verifies verbatim evidence, and produces deterministic morning reports for human review.

[![Version](https://img.shields.io/badge/version-0.2.0-informational.svg)](CHANGELOG.md)
[![CI](https://github.com/Ramya16-20/night-shift/actions/workflows/ci.yml/badge.svg)](https://github.com/Ramya16-20/night-shift/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Ramya16-20/night-shift)](https://github.com/Ramya16-20/night-shift/releases/tag/v0.2.0)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-edition%202021%20%7C%20MSRV%201.88-orange.svg)](Cargo.toml)

> **Status note (`0.2.0` + post-release on `main`):** Local checks pass (`233` tests on `rustc 1.100.1`, including the post-`0.2.0` `init`, `report`, `list`, `stats`, `diff`, `config`, `verify-state`, and `history` commands). GitHub Actions CI passed on `main` on 2026-12-23 - including the OS matrix (`ubuntu-latest`, `windows-latest`, `macos-latest`), MSRV `1.88.0`, `cargo-deny`, and `cargo-llvm-cov` - with operator-expansion CI verified in [CI run `51345918805`](https://github.com/Ramya16-20/night-shift/actions/runs/51345918805) (commit `3c02b27`, 230-test tree; local unreleased tree adds `history --exclude-search`; earlier 228-test run `51343540528`, 227-test run `51341815661`, 226-test run `51340024397`, 225-test run `51336472390`, 222-test run `51330145370`, 221-test run `51328496274`, 220-test run `51327116160`, 219-test run `51324992677`, 216-test run `51322773465`, 214-test run `51319153760`, 212-test run `51314263744`, 211-test run `51311837792`, 203-test run `51299979784`, and 197-test run `51286604885` also passed), and the [`v0.2.0` release workflow](https://github.com/Ramya16-20/night-shift/releases/tag/v0.2.0) published archives and SHA-256 checksums for Linux, Windows, and macOS. Remaining external items are listed under [Limitations & pending items](#limitations--pending-items).

## Why Night Shift

- **Safe by design**: strictly read-only with no GitHub write code anywhere in the repository; every suggestion requires human approval.
- **Evidence-first**: every automatic label or duplicate suggestion must cite exact verbatim substrings from the source issue(s).
- **Deterministic & resumable**: byte-identical reports across clean, interrupted/resumed, and replayed runs, backed by atomic checkpoints and content/basis hashing.
- **Offline-ready**: works out of the box on local JSON fixtures with zero credentials or network access.
- **Built for operators**: validated TOML config, `doctor` diagnostics, `explain` audit trails, shell completions, and flexible report formats (`markdown`, `json`, `csv`, `html`).

## Features

| Capability | Summary |
| --- | --- |
| Read-only intake | Offline JSON fixture (`fixtures/issues.json`) and read-only GitHub REST API (`ureq` v3, pagination, PR filtering, `--since`, `ETag`/`304`, rate-limit detection, GitHub Enterprise `api_base`). |
| Classification | Deterministic offline `RuleClassifier` by default (`bug`, `enhancement`, `documentation`, `performance`, `unknown`); optional opt-in OpenAI-compatible LLM (`hybrid` or `llm` mode). |
| Duplicate detection | Exact incremental weighted-Jaccard inverted index (`DuplicateIndex`) comparing only against strictly earlier issue numbers. |
| Verification & routing | Verbatim evidence checks, finite score bounds, confidence/similarity thresholds, closed-issue skipping, and human-review routing. |
| Report formats | Deterministic `report.md` and `report.json` by default, plus optional `report.csv` (formula-injection protected) and self-contained `report.html` dashboard. |
| Checkpoints & resume | Atomic `state.json` (temp + `sync_all` + rename), append-only `log.jsonl`, `content_hash`/`basis_hash` invalidation, and config-fingerprinted `pipeline_version`. |
| Watch / overnight mode | Repeated polling (`--watch`, `--interval`, `--duration`, `--cycles`) with cursor/ETag reuse and bounded rate-limit retry/backoff. |
| Operator commands | `init` (starter config), `report` (offline report regeneration), `list` (stored decisions), `stats` (stored decision/category aggregates), `diff` (compare two state snapshots), `config` (print effective configuration), `verify-state` (checkpoint integrity check), `history` (run-log summary), `doctor` (offline checks + optional `--online`), `explain <NUMBER>`, and `completions <SHELL>`. |
| Validated config | Optional `night-shift.toml` / `--config <PATH>` with `deny_unknown_fields` and precedence `CLI > config > defaults`. |
| Hardening | `#![forbid(unsafe_code)]`, strict origin-restricted auth headers, `RedirectAuthHeaders::Never`, no secrets in logs or reports. |

## Architecture

```mermaid
flowchart LR
    Intake["Intake<br/>fixture or GitHub API"] --> Normalize["Normalize<br/>strip md, stopwords, stem"]
    Normalize --> Classify["Classify<br/>RuleClassifier default"]
    Classify --> Duplicates["Duplicates<br/>DuplicateIndex weighted Jaccard"]
    Duplicates --> Verify["Verify<br/>verbatim evidence & policy"]
    Verify --> Report["Report<br/>md, json, csv, html"]

    Classify -. "opt-in hybrid or llm" .-> LLM["LLM Classifier<br/>OpenAI-compatible API"]
    LLM -. "content-hash cache" .-> LLMCache["llm-cache.json"]

    Intake -. "cursor & ETag" .-> State["state.json<br/>atomic snapshot"]
    Classify -. "checkpoint" .-> State
    Verify -. "outcomes" .-> State
    State -. "append events" .-> Log["log.jsonl<br/>append-only log"]
```

### Pipeline stages

1. **Intake (`src/intake/`)**: `FixtureSource` reads local JSON arrays; `GitHubSource` performs read-only `GET` requests with `Link: rel="next"` pagination, PR filtering, `--since` filtering, conditional `If-None-Match`/`304`, and HTTP `403`/`429` rate-limit detection.
2. **Normalize (`src/normalize.rs`)**: strips Markdown syntax and bare URLs, lowercases, drops short/numeric tokens and stopwords, and applies deterministic English suffix stemming.
3. **Classify (`src/classify.rs`, `src/llm.rs`)**: `RuleClassifier` scores labels, title, and body with explicit weights (`confidence < 1.0`, up to 4 verbatim quotes). Optional `LlmClassifier` runs only when `classifier.mode` is `"hybrid"` or `"llm"`.
4. **Duplicates (`src/duplicates.rs`)**: `DuplicateIndex` computes exact weighted-Jaccard similarity (title `2.0`, body-only `1.0`) against strictly earlier issue numbers using sound weight-ratio, prefix, and numerator pruning.
5. **Verify (`src/verify.rs`)**: validates verbatim evidence, finite score bounds, confidence/similarity thresholds, and candidate ordering; skips closed issues with `"issue is closed"`; routes uncertain or failed checks to human review.
6. **Report (`src/report.rs`)**: emits deterministic morning reports sorted by ascending issue number with no wall-clock timestamps or random identifiers.
7. **State & Watch (`src/state.rs`, `src/pipeline.rs`)**: manages atomic `state.json`, append-only `log.jsonl`, hash-based reuse, `--fail-after` interruption, optional `--jobs` parallel classification, and bounded watch-mode polling.

For full module contracts, invariants, and state schemas, see [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

## Installation & build

Prerequisites: Rust toolchain (edition `2021`, tested locally with `rustc 1.100.1`; `Cargo.toml` declares MSRV `1.88`, verified in GitHub Actions on Rust `1.88.0`).

**Windows (PowerShell)** — if Cargo is not on `PATH`:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --release
.\target\release\night-shift.exe --version
```

**Linux / macOS (bash)**:

```sh
cargo build --release
./target/release/night-shift --version
```

Optionally install the binary into Cargo's bin directory:

```sh
cargo install --path .
```

## Quick start

```sh
# 0. Write a starter night-shift.toml template (optional; defaults work without it)
cargo run -- init

# 1. Offline fixture triage (default: markdown + json reports)
cargo run -- triage --fixture fixtures/issues.json --dry-run

# 2. Simulated interruption after 2 new issues (exits 75), resume, then idempotent replay
cargo run -- triage --fixture fixtures/issues.json --state-dir .night-shift --out .night-shift/out --fail-after 2 --dry-run
cargo run -- triage --fixture fixtures/issues.json --state-dir .night-shift --out .night-shift/out --dry-run
cargo run -- triage --fixture fixtures/issues.json --state-dir .night-shift --out .night-shift/out --dry-run

# 3. Short 2-cycle watch smoke test on the offline fixture
cargo run -- triage --fixture fixtures/issues.json --watch --interval 10ms --cycles 2 --state-dir .night-shift --out .night-shift/out --dry-run

# 4. Emit CSV and self-contained HTML reports alongside Markdown and JSON
cargo run -- triage --fixture fixtures/issues.json --format markdown,json,csv,html --dry-run

# 5. Live read-only GitHub intake (GITHUB_TOKEN is optional for public repos)
cargo run -- triage --repo owner/name --dry-run

# 6. Regenerate reports offline from saved state (no fetch, no reclassification)
cargo run -- report --state-dir .night-shift --out .night-shift/out --format markdown,json,csv,html

# 7. Operator commands
cargo run -- doctor --fixture fixtures/issues.json --state-dir .night-shift
cargo run -- list --state-dir .night-shift
cargo run -- stats --state-dir .night-shift
cargo run -- diff --from .night-shift-old --to .night-shift
cargo run -- config --json
cargo run -- verify-state --state-dir .night-shift
cargo run -- history --state-dir .night-shift --limit 10
cargo run -- explain 101 --state-dir .night-shift
cargo run -- completions powershell
```

To pass a token on PowerShell: `$env:GITHUB_TOKEN = "<token>"` (or `export GITHUB_TOKEN="<token>"` on bash). Never commit tokens or place them in `night-shift.toml`.

## CLI reference

Running `night-shift` with no arguments, `--help` (`-h`), or `--version` (`-V`) exits `0`.

### `night-shift triage [OPTIONS]`

| Flag | Default | Description |
| --- | --- | --- |
| `--config <PATH>` | auto-load `night-shift.toml` | Path to a TOML configuration file (fails with exit `1` if missing or invalid when passed explicitly). |
| `--fixture <PATH>` | `fixtures/issues.json` | Offline JSON fixture path (conflicts with `--repo`). |
| `--repo <OWNER/NAME>` | none | Read-only GitHub repository (conflicts with `--fixture`). |
| `--state-dir <DIR>` | `.night-shift` | Directory for `state.json`, `log.jsonl`, and optional `llm-cache.json`. |
| `--out <DIR>` | `.night-shift/out` | Directory for generated report files. |
| `--format <FORMAT>` | `markdown,json` (or `[report].formats`) | Report format(s): `markdown`, `json`, `csv`, `html` (comma-separated or repeated). |
| `--dry-run` | off (behavior is always read-only) | Prints a confirmation note that no GitHub writes occur. |
| `--max-issues <N>` | none | Maximum number of issues to fetch. |
| `--since <RFC3339>` | none | Only fetch issues updated at or after this RFC3339 timestamp. |
| `--fail-after <N>` | none | Demo/test fault injection: save checkpoints and exit `75` after classifying `N` new issues. |
| `--watch` | off | Poll repeatedly until `--cycles`, `--duration`, or Ctrl+C. |
| `--interval <DURATION>` | `60s` | Delay between watch cycles (`ms`, `s`, `m`, `h`, or plain seconds). |
| `--duration <DURATION>` | none | Optional total duration bound for `--watch`. |
| `--cycles <N>` | none | Optional maximum number of completed cycles (`>= 1`). |
| `--jobs <N>` | `1` (or `[performance].jobs`) | Classification worker threads (`0` = auto up to `64`, max `64`; sequential when `1` or with `--fail-after`). |

### `night-shift init [OPTIONS]`

Writes the commented starter configuration template bundled from `night-shift.example.toml` to a file, creating missing parent directories. Never touches state or GitHub.

| Flag | Default | Description |
| --- | --- | --- |
| `--output <PATH>` | `night-shift.toml` | Destination path for the generated configuration file. |
| `--force` | off | Overwrite an existing file; without this flag an existing target fails with exit `1` and is left unchanged. |

### `night-shift report [OPTIONS]`

Strictly offline report regeneration from `<state-dir>/state.json`: reconstructs the deterministic morning report using the stored issue payloads and verified outcomes, without fetching from GitHub, reclassifying, or modifying `state.json`/`log.jsonl`. The `Source` label is rebuilt from the canonical stored fingerprint (`fixture <absolute path>` or `github <owner/name>`); reports are byte-identical to the original triage outputs for GitHub sources and absolute fixture paths, while relative `--fixture` paths are normalized to their canonical absolute path. Fails with exit `1` if state is missing, has an incompatible schema version, or lacks stored issue payloads (re-run `triage` to refresh older state). With `--check`, compares regenerated bytes against existing files under `--out` without creating directories or overwriting files; prints per-format `match`/`missing`/`drift` status and exits `3` when any file is missing or differs. Add `--json` with `--check` to emit the check result (`out_dir`, `source`, `files`, `all_match`) as pretty-printed JSON while keeping the same exit code.

| Flag | Default | Description |
| --- | --- | --- |
| `--config <PATH>` | auto-load `night-shift.toml` | TOML config file for `[report].formats` (CLI `--format` overrides it). |
| `--state-dir <DIR>` | `.night-shift` | Directory containing saved `state.json`. |
| `--out <DIR>` | `.night-shift/out` | Directory for regenerated report files (or files compared by `--check`). |
| `--format <FORMAT>` | `markdown,json` (or `[report].formats`) | Report format(s): `markdown`, `json`, `csv`, `html` (comma-separated or repeated). |
| `--check` | off | Verify existing report files match regenerated bytes; exit `3` on missing or drifted files without writing. |
| `--json` | off | With `--check`, print the machine-readable check result as pretty-printed JSON (requires `--check`). |

### `night-shift list [OPTIONS]`

Offline overview of stored triage decisions in `<state-dir>/state.json`, sorted by ascending issue number by default (or by `--sort`; `--reverse` flips the sorted order before `--limit`). Text rows show issue number, decision, category, confidence, duplicate count, and a control-character-sanitized title (or `(issue payload not stored)` for legacy records); `--with-evidence`/`--without-evidence` filter by stored classification evidence presence (mutually exclusive), `--with-reasons`/`--without-reasons` filter by stored review reason presence (mutually exclusive; `--without-reasons` also conflicts with `--min-reasons`), `--min-reasons`/`--max-reasons` filter by inclusive stored reason-count bounds, and `--with-duplicates`/`--without-duplicates` filter by verified duplicate presence (mutually exclusive; `--without-duplicates` also conflicts with `--min-duplicates`). `--json` emits a deterministic JSON object with full-snapshot decision counts and filtered rows. `--csv` emits a header row (`number,decision,category,confidence,duplicate_count,title`) and filtered rows with LF endings; text cells beginning with `=`, `+`, `-`, or `@` are prefixed with `'` to neutralize spreadsheet formula injection.

| Flag | Default | Description |
| --- | --- | --- |
| `--state-dir <DIR>` | `.night-shift` | Directory containing saved `state.json`. |
| `--decision <DECISION>` | all | Filter rows by stored decision: `suggested`, `needs_review`, or `skipped`. |
| `--category <CATEGORY>` | all | Filter rows by stored category: `bug`, `enhancement`, `documentation`, `performance`, or `unknown`. |
| `--search <TEXT>` | none | Only list issues whose stored title contains this text (case-insensitive); records without stored payloads never match. |
| `--label <LABEL>` | none | Only list issues carrying this stored label (case-insensitive exact match, not substring); records without stored payloads never match. |
| `--limit <N>` | unlimited | Maximum number of filtered rows to print after sorting (`>= 1`). |
| `--min-confidence <CONFIDENCE>` | none | Only list issues whose stored confidence is at least this value (`0.0..=1.0`). |
| `--max-confidence <CONFIDENCE>` | none | Only list issues whose stored confidence is at most this value (`0.0..=1.0`); combine with `--min-confidence` for a closed range. |
| `--with-evidence` | off | Only list issues with at least one stored classification evidence citation. |
| `--without-evidence` | off | Only list issues with no stored classification evidence citations (conflicts with `--with-evidence`). |
| `--with-reasons` | off | Only list issues with at least one stored review reason. |
| `--without-reasons` | off | Only list issues with no stored review reasons (conflicts with `--with-reasons` and `--min-reasons`). |
| `--min-reasons <N>` | none | Only list issues with at least `N` stored review reasons (`>= 1`); combines with `--with-reasons` and with `--max-reasons` as a closed range. |
| `--max-reasons <N>` | none | Only list issues with at most `N` stored review reasons (`>= 1`); combines with `--min-reasons` as a closed range (inverted ranges yield an empty list). |
| `--with-duplicates` | off | Only list issues with at least one verified duplicate suggestion (conflicts with `--without-duplicates`). |
| `--without-duplicates` | off | Only list issues with no verified duplicate suggestions (conflicts with `--with-duplicates` and `--min-duplicates`). |
| `--min-duplicates <N>` | none | Only list issues with at least `N` verified duplicate suggestions (`>= 1`); combines with `--with-duplicates` using the stricter threshold and with `--max-duplicates` as a closed range. |
| `--max-duplicates <N>` | none | Only list issues with at most `N` verified duplicate suggestions (`>= 1`); combines with `--min-duplicates` as a closed range (inverted ranges yield an empty list). |
| `--sort <ORDER>` | `number` | Row order before `--limit`: `number` (ascending issue number), `confidence` (highest first), `duplicates` (most verified duplicates first), or `decision` (needs_review first, then suggested, then skipped); ties break by issue number. |
| `--reverse` | off | Reverse the sorted row order before applying `--limit`. |
| `--json` | off | Emit the list, snapshot decision counts, and `shown` after filtering as pretty-printed JSON. |
| `--csv` | off | Emit the filtered rows as CSV (conflicts with `--json`); safer-than-default cells for formula-leading text. |

### `night-shift stats [OPTIONS]`

Offline aggregate view of `<state-dir>/state.json`: total issues, decision counts, category counts in fixed order (`bug`, `enhancement`, `documentation`, `performance`, `unknown`), evidence coverage, issues with duplicate suggestions, and issues with review reasons. Never modifies state or logs.

| Flag | Default | Description |
| --- | --- | --- |
| `--state-dir <DIR>` | `.night-shift` | Directory containing saved `state.json`. |
| `--json` | off | Emit counts, categories, source, schema/pipeline versions as pretty-printed JSON. |
| `--fail-if-needs-review` | off | Print normal output, then exit with code `3` when any issue has `needs_review` status. |
| `--fail-if-empty` | off | Print normal output, then exit with code `3` when the snapshot contains zero issues. |
| `--fail-if-missing-evidence` | off | Print normal output, then exit with code `3` when any issue has no classification evidence citations. |
| `--fail-if-duplicates` | off | Print normal output, then exit with code `3` when any issue has verified duplicate suggestions. |
| `--fail-if-review-reasons` | off | Print normal output, then exit with code `3` when any issue has stored review reasons. |
| `--fail-if-skipped` | off | Print normal output, then exit with code `3` when any issue has `skipped` status. |

### `night-shift diff [OPTIONS]`

Offline comparison of two saved state snapshots, sorted by ascending issue number. Reports issues added (present only in `--to`), removed (present only in `--from`), and changed when compared fields differ: decision, category, classification confidence, or verified duplicate candidate numbers. Unchanged issues are counted only. Read-only: neither snapshot nor log is modified.

| Flag | Default | Description |
| --- | --- | --- |
| `--from <DIR>` | required | Baseline state directory containing `state.json`. |
| `--to <DIR>` | required | Newer state directory containing `state.json`. |
| `--change <KIND>` | all | Only report `added`, `removed`, or `changed` issues (summary counts still describe the whole comparison). |
| `--json` | off | Emit the comparison, versions, counts, and per-issue changes as pretty-printed JSON. |
| `--fail-on-change` | off | Print normal output, then exit with code `3` when any reported issue was added, removed, or changed (or matches `--change` when set). |

### `night-shift config [OPTIONS]`

Loads and validates the effective configuration (defaults merged with `night-shift.toml` or `--config`) and prints it to stdout as TOML, or pretty-printed JSON with `--json`. Never touches state, logs, or GitHub; invalid or missing explicit configs fail with exit `1`.

| Flag | Default | Description |
| --- | --- | --- |
| `--config <PATH>` | auto-load `night-shift.toml` | TOML config file to load and validate. |
| `--json` | off | Print the effective configuration as pretty-printed JSON instead of TOML. |

### `night-shift verify-state [OPTIONS]`

Offline integrity check of `<state-dir>/state.json`: validates schema version, checks each record number matches its map key and stored issue number, recomputes `content_hash` from stored issue payloads where present, and recomputes the ordered `basis_hash` chain over earlier records' `content_hash` values. Legacy records without stored payloads are counted under `without_payload` and skip the payload hash check without failing, unless `--strict` is set, in which case each is reported as a `missing_payload` error. Prints a report and exits `0` when valid; exits `1` after printing the report when any integrity error exists. Never modifies state or logs.

| Flag | Default | Description |
| --- | --- | --- |
| `--state-dir <DIR>` | `.night-shift` | Directory containing saved `state.json`. |
| `--strict` | off | Treat records without stored issue payloads as integrity errors (`missing_payload`, exit `1`). |
| `--json` | off | Emit the verification report (validity, counts, and errors) as pretty-printed JSON. |

### `night-shift history [OPTIONS]`

Offline summary of `<state-dir>/log.jsonl`: parses every event line, reports total event counts by event type in lexicographic order, and prints the most-recent events newest-first (default `20`). `--event`, `--exclude-event`, `--since <RFC3339>`, `--until <RFC3339>`, `--search <TEXT>`, `--exclude-search <TEXT>`, `--issue <N>`, `--exclude-issue <N>`, `--cycle <N>`, and `--exclude-cycle <N>` filter only the recent event list (comma-separated or repeated events; timestamp bounds are inclusive; search is case-insensitive over rendered summaries; exclude-search removes summaries containing the text; issue filters to `issue_processed`/`checkpoint_saved` events for that number; exclude-issue removes issue-linked events for that number; cycle filters to `cycle_started`/`cycle_completed`/`rate_limited` events for that watch cycle; exclude-cycle removes those watch-cycle events for that cycle number; exclusions win over inclusions) while `total_events` and `counts` still describe the full log. `--fail-on-event` (comma-separated or repeated) is a CI gate: it checks the full log for any matching event type and exits `3` after printing normal output when one is present, independent of `--event`/`--exclude-event`/`--since`/`--until`/`--search`/`--exclude-search`/`--issue`/`--exclude-issue`/`--cycle`/`--exclude-cycle`/`--limit`. Text summaries sanitize control characters from free-form fields (`source`, `reason`, `message`). Never modifies state or logs; missing logs or malformed lines fail with exit `1` and include the 1-based line number.

| Flag | Default | Description |
| --- | --- | --- |
| `--state-dir <DIR>` | `.night-shift` | Directory containing `log.jsonl`. |
| `--limit <N>` | `20` | Maximum number of most-recent matching events to print (`>= 1`). |
| `--event <EVENT>` | all | Only include these event types in the recent list (`run_started`, `run_resumed`, `issue_processed`, `checkpoint_saved`, `run_interrupted`, `run_completed`, `cycle_started`, `cycle_completed`, `rate_limited`); comma-separated or repeated. |
| `--exclude-event <EVENT>` | none | Exclude these event types from the recent list (same names as `--event`; comma-separated or repeated); exclusions win over inclusions, and `total_events`/`counts` remain full-log. |
| `--since <RFC3339>` | none | Only include events at or after this RFC3339 timestamp in the recent list; `total_events`/`counts` remain full-log. |
| `--until <RFC3339>` | none | Only include events at or before this RFC3339 timestamp in the recent list; combinable with `--since` for an inclusive time window. |
| `--search <TEXT>` | none | Only include events whose rendered summary contains this text (case-insensitive); `total_events`/`counts` remain full-log. |
| `--exclude-search <TEXT>` | none | Exclude events whose rendered summary contains this text (case-insensitive); exclusions win over `--search`, and `total_events`/`counts` remain full-log. |
| `--issue <N>` | none | Only include recent events tied to this issue number (`issue_processed`/`checkpoint_saved`); `total_events`/`counts` remain full-log. |
| `--exclude-issue <N>` | none | Exclude recent issue-linked events (`issue_processed`/`checkpoint_saved`) for this issue number (`>= 1`); exclusions win over `--issue`, and `total_events`/`counts` remain full-log. |
| `--cycle <N>` | none | Only include recent watch-cycle events for this cycle number, `>= 1` (`cycle_started`/`cycle_completed`/`rate_limited`); `total_events`/`counts` remain full-log. |
| `--exclude-cycle <N>` | none | Exclude recent watch-cycle events (`cycle_started`/`cycle_completed`/`rate_limited`) for this cycle number (`>= 1`); exclusions win over `--cycle`, and `total_events`/`counts` remain full-log. |
| `--fail-on-event <EVENT>` | none | CI gate: exit `3` after printing output when any matching event type occurs anywhere in the log; comma-separated or repeated. |
| `--json` | off | Emit total, counts, log path, and recent events as pretty-printed JSON. |

### `night-shift doctor [OPTIONS]`

Offline by default; checks config validation, report formats, state directory writability, `state.json` compatibility, `log.jsonl` parseability, and token env-var presence (value never printed). Text output replaces control characters in check names/details with spaces so each check stays one line; `--json` preserves raw details escaped by JSON. `--fail-on-warn` is a CI gate: it prints normal output first and exits `3` when any check is `warn` (fatal `fail` checks still exit `1`).

| Flag | Default | Description |
| --- | --- | --- |
| `--config <PATH>` | auto-load `night-shift.toml` | TOML config file to validate. |
| `--state-dir <DIR>` | `.night-shift` | State directory to inspect (not created if missing). |
| `--fixture <PATH>` | none | Validate `state.json` source compatibility against this fixture (conflicts with `--repo`). |
| `--repo <OWNER/NAME>` | none | Validate `state.json` source compatibility against this repo (conflicts with `--fixture`). |
| `--online` | off | Perform a read-only `GET <api_base>/rate_limit` connectivity check. |
| `--json` | off | Emit the check report as a single JSON object. |
| `--fail-on-warn` | off | Exit `3` after printing output when any check has status `warn` (`fail` still exits `1`). |

### `night-shift explain <NUMBER> [OPTIONS]`

Inspects a stored issue record in `<state-dir>/state.json` and displays its decision (`suggested`, `needs_review`, or `skipped`), category, confidence, verbatim evidence citations, duplicate suggestions, review reasons, and short content/basis hashes. Text output replaces control characters in free-form stored fields (title, state, issue and evidence-source URLs, review reasons) with spaces so terminal output cannot be manipulated; `--json` emits the raw stored strings escaped by JSON.

| Argument / Flag | Default | Description |
| --- | --- | --- |
| `<NUMBER>` | required | Issue number to look up in `state.json`. |
| `--state-dir <DIR>` | `.night-shift` | Directory containing `state.json`. |
| `--json` | off | Print the stored explanation as pretty-printed JSON. |

### `night-shift completions <SHELL>`

Generates shell completion scripts to stdout for `bash`, `zsh`, `fish`, `powershell`, or `elvish`.

### Exit codes

| Code | Meaning |
| ---: | --- |
| `0` | Success (`triage`, `explain`, `completions`, `--help`/`--version`, or `doctor` with no `fail` checks; `warn` still exits `0` unless `--fail-on-warn` is set). |
| `1` | Runtime, intake, config validation, incompatible state, missing `explain` issue, or `doctor` failure. |
| `2` | CLI misuse (unknown flag, invalid duration/cycles/jobs value, conflicting `--fixture`/`--repo`). |
| `3` | Policy gate failed (`stats --fail-if-needs-review`/`--fail-if-empty`/`--fail-if-missing-evidence`/`--fail-if-duplicates`/`--fail-if-review-reasons`/`--fail-if-skipped`, `diff --fail-on-change`, `report --check`, `history --fail-on-event`, `doctor --fail-on-warn`); normal output is printed first. |
| `75` | Simulated interruption triggered by `--fail-after <N>`. |

## Configuration

Night Shift optionally loads `night-shift.toml` from the current working directory (or `--config <PATH>`). Precedence is **CLI flags > config file > built-in defaults**. Unknown keys are rejected.

```toml
[classifier]
mode = "rules"           # "rules" | "hybrid" | "llm"
min_confidence = 0.6

[classifier.llm]
api_base = "https://api.openai.com/v1"
model = "gpt-4o-mini"
api_key_env = "OPENAI_API_KEY"
timeout_secs = 30
cache = true

[duplicates]
threshold = 0.35
max_suggestions = 3

[github]
api_base = "https://api.github.com"
token_env = "GITHUB_TOKEN"

[report]
formats = ["markdown", "json"]  # markdown, json, csv, html

[performance]
jobs = 1                 # 1 = sequential, 0 = auto (max 64)
```

See [`docs/CONFIGURATION.md`](docs/CONFIGURATION.md) and [`night-shift.example.toml`](night-shift.example.toml) for additive `extra_labels`/`extra_keywords`, GitHub Enterprise settings, and full validation rules.

## Output files

Runtime artifacts live under `--state-dir` (default `.night-shift/`) and `--out` (default `.night-shift/out/`), both ignored by `.gitignore`. Morning reports contain **no wall-clock timestamps** or random IDs.

| File | Location | Purpose |
| --- | --- | --- |
| `report.md` | `<out>/` | Human-readable Markdown report with summary, citations, review reasons, skipped issues, and dry-run footer. |
| `report.json` | `<out>/` | Pretty-printed deterministic JSON (`schema_version: 1`), sorted by ascending issue number. |
| `report.csv` | `<out>/` | Optional UTF-8 CSV (no BOM, `\n` endings) with formula-injection protection. |
| `report.html` | `<out>/` | Optional self-contained single-file HTML dashboard (inline CSS/JS, filter tabs, no external assets). |
| `state.json` | `<state-dir>/` | Atomic checkpoint snapshot (`schema_version`, `pipeline_version`, `source`, `cursor`, `etag`, per-issue records). |
| `log.jsonl` | `<state-dir>/` | Append-only JSON Lines event log with Unix epoch timestamps. |
| `llm-cache.json` | `<state-dir>/` | Optional atomic content-hash cache written only when LLM mode runs with `classifier.llm.cache = true`. |

### Report example (fixture)

Excerpt from running on `fixtures/issues.json` (6 fetched: 4 suggested `#101`-`#104`, 1 needs review `#105`, 1 skipped closed `#106`, 1 duplicate suggestion `#102` -> `#101` at similarity `0.50`; full output in [`docs/DEMOS.md`](docs/DEMOS.md)):

```markdown
# Night Shift Morning Report

- Source: `fixture fixtures/issues.json`
- Mode: dry-run (read-only; no GitHub changes made)
- Issues fetched: 6
- Suggested: 4
- Needs human review: 1
- Skipped: 1
- Duplicate suggestions: 1

## Suggested

### #102 App crashes saving report with Overdue filter
- Issue: https://github.com/example/night-shift/issues/102
- Proposed label/category: `bug` (confidence: 0.83)
- Duplicate suggestions:
  - Possible duplicate of [#101](https://github.com/example/night-shift/issues/101) (similarity: 0.50; shared terms: `app`, `bound`, `crash`, `filter`, `index`, `overdue`, `report`, `save`, `step`)

## Needs human review

### #105 It broke again
- Reasons:
  - classification confidence 0.17 is below minimum threshold 0.60
  - classification category is unknown
  - classification has no evidence citations

## Skipped

### #106 Triage run takes several minutes on large repositories
- Reason: issue is closed
```

## Reliability & safety

- **Read-only dry-run guarantee**: zero GitHub write endpoints exist in the repository; all suggestions await human approval.
- **Atomic checkpoints**: `state.json` (and `llm-cache.json`) are written via temp file in the same directory -> flush -> `sync_all` -> rename.
- **Hash invalidation**: `content_hash` detects edits to an issue; `basis_hash` covers all strictly earlier `(number, content_hash)` pairs so earlier edits reuse stored classifications and recompute only duplicates and verification.
- **Config fingerprint**: non-default classifier/LLM/duplicate settings append `/cfg-<16-hex>` to `pipeline_version` in `state.json`, preventing silent mixing of incompatible checkpoints (exit `1`).
- **Human review & closed issues**: closed issues are skipped; uncertain, ambiguous, or unverified results are routed to `needs_review`.
- **Output injection safety**: CSV text cells starting with `=`, `+`, `-`, or `@` (after optional leading whitespace) are prefixed with `'`. HTML escapes all dynamic text and renders links only for `http://` / `https://` URLs.
- **Token & prompt hygiene**: secrets are read only from environment variables, sent only to the matching HTTPS origin with `RedirectAuthHeaders::Never`, never logged, and redacted from LLM error excerpts. Issue content sent to an LLM is JSON-serialized as untrusted data under a fixed system prompt.

## Performance

`DuplicateIndex` (`src/duplicates.rs`) is an exact incremental inverted index whose results match the brute-force reference while pruning unreachable candidates. Optional `--jobs <N>` classifies only uncached issues via `std::thread::scope` while keeping checkpoints and reports sequential and byte-identical to `--jobs 1`.

Synthetic dense-vocabulary benchmark (`cargo run --release --example benchmark -- <N>`, Windows PowerShell 5.1, `rustc 1.100.1`, `--release`; environment-specific — full details in [`docs/PERFORMANCE.md`](docs/PERFORMANCE.md)):

| Issues (`N`) | `DuplicateIndex` time | Duplicate suggestions | Brute-force reference |
| ---: | ---: | ---: | --- |
| 1,000 | 339.33 ms | 868 | 8,132.32 ms (868) |
| 2,000 | 1,010.45 ms | 2,920 | not run |
| 5,000 | 6,219.35 ms | 11,430 | not run |
| 10,000 | 28,468.42 ms | 26,418 | not run |

## Optional LLM classifier

By default (`classifier.mode = "rules"`), Night Shift runs completely offline with zero LLM calls. Opt in via `night-shift.toml`:

- `mode = "hybrid"`: calls the configured OpenAI-compatible `/chat/completions` endpoint; falls back to `RuleClassifier` on missing key, network/HTTP failure, or invalid JSON/schema.
- `mode = "llm"`: calls the LLM endpoint; returns `unknown` with confidence `0.0` on failure so verification routes the issue to human review.
- Strict `deny_unknown_fields` JSON parsing and verbatim evidence filtering still run, followed by `src/verify.rs`.
- When `cache = true`, valid parsed responses are cached atomically in `<state-dir>/llm-cache.json` by SHA-256 of `(api_base, model, prompt_version, content_hash)`. Errors and fallbacks are never cached.
- Verified offline using a scripted fake transport (`tests/llm.rs`); **no live LLM API call has been executed here**.

## Development & testing

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo doc --no-deps
cargo test
```

On Windows PowerShell, set `$env:RUSTDOCFLAGS = "-D warnings"` before `cargo doc --no-deps`.
The same offline verification gates as the CI `check` job run via `bash scripts/check.sh`
(Linux/macOS/Git Bash) or `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check.ps1`
(Windows PowerShell).

The local offline suite passes **233 tests** (`0` failed, `0` ignored):

- Unit tests (`src/` / `lib`): **88**
- Integration tests (`tests/`): `checkpoints` (4), `cli` (16), `config` (6), `edge_cases` (8), `fixtures` (4), `intake` (11), `llm` (3), `ops` (59), `perf` (6), `properties` (11), `snapshots` (5), `triage` (4), `verify_report` (4), `watch` (4)

CI workflow [`.github/workflows/ci.yml`](.github/workflows/ci.yml) runs least-privilege (`contents: read`) checks across `ubuntu-latest`, `windows-latest`, and `macos-latest`: formatting/clippy/doc/test (`check`), OS matrix tests (`test-matrix`), Rust `1.88.0` MSRV (`msrv`), `cargo-llvm-cov` LCOV artifact (`coverage`), and `cargo-deny` (`deny` reading [`deny.toml`](deny.toml)). Tag-triggered release builds with SHA-256 checksums are configured in [`.github/workflows/release.yml`](.github/workflows/release.yml); the `v0.2.0` tag run published `night-shift-0.2.0-*` archives for Linux `x86_64`, Windows `x86_64`, macOS `aarch64`, and macOS `x86_64`, plus `SHA256SUMS-*.txt` files, in the [v0.2.0 GitHub Release](https://github.com/Ramya16-20/night-shift/releases/tag/v0.2.0). All CI jobs and the release publish job completed successfully on GitHub Actions on 2026-12-23. See [`docs/CI_CD.md`](docs/CI_CD.md) for full details, [`docs/QUALITY.md`](docs/QUALITY.md) and [`docs/EVIDENCE.md`](docs/EVIDENCE.md) for `0.2.0` checks and captured evidence, and [`docs/DEMOS.md`](docs/DEMOS.md) for historical `0.1.0` demo transcripts.

## Limitations & pending items

- **Read-only by design**: no GitHub write actions (no labeling, commenting, or closing issues).
- **Omega SDK adapter / Tirion build**: native pure-Rust checkpoints/stages are implemented; external Omega/Tirion integration awaits verified specs ([`docs/OMEGA_INTEGRATION.md`](docs/OMEGA_INTEGRATION.md)).
- **SonarQube scan**: not run (scanner/server unavailable; Rust analyzer support unverified).
- **Real 6-hour wall-clock run**: watch mode is tested via short fixture runs and fake-clock unit tests, not a full 6-hour overnight run.
- **Live LLM API call**: LLM path verified offline with a fake transport only; no live API call has been executed.
- **Local MSRV toolchain**: Rust `1.88.0` is not installed on the development machine (only `rustc 1.100.1`), though the GitHub Actions `msrv` job passed on `1.88.0`.

## Roadmap

- [x] Issues 01-07: CLI scaffold, read-only intake, classification & duplicates, verification & morning reports, native checkpoints/resume, watch harness & demos, local quality checks & docs.
- [x] PR #8: Repository foundation, templates, and policies.
- [x] PR #11: Validated TOML configuration (`night-shift.toml`, `--config`, config fingerprint).
- [x] PR #12: Optional CSV and self-contained HTML morning report formats.
- [x] PR #13: Operator commands (`doctor`, `explain`, `completions`).
- [x] PR #14: Incremental `DuplicateIndex`, `--jobs` parallel classification, and benchmark.
- [x] PR #15: Optional OpenAI-compatible LLM classifier (`hybrid`/`llm` modes, caching).
- [x] PR #16 & release prep (`0.2.0`): `proptest`/`insta` hardening tests, multi-platform CI/release workflows, `deny.toml`, version bump, and refreshed documentation.
- [x] `v0.2.0` released via GitHub Actions (all four platform archives + `SHA256SUMS-*.txt`); remote CI green including MSRV `1.88.0`, `cargo-deny`, coverage, and OS matrix.
- [x] PR #21: `night-shift init` starter configuration template command.
- [x] PR #22: `night-shift report` offline report regeneration from saved `state.json`.
- [x] PR #23: `night-shift list` stored decision listing with `--decision` filter and `--json`.
- [x] PR #24: [`docs/OPERATIONS.md`](docs/OPERATIONS.md) operator runbook.
- [x] PR #25: Cross-platform local verification scripts (`scripts/check.sh`, `scripts/check.ps1`).
- [ ] Pending external/long-running items: Omega/Tirion integration, SonarQube scan, real 6-hour run, live LLM API call.

## Project structure

```text
.
├── .github/workflows/
│   ├── ci.yml               # Multi-platform CI, MSRV, coverage, and cargo-deny
│   └── release.yml          # Tag-triggered release archives and SHA-256 checksums
├── Cargo.toml               # Crate metadata, dependencies, MSRV 1.88, forbid(unsafe_code)
├── CHANGELOG.md             # Release and unreleased change notes
├── deny.toml                # cargo-deny policy (advisories, licenses v2, bans, sources)
├── PLAN.md                  # Original ordered plan
├── README.md                # Project overview and usage
├── night-shift.example.toml # Commented sample configuration
├── docs/                    # Architecture, config, operations runbook, demos, evidence, perf, quality, ADRs
├── examples/benchmark.rs    # Synthetic DuplicateIndex benchmark
├── fixtures/issues.json     # Offline 6-issue demo fixture
├── scripts/                 # Cross-platform local verification (check.sh, check.ps1)
├── src/                     # Library, CLI, pipeline, classifiers, state, reports, ops
└── tests/                   # 14 integration test suites (145 tests + 88 lib unit tests) + snapshots/
```

## Documentation index

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — module map, pipeline contracts, state schema, concurrency, security boundaries
- [`docs/CONFIGURATION.md`](docs/CONFIGURATION.md) — TOML schema, validation rules, precedence, GitHub Enterprise, LLM config
- [`docs/OPERATIONS.md`](docs/OPERATIONS.md) — operator runbook: bootstrap, triage, offline report/list, watch mode, recovery, troubleshooting, secret hygiene
- [`docs/PERFORMANCE.md`](docs/PERFORMANCE.md) — `DuplicateIndex` design, `--jobs` parallelism, synthetic benchmarks
- [`docs/DEMOS.md`](docs/DEMOS.md) — captured interrupted-run, resume, replay, and 2-cycle watch smoke outputs
- [`docs/EVIDENCE.md`](docs/EVIDENCE.md) — captured verification results and live read-only GitHub smoke check
- [`docs/CI_CD.md`](docs/CI_CD.md) — CI jobs, `deny.toml` policy, release workflow, tagging procedure, and local equivalents
- [`docs/QUALITY.md`](docs/QUALITY.md) — crate hardening, CI workflow, SonarQube status, and limitations
- [`docs/OMEGA_INTEGRATION.md`](docs/OMEGA_INTEGRATION.md) — native Rust checkpoints vs. pending Omega/Tirion specs
- [`docs/adr/`](docs/adr/README.md) - architecture decision records (0001-0008)

## Contributing & security

- Contributions: see [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md).
- Security reports: see [`SECURITY.md`](SECURITY.md).
- Changes: see [`CHANGELOG.md`](CHANGELOG.md).

## License

Licensed under the MIT License. See [`LICENSE`](LICENSE).
