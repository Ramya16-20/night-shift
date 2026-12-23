# Verification and Demo Evidence

> **Historical capture (2026-12-22):** This log captures the Issue 07 baseline
> (`82` tests) prior to PRs #11-#15. The current repository state passes `144`
> local tests; see [`../README.md`](../README.md) and
> [`PERFORMANCE.md`](PERFORMANCE.md) for current totals and benchmarks.

Captured on **2026-12-22** on Windows (PowerShell 5.1) for `night-shift 0.1.0`
using `rustc 1.100.1 (20ddd0171 2026-11-25)` and `cargo 1.100.1 (3acc79c0c 2026-11-05)`.

All generated runtime state/output directories were written under the ignored
temporary directory `.night-shift-demo/` and deleted immediately after capture
(`CLEANUP_DONE=True`). No generated runtime state is committed.

## 1. Automated checks

Exact commands run with `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"` and
`$env:RUSTDOCFLAGS = "-D warnings"`:

| Command | Exit code | Summary |
| --- | --- | --- |
| `cargo fmt --check` | `0` | Clean |
| `cargo clippy --all-targets -- -D warnings` | `0` | Finished with 0 warnings/errors |
| `cargo doc --no-deps` | `0` | Generated `target\doc\night_shift\index.html` with 0 warnings |
| `cargo test` | `0` | **82 passed; 0 failed; 0 ignored** |
| `cargo build` | `0` | Built `target\debug\night-shift.exe` |

### `cargo test` breakdown

| Test target | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Unit tests (`src/lib.rs`) | 38 | 0 | 0 |
| Binary unit tests (`src/main.rs`) | 0 | 0 | 0 |
| `tests/checkpoints.rs` | 4 | 0 | 0 |
| `tests/cli.rs` | 14 | 0 | 0 |
| `tests/fixtures.rs` | 4 | 0 | 0 |
| `tests/intake.rs` | 11 | 0 | 0 |
| `tests/triage.rs` | 4 | 0 | 0 |
| `tests/verify_report.rs` | 3 | 0 | 0 |
| `tests/watch.rs` | 4 | 0 | 0 |
| Doc-tests (`night_shift`) | 0 | 0 | 0 |
| **Total** | **82** | **0** | **0** |

## 2. Fresh fixture demo outputs

Run using `$bin = ".\target\debug\night-shift.exe"` against the bundled offline
fixture `fixtures/issues.json`.

### Clean triage (exit `0`)

```powershell
& $bin triage --fixture fixtures/issues.json --state-dir .night-shift-demo/clean --out .night-shift-demo/clean/out --dry-run
```

```text
note: dry-run performs no GitHub writes
fetched 6 issue(s) from fixture fixtures/issues.json
processed=6 reused=0 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: .night-shift-demo/clean/out\report.md
report json: .night-shift-demo/clean/out\report.json
EXIT_CODE=0
```

### Interrupted run with `--fail-after 2` (exit `75`)

```powershell
& $bin triage --fixture fixtures/issues.json --state-dir .night-shift-demo/resume --out .night-shift-demo/resume/out --fail-after 2 --dry-run
```

```text
interrupted: simulated interruption after classifying 2 issue(s) (--fail-after 2) (processed=2 reused=0 duplicates_recomputed=0; state saved in '.night-shift-demo/resume')
EXIT_CODE=75
report.md exists: False
state.json exists: True
```

### Resume from checkpoint (exit `0`)

```powershell
& $bin triage --fixture fixtures/issues.json --state-dir .night-shift-demo/resume --out .night-shift-demo/resume/out --dry-run
```

```text
note: dry-run performs no GitHub writes
fetched 6 issue(s) from fixture fixtures/issues.json
processed=4 reused=2 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: .night-shift-demo/resume/out\report.md
report json: .night-shift-demo/resume/out\report.json
EXIT_CODE=0
```

### Idempotent rerun (exit `0`)

```powershell
& $bin triage --fixture fixtures/issues.json --state-dir .night-shift-demo/resume --out .night-shift-demo/resume/out --dry-run
```

```text
note: dry-run performs no GitHub writes
fetched 6 issue(s) from fixture fixtures/issues.json
processed=0 reused=6 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: .night-shift-demo/resume/out\report.md
report json: .night-shift-demo/resume/out\report.json
EXIT_CODE=0
```

### Byte-for-byte determinism check (clean vs. interrupted + resumed + replayed)

```text
report.md match: True (4C7622CB2797D577DE327B36A82F4646F1BE886707D56002CE03E453EA4E5FFE)
report.json match: True (0B07196D33938660BC9E5D8D6573E7FCD9D9C6FECFEFF431B3EB8065452C459D)
```

### Short watch-mode smoke run (2 cycles, exit `0`)

```powershell
& $bin triage --fixture fixtures/issues.json --watch --interval 10ms --cycles 2 --state-dir .night-shift-demo/watch --out .night-shift-demo/watch/out --dry-run
```

```text
note: dry-run performs no GitHub writes
watch completed (cycles_completed) for fixture fixtures/issues.json
cycles=2 processed=6 reused=6 duplicates_recomputed=0 rate_limit_retries=0 elapsed_ms=180
last_issues_fetched=6 suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: .night-shift-demo/watch/out\report.md
report json: .night-shift-demo/watch/out\report.json
EXIT_CODE=0
```

