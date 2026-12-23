# CI/CD and Release Automation

This document describes the GitHub Actions workflows, dependency policy, release procedure, and local verification equivalents for `night-shift`.

> **Execution status (2026-12-23):** Both workflows have now been executed on GitHub Actions for `Ramya16-20/night-shift`:
>
> - **CI** passed on `main` (run [`51258410971`](https://github.com/Ramya16-20/night-shift/actions/runs/51258410971)): `check`, `test-matrix` (`ubuntu-latest`, `windows-latest`, `macos-latest`), `msrv` (`1.88.0`), `coverage` (`cargo-llvm-cov`), and `deny` (`cargo-deny`) all completed successfully.
> - **Post-release CI** passed on `main` (run [`51270735517`](https://github.com/Ramya16-20/night-shift/actions/runs/51270735517), commit `1e8d1fc`): the same five jobs all completed successfully for the post-`0.2.0` tree (`init`, `report`, `list`, runbook, verification scripts; 176 tests).
> - **Operator-expansion CI** passed on `main` (run [`51345918805`](https://github.com/Ramya16-20/night-shift/actions/runs/51345918805), commit `3c02b27`): all jobs completed successfully for the unreleased operator tree (`stats`, `diff`, `config`, `verify-state`, `history`, filters/CSV/search/label/evidence/reasons, `stats --fail-if-missing-evidence`, sorting, policy gates, `doctor --fail-on-warn`, `explain` sanitization; 230 tests; local unreleased tree adds `stats --fail-if-skipped`); earlier runs [`51343540528`](https://github.com/Ramya16-20/night-shift/actions/runs/51343540528) (228 tests), [`51341815661`](https://github.com/Ramya16-20/night-shift/actions/runs/51341815661) (227 tests), [`51340024397`](https://github.com/Ramya16-20/night-shift/actions/runs/51340024397) (226 tests), [`51336472390`](https://github.com/Ramya16-20/night-shift/actions/runs/51336472390) (225 tests), [`51330145370`](https://github.com/Ramya16-20/night-shift/actions/runs/51330145370) (222 tests), [`51328496274`](https://github.com/Ramya16-20/night-shift/actions/runs/51328496274) (221 tests), [`51327116160`](https://github.com/Ramya16-20/night-shift/actions/runs/51327116160) (220 tests), [`51324992677`](https://github.com/Ramya16-20/night-shift/actions/runs/51324992677) (219 tests), [`51322773465`](https://github.com/Ramya16-20/night-shift/actions/runs/51322773465) (216 tests), [`51319153760`](https://github.com/Ramya16-20/night-shift/actions/runs/51319153760) (214 tests), [`51314263744`](https://github.com/Ramya16-20/night-shift/actions/runs/51314263744) (212 tests), [`51311837792`](https://github.com/Ramya16-20/night-shift/actions/runs/51311837792) (211 tests), [`51299979784`](https://github.com/Ramya16-20/night-shift/actions/runs/51299979784) (203 tests), and [`51286604885`](https://github.com/Ramya16-20/night-shift/actions/runs/51286604885) (197 tests) also passed all jobs.
> - **Release** passed for tag `v0.2.0` (run [`51257709373`](https://github.com/Ramya16-20/night-shift/actions/runs/51257709373)): all four cross-platform builds and the `Publish GitHub Release` job succeeded, publishing [v0.2.0](https://github.com/Ramya16-20/night-shift/releases/tag/v0.2.0) with archives and `SHA256SUMS-*.txt` files.
>
> Locally on Windows (`rustc 1.100.1`), `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo doc --no-deps` with `-D warnings`, and `cargo test` (`168` passed at the `0.2.0` release; `176` at CI run `51270735517`; `233` passed on the current unreleased `main`) have been run, including via `scripts/check.ps1` (and `scripts/check.sh` under Git Bash). The local machine does not have `cargo-deny`, `cargo-llvm-cov`, or the Rust `1.88.0` toolchain installed; those checks are verified by the GitHub Actions runs above and remain unexecuted locally.
>
> **Latest CI status (2026-12-23 audit):** the latest `main` run for `48f3a67` ([`51356914563`](https://github.com/Ramya16-20/night-shift/actions/runs/51356914563)) and the prior `main` run for `a836f37` (`51350858652`) concluded `failure` **only** because GitHub could not acquire a macOS arm64 hosted runner (`test (macos-latest)` cancelled after queueing; annotation: *"The job was not acquired by Runner of type hosted even after multiple attempts"*). All other jobs on both runs succeeded. PR #77 run `51356859003` had the same macOS cancellation, and runs `51347911163`, `51344826647`, and `51333645759` were cancelled by `cancel-in-progress` concurrency. The last verified green `main` run remains `51345918805` on `3c02b27` (230-test tree); the current 233-test tree is locally verified and awaits a green remote re-run.

## Workflows overview

| Workflow | File | Triggers | Permissions | Concurrency |
| --- | --- | --- | --- | --- |
| CI | [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) | `push` (`main`), `pull_request`, `workflow_dispatch` | `contents: read` | Cancel in-progress per workflow + ref |
| Release | [`.github/workflows/release.yml`](../.github/workflows/release.yml) | `push` tags `v*`, `workflow_dispatch` | Workflow `contents: read`; `publish` job `contents: write` | Never cancel in-progress per workflow + ref |

Neither workflow uses `pull_request_target`. All third-party actions are pinned at maintained major versions (`actions/checkout@v7`, `actions/upload-artifact@v4`, `actions/download-artifact@v4`, `Swatinem/rust-cache@v2`, `EmbarkStudios/cargo-deny-action@v2`, `softprops/action-gh-release@v2`), with `dtolnay/rust-toolchain@stable` (`@master` with `toolchain: "1.88.0"` for MSRV) and `taiki-e/install-action@cargo-llvm-cov`.

## CI jobs (`.github/workflows/ci.yml`)

| Job | Runner | Purpose / Commands |
| --- | --- | --- |
| `check` | `ubuntu-latest` | Installs `stable` (`rustfmt`, `clippy`), caches Cargo artifacts, then runs `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked`, and `cargo test --locked`. |
| `test-matrix` | `ubuntu-latest`, `windows-latest`, `macos-latest` (`fail-fast: false`) | Runs `cargo test --locked` on stable Rust across all three desktop OSes. |
| `msrv` | `ubuntu-latest` | Installs Rust `1.88.0` (no extra components) and runs `cargo check --all-targets --locked` and `cargo test --locked`. |
| `coverage` | `ubuntu-latest` | Installs stable Rust with `llvm-tools-preview` and `cargo-llvm-cov`, runs `cargo llvm-cov --workspace --all-targets --locked --lcov --output-path lcov.info`, and uploads `lcov.info` as artifact `coverage-lcov` (retained 14 days; no external coverage service token required). |
| `deny` | `ubuntu-latest` | Installs stable Rust and runs `EmbarkStudios/cargo-deny-action@v2` (`command: check`) against [`deny.toml`](../deny.toml). |

### MSRV `1.88.0` note

`Cargo.toml` declares `rust-version = "1.88"`. Local inspection via `cargo metadata --format-version 1 --locked` shows:

- All runtime dependencies declare `rust-version <= 1.88`.
- Test-only dev-dependency `proptest 1.12.0` declares `rust-version = "1.88"`.

The `msrv` job ran on GitHub Actions on 2026-12-23 and passed on Rust `1.88.0` (`cargo check --all-targets --locked` and `cargo test --locked`). The `1.88.0` toolchain is still not installed on the local Windows development machine, so local verification uses `rustc 1.100.1`.

## Dependency policy (`deny.toml`)

[`deny.toml`](../deny.toml) enforces four `cargo-deny` checks (no separate `cargo-audit` config is kept because `[advisories]` covers RustSec advisories):

- **`[advisories]`**: flags vulnerabilities via RustSec defaults, warns on `yanked` crates, and checks `unmaintained = "workspace"`.
- **`[licenses]`**: uses `version = 2` with `confidence-threshold = 0.8` and an explicit permissive SPDX `allow` list derived from `cargo metadata --locked` (`MIT`, `MIT-0`, `Apache-2.0`, `Apache-2.0 WITH LLVM-exception`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Unicode-3.0`, `Zlib`, `MPL-2.0`, `CC0-1.0`, `BSL-1.0`, `CDLA-Permissive-2.0`, `0BSD`, `Unlicense`). No OpenSSL crate is present in `Cargo.lock`.
- **`[bans]`**: sets `multiple-versions = "warn"` (currently `windows-sys 0.52.0`/`0.101.0` appear in the locked graph), `wildcards = "deny"`, and `highlight = "all"`.
- **`[sources]`**: sets `unknown-registry = "deny"`, `unknown-git = "deny"`, and restricts registries to `https://github.com/rust-lang/crates.io-index`.

> **Execution status:** The `deny` job (`cargo-deny-action@v2` with `command: check`) passed on GitHub Actions for the `0.2.0` CI runs on 2026-12-23. `cargo-deny` is not installed on the local Windows machine, so `cargo deny check` has not been run locally. Note that newer `cargo-deny` releases may emit deprecation notices for `[licenses] version = 2`; adjust only after reviewing local `cargo deny check` output.

## Release workflow (`.github/workflows/release.yml`)

### Matrix targets and runners

| Runner | Target | Archive | Binary inside archive |
| --- | --- | --- | --- |
| `ubuntu-latest` | `x86_64-unknown-linux-gnu` | `.tar.gz` | `night-shift` |
| `windows-latest` | `x86_64-pc-windows-msvc` | `.zip` | `night-shift.exe` |
| `macos-latest` | `aarch64-apple-darwin` | `.tar.gz` | `night-shift` |
| `macos-15-intel` | `x86_64-apple-darwin` | `.tar.gz` | `night-shift` |

> **Runner note:** GitHub Actions retired `macos-13` on December 4, 2025. The `x86_64-apple-darwin` build uses `macos-15-intel` instead.

### Artifact naming and checksums

Each build job runs `cargo build --release --locked --target <target>` with `fail-fast: false` and produces:

- Archive: `night-shift-${VERSION}-${TARGET}.tar.gz` (Unix) or `night-shift-${VERSION}-${TARGET}.zip` (Windows), where `${VERSION}` is `github.ref_name` with any leading `v` stripped (and `/` replaced with `-` for safety on `workflow_dispatch`).
- Archive contents: directory `night-shift-${VERSION}-${TARGET}/` containing the compiled binary (`night-shift` or `night-shift.exe`), `README.md`, `LICENSE`, and `CHANGELOG.md`.
- Checksum: `SHA256SUMS-${TARGET}.txt` formatted as `<lowercase-sha256>  <archive-filename>` (two spaces, trailing LF) using `sha256sum` (Linux), `shasum -a 256` (macOS), or `Get-FileHash -Algorithm SHA256` (Windows).

When triggered by a `v*` tag push, the `publish` job (which holds `permissions: contents: write`) downloads all build artifacts and publishes a non-draft, non-prerelease GitHub Release via `softprops/action-gh-release@v2` with `generate_release_notes: true`. Manual `workflow_dispatch` runs build and upload artifacts without creating a GitHub Release.

### Release tagging procedure

1. Confirm `Cargo.toml` version, `Cargo.lock`, and `CHANGELOG.md` reflect the release (`X.Y.Z`) and all checks pass on `main`.
2. Verify CI is green on `main`.
3. Create and push an annotated tag from the release commit:

```sh
git tag -a vX.Y.Z -m "Release vX.Y.Z"
git push origin vX.Y.Z
```

4. Monitor the `Release` workflow on GitHub Actions until all four target builds and the `Publish GitHub Release` job complete.
5. Verify the attached archives and `SHA256SUMS-*.txt` files on the GitHub Release page (for example, `sha256sum -c SHA256SUMS-x86_64-unknown-linux-gnu.txt` on Linux).

### Verified `v0.2.0` release run

On 2026-12-23 the annotated tag `v0.2.0` triggered release run [`51257709373`](https://github.com/Ramya16-20/night-shift/actions/runs/51257709373), which completed successfully. The [v0.2.0 GitHub Release](https://github.com/Ramya16-20/night-shift/releases/tag/v0.2.0) contains:

- `night-shift-0.2.0-x86_64-unknown-linux-gnu.tar.gz`
- `night-shift-0.2.0-x86_64-pc-windows-msvc.zip`
- `night-shift-0.2.0-aarch64-apple-darwin.tar.gz`
- `night-shift-0.2.0-x86_64-apple-darwin.tar.gz`
- `SHA256SUMS-x86_64-unknown-linux-gnu.txt`, `SHA256SUMS-x86_64-pc-windows-msvc.txt`, `SHA256SUMS-aarch64-apple-darwin.txt`, `SHA256SUMS-x86_64-apple-darwin.txt`

## Local equivalents

Run the core CI checks locally before opening a PR:

```sh
# One-command equivalent of the CI `check` job (fmt, clippy, doc, test)
bash scripts/check.sh

# Or run each step directly:
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked
cargo test --locked
```

On Windows PowerShell, run `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check.ps1`
or run the steps directly (if Cargo is not on `PATH`):

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
$env:RUSTDOCFLAGS = "-D warnings"
cargo doc --no-deps --locked
cargo test --locked
```

Optional checks if you install the corresponding tools locally:

```sh
# Dependency advisories, licenses, bans, and sources
cargo deny check

# Coverage report (requires llvm-tools-preview and cargo-llvm-cov)
cargo llvm-cov --workspace --all-targets --locked --lcov --output-path lcov.info

# MSRV check (if rustup toolchain 1.88.0 is installed)
cargo +1.88.0 check --all-targets --locked
cargo +1.88.0 test --locked
```

## Maintenance notes

- **Dependabot:** [`.github/dependabot.yml`](../.github/dependabot.yml) opens weekly PRs against `main` for both `cargo` and `github-actions` ecosystems.
- **Action version bumps:** Keep action majors consistent across `ci.yml` and `release.yml` when reviewing Dependabot PRs (for example, upgrading `actions/checkout` across both workflows together).
- **Keeping `deny.toml` current:** When adding or upgrading dependencies, review any license or duplicate-version changes reported by the `deny` job. Only add SPDX identifiers for verified permissive licenses or scoped exceptions with a written reason.
- **Verified remotely (2026-12-23):** last verified green `main` CI run was [`51345918805`](https://github.com/Ramya16-20/night-shift/actions/runs/51345918805) on `3c02b27` (230 tests), including MSRV `1.88.0`, `cargo-deny`, `cargo-llvm-cov`, and the OS matrix; the `v0.2.0` release workflow published all four platform archives, checksums, and the GitHub Release. Latest `main` runs `51356914563` (`48f3a67`) and `51350858652` (`a836f37`) failed only on macOS arm64 runner acquisition; re-run after capacity recovers before claiming the 233-test tree is remotely green.
- **Pending external items:** SonarQube Cloud analysis/quality gate, a real 6-hour overnight Omega watch run, a live LLM API call, and Omega/Tirion integration remain pending.
