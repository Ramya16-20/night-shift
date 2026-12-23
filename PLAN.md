# Night Shift Triage

## Goal
Triage new GitHub issues overnight: classify them, suggest possible duplicates, and produce a morning report. Start in dry-run mode; a human reviews suggested changes.

## Design
Rust core: issue intake, normalization, result validation, and reporting. Omega agents: classify, verify and report with checkpoints and a log.
Keep triage logic in Rust and use the official Node.js Omega SDK for orchestration. A Tirion build session is still pending.

## Ordered issues
01. Scaffold the Rust CLI, fixtures, and README.
02. Add read-only GitHub intake, pagination, rate limits, and fixture mode.
03. Produce structured classifications, confidence, evidence, and duplicate suggestions.
04. Verify results and generate a morning report; route uncertain cases to human review.
05. Integrate Omega checkpoints, restart/resume, and idempotent replay.
06. Add tests, an interrupted-run demo, and a six-hour run log.
07. Add SonarQube checks, documentation, and demo evidence.

## Acceptance
Fixture demo works without credentials; restart avoids duplicate work; reports cite sources and flag uncertainty; tests pass. Record actual checks and run evidence.

## Progress (as of 2026-12-23)

### Ordered issues (01-07)

- [x] **01. Scaffold the Rust CLI, fixtures, and README.** Complete (`clap` CLI, `fixtures/issues.json`, initial docs).
- [x] **02. Read-only GitHub intake, pagination, rate limits, and fixture mode.** Complete (`src/intake/`, `ureq` v3, `Link: rel="next"`, PR/`--since` filtering, `ETag`/`304`, rate-limit detection, offline mocked transport tests; historical public smoke check against `octocat/Hello-World` recorded 2026-12-22).
- [x] **03. Structured classifications, confidence, evidence, and duplicate suggestions.** Complete (`RuleClassifier`, verbatim citations, weighted-Jaccard duplicates).
- [x] **04. Verify results and generate a morning report; route uncertain cases to human review.** Complete (`src/verify.rs`, deterministic `report.md` / `report.json`, closed-issue skipping).
- [ ] **05. Checkpoints, restart/resume, and idempotent replay — PARTIAL.** Native pure-Rust implementation complete (`state.json` atomic writes, `log.jsonl`, content/basis hashing, `--fail-after` exit `75`). Added official Omega SDK wrapper (`integrations/omega/`, `@future-agi/omega-core`/`omega-sdk`/`omega-memory` `1.9.0`) and verified a real `SIGKILL` checkpoint/resume with Omega + Codex morning-brief subagent (`runs/omega-demo/`). **Pending external:** verified Tirion build session (Tirion CLI `0.6.0.998` installed, providers not authenticated).
- [ ] **06. Tests, interrupted-run demo, and six-hour run log — PARTIAL.** Automated offline tests, interrupted-run/resume/replay demos, short 2-cycle watch smoke run, and Omega `SIGKILL` resume demo complete (`docs/DEMOS.md`, `runs/omega-demo/`). **Pending external:** genuine real 6-hour wall-clock overnight Omega run log.
- [ ] **07. Quality checks, documentation, and demo evidence — PARTIAL.** Local Rust checks passed; the 2:12 Edge-TTS video covers triage and the Omega restart. **Pending:** a passing SonarQube Cloud gate on `main`, Tirion build footage, feedback, and hackathon submission.

### Post-baseline upgrades (`0.2.0`)

- [x] **PR #8**: Repository foundation, templates, and policies.
- [x] **PR #11**: Validated TOML configuration (`night-shift.toml`, `--config`, config fingerprint in `pipeline_version`).
- [x] **PR #12**: Optional CSV (`report.csv`, formula-injection neutralized) and self-contained HTML dashboard (`report.html`) formats.
- [x] **PR #13**: Operator commands (`doctor`, `explain`, `completions`).
- [x] **PR #14**: Incremental exact `DuplicateIndex`, `--jobs <N>` parallel classification, and synthetic benchmark (`docs/PERFORMANCE.md`).
- [x] **PR #15**: Optional OpenAI-compatible LLM classifier (`hybrid` / `llm` modes, prompt framing, atomic content-hash caching, verified offline with fake transport).
- [x] **PR #16 & hardening / CI / release (`0.2.0`)**: `proptest` property tests, `insta` snapshots, edge-case tests, `docs/ARCHITECTURE.md` and ADRs `0001`-`0006`, multi-platform CI workflow (`.github/workflows/ci.yml`), `deny.toml`, release workflow (`.github/workflows/release.yml`), `docs/CI_CD.md`, version bump to `0.2.0`, and refreshed verification docs.

### Post-release increments (unreleased, 2026-12-23)

- [x] **PR #21**: `night-shift init [--output <PATH>] [--force]` starter configuration template command and tests.
- [x] **PR #22**: `night-shift report [--state-dir <DIR>] [--out <DIR>] [--format <FORMAT>]` offline deterministic report regeneration from saved `state.json` (schema/payload validation, canonical source-label reconstruction).
- [x] **PR #23**: `night-shift list [--state-dir <DIR>] [--decision suggested|needs_review|skipped] [--json]` stored decision listing with safe inline titles.
- [x] **PR #24**: [`docs/OPERATIONS.md`](docs/OPERATIONS.md) operator runbook, linked from README and CONTRIBUTING.
- [x] **PR #25**: Cross-platform local verification scripts (`scripts/check.sh`, `scripts/check.ps1`) mirroring CI `check` gates.

