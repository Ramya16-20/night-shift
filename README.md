# Night Shift

**Overnight, read-only GitHub issue triage in Rust.**

Night Shift classifies new issues, suggests likely duplicates, verifies every citation against the source issue, and produces a deterministic morning report for human review. It works offline on JSON fixtures and can read public or private repositories through the GitHub REST API without ever labelling, commenting on, or closing an issue.

[![Version](https://img.shields.io/badge/version-0.2.0-informational.svg)](CHANGELOG.md)
[![CI](https://github.com/Ramya16-20/night-shift/actions/workflows/ci.yml/badge.svg)](https://github.com/Ramya16-20/night-shift/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-edition%202021%20%7C%20MSRV%201.88-orange.svg)](Cargo.toml)

## Why Night Shift

- **Read-only by design.** The triage tool has no GitHub write endpoints. Every suggested label or duplicate is advisory and requires human approval.
- **Evidence first.** Classifications and duplicate suggestions must cite exact verbatim text from the source issue. Unsure results go to `needs_review`, not into the suggested list.
- **Deterministic and resumable.** Reports are byte-identical across clean, interrupted/resumed, and replayed runs. State is checkpointed atomically in `state.json`; history is appended to `log.jsonl`.
- **Offline ready.** The bundled six-issue fixture runs without credentials or network access.
- **Built for operators.** Validated TOML configuration, audit commands, policy gates, shell completions, and Markdown/JSON/CSV/HTML reports.

## Quick start

**Prerequisites:** Rust (edition 2021, MSRV `1.88`).

```sh
# Build and run the offline fixture demo
cargo build --release
cargo run -- triage --fixture fixtures/issues.json --dry-run

# Simulate an interruption after two issues (exit 75), then resume from the checkpoint
cargo run -- triage --fixture fixtures/issues.json --state-dir .night-shift --out .night-shift/out --fail-after 2 --dry-run
cargo run -- triage --fixture fixtures/issues.json --state-dir .night-shift --out .night-shift/out --dry-run

# Run the same command again to verify idempotent replay (processed=0 reused=6)
cargo run -- triage --fixture fixtures/issues.json --state-dir .night-shift --out .night-shift/out --dry-run

# Regenerate reports from saved state without fetching or reclassifying
cargo run -- report --state-dir .night-shift --out .night-shift/out --format markdown,json,csv,html

# Read-only live GitHub intake (GITHUB_TOKEN is optional for public repositories)
cargo run -- triage --repo owner/name --dry-run
```

On Windows, if Cargo is not on `PATH`, start with:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo run -- triage --fixture fixtures/issues.json --dry-run
```

The fixture produces:

```text
fetched 6 issue(s) from fixture ...\fixtures\issues.json
processed=6 reused=0 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
```

## What it does

| Stage | Implementation |
| --- | --- |
| Intake | Offline JSON fixture or read-only GitHub REST API via `ureq` v3: pagination, PR filtering, `--since`, `ETag`/`304`, rate-limit detection, GitHub Enterprise `api_base` |
| Classification | Deterministic `RuleClassifier` by default (`bug`, `enhancement`, `documentation`, `performance`, `unknown`) with bounded confidence and verbatim evidence; optional opt-in OpenAI-compatible LLM (`hybrid`/`llm`) |
| Duplicates | Exact incremental weighted-Jaccard inverted index; compares only against strictly earlier issue numbers |
| Verification | Validates verbatim citations, score bounds, threshold rules, duplicate evidence on both issues, closed-issue skipping, and human-review routing |
| Reports | `report.md`, `report.json`, optional `report.csv` (formula-injection protected) and self-contained `report.html` |
| Checkpoints | Atomic `state.json`, append-only `log.jsonl`, `content_hash`/`basis_hash` reuse, `--fail-after` exit `75`, idempotent replay |
| Watch mode | Repeated polling with `--watch`, `--interval`, `--duration`, `--cycles`, cursor/ETag reuse, bounded rate-limit retry/backoff |

### Architecture

```mermaid
flowchart LR
    Intake["Intake<br/>fixture or GitHub API"] --> Normalize["Normalize"]
    Normalize --> Classify["Classify"]
    Classify --> Duplicates["Duplicates"]
    Duplicates --> Verify["Verify"]
    Verify --> Report["Morning report"]
    Classify -. "opt-in" .-> LLM["LLM classifier"]
    Intake -.-> State["state.json + log.jsonl"]
    Classify -.-> State
    Verify -.-> State
```

The pipeline stages are exposed in `src/pipeline.rs` (`intake -> classify -> duplicates -> verify -> report`) with checkpointing owned by `src/state.rs`. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for module contracts and state schemas.

## Commands

| Command | Purpose |
| --- | --- |
| `night-shift triage` | Fetch, triage, verify, and write reports; supports fixture/repo, watch mode, formats, and `--dry-run` |
| `night-shift report` | Regenerate reports offline from saved state (`--check` mode available) |
| `night-shift list` | List stored decisions with filtering, sorting, CSV/JSON output, and reason/duplicate bounds |
| `night-shift stats` | Aggregate stored decisions, categories, evidence, duplicates, and review reasons; supports policy gates |
| `night-shift diff` | Compare two state snapshots (`--fail-on-change` available) |
| `night-shift config` | Print effective configuration |
| `night-shift verify-state` | Validate checkpoint integrity and payloads |
| `night-shift history` | Summarise `log.jsonl` with event filters, search, and policy gates |
| `night-shift doctor` | Offline configuration and state diagnostics |
| `night-shift explain <NUMBER>` | Show one stored decision with evidence, reasons, duplicates, and hashes |
| `night-shift init` | Write a starter `night-shift.toml` from the bundled template |
| `night-shift completions <SHELL>` | Generate shell completion scripts |

Policy gates (`--fail-if-*`, `--fail-on-*`, `--check`) print normal output first and exit with code `3` when a gate fails. `--dry-run` is the default safe posture: the triage tool never modifies GitHub data. Full flag reference and exit codes: [docs/OPERATIONS.md](docs/OPERATIONS.md).

## Omega orchestration wrapper

The optional Node.js wrapper in [`integrations/omega/`](integrations/omega/) runs the Rust CLI as Omega tools under the official Future AGI SDK (`@future-agi/omega-core`, `omega-sdk`, `omega-memory` `1.9.0`) and supervises a read-only Codex morning-report subagent through Omega's `CommandSubagentRunner`. Omega saves checkpoints and timestamped logs under `runs/omega*`, and resumes from `checkpoint.json` after a hard kill.

```sh
cargo build --locked
cd integrations/omega
npm ci
npm run triage
npm run crash-demo
npm run crash-demo -- --codex  # use an authenticated Codex CLI for the handover
```

The default produces an offline handover. `--codex` sends the verified report
excerpt to the configured Codex model. Resume an interrupted run with
`npm run triage -- --run-dir <existing-directory> --resume`.

Verified on 2026-12-23: the worker was killed with `SIGKILL` after `triage`, `verify`, and `stats` were checkpointed; resume finished `morning_brief` and `final`, started only **2** steps after resume, and left exactly **6** Rust `issue_processed` events (not 12). Raw logs: [`runs/omega-demo/`](runs/omega-demo/). Full design and honest Tirion status: [docs/OMEGA_INTEGRATION.md](docs/OMEGA_INTEGRATION.md).

## Verification

Local checks on Windows with `rustc 1.100.1` / `cargo 1.100.1`:

| Check | Result |
| --- | --- |
| `cargo fmt --check` | pass |
| `cargo clippy --all-targets --locked -- -D warnings` | pass |
| `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` | pass |
| `cargo test --locked` | **233 passed, 0 failed, 0 ignored** (88 unit + 145 integration) |
| `scripts/check.ps1` | pass (`all verification checks passed`) |
| Fixture triage | exit `0`; 4 suggested, 1 needs review, 1 skipped, 1 duplicate suggestion |
| `--fail-after 2` demo | exit `75`; resume processes remaining 4; replay processes 0; reports byte-identical |
| Omega crash/resume demo (`node demo-crash.mjs`) | pass — `SIGKILL`, resumed `status=succeeded`, 2 steps after resume, 6 `issue_processed` events |

**CI status:** GitHub Actions jobs cover formatting/clippy/docs/tests, Ubuntu/Windows/macOS tests, Rust `1.88.0` MSRV, `cargo-llvm-cov` coverage, and `cargo-deny`. The last verified green `main` run was [`51345918805`](https://github.com/Ramya16-20/night-shift/actions/runs/51345918805) on commit `3c02b27` (230-test tree). The latest run for current `main` (`48f3a67`, run [`51356914563`](https://github.com/Ramya16-20/night-shift/actions/runs/51356914563)) reported `failure` **only** because GitHub could not acquire a macOS arm64 hosted runner; all other jobs passed. The 233-test tree is verified locally and awaits a green remote re-run. Release `v0.2.0` was published successfully with Linux, Windows, and macOS archives plus SHA-256 checksums. Details: [docs/EVIDENCE.md](docs/EVIDENCE.md) and [docs/CI_CD.md](docs/CI_CD.md).

## Hackathon readiness

Night Shift was developed for the [WeMakeDevs Night Shift hackathon](https://www.wemakedevs.org/hackathons/nightshift). The application itself is complete and tested as a read-only Rust triage CLI. The event's platform-specific submission requirements are tracked honestly below:

| Submission requirement | Status |
| --- | --- |
| Public GitHub repository with README and run instructions | **Yes** — this repository |
| Working overnight-agent chore with morning report and honest limitations | **Yes** — fixture demo, watch harness, deterministic reports |
| Pull-the-plug restart/resume demonstration | **Yes** — native Rust checkpoints (`--fail-after 2` → resume → replay) **and** real Omega `SIGKILL` resume ([`runs/omega-demo/`](runs/omega-demo/)) |
| Built with **Tirion** (Sonar coding agent) | **Pending** — Tirion `0.6.0.998` CLI is installed, but no provider account is authenticated there and no Tirion build session has been recorded |
| Agents running on **Omega** (Future AGI framework) | **Yes for short runs** — official Omega SDK workflow + supervised Codex subagent verified; see [docs/OMEGA_INTEGRATION.md](docs/OMEGA_INTEGRATION.md) |
| Real unattended run of **at least 6 hours** with timestamped logs | **Pending** — requires real wall-clock time; short Omega run verified, no ≥6-hour run claimed |
| **SonarQube Cloud** project connected with quality gate passing on `main` | **Pending** — no SonarQube account, token, or project link is available here |
| Demo video (≤ 3 minutes) | [Watch the 2:12 YouTube demo](https://youtu.be/j79R86X0wMg) of the fixture and Omega restart. Tirion build footage is pending. |
| Feedback form on Tirion and Omega | **Pending** — user-side submission step |

No 6-hour run log, SonarQube, or Tirion build evidence is fabricated. Pending items require external accounts, tools, and wall-clock time. See [docs/EVIDENCE.md](docs/EVIDENCE.md) for the complete, timestamped evidence index.

## Limitations

- **Read-only triage.** No labels, comments, closes, or PRs are ever written by the tool. Suggestions require human approval.
- **No Tirion build yet.** Tirion CLI is installed, but provider authentication was not completed and the repository has no verified Tirion edit/build transcript.
- **Omega wrapper verified for short fixture runs.** The real crash/resume test covers the six-issue fixture; no genuine ≥6-hour Omega watch run exists yet.
- **No real 6-hour overnight run yet.** Short fixture watch cycles and fake-clock unit tests pass; an overnight capture remains pending.
- **No live LLM call tested.** The optional LLM classifier is verified offline with a scripted fake transport only; default `rules` mode is fully offline.
- **No SonarQube scan run.** Scanner/server access and Rust analyzer support remain unverified.
- **MSRV.** `Cargo.toml` declares Rust `1.88`; local verification used `1.100.1` and the remote CI `MSRV (1.88.0)` job passes.

## Project layout

```text
src/                 Rust library, CLI, pipeline, intake, classifiers, state, reports
tests/               Integration and property/snapshot tests (145 tests across 14 suites)
fixtures/issues.json Canonical six-issue offline fixture
docs/                Architecture, configuration, operations, quality, evidence, CI/CD, ADRs
integrations/omega/  Omega SDK workflow, checkpoint saver, and real crash/resume demo
runs/omega-demo/     Timestamped evidence from the Omega SIGKILL/resume test
scripts/             Cross-platform local verification (check.sh, check.ps1)
examples/benchmark.rs Synthetic DuplicateIndex benchmark
.github/workflows/   CI and tag-triggered release workflows
```

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — modules, invariants, state schemas
- [docs/CONFIGURATION.md](docs/CONFIGURATION.md) — TOML configuration and precedence
- [docs/OPERATIONS.md](docs/OPERATIONS.md) — operator runbook and command reference
- [docs/DEMOS.md](docs/DEMOS.md) — captured clean, interrupted, resume, replay, and watch demos
- [docs/EVIDENCE.md](docs/EVIDENCE.md) — local checks, smoke runs, historical captures, CI/release evidence
- [docs/QUALITY.md](docs/QUALITY.md) — hardening, CI gates, and pending checks
- [docs/CI_CD.md](docs/CI_CD.md) — workflows, release process, maintenance
- [docs/OMEGA_INTEGRATION.md](docs/OMEGA_INTEGRATION.md) — native durable checkpointing, Omega wrapper design/evidence, Tirion status
- [CHANGELOG.md](CHANGELOG.md) — release history and unreleased changes
- [PLAN.md](PLAN.md) — ordered project plan and progress

## Contributing & security

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). Please do not open public issues for security reports; follow [SECURITY.md](SECURITY.md). Never commit tokens or place secrets in `night-shift.toml`.

## AI tools used

OpenCode assisted with implementation, verification, and documentation. OpenAI
Codex CLI generated the optional Omega-supervised handover, and Microsoft Edge
neural text-to-speech narrated the demo.

## License

This project is licensed under the **MIT License**. See [LICENSE](LICENSE) for the full text.

Copyright (c) 2026 Ramya16-20.
