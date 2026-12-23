# Contributing to Night Shift

Thank you for your interest in contributing to Night Shift (`night-shift`).

## Prerequisites

- **Rust toolchain** with `rustfmt` and `clippy`:
  - **Tested locally with:** Rust `1.100.1` (`rustc`, `cargo`, `clippy`, `rustfmt`)
  - **Declared MSRV:** `1.88` (in `Cargo.toml`, matching dependency requirements; verified in GitHub Actions on `1.88.0`, not installed locally)
- On Windows (PowerShell), if Cargo is not on `PATH`:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
```

## Local checks

Run these before opening a pull request. All commands must exit with code `0`:

```sh
# One-command equivalent of the CI `check` job (fmt, clippy, doc, test)
bash scripts/check.sh

# Build
cargo build --locked

# Offline test suite (never hits the network)
cargo test --locked

# Formatting
cargo fmt --check

# Lints (warnings are errors)
cargo clippy --all-targets --locked -- -D warnings

# Documentation (warnings are errors)
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked
```

In Windows PowerShell, set `RUSTDOCFLAGS` before running `cargo doc`:

```powershell
$env:RUSTDOCFLAGS = "-D warnings"
cargo doc --no-deps --locked
```

Or run the equivalent convenience script (passes `-D warnings` to clippy and rustdoc and
fails on the first non-zero exit code; use `-SkipDoc` / `-SkipTests` to skip steps):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check.ps1
```

Optional CI equivalents (if the corresponding tools are installed locally):

```sh
cargo deny check
cargo llvm-cov --workspace --all-targets --locked --lcov --output-path lcov.info
```

See [`docs/CI_CD.md`](docs/CI_CD.md) for the full CI job matrix, `deny.toml` policy, and release tagging procedure, and [`docs/OPERATIONS.md`](docs/OPERATIONS.md) for the operator runbook (bootstrap, triage, offline report/list, watch mode, recovery, and troubleshooting).

Run `cargo fmt` to apply formatting rules defined in `rustfmt.toml`.

## Branches and commits

- Create a focused branch off `main` (e.g., `feat/watch-summary`, `fix/cursor-reset`, `docs/contributing`).
- Use [Conventional Commits](https://www.conventionalcommits.org/) prefixes:
  - `feat:` new user-facing capability
  - `fix:` bug fix
  - `docs:` documentation only
  - `test:` adding or updating tests
  - `refactor:` internal code change with no behavior change
  - `ci:` workflow or automation updates
  - `chore:` maintenance, metadata, or config updates
- Keep pull requests focused and include a short summary of what changed and which checks were run.

## Design rules

- **Dry-run / read-only safety:** Night Shift must **not** include GitHub write operations (no commenting, labeling, closing issues, or modifying pull requests). All suggestions require human review.
- **No `unsafe`:** `#![forbid(unsafe_code)]` is enforced in `Cargo.toml` and both crate roots (`src/lib.rs`, `src/main.rs`).
- **Typed errors:** Propagate errors using `Result` and the crate's error types (`src/error.rs`). Avoid `unwrap()`, `expect()`, and `panic!()` in production code outside `#[cfg(test)]`.
- **No secrets:** Never commit tokens, credentials, or generated runtime directories (`.night-shift/`, `.night-shift-demo/`).

## Adding tests

- **Offline fixture requirement:** Automated tests must **never** make live network requests or depend on wall-clock sleeps.
  - Use the bundled fixture (`fixtures/issues.json`) or temporary files for intake and CLI tests.
  - Use the scripted `HttpTransport` test double for GitHub API behavior (see `tests/intake.rs`).
  - Use the fake clock/sleeper for watch-mode timing and retry tests (see unit tests in `src/lib.rs`).
- Add unit tests alongside the module you touch or integration tests under `tests/`.
- Keep report output deterministic (no timestamps, random IDs, or non-deterministic map iteration in `report.md` or `report.json`).

## Refreshing `docs/EVIDENCE.md`

When behavior, CLI output, or test counts change meaningfully:

1. Run the local checks (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo doc --no-deps` with `-D warnings`, `cargo test`, `cargo build`) and record exact exit codes and test totals.
2. Run the fixture clean, `--fail-after 2`, resume, replay, and 2-cycle watch smoke demos writing into `.night-shift-demo/` (which is listed in `.gitignore`).
3. Verify byte-for-byte determinism between the clean run and the interrupted + resumed + replayed run (`report.md` and `report.json` SHA-256 hashes).
4. Delete `.night-shift-demo/` after capturing output and confirm cleanup in `docs/EVIDENCE.md`.
5. Never fabricate unexecuted results (such as SonarQube scans, live multi-page runs, or six-hour wall-clock runs).
