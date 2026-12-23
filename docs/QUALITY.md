# Quality Checks and Limitations

This document records the quality checks actually executed locally for
`night-shift` on `main` after the post-`0.2.0` operator additions (as of
**2026-12-23**), the checks that are **not** available or executed in this
environment, and known project limitations. The `v0.2.0` release itself was
validated with `168` tests; the current tree adds the `init`, `report`, `list`,
`stats`, `diff`, `config`, `verify-state`, and `history` commands plus
integration and unit tests for **233** tests total. See [`EVIDENCE.md`](EVIDENCE.md) for captured outputs
and per-target test counts, and [`CI_CD.md`](CI_CD.md) for the GitHub Actions
workflows and dependency policy.

## Toolchain used locally

Verified on Windows (PowerShell 5.1) with the toolchain at
`%USERPROFILE%\.cargo\bin`:

- `rustc 1.100.1 (20ddd0171 2026-11-25)`
- `cargo 1.100.1 (3acc79c0c 2026-11-05)`
- `rustfmt 1.11.0-stable (20ddd01716 2026-11-25)`
- `clippy 0.1.100 (20ddd01716 2026-11-25)`

`Cargo.toml` declares `rust-version = "1.88"`, aligned with all runtime
dependencies and test-only dev-dependency `proptest 1.12.0` (which declares
`rust-version = "1.88"`). The Rust `1.88.0` toolchain is **not** installed
locally, but the GitHub Actions `msrv` job passed on `1.88.0` on 2026-12-23
(see below).

## Checks executed locally (unreleased `main`, 2026-12-23)

All commands below were run with `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"`
and exited with code `0` (see [`EVIDENCE.md`](EVIDENCE.md) for full captured
outputs). The same gates also pass via `scripts/check.ps1` (Windows) and
`scripts/check.sh` (Linux/macOS/Git Bash):

| Check | Exact command | Result |
| --- | --- | --- |
| Metadata check | `cargo metadata --no-deps --format-version 1` | Pass (`night-shift` `0.2.0`, `rust_version = "1.88"`) |
| Type check | `cargo check` | Pass (exit `0`; updated `Cargo.lock`) |
| Formatting | `cargo fmt --check` | Pass (exit `0`) |
| Lints | `cargo clippy --all-targets -- -D warnings` | Pass (exit `0`) |
| Documentation | `$env:RUSTDOCFLAGS = "-D warnings"; cargo doc --no-deps` | Pass (exit `0`) |
| Tests | `cargo test` | Pass (exit `0`; **233 passed, 0 failed, 0 ignored**) |
| Version CLI | `cargo run --quiet -- --version` | Pass (`night-shift 0.2.0`) |
| Local gate script (Windows) | `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check.ps1` | Pass (exit `0`; all four gates) |
| Local gate script (Git Bash) | `bash scripts/check.sh` / `bash -n scripts/check.sh` | Pass (exit `0`; syntax check and full gates) |

### Post-`0.2.0` operator additions (unreleased)

- `night-shift init` (starter config template from `night-shift.example.toml`,
  parent-directory creation, overwrite protection via `--force`).
- `night-shift report` (offline deterministic report regeneration from saved
  `state.json`, `[report].formats`/`--format` precedence, schema and stored
  issue-payload validation, canonical source-label reconstruction, plus
  `--check` drift/missing-file detection with exit code `3`).
- `night-shift list` (stored decisions sorted by issue number, optional
  `--decision suggested|needs_review|skipped`, `--category`, `--limit`,
  `--min-confidence`, `--with-duplicates`, `--json`, and `--csv` export;
  full-snapshot decision counts, control-character-safe inline titles,
  formula-injection CSV neutralization, legacy-payload fallback).
- `night-shift stats` (offline stored-state aggregates with fixed category
  order, evidence/duplicate/review counts, schema/pipeline versions, `--json`,
  and `--fail-if-needs-review` gate exit code `3`).
- `night-shift diff --from <DIR> --to <DIR>` (offline snapshot comparison with
  added/removed/changed issue details, `--change` filtering, `--json`, and
  `--fail-on-change` gate exit code `3`).
- `night-shift config` (validated effective config as TOML or `--json` without
  touching state/logs or exposing secret values).
- `night-shift verify-state` (offline `state.json` integrity check covering
  record/issue numbers, recomputed content hashes from stored payloads, and
  the ordered basis-hash chain, exiting `1` on errors).
- `night-shift history` (offline `log.jsonl` summary with event counts by type,
  newest-first recent events, sanitized summaries, and line-specific parse
  errors).
- Integration tests in `tests/ops.rs` grew from 8 to 59; lib unit tests grew
  from 74 to 88; `docs/OPERATIONS.md` and `scripts/check.{sh,ps1}` were added.

### Test suite hardening (`0.2.0`)