### Verification summary (`0.2.0`, 2026-12-23)

- Local Windows checks (`rustc 1.100.1`): `cargo check`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`, `cargo test` (**168 passed, 0 failed, 0 ignored at the `0.2.0` release; 176 at CI run `51270735517`; 233 passed on the current unreleased tree**), and `cargo run --quiet -- --version` (`night-shift 0.2.0`) all exit `0`. The scripted gates `scripts/check.ps1` and `scripts/check.sh` also exit `0`.
- Fixture demos (`--fail-after 2` exit `75`, resume, replay, `--jobs 2` byte-identical hashes, `--format markdown,json,csv,html`, `doctor`, `explain 105`, `completions bash`) captured in `docs/EVIDENCE.md`. Post-release ops smoke checks (`init`, `report`, `list`, `list --json`, `explain`, `doctor`) and current operator-expansion smoke checks (`stats`, `stats --fail-if-needs-review` exit `3`, `list` filters/CSV, `config`, `verify-state`, `history`, `report --check`, `diff`, `diff --fail-on-change` exit `3`) are captured in the unreleased section of `docs/EVIDENCE.md`.
- GitHub Actions (2026-12-23): CI run [`51258410971`](https://github.com/Ramya16-20/night-shift/actions/runs/51258410971) passed on `main` (including OS matrix, MSRV `1.88.0`, `cargo-deny`, and `cargo-llvm-cov`); post-release CI run [`51270735517`](https://github.com/Ramya16-20/night-shift/actions/runs/51270735517) passed on `main` commit `1e8d1fc` for the 176-test tree; operator-expansion CI run [`51286604885`](https://github.com/Ramya16-20/night-shift/actions/runs/51286604885) passed on `main` commit `59ebacd` for the 197-test tree; latest green operator-expansion CI run [`51345918805`](https://github.com/Ramya16-20/night-shift/actions/runs/51345918805) passed on `main` commit `3c02b27` for the 230-test tree (earlier [`51343540528`](https://github.com/Ramya16-20/night-shift/actions/runs/51343540528) on `949a92d` passed for the 228-test tree, [`51341815661`](https://github.com/Ramya16-20/night-shift/actions/runs/51341815661) on `63e15ec` passed for the 227-test tree, [`51340024397`](https://github.com/Ramya16-20/night-shift/actions/runs/51340024397) on `d2f63af` passed for the 226-test tree, [`51336472390`](https://github.com/Ramya16-20/night-shift/actions/runs/51336472390) on `0d9a0ed` passed for the 225-test tree, [`51330145370`](https://github.com/Ramya16-20/night-shift/actions/runs/51330145370) on `8cad644` passed for the 222-test tree, [`51328496274`](https://github.com/Ramya16-20/night-shift/actions/runs/51328496274) on `ee925aa` passed for the 221-test tree, [`51327116160`](https://github.com/Ramya16-20/night-shift/actions/runs/51327116160) on `fef60d4` passed for the 220-test tree, [`51324992677`](https://github.com/Ramya16-20/night-shift/actions/runs/51324992677) on `e936352` passed for the 219-test tree, [`51322773465`](https://github.com/Ramya16-20/night-shift/actions/runs/51322773465) on `3030f32` passed for the 216-test tree, [`51319153760`](https://github.com/Ramya16-20/night-shift/actions/runs/51319153760) on `2373dea` passed for the 214-test tree, [`51314263744`](https://github.com/Ramya16-20/night-shift/actions/runs/51314263744) on `6659e40` passed for the 212-test tree, [`51311837792`](https://github.com/Ramya16-20/night-shift/actions/runs/51311837792) on `f3a31e4` passed for the 211-test tree, and [`51299979784`](https://github.com/Ramya16-20/night-shift/actions/runs/51299979784) on `bda0f3f` passed for the 203-test tree); Release run [`51257709373`](https://github.com/Ramya16-20/night-shift/actions/runs/51257709373) published [v0.2.0](https://github.com/Ramya16-20/night-shift/releases/tag/v0.2.0) with four platform archives and `SHA256SUMS-*.txt` files. **Latest runs (not green):** main run [`51356914563`](https://github.com/Ramya16-20/night-shift/actions/runs/51356914563) on `48f3a67` and earlier main run [`51350858652`](https://github.com/Ramya16-20/night-shift/actions/runs/51350858652) on `a836f37` concluded `failure` solely because GitHub could not acquire a macOS arm64 hosted runner (all other jobs succeeded); PR #77 run `51356859003` had the same macOS cancellation; runs `51347911163`, `51344826647`, and `51333645759` were cancelled by `cancel-in-progress` concurrency when newer main pushes arrived. The 233-test tree is locally verified and awaits a green remote re-run.

### Remaining pending external items

- Tirion build session / provider authentication (Tirion CLI `0.6.0.998` installed; no provider configured)
- SonarQube Cloud project and passing quality gate on `main`
- Real 6-hour wall-clock watch run (never fabricated)
- YouTube upload, Tirion/Omega feedback form, and WeMakeDevs submission
- Live LLM API call for the optional Rust classifier
- Locally uninstalled optional tools: Rust `1.88.0` toolchain, `cargo-deny`, `cargo-llvm-cov`, `cargo-audit` (MSRV, `cargo-deny`, and coverage verified in GitHub Actions; `cargo-audit` is covered by `cargo-deny` advisories)