Cycle events from `.night-shift-demo/watch/log.jsonl`:

```jsonl
{"event":"cycle_started","timestamp":1797956331,"cycle":1,"source":"fixture:\\\\?\\C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json"}
{"event":"cycle_completed","timestamp":1797956332,"cycle":1,"issues_fetched":6,"processed":6,"reused":0,"duplicates_recomputed":0,"not_modified":false}
{"event":"cycle_started","timestamp":1797956332,"cycle":2,"source":"fixture:\\\\?\\C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json"}
{"event":"cycle_completed","timestamp":1797956332,"cycle":2,"issues_fetched":6,"processed":0,"reused":6,"duplicates_recomputed":0,"not_modified":false}
```

## 3. `report.md` excerpt (citations, human review, skipped closed issue)

From `.night-shift-demo/resume/out/report.md`:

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

### #101 Crash when saving a filtered report
- Issue: https://github.com/example/night-shift/issues/101
- Proposed label/category: `bug` (confidence: 0.83)
- Evidence:
  - [#101](https://github.com/example/night-shift/issues/101) `labels`: "bug"
  - [#101](https://github.com/example/night-shift/issues/101) `title`: "Crash"
  - [#101](https://github.com/example/night-shift/issues/101) `body`: "Steps to reproduce"
  - [#101](https://github.com/example/night-shift/issues/101) `body`: "index out of bounds"

### #102 App crashes saving report with Overdue filter
- Issue: https://github.com/example/night-shift/issues/102
- Proposed label/category: `bug` (confidence: 0.83)
- Evidence:
  - [#102](https://github.com/example/night-shift/issues/102) `labels`: "bug"
  - [#102](https://github.com/example/night-shift/issues/102) `title`: "crashes"
  - [#102](https://github.com/example/night-shift/issues/102) `body`: "crashes"
  - [#102](https://github.com/example/night-shift/issues/102) `body`: "index out of bounds"
- Duplicate suggestions:
  - Possible duplicate of [#101](https://github.com/example/night-shift/issues/101) (similarity: 0.50; shared terms: `app`, `bound`, `crash`, `filter`, `index`, `overdue`, `report`, `save`, `step`)
    - [#102](https://github.com/example/night-shift/issues/102) `title`: "App crashes saving report with Overdue filter"
    - [#102](https://github.com/example/night-shift/issues/102) `body`: "When I filter reports to Overdue and click Save, the application crashes with an index out of bounds error. Same steps as reported before."
    - [#101](https://github.com/example/night-shift/issues/101) `title`: "Crash when saving a filtered report"
    - [#101](https://github.com/example/night-shift/issues/101) `body`: "The app exits with an index out of bounds panic."

## Needs human review

### #105 It broke again
- Issue: https://github.com/example/night-shift/issues/105
- Reasons:
  - classification confidence 0.17 is below minimum threshold 0.60
  - classification category is unknown
  - classification has no evidence citations
- Classification attempt: `unknown` (confidence: 0.17)
- Evidence: none

## Skipped

### #106 Triage run takes several minutes on large repositories
- Issue: https://github.com/example/night-shift/issues/106
- Reason: issue is closed

---

Dry-run: no GitHub changes were made, and all suggestions require human approval.
```

(Issues `#103` and `#104` are omitted from the excerpt above; full report output
is shown in [`docs/DEMOS.md`](DEMOS.md).)

## 4. Cleanup confirmation

```text
CLEANUP_DONE=True
```

## 5. Live read-only GitHub smoke check (executed 2026-12-22)

Command (no `GITHUB_TOKEN` set; output directory under a temporary folder outside the repository):

```powershell
cargo run --quiet -- triage --repo octocat/Hello-World --max-issues 3 --state-dir <temp>\s --out <temp>\o --dry-run
```

Captured output:

```text
note: dry-run performs no GitHub writes
fetched 3 issue(s) from github octocat/Hello-World
processed=3 reused=0 duplicates_recomputed=0
suggested=0 needs_review=0 skipped=3 duplicate_suggestions=0
report markdown: <temp>\o\report.md
report json: <temp>\o\report.json
EXIT_CODE=0
```

This confirms the real HTTPS/`ureq` path and JSON mapping work against
`https://api.github.com`. All 3 fetched issues were closed and therefore skipped.
Live pagination beyond one page, conditional `304` responses, and rate-limit
waits were not observed in this smoke check; those paths are covered by the
offline scripted transport tests in `tests/intake.rs`.

## 6. Items not executed / pending

The following were **not** executed in this environment and remain pending for
the user:

- **Real six-hour wall-clock watch run** (and live-repository overnight log)
- **SonarQube scan** (scanner/server unavailable; Rust analyzer support unverified)
- **External Omega SDK adapter and Tirion build** (no verified specs available)
- **GitHub Actions CI run** (`.github/workflows/ci.yml` created locally; no remote configured)
- **Optional checks** (`cargo audit`, `cargo deny`, code coverage)