Test-only dev-dependencies added under `[dev-dependencies]` in `Cargo.toml`
(no extra runtime dependencies for property/snapshot testing):

- `proptest = "1"` (resolved to `1.12.0` in `Cargo.lock`) — property-based tests
  in `tests/properties.rs` (11 tests, 64 cases each) covering normalization
  invariants, duplicate similarity bounds/symmetry/index equivalence, content
  and basis hashing, `StateSnapshot` JSON round-trips, CSV quoting/formula
  neutralization, and HTML escaping/URL filtering.
- `insta = "1"` (resolved to `1.49.0` in `Cargo.lock`) — deterministic snapshot
  tests in `tests/snapshots.rs` (5 tests) with snapshots committed under
  `tests/snapshots/` covering fixture Markdown, JSON, CSV, and HTML reports plus
  classifications/duplicates summaries.
- Targeted edge-case tests in `tests/edge_cases.rs` (8 tests) covering
  Unicode/emoji/CJK pipeline and report rendering, CSV injection variants,
  100k+ char multibyte issues and LLM prompt truncation boundaries, empty config
  and unknown nested keys, `--jobs` CLI override, state mode mismatch, corrupt
  `state.json`, unwritable state directory, single-issue resume invalidation,
  and `--watch --cycles 0`.

## Crate hardening

- `#![forbid(unsafe_code)]` is set in both crate roots (`src/lib.rs` and
  `src/main.rs`) and enforced via `[lints.rust] unsafe_code = "forbid"` in
  `Cargo.toml`.
- Production code paths avoid panicking on user input: I/O, JSON, HTTP, CLI
  parsing, config, LLM, and state errors propagate via typed `Result` values.
- CSV output neutralizes formula injection (`'` prefix for cells beginning with
  `=`, `+`, `-`, or `@` after optional leading whitespace), and HTML output
  escapes all dynamic text while restricting links to `http://`/`https://`.
- Auth headers and API keys are read strictly from environment variables,
  restricted to validated HTTPS origins with `RedirectAuthHeaders::Never`, never
  logged, and redacted from error excerpts.

## CI/CD workflows

[`.github/workflows/ci.yml`](../.github/workflows/ci.yml) defines least-privilege
(`permissions: contents: read`) jobs:

1. `check` (`ubuntu-latest`): `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked`, and `cargo test --locked`.
2. `test-matrix` (`ubuntu-latest`, `windows-latest`, `macos-latest`): `cargo test --locked`.
3. `msrv` (`ubuntu-latest`, Rust `1.88.0`): `cargo check --all-targets --locked` and `cargo test --locked`.
4. `coverage` (`ubuntu-latest`): `cargo-llvm-cov` LCOV report uploaded as artifact `coverage-lcov`.
5. `deny` (`ubuntu-latest`): `EmbarkStudios/cargo-deny-action@v2` reading [`deny.toml`](../deny.toml).

Tag-triggered release archives and SHA-256 checksums are configured in
[`.github/workflows/release.yml`](../.github/workflows/release.yml). See
[`CI_CD.md`](CI_CD.md) for full details.

## Verified on GitHub Actions (`0.2.0`, 2026-12-23)

