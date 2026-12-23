# Quality Checks and Limitations

> **Historical snapshot (2026-12-22):** This document records the Issue 07
> baseline (`82` tests, pre-PRs #11-#15). Since then, `Cargo.toml` declares
> `rust-version = "1.85"` (MSRV toolchain not yet verified locally), optional
> LLM classification (`classifier.mode = "hybrid" | "llm"`) was added off by
> default, test-only dev-dependencies (`proptest = "1"`, `insta = "1"`) were
> added for property/snapshot hardening, and the local suite grew to `168`
> tests. See [`../README.md`](../README.md) and
> [`ARCHITECTURE.md`](ARCHITECTURE.md) for current status.

This document records the quality checks actually executed locally for
`night-shift` `0.1.0`, the checks that are **not** available in this
environment, and known project limitations.

## Toolchain used locally

Verified on Windows (PowerShell 5.1) with the toolchain at
`%USERPROFILE%\.cargo\bin`:

- `rustc 1.100.1 (20ddd0171 2026-11-25)`
- `cargo 1.100.1 (3acc79c0c 2026-11-05)`
- `rustfmt 1.11.0-stable (20ddd01716 2026-11-25)`
- `clippy 0.1.100 (20ddd01716 2026-11-25)`

`rust-version` is intentionally omitted from `Cargo.toml` because only
`rustc 1.100.1` was tested here, while dependency manifests (`clap 4.6.10`,
`ureq 3.6.0`) declare `rust-version = "1.85"`.

## Checks executed locally

All commands below were run with `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"`
and exited with code `0` (see [`docs/EVIDENCE.md`](EVIDENCE.md) for captured output
and test counts):

| Check | Exact command | Result |
| --- | --- | --- |
| Formatting | `cargo fmt --check` | Pass (exit `0`) |
| Lints | `cargo clippy --all-targets -- -D warnings` | Pass (exit `0`) |
| Documentation | `$env:RUSTDOCFLAGS = "-D warnings"; cargo doc --no-deps` | Pass (exit `0`) |
| Tests | `cargo test` | Pass (exit `0`; 82 passed, 0 failed, 0 ignored) |
| Debug build | `cargo build` | Pass (exit `0`) |

## Crate hardening

- `#![forbid(unsafe_code)]` is set in both crate roots (`src/lib.rs` and
  `src/main.rs`) and enforced via `[lints.rust] unsafe_code = "forbid"` in
  `Cargo.toml`.
- Production code paths avoid panicking on user input: I/O, JSON, HTTP, CLI
  parsing, and state errors propagate via typed `Result` values (`IntakeError`,
  `ReportError`, `StateError`, `TriageError`, `ValidationError`). A scan of
  `src/` confirms zero `unwrap()`, `expect()`, or `panic!()` calls outside
  `#[cfg(test)]` modules (only `cli.rs` retains an internal `unreachable!` on a
  locally matched unit string).
- No runtime dependencies were added for issue 07.
- An intra-doc link warning in `src/lib.rs` (`argv[0]`) was fixed by formatting
  it as inline code (`` `argv[0]` ``) so `cargo doc --no-deps` passes under
  `-D warnings`.

## CI workflow

[`.github/workflows/ci.yml`](../.github/workflows/ci.yml) defines a GitHub
Actions workflow triggered on `push` and `pull_request` using stable Rust on
`ubuntu-latest`. It runs:

1. `cargo fmt --check`
2. `cargo clippy --all-targets -- -D warnings`
3. `cargo test`

> **Not executed on GitHub:** No remote repository is configured in this
> environment, so the workflow has not yet been triggered or verified on GitHub
> Actions.

## SonarQube status

**Not run.** Neither a SonarQube server nor `sonar-scanner` is available in this
environment, and Rust language analyzer support in the target SonarQube instance
is unverified. No SonarQube results are claimed or fabricated.

### What remains for the user

- If SonarQube is required, provision a SonarQube server and scanner with a
  verified Rust-capable analyzer, configure a `sonar-project.properties` file,
  and run the scan against this repository.
- Otherwise, accept the local `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo doc --no-deps`, and `cargo test` baseline (and confirm CI passes once a
  remote is configured).

### Test hardening (post-baseline, 2026-12-23)

Test-only dev-dependencies were added under `[dev-dependencies]` in `Cargo.toml`
(no runtime dependencies added):

- `proptest = "1"` (resolved to `1.12.0` in `Cargo.lock`) — property-based tests
  in `tests/properties.rs` (11 tests, 64 cases each) covering normalization
  invariants, duplicate similarity bounds/symmetry/index equivalence, content
  and basis hashing, `StateSnapshot` JSON round-trips, CSV quoting/formula
  neutralization, and HTML escaping/URL filtering.
- `insta = "1"` (resolved to `1.49.0` in `Cargo.lock`) — deterministic snapshot
  tests in `tests/snapshots.rs` (5 tests) with snapshots committed under
  `tests/snapshots/` covering fixture Markdown, JSON, CSV, and HTML reports plus
  classifications/duplicates summaries (verified with `INSTA_UPDATE=no` across
  two consecutive runs).
- Targeted edge-case tests in `tests/edge_cases.rs` (8 tests) covering
  Unicode/emoji/CJK pipeline and report rendering, CSV injection variants,
  100k+ char multibyte issues and LLM prompt truncation boundaries, empty config
  and unknown nested keys, `--jobs` CLI override, state mode mismatch, corrupt
  `state.json`, unwritable state directory, single-issue resume invalidation,
  and `--watch --cycles 0`.

Current local verification (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo doc --no-deps` with `RUSTDOCFLAGS=-D warnings`, and `cargo test` with
`INSTA_UPDATE=no`) exits `0` with **168 passed; 0 failed; 0 ignored**.

### Optional future checks (not run here)

The following tools were **not** installed or run in this environment and are
listed only as optional follow-ups:

- `cargo audit` (RustSec advisory check on `Cargo.lock`)
- `cargo deny` (license, ban, and advisory policy checks)
- Code coverage (e.g., `cargo llvm-cov` or `cargo tarpaulin`)

## Known limitations

- **Dry-run is the only mode**: Night Shift contains **no GitHub write code**
  (no comments, labels, closing, or PR actions). It performs only read-only
  `GET` intake and local file generation (`state.json`, `log.jsonl`, `report.md`,
  `report.json`), even if `--dry-run` is omitted.
- **Deterministic rule-based classification**: Classification and duplicate
  detection use transparent offline rules and weighted Jaccard similarity — not
  an LLM, embeddings, or ML model. Ambiguous or low-signal issues are routed to
  human review.
- **Omega SDK / Tirion build pending**: No verified Omega Rust SDK or Tirion
  build specification is available in this environment. Checkpointing, logging,
  resume, and idempotent replay are implemented natively in pure Rust (see
  [`docs/OMEGA_INTEGRATION.md`](OMEGA_INTEGRATION.md)).
- **Six-hour real wall-clock run pending**: The watch loop harness is verified
  via unit tests (fake clock/sleeper) and short fixture runs, but an actual
  six-hour wall-clock run has not been executed here.
- **Live GitHub intake**: smoke-tested on 2026-12-22 against the public
  `octocat/Hello-World` repository without a token (3 issues fetched, exit `0`;
  all 3 were closed and therefore skipped). Live pagination, conditional `304`,
  and rate-limit retry paths are exercised only by the offline scripted
  transport tests, so run `--repo owner/name` with your own repository (and
  optional `GITHUB_TOKEN`) before relying on it overnight.
