# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0/).

## [Unreleased]

### Added

- Added `--repo`, `--watch-seconds`, and `--interval-seconds` to the Omega runner so it can supervise a bounded Rust watch and produce the handover after the watch completes.
- Added official Omega orchestration wrapper under [`integrations/omega/`](integrations/omega/) (`@future-agi/omega-core`, `@future-agi/omega-sdk`, `@future-agi/omega-memory` `1.9.0`) that runs the read-only Rust CLI as Omega tools (`triage`, `verify-state`, `stats`) and supervises a read-only Codex morning-report subagent via `CommandSubagentRunner` + `LocalSandbox`; saves atomic `checkpoint.json`, `checkpoints.jsonl`, and timestamped `run.log` under `runs/omega*` and supports `--resume`.
- Added an Omega pull-the-plug demo (`integrations/omega/demo-crash.mjs`) and timestamped evidence in [`runs/omega-demo/`](runs/omega-demo/). After forced termination, only the morning brief and final step started on resume; the Rust state log recorded exactly six `issue_processed` events. The [YouTube demo](https://youtu.be/40BZ08bzE6s) covers this run.
- Added `night-shift list --max-duplicates <N>` (`N >= 1`) to list only issues with at most N verified duplicate suggestions, combinable with `--min-duplicates` as a closed range (inverted ranges yield an empty list) and with all other list filters/sorting/CSV/JSON while preserving full-snapshot counts.
- Added `night-shift list --reverse` to reverse the filtered/sorted row order before applying `--limit`, combinable with all filters, sorting, JSON, and CSV while preserving full-snapshot decision counts.
- Added `night-shift list --min-reasons <N>` and `--max-reasons <N>` (`N >= 1`) to filter stored issues by inclusive stored review-reason count bounds, combinable with each other as a closed range (inverted ranges yield an empty list), with `--with-reasons`/`--without-reasons`, and with all other list filters/sorting/CSV/JSON while preserving full-snapshot counts.
- Added `night-shift list --label <LABEL>` to filter rows by case-insensitive exact stored-label match (not substring; combinable with all other filters/sorting/CSV/JSON; legacy records without stored payloads never match); full-snapshot decision counts remain unchanged.
- Added `night-shift init [--output <PATH>] [--force]` to write the bundled `night-shift.example.toml` template to a starter configuration file (creates missing parent directories; refuses to overwrite existing files without `--force`), with integration tests for default/custom paths, overwrite protection, and `doctor` validation.
- Added `night-shift list --sort decision` ordering review-needed issues first, then suggested, then skipped, tie-breaking by issue number and combining with filters/`--limit`/JSON/CSV while preserving full-snapshot counts.
- Added `night-shift list --without-duplicates` to filter stored issues with no verified duplicate suggestions, conflicting with `--with-duplicates` and `--min-duplicates` and preserving full-snapshot counts.
- Added `night-shift list --max-confidence <CONFIDENCE>` (`0.0..=1.0`) to filter stored issues by an inclusive upper confidence bound, combinable with `--min-confidence` for a closed range and with all other list filters/sorting/limit/JSON/CSV while preserving full-snapshot counts.
- Added `night-shift list --with-reasons` and `--without-reasons` (mutually exclusive) to filter stored issues by whether verification recorded any review reasons, combinable with all other list filters/sorting/limit/CSV/JSON while preserving full-snapshot counts.
- Added `night-shift history --exclude-search <TEXT>` to omit recent events whose rendered summary contains the text (case-insensitive), winning over `--search` and combining with all other recent-list filters while preserving full-log `total_events`/`counts` and full-log `--fail-on-event` gating.
- Added `night-shift history --exclude-cycle <N>` (`N >= 1`) to omit watch-cycle events (`cycle_started`/`cycle_completed`/`rate_limited`) for that cycle number from the recent list, winning over `--cycle` and combining with all other recent-list filters while preserving full-log `total_events`/`counts` and full-log `--fail-on-event` gating.
- Added `night-shift history --exclude-issue <N>` (`N >= 1`) to omit issue-linked events (`issue_processed`/`checkpoint_saved`) for that issue number from the recent list, winning over `--issue` and combining with all other recent-list filters while preserving full-log `total_events`/`counts` and full-log `--fail-on-event` gating.
- Added `night-shift history --exclude-event <EVENT>` (comma-separated or repeated) to omit matching event types from the recent list, winning over `--event` inclusions and combining with all other filters while preserving full-log `total_events`/`counts` and full-log `--fail-on-event` gating.
- Added `night-shift history --cycle <N>` (`N >= 1`) to limit the recent event list to watch-cycle events (`cycle_started`, `cycle_completed`, `rate_limited`) for that cycle number, combinable with `--event`/`--since`/`--until`/`--search`/`--issue`/`--limit`/`--json` while preserving full-log `total_events`/`counts` and full-log `--fail-on-event` gating.
- Added `night-shift history --issue <N>` (`N >= 1`) to limit the recent event list to issue-linked events (`issue_processed` and `checkpoint_saved`) for that issue number, combinable with `--event`/`--since`/`--until`/`--search`/`--limit`/`--json` while preserving full-log `total_events`/`counts` and full-log `--fail-on-event` gating.
- Added `night-shift stats --fail-if-skipped`: prints normal text/JSON output then exits `3` when any issue has `skipped` status (`skipped > 0`); combinable with the other stats gates, while default stats behavior stays exit `0`.
- Added `night-shift stats --fail-if-review-reasons`: prints normal text/JSON output then exits `3` when any issue has stored review reasons (`with_review_reasons > 0`); combinable with the other stats gates, while default stats behavior stays exit `0`.
- Added `night-shift stats --fail-if-duplicates`: prints normal text/JSON output then exits `3` when any issue has verified duplicate suggestions (`with_duplicate_suggestions > 0`); combinable with the other stats gates, while default stats behavior stays exit `0`.
- Added `night-shift stats --fail-if-missing-evidence`: prints normal text/JSON output then exits `3` when any issue has no classification evidence citations (`without_evidence > 0`); combinable with the other stats gates, while default stats behavior stays exit `0`.
- Added `night-shift list --with-evidence` and `--without-evidence` (mutually exclusive) to filter stored issues by whether their classification has any evidence citations, combinable with all other list filters/sorting/limit/CSV/JSON while preserving full-snapshot counts.
- Added `night-shift list --min-duplicates <N>` (`N >= 1`) to list only issues with at least N verified duplicate suggestions, combinable with `--with-duplicates` (stricter threshold applies) and all other list filters/sorting/CSV/JSON while preserving full-snapshot counts.
- Added `night-shift history --search <TEXT>` to filter the recent event list by case-insensitive substring match against rendered summaries, combinable with `--event`/`--since`/`--until`/`--limit`/`--json` while preserving full-log `total_events`/`counts` and full-log `--fail-on-event` gating.
- Added `night-shift history --until <RFC3339>` to filter the recent event list to events at or before an inclusive RFC3339 cutoff, combinable with `--since` for an inclusive time window and with `--event`/`--limit`/`--json` while preserving full-log `total_events`/`counts`; `--fail-on-event` still checks the full log.
- Added `night-shift doctor --fail-on-warn` CI gate: prints normal output (text or `--json`) then exits `3` when any check has `warn` status, while fatal `fail` checks continue to exit `1` and default warning behavior stays exit `0`.
- Added `night-shift history --since <RFC3339>` to filter the recent event list to events at or after an inclusive RFC3339 cutoff (timezone offsets accepted), combinable with `--event`/`--limit`/`--json` while preserving full-log `total_events`/`counts`; `--fail-on-event` still checks the full log.
- Added `night-shift history --fail-on-event <EVENT>` CI gate (comma-separated or repeated) that checks the full `log.jsonl` and exits `3` after printing normal output when a matching event type occurs, independent of `--event`/`--limit` filters.
- Added `night-shift history --event <EVENT>` (comma-separated or repeated, validated against the nine event types) to filter the recent event list by type while preserving full-log `total_events` and counts; `--limit` applies after filtering.
- Added `night-shift history [--state-dir <DIR>] [--limit <N>] [--json]` to summarize `log.jsonl` offline with event counts by type, newest-first recent events, sanitized summaries, and line-specific malformed-log errors.
- Added `night-shift verify-state --strict` to treat legacy records without stored issue payloads as `missing_payload` integrity errors (exit `1`), while default non-strict behavior remains unchanged.
- Added `night-shift verify-state [--state-dir <DIR>] [--json]` to validate saved checkpoint integrity offline: record/issue number alignment, recomputed content hashes from stored payloads, and the ascending basis-hash chain, with clear per-issue error codes and legacy payload handling.
- Added `night-shift config [--config <PATH>] [--json]` to print the validated effective configuration as TOML or pretty-printed JSON without touching state, logs, or GitHub.
- Added `night-shift report --check --json` to emit machine-readable drift-check results (`out_dir`, `source`, per-format `files` with `format`/`path`/`status`, and `all_match`) while preserving exit code `3` on missing or drifted files; `--json` requires `--check`.
- Added `night-shift report --check` to compare regenerated report bytes against existing files under `--out` without creating directories or writing files, printing per-format `match`/`missing`/`drift` status and exiting `3` on mismatch.
- Added `night-shift report [--config <PATH>] [--state-dir <DIR>] [--out <DIR>] [--format <FORMAT>]` to regenerate deterministic morning reports from saved `state.json` without fetching, reclassifying, or modifying state/logs; validates schema compatibility and stored issue payloads, supports `[report].formats`/`--format` precedence, and reconstructs human-readable fixture/GitHub source labels from canonical fingerprints (`display_source_label`).
- Added `night-shift list [--state-dir <DIR>] [--decision suggested|needs_review|skipped] [--category bug|enhancement|documentation|performance|unknown] [--limit <N>] [--json]` to inspect stored triage decisions sorted by issue number, with full-snapshot decision counts, JSON output, control-character-safe inline titles, and graceful handling of legacy records without stored issue payloads.
- Added `night-shift list --search <TEXT>` to filter rows by case-insensitive substring match against stored issue titles (combinable with all other filters/sorting/CSV/JSON; legacy records without stored payloads never match); full-snapshot decision counts remain unchanged.
- Added `night-shift list --sort number|confidence|duplicates` to order filtered rows before `--limit` (highest confidence first or most verified duplicate suggestions first, tie-breaking by ascending issue number); default `number` order is unchanged.
- Added `night-shift list --min-confidence <CONFIDENCE>` (`0.0..=1.0`) and `--with-duplicates` filters, combinable with existing decision/category/limit/CSV/JSON options.
- Added `night-shift list --csv` export (conflicts with `--json`) emitting filtered rows with `number,decision,category,confidence,duplicate_count,title` headers and formula-injection neutralization for text cells.
- Added `night-shift stats --fail-if-empty`, which prints normal output then exits `3` when the saved snapshot contains zero issues; combinable with `--fail-if-needs-review`.
- Added `night-shift stats [--state-dir <DIR>] [--json]` to summarize stored state offline: decision counts, fixed-order category counts, evidence coverage, issues with duplicate suggestions, issues with review reasons, and stored schema/pipeline versions.
- Added `night-shift diff --from <DIR> --to <DIR> [--json]` to compare two saved state snapshots offline, reporting added, removed, and changed issues (decision, category, confidence, verified duplicate candidates) in ascending issue-number order.
- Added `night-shift diff --change added|removed|changed` to filter reported change rows while preserving full comparison summary counts; with `--fail-on-change`, the gate evaluates the filtered rows.
- Added CI policy gates: `night-shift stats --fail-if-needs-review` exits `3` after printing output when any issue needs human review, and `night-shift diff --fail-on-change` exits `3` after printing output when snapshots differ.
- Added [`docs/OPERATIONS.md`](docs/OPERATIONS.md): an operator runbook covering configuration bootstrap, fixture/GitHub triage, offline `report`/`list`/`explain`/`doctor` usage, watch mode, exit codes, state backup and schema compatibility, troubleshooting, and secret hygiene, cross-linked from README and CONTRIBUTING.
- Added cross-platform local verification scripts (`scripts/check.sh` for Linux/macOS/Git Bash and `scripts/check.ps1` for Windows PowerShell) that run the same offline gates as the CI `check` job (`fmt`, `clippy -D warnings`, `rustdoc -D warnings`, `cargo test --locked`), with optional skipping of doc/test steps and automatic `~/.cargo/bin` fallback.

### CI/Release

- Verified latest GitHub Actions CI on `main` (run [`51345918805`](https://github.com/Ramya16-20/night-shift/actions/runs/51345918805), commit `3c02b27`, 2026-12-23): `check` (fmt, clippy, rustdoc, test), `test-matrix` (`ubuntu-latest`, `windows-latest`, `macos-latest`), `msrv` (Rust `1.88.0`), `coverage` (`cargo-llvm-cov`), and `deny` (`cargo-deny`) all completed successfully for the 230-test operator-expansion tree; earlier runs `51343540528` (228 tests), `51341815661` (227 tests), `51340024397` (226 tests), `51336472390` (225 tests), `51330145370` (222 tests), `51328496274` (221 tests), `51327116160` (220 tests), `51324992677` (219 tests), `51322773465` (216 tests), `51319153760` (214 tests), `51314263744` (212 tests), `51311837792` (211 tests), `51299979784` (203 tests), and `51286604885` (197 tests) also passed.
- Verified GitHub Actions CI on `main` (run [`51286604885`](https://github.com/Ramya16-20/night-shift/actions/runs/51286604885), commit `59ebacd`, 2026-12-23): `check` (fmt, clippy, rustdoc, test), `test-matrix` (`ubuntu-latest`, `windows-latest`, `macos-latest`), `msrv` (Rust `1.88.0`), `coverage` (`cargo-llvm-cov`), and `deny` (`cargo-deny`) all completed successfully for the 197-test operator-expansion tree.
- Verified post-release GitHub Actions CI on `main` (run [`51270735517`](https://github.com/Ramya16-20/night-shift/actions/runs/51270735517), commit `1e8d1fc`, 2026-12-23): `check` (fmt, clippy, rustdoc, test), `test-matrix` (`ubuntu-latest`, `windows-latest`, `macos-latest`), `msrv` (Rust `1.88.0`), `coverage` (`cargo-llvm-cov`), and `deny` (`cargo-deny`) all completed successfully for the 176-test tree.
- Verified GitHub Actions CI on `main` (run `51258410971`, 2026-12-23): `check`, `test-matrix` (`ubuntu-latest`, `windows-latest`, `macos-latest`), `msrv` (Rust `1.88.0`), `coverage` (`cargo-llvm-cov`), and `deny` (`cargo-deny`) all passed.
- Triggered and verified the tag-triggered release workflow for `v0.2.0` (run `51257709373`, 2026-12-23): published the [v0.2.0 GitHub Release](https://github.com/Ramya16-20/night-shift/releases/tag/v0.2.0) with Linux `x86_64`, Windows `x86_64`, macOS `aarch64`, and macOS `x86_64` archives plus matching `SHA256SUMS-*.txt` files.
- Merged Dependabot PRs #10 (`actions/checkout` `4` to `7`) and #9 (`sha2` `0.10` to `0.11`).

### Fixed

- Tirion added a check to reject `--resume` combined with `--fixture` or `--codex` before writing run files.
- Fixed `night-shift doctor` text output to replace control characters in check names/details with spaces so each status line stays one line; `--json` preserves raw details escaped by JSON.
- Fixed `night-shift explain` text output to replace control characters in free-form stored fields (issue title, state, issue and evidence-source URLs, and review reasons) with spaces, preventing terminal escape/manipulation sequences while preserving raw stored values in `--json` output and leaving clean fixtures byte-identical.
- Fixed `night-shift list` decision counts (`suggested`/`needs_review`/`skipped`) to always reflect the full snapshot even when `--limit` or other row filters stop iteration early.

### Documentation

- Rewrote `README.md` into a concise project overview with quickstart, feature/command tables, verification summary, honest hackathon-readiness checklist, limitations, documentation index, and explicit MIT License section; refreshed `PLAN.md`, `docs/QUALITY.md`, `docs/EVIDENCE.md`, and `docs/CI_CD.md` to disclose that latest `main` CI runs failed only on macOS arm64 runner acquisition and that issues 05–07 remain partially complete pending external Omega/Tirion, SonarQube, 6-hour run, and video/submission work.
- Added ADRs [0007](docs/adr/0007-offline-operator-commands-and-exit-code-gates.md) (offline operator commands and exit-code gates) and [0008](docs/adr/0008-cli-output-hygiene.md) (CLI output hygiene for stored untrusted text), registered in `docs/adr/README.md`.
- Added CLI parsing contract unit tests covering `report --check`/`--json` requirement and formats, `list` filters/sorting/search/CSV conflict/defaults, `history` event and gate lists/invalid values, and `stats`/`diff`/`verify-state`/`doctor`/`config`/`init`/`explain` flags, conflicts, and defaults.
- Refreshed test counts (**233** tests: 88 unit, 59 ops integration), captured operator command smoke evidence (`stats`, `stats --fail-if-needs-review`, `stats --fail-if-missing-evidence`, `stats --fail-if-duplicates`, `stats --fail-if-review-reasons`, `stats --fail-if-skipped`, `list` filters/CSV/search/label/evidence/reasons/reasons-range/duplicates/confidence-range/min-duplicates/max-duplicates/reverse, sorting, `config`, `verify-state`, `history` filters/since/until/search/issue/exclude-issue/cycle/exclude-cycle/exclude-search/exclude-event/gate, `doctor --fail-on-warn`, `report --check`, `diff`, `diff --fail-on-change`), and remote CI run `51345918805` across `README.md`, `docs/QUALITY.md`, `docs/EVIDENCE.md`, `docs/ARCHITECTURE.md`, `docs/CI_CD.md`, `PLAN.md`, and `CHANGELOG.md`; preserved earlier 0.2.0/0.1.0 historical evidence captures.
- Refreshed test counts and post-release documentation for the unreleased `init`/`report`/`list` commands, operations runbook, and verification scripts (`README.md`, `docs/QUALITY.md`, `docs/EVIDENCE.md` unreleased section, `docs/ARCHITECTURE.md`, `docs/CONFIGURATION.md`, `docs/OPERATIONS.md`, `docs/CI_CD.md`, `PLAN.md`); clarified that `report` rebuilds the `Source` label from the canonical fingerprint (relative fixture paths normalize to absolute paths).
- Updated `README.md`, `docs/CI_CD.md`, `docs/QUALITY.md`, `docs/EVIDENCE.md`, `PLAN.md`, and `CONTRIBUTING.md` with verified remote CI, `v0.2.0` release, MSRV `1.88.0`, `cargo-deny`, and coverage results.

## [0.2.0] - 2026-12-23

### Changed

- Bumped crate version from `0.1.0` to `0.2.0` (`Cargo.toml` and `Cargo.lock`) and declared `rust-version = "1.88"` aligned with runtime dependencies and dev-dependency `proptest 1.12.0` (verified in GitHub Actions on `1.88.0`; the local Windows toolchain is `1.100.1`).
- Configured `[profile.release]` (`lto = "thin"`, `codegen-units = 1`, `strip = true`), crate metadata (`authors`, `repository`, `documentation`, `keywords`, `categories`), and coverage artifact patterns in `.gitignore` (`lcov.info`, `*.profraw`, `*.profdata`, `.llvm-cov*`, `/coverage/`).

### Added

- Optional OpenAI-compatible `/chat/completions` LLM classifier (`src/llm.rs`), off by default (`classifier.mode = "rules"`), with `hybrid` (rule fallback on failure) and `llm` (`unknown`/`0.0` fallback to human review) modes, `[classifier.llm]` config validation (`api_base`, `model`, `api_key_env`, `timeout_secs`, `cache`), untrusted-data prompt framing, strict `deny_unknown_fields` JSON response parsing, verbatim evidence filtering, API key redaction in errors, atomic content-hash caching (`<state-dir>/llm-cache.json`), and offline fake-transport tests (no live LLM API call executed).
- Exact incremental inverted-index duplicate detection (`DuplicateIndex` in `src/duplicates.rs`) with weighted-Jaccard weight-ratio, prefix, and numerator pruning; results remain identical to the brute-force reference and the pipeline reuses the index across checkpointed runs.
- Optional deterministic parallel classification via `triage --jobs <N>` and `[performance].jobs` (default `1`, `0` = auto up to `64`, max `64`; disabled when `--fail-after` is set), with byte-identical reports and `state.json` outputs.
- Synthetic benchmark example (`examples/benchmark.rs`), exactness/parallel regression tests (`tests/perf.rs`), and measured results in `docs/PERFORMANCE.md`.
- Operator subcommands (`src/ops.rs`): `doctor` (offline config, report formats, state directory writability, `state.json` compatibility, `log.jsonl` parseability, secret-safe credential presence, optional `--online` read-only `GET <api_base>/rate_limit`, and `--json`), `explain <NUMBER>` (stored decision, category/confidence, evidence citations, duplicates, review reasons, short hashes, and `--json`), and `completions <SHELL>` (`bash`, `zsh`, `fish`, `powershell`, `elvish` via `clap_complete`).
- Optional CSV (`report.csv`) and self-contained single-file HTML dashboard (`report.html`) morning report formats selectable via `[report].formats` in config and `--format` on `triage` (comma-separated or repeated; precedence CLI > config > default `["markdown", "json"]`, keeping default output unchanged).
- CSV formula-injection neutralization (`'` prefix for text cells starting with `=`, `+`, `-`, or `@` after optional leading whitespace), plain UTF-8 without BOM, and `\n` line endings.
- Deterministic HTML dashboard with inline CSS/JS (dark/light responsive styling, no external assets, no wall-clock timestamps), summary cards, filter tabs, HTML escaping of all dynamic text, and `http://`/`https://`-only links.
- Validated TOML configuration file support (`night-shift.toml` auto-discovery in the current directory and `--config <PATH>` flag) with CLI > config > defaults precedence (`src/config.rs`, `night-shift.example.toml`, `docs/CONFIGURATION.md`).
- Configurable classifier confidence threshold and additive per-category extra labels and keywords/phrases (trimmed, case-insensitive labels; stemmed single-word keywords and multi-word phrases; verbatim evidence preserved).
- Configurable duplicate similarity threshold and `max_suggestions` cap threaded through duplicate detection and `VerificationPolicy` / `PipelinePolicy`.
- Deterministic config fingerprint appended to `state.json` `pipeline_version` for non-default triage settings so incompatible checkpoints fail cleanly with exit code `1`.
- Configurable GitHub `api_base` (with origin-restricted `Authorization` header and `RedirectAuthHeaders::Never`) and `token_env` environment variable name.

### CI/Release

- Upgraded [`.github/workflows/ci.yml`](.github/workflows/ci.yml) with `permissions: contents: read`, cancel-in-progress concurrency, `workflow_dispatch`, and five jobs: `check` (`fmt`, `clippy --locked`, `rustdoc -D warnings`, `test --locked`), `test-matrix` (`ubuntu-latest`, `windows-latest`, `macos-latest`), `msrv` (Rust `1.88.0`), `coverage` (`cargo-llvm-cov` LCOV artifact upload), and `deny` (`EmbarkStudios/cargo-deny-action@v2`).
- Added [`deny.toml`](deny.toml) configuring `[advisories]`, `[licenses]` (`version = 2`, permissive SPDX allow list checked against `cargo metadata --locked`), `[bans]` (`multiple-versions = "warn"`, `wildcards = "deny"`), and `[sources]` (`unknown-registry = "deny"`, `unknown-git = "deny"`).
- Added [`.github/workflows/release.yml`](.github/workflows/release.yml) triggered on `v*` tags (and `workflow_dispatch` build-only dry runs) to build release binaries for Linux `x86_64`, Windows `x86_64`, macOS `aarch64`, and macOS `x86_64` (`macos-15-intel`, replacing retired `macos-13`), package `.tar.gz`/`.zip` archives with `README.md`, `LICENSE`, and `CHANGELOG.md`, emit `SHA256SUMS-<target>.txt`, and publish GitHub Releases on tags via `softprops/action-gh-release@v2` (`permissions: contents: write` scoped to `publish`).
- Added [`docs/CI_CD.md`](docs/CI_CD.md) and updated `CONTRIBUTING.md` and `README.md` with CI/release equivalents and execution status (remote Actions, MSRV `1.88.0`, `cargo-deny`, and `cargo-llvm-cov` later verified on GitHub Actions on 2026-12-23; noted dev-dependency `proptest 1.12.0` declares `rust-version = "1.88"`).

### Documentation

- Rewrote `README.md` as a polished project landing page with CI/license/Rust badges, Mermaid architecture diagram, complete CLI and config reference, output table, fixture report excerpt, reliability/safety summary, benchmark table, optional LLM overview, test breakdown (updated to `168` tests for `0.2.0`), limitations, and roadmap.
- Added `docs/ARCHITECTURE.md` covering goals/non-goals, module map, pipeline stage contracts and invariants, `state.json`/`log.jsonl` checkpoint design, `--jobs` concurrency, optional LLM architecture and security boundaries, report injection safety, and test strategy map.
- Added Architecture Decision Records (`docs/adr/0001` through `0006`) and index (`docs/adr/README.md`).
- Added historical-capture cross-link notes to `docs/DEMOS.md`, `docs/EVIDENCE.md`, and `docs/QUALITY.md`.

### Tests

- Added `proptest = "1"` and `insta = "1"` under `[dev-dependencies]` (no runtime dependencies added) to harden offline verification.
- Added property-based tests in `tests/properties.rs` (11 tests) covering Unicode normalization invariants, weighted-Jaccard similarity symmetry/bounds/`DuplicateIndex` equivalence, content and basis hashing, `StateSnapshot` round-trips, CSV quoting/formula safety, and HTML XSS/URL filtering.
- Added `insta` snapshot tests in `tests/snapshots.rs` (5 tests, committed snapshots in `tests/snapshots/`) covering fixture Markdown, JSON, CSV, and HTML reports plus classifications and duplicate summaries.
- Added targeted edge-case tests in `tests/edge_cases.rs` (8 tests) covering Unicode/emoji/CJK pipelines, CSV injection variants, 100k+ char multibyte inputs and LLM prompt truncation, empty/nested-unknown config files, `--jobs` CLI override, state compatibility errors, single-issue resume invalidation, and `--watch --cycles 0`.
- Updated local test count to `168` passed (`74` lib unit tests + `94` integration tests across 14 suites).

## [0.1.0] - 2026-12-22

### Added

- Rust CLI built with `clap` (`--help`, `--version`, and `triage` subcommand) with `#![forbid(unsafe_code)]` enforced in both crate roots and `Cargo.toml`.
- Offline fixture intake (`fixtures/issues.json`) and read-only GitHub REST API intake (`ureq` v3) supporting `Link: rel="next"` pagination, PR filtering, `--since` filtering, conditional `ETag`/`304` requests, rate-limit error detection, and optional `GITHUB_TOKEN` restricted to `https://api.github.com`.
- Deterministic text normalization (`src/normalize.rs`), rule-based classification (`RuleClassifier` with confidence `< 1.0` and verbatim evidence citations), and weighted-Jaccard duplicate detection against strictly earlier issue numbers.
- Verification and human-review routing (`src/verify.rs`) checking verbatim evidence quotes, score bounds, policy thresholds, duplicate candidates, and closed-issue skipping.
- Deterministic morning report output (`report.md` and `report.json`) with no timestamps or random identifiers.
- Native Rust durable checkpointing (`state.json`, atomic temp-file + `sync_all` + rename), append-only event log (`log.jsonl`), content/basis hashing for restart/resume and idempotent replay, and `--fail-after` fault injection (exit code `75`).
- Watch mode (`--watch`, `--interval`, `--duration`, `--cycles`) with cursor/ETag reuse, bounded rate-limit retry/backoff, and cycle event logging.
- Offline test suite (`82 passed; 0 failed; 0 ignored`) covering unit, fixture, intake (mocked HTTP transport), classification/duplicate, verification/report, checkpoint/resume, CLI, and watch-mode behavior.
- Documentation and local verification evidence in `README.md`, `docs/DEMOS.md`, `docs/QUALITY.md`, `docs/EVIDENCE.md`, and `docs/OMEGA_INTEGRATION.md`, plus GitHub Actions CI workflow (`.github/workflows/ci.yml`).

### Security

- Strictly read-only dry-run behavior: no GitHub write code exists in the repository; all suggestions require human approval.

[Unreleased]: https://github.com/Ramya16-20/night-shift/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/Ramya16-20/night-shift/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/Ramya16-20/night-shift/releases/tag/v0.1.0