- **CI on `main`** (run [`51258410971`](https://github.com/Ramya16-20/night-shift/actions/runs/51258410971), `success`): all five jobs passed — `check` (fmt, clippy, rustdoc with warnings denied, tests), `test-matrix` on `ubuntu-latest`, `windows-latest`, and `macos-latest`, `msrv` on Rust `1.88.0`, `coverage` (`cargo-llvm-cov` LCOV artifact), and `deny` (`cargo-deny` reading `deny.toml`).
- **Post-release CI on `main`** (run [`51270735517`](https://github.com/Ramya16-20/night-shift/actions/runs/51270735517), commit `1e8d1fc`, `success`): all five jobs passed for the 176-test post-`0.2.0` tree (including `test-matrix` on Linux, Windows, and macOS, `msrv` `1.88.0`, coverage, and `cargo-deny`).
- **Operator expansion CI on `main`** (run [`51345918805`](https://github.com/Ramya16-20/night-shift/actions/runs/51345918805), commit `3c02b27`, `success`): all jobs passed for the 230-test tree (`fmt, clippy, doc, test`, `test-matrix` on Linux/Windows/macOS, `MSRV (1.88.0)`, `Coverage (llvm-cov)`, and `cargo-deny`); earlier runs [`51343540528`](https://github.com/Ramya16-20/night-shift/actions/runs/51343540528), commit `949a92d` (228 tests), [`51341815661`](https://github.com/Ramya16-20/night-shift/actions/runs/51341815661), commit `63e15ec` (227 tests), [`51340024397`](https://github.com/Ramya16-20/night-shift/actions/runs/51340024397), commit `d2f63af` (226 tests), [`51336472390`](https://github.com/Ramya16-20/night-shift/actions/runs/51336472390), commit `0d9a0ed` (225 tests), [`51330145370`](https://github.com/Ramya16-20/night-shift/actions/runs/51330145370), commit `8cad644` (222 tests), [`51328496274`](https://github.com/Ramya16-20/night-shift/actions/runs/51328496274), commit `ee925aa` (221 tests), [`51327116160`](https://github.com/Ramya16-20/night-shift/actions/runs/51327116160), commit `fef60d4` (220 tests), [`51324992677`](https://github.com/Ramya16-20/night-shift/actions/runs/51324992677), commit `e936352` (219 tests), [`51322773465`](https://github.com/Ramya16-20/night-shift/actions/runs/51322773465), commit `3030f32` (216 tests), [`51319153760`](https://github.com/Ramya16-20/night-shift/actions/runs/51319153760), commit `2373dea` (214 tests), [`51314263744`](https://github.com/Ramya16-20/night-shift/actions/runs/51314263744), commit `6659e40` (212 tests), [`51311837792`](https://github.com/Ramya16-20/night-shift/actions/runs/51311837792), commit `f3a31e4` (211 tests), [`51299979784`](https://github.com/Ramya16-20/night-shift/actions/runs/51299979784), commit `bda0f3f` (203 tests), and [`51286604885`](https://github.com/Ramya16-20/night-shift/actions/runs/51286604885), commit `59ebacd` (197 tests), also passed all jobs.
- **Release `v0.2.0`** (run [`51257709373`](https://github.com/Ramya16-20/night-shift/actions/runs/51257709373), `success`): all four target builds and `Publish GitHub Release` succeeded. The [v0.2.0 release](https://github.com/Ramya16-20/night-shift/releases/tag/v0.2.0) contains archives for Linux `x86_64`, Windows `x86_64`, macOS `aarch64`, and macOS `x86_64`, each with a matching `SHA256SUMS-*.txt` file.

**Latest CI status (2026-12-23 audit):** the latest `main` run for `48f3a67` ([`51356914563`](https://github.com/Ramya16-20/night-shift/actions/runs/51356914563)) and the prior `main` run for `a836f37` (`51350858652`) concluded `failure` **only** because GitHub could not acquire a macOS arm64 hosted runner. The other six jobs on each run succeeded. PR #77 run `51356859003` had the same macOS cancellation, and runs `51347911163`, `51344826647`, and `51333645759` were cancelled by `cancel-in-progress` concurrency. The last verified green `main` run remains `51345918805` on `3c02b27` for the 230-test tree; the current 233-test tree is locally verified and awaits a green remote re-run.

## Not run locally / pending external checks

The following checks were **not** executed on the local Windows development
machine and no local results are claimed (some are covered by the GitHub
Actions runs above):

- **SonarQube scan**: neither a SonarQube server nor `sonar-scanner` is
  available here, and Rust language analyzer support in the target instance is
  unverified.
- **Local MSRV `1.88.0` toolchain**: only `rustc 1.100.1` is installed
  locally; the `msrv` job passed remotely on `1.88.0`.
- **Local `cargo-deny`**: not installed locally; the `deny` job passed remotely.
- **Local `cargo-llvm-cov` / `cargo-audit`**: not installed locally (coverage is
  produced remotely by the `coverage` job; `[advisories]` in `deny.toml`
  provides RustSec advisory checks in CI).
- **Live LLM API call**: optional LLM classifier (`hybrid` / `llm` modes) is
  verified offline via a scripted fake transport (`tests/llm.rs`) only.
- **Real six-hour wall-clock watch run**: watch mode is verified via short
  fixture runs and fake-clock unit tests only.
- **Tirion build**: the CLI is installed; a build session is still pending.
  The separate Omega fixture and restart test passed; see
  [`OMEGA_INTEGRATION.md`](OMEGA_INTEGRATION.md).

## Known limitations

- **Read-only by design**: Night Shift contains **no GitHub write code**
  (no comments, labels, closing, or PR actions). All suggestions require human
  approval.
- **Default classifier is deterministic rule-based**: `classifier.mode = "rules"`
  runs completely offline without an LLM, embeddings, or ML model. Optional
  `hybrid`/`llm` modes are opt-in and always pass through `src/verify.rs`.
- **Historical live GitHub intake smoke (2026-12-22)**: smoke-tested once
  against the public `octocat/Hello-World` repository without a token (3 closed
  issues fetched, exit `0`, all 3 skipped). Live pagination, conditional `304`,
  and rate-limit retry paths are exercised only by offline scripted transport
  tests (`tests/intake.rs`).

## Historical baseline note

The original Issue 07 baseline (2026-12-22, `night-shift 0.1.0`) passed `82`
tests on `rustc 1.100.1`; that full capture is preserved in the historical
section of [`EVIDENCE.md`](EVIDENCE.md).
