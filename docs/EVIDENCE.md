# Verification and Demo Evidence

## SonarQube Cloud (2026-12-23)

The imported [SonarQube Cloud project](https://sonarcloud.io/project/overview?id=Ramya16-20_night-shift)
ran automatic analysis on `main`. The analysis at `17:34:33Z` covered commit
`28b8b70bae9749ea0d17dc8bad6c7ab5eac172cc`. The
[quality gate API](https://sonarcloud.io/api/qualitygates/project_status?projectKey=Ramya16-20_night-shift&branch=main)
returned `OK` with all evaluated new-code conditions passing.

## Tirion build session (2026-12-23)

Tirion `0.6.0.998`, session `sess_b628cb4ed92d5720`, used the ChatGPT
subscription profile with `gpt-6-luna`. At `17:21:04.306Z`, its `apply_patch`
tool returned `Success` for `integrations/omega/run.mjs`. The patch prevents
`--resume` from ignoring an explicit `--fixture` or `--codex` flag.

The session later timed out during follow-up verification. Independent
checks on the applied patch: `node --check` passed, `--help` printed the
new restriction, and both `--resume --codex` and `--resume --fixture=PATH`
exited `1` before writing any run files.

## Omega SDK crash/resume evidence (2026-12-23, `integrations/omega/`)

Captured on Windows (PowerShell 5.1, Node `v24.21.0`, npm `11.19.0`) using
`integrations/omega/package.json` with `@future-agi/omega-core`,
`@future-agi/omega-sdk`, and `@future-agi/omega-memory` pinned to `1.9.0`
(`npm install` added 4 packages). The timestamped demo and checkpoint logs are in
[`../runs/omega-demo/`](../runs/omega-demo/). Full checkpoints and workflow
results are local artifacts.

Command: `cd integrations/omega; node demo-crash.mjs` (which spawns
`run.mjs`, kills it with `SIGKILL`, then runs `run.mjs --resume`).

Observed output from `runs/omega-demo/crash-demo.log` (UTC timestamps):

```text
[2026-12-23T16:32:30.266Z] checkpoint saved after completed=[input, triage, verify, stats], next=[morning_brief]
[2026-12-23T16:32:30.272Z] pulling the plug: terminating the Omega worker while morning_brief runs
[2026-12-23T16:32:30.394Z] worker exited with code=null signal=SIGKILL
[2026-12-23T16:33:05.005Z] resumed status=succeeded steps=input,triage,verify,stats,morning_brief,final
[2026-12-23T16:33:05.010Z] final brief source=omega-command-subagent:codex
[2026-12-23T16:33:05.020Z] total workflow.step.started events=7; after resume=2
[2026-12-23T16:33:05.021Z] night-shift issue_processed events=6 (expected 6, not 12)
[2026-12-23T16:33:05.021Z] pull-the-plug verification=PASS
```

The updated `npm run crash-demo -- --codex` also passed at
`2026-12-23T16:50:10.137Z`. Its event records identified the two restarted
steps by name (`morning_brief`, `final`), and the Rust log again contained
exactly six `issue_processed` events.

Notes: Omega emitted `OMEGA_WORKFLOW_TOOL_JOURNAL_ABSENT` because no durable
tool journal is configured; the unaffected pre-crash tool steps were restored
from checkpoint state (verified by 2 post-resume step starts and 6 Rust
`issue_processed` events). This is a short fixture run, **not** a ≥6-hour
unattended run.

## Unreleased operator expansion verification (2026-12-23, PRs #21-#77)

Captured on **2026-12-23** on Windows (PowerShell 5.1) for the post-`0.2.0`
`main` tree containing PRs #21-#77 (`init`, `report`, `list`, `stats`, `diff`,
`config`, `verify-state`, `history`, filters/CSV, policy gates, and documentation),
using the local toolchain (`rustc 1.100.1 (20ddd0171 2026-11-25)`,
`cargo 1.100.1 (3acc79c0c 2026-11-05)`).

All generated runtime state/output directories were written outside the
repository under `C:\Users\DELL\AppData\Local\Temp\opencode\ns-refresh` and deleted
immediately after capture (`CLEANUP_DONE=True`). No generated runtime state is
committed, and `fixtures/issues.json` was not modified; the `diff` comparison
fixture was a temporary copy outside the repository.

### Automated checks (current unreleased `main`)

| Command | Exit code | Summary |
| --- | --- | --- |
| `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check.ps1` | `0` | `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked`, and `cargo test --locked` all passed |
| `cargo test --locked` | `0` | **233 passed; 0 failed; 0 ignored** |

### `cargo test` breakdown (current unreleased `main`)

| Test target | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Unit tests (`src/lib.rs`) | 88 | 0 | 0 |
| Binary unit tests (`src/main.rs`) | 0 | 0 | 0 |
| `tests/checkpoints.rs` | 4 | 0 | 0 |
| `tests/cli.rs` | 16 | 0 | 0 |
| `tests/config.rs` | 6 | 0 | 0 |
| `tests/edge_cases.rs` | 8 | 0 | 0 |
| `tests/fixtures.rs` | 4 | 0 | 0 |
| `tests/intake.rs` | 11 | 0 | 0 |
| `tests/llm.rs` | 3 | 0 | 0 |
| `tests/ops.rs` | 59 | 0 | 0 |
| `tests/perf.rs` | 6 | 0 | 0 |
| `tests/properties.rs` | 11 | 0 | 0 |
| `tests/snapshots.rs` | 5 | 0 | 0 |
| `tests/triage.rs` | 4 | 0 | 0 |
| `tests/verify_report.rs` | 4 | 0 | 0 |
| `tests/watch.rs` | 4 | 0 | 0 |
| Doc-tests (`night_shift`) | 0 | 0 | 0 |
| **Total** | **233** | **0** | **0** |

### Remote CI verification (current unreleased `main`, 2026-12-23)

GitHub Actions CI on `main` run [`51345918805`](https://github.com/Ramya16-20/night-shift/actions/runs/51345918805)
(commit `3c02b27`, 230-test tree) completed with `success`; all jobs passed:
`fmt, clippy, doc, test` (`check`), `test (ubuntu-latest)`,
`test (windows-latest)`, `test (macos-latest)`, `MSRV (1.88.0)`,
`Coverage (llvm-cov)`, and `cargo-deny`. Earlier runs
[`51343540528`](https://github.com/Ramya16-20/night-shift/actions/runs/51343540528)
(commit `949a92d`, 228-test tree),
[`51341815661`](https://github.com/Ramya16-20/night-shift/actions/runs/51341815661)
(commit `63e15ec`, 227-test tree),
[`51340024397`](https://github.com/Ramya16-20/night-shift/actions/runs/51340024397)
(commit `d2f63af`, 226-test tree),
[`51336472390`](https://github.com/Ramya16-20/night-shift/actions/runs/51336472390)
(commit `0d9a0ed`, 225-test tree),
[`51330145370`](https://github.com/Ramya16-20/night-shift/actions/runs/51330145370)
(commit `8cad644`, 222-test tree),
[`51328496274`](https://github.com/Ramya16-20/night-shift/actions/runs/51328496274)
(commit `ee925aa`, 221-test tree),
[`51319153760`](https://github.com/Ramya16-20/night-shift/actions/runs/51319153760)
(commit `2373dea`, 214-test tree),
[`51314263744`](https://github.com/Ramya16-20/night-shift/actions/runs/51314263744)
(commit `6659e40`, 212-test tree),
[`51311837792`](https://github.com/Ramya16-20/night-shift/actions/runs/51311837792)
(commit `f3a31e4`, 211-test tree),
[`51299979784`](https://github.com/Ramya16-20/night-shift/actions/runs/51299979784)
(commit `bda0f3f`, 203-test tree), and
[`51286604885`](https://github.com/Ramya16-20/night-shift/actions/runs/51286604885)
(commit `59ebacd`, 197-test tree) also completed with `success` across all jobs.

**Later runs (not green, 2026-12-23 audit):** `main` run [`51356914563`](https://github.com/Ramya16-20/night-shift/actions/runs/51356914563) on `48f3a67` and run `51350858652` on `a836f37` concluded `failure` solely because the `test (macos-latest)` job was never acquired by a hosted runner (annotation: *"The job was not acquired by Runner of type hosted even after multiple attempts"*; notice: *"Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times."*). The other six jobs succeeded on both runs. PR #77 run `51356859003` had the same macOS cancellation, and runs `51347911163` (`be3c1d5`), `51344826647` (`1a1e06c`), and `51333645759` (`104e448`) were cancelled by `cancel-in-progress` concurrency when newer `main` pushes arrived. The last green `main` run remains `51345918805` (`3c02b27`, 230 tests); the current 233-test tree is locally verified and awaits a remote re-run.

### Operator command smoke (`stats`, `diff`, `config`, `verify-state`, `history`, filters, gates)

Run with `$bin = ".\target\debug\night-shift.exe"`,
`$fixture = (Resolve-Path fixtures/issues.json).Path`, and
`$tmp = "C:\Users\DELL\AppData\Local\Temp\opencode\ns-refresh"`.

Initial triage (exit `0`):

```text
fetched 6 issue(s) from fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
processed=6 reused=0 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: C:\Users\DELL\AppData\Local\Temp\opencode\ns-refresh\out\report.md
report json: C:\Users\DELL\AppData\Local\Temp\opencode\ns-refresh\out\report.json
note: dry-run performs no GitHub writes
```

`stats --state-dir $tmp\state` (exit `0`) and
`stats --state-dir $tmp\state --fail-if-needs-review` (exit `3`, same output printed first):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
state: schema_version=1 pipeline_version=rules-v1/dup-weighted-jaccard-v1
issues: 6
decisions: suggested=4 needs_review=1 skipped=1
categories: bug=2 enhancement=1 documentation=1 performance=1 unknown=1
evidence: with_evidence=5 without_evidence=1
duplicates: with_duplicates=1
reviews: with_reasons=2
```

`stats --state-dir $tmp\state --fail-if-missing-evidence` (exit `3`; same output printed first, since fixture #105 lacks evidence):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
state: schema_version=1 pipeline_version=rules-v1/dup-weighted-jaccard-v1
issues: 6
decisions: suggested=4 needs_review=1 skipped=1
categories: bug=2 enhancement=1 documentation=1 performance=1 unknown=1
evidence: with_evidence=5 without_evidence=1
duplicates: with_duplicates=1
reviews: with_reasons=2
```

`stats --state-dir $tmp\state --fail-if-duplicates` (exit `3`; same output printed first, since fixture #102 has a verified duplicate suggestion):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
state: schema_version=1 pipeline_version=rules-v1/dup-weighted-jaccard-v1
issues: 6
decisions: suggested=4 needs_review=1 skipped=1
categories: bug=2 enhancement=1 documentation=1 performance=1 unknown=1
evidence: with_evidence=5 without_evidence=1
duplicates: with_duplicates=1
reviews: with_reasons=2
```

`stats --state-dir $tmp\state --fail-if-review-reasons` (exit `3`; same output printed first, since fixture #105/#106 have stored review reasons):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
state: schema_version=1 pipeline_version=rules-v1/dup-weighted-jaccard-v1
issues: 6
decisions: suggested=4 needs_review=1 skipped=1
categories: bug=2 enhancement=1 documentation=1 performance=1 unknown=1
evidence: with_evidence=5 without_evidence=1
duplicates: with_duplicates=1
reviews: with_reasons=2
```

`stats --state-dir $tmp\state --fail-if-skipped` (exit `3`; same output printed first, since fixture #106 is skipped):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
state: schema_version=1 pipeline_version=rules-v1/dup-weighted-jaccard-v1
issues: 6
decisions: suggested=4 needs_review=1 skipped=1
categories: bug=2 enhancement=1 documentation=1 performance=1 unknown=1
evidence: with_evidence=5 without_evidence=1
duplicates: with_duplicates=1
reviews: with_reasons=2
```

`list --decision suggested --limit 2` (exit `0`, full-snapshot counts preserved):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 2; suggested=4 needs_review=1 skipped=1)
#101   suggested    bug           0.83  dup=0  Crash when saving a filtered report
#102   suggested    bug           0.83  dup=1  App crashes saving report with Overdue filter
```

`list --state-dir $tmp\state --max-confidence 0.80` (exit `0`; issues at or below 0.80, full-snapshot counts intact):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 3; suggested=4 needs_review=1 skipped=1)
#104   suggested    documentation 0.79  dup=0  README quickstart has the wrong binary name
#105   needs_review unknown       0.17  dup=0  It broke again
#106   skipped      performance   0.78  dup=0  Triage run takes several minutes on large repositories
```

`list --state-dir $tmp\state --min-confidence 0.70 --max-confidence 0.80 --json` (exit `0`; closed confidence range):

```json
{
  "source": "fixture C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json",
  "total_issues": 6,
  "shown": 2,
  "suggested": 4,
  "needs_review": 1,
  "skipped": 1,
  "issues": [
    {
      "number": 104,
      "decision": "suggested",
      "category": "documentation",
      "confidence": 0.7929,
      "duplicate_count": 0,
      "title": "README quickstart has the wrong binary name"
    },
    {
      "number": 106,
      "decision": "skipped",
      "category": "performance",
      "confidence": 0.7826,
      "duplicate_count": 0,
      "title": "Triage run takes several minutes on large repositories"
    }
  ]
}
```

`list --category bug --min-confidence 0.8 --csv` (exit `0`):

```csv
number,decision,category,confidence,duplicate_count,title
101,suggested,bug,0.83,0,Crash when saving a filtered report
102,suggested,bug,0.83,1,App crashes saving report with Overdue filter
```

`list --with-duplicates` (exit `0`):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 1; suggested=4 needs_review=1 skipped=1)
#102   suggested    bug           0.83  dup=1  App crashes saving report with Overdue filter
```

`list --sort confidence --limit 2` (exit `0`, sorted before limiting) and
`list --sort duplicates --limit 2 --csv` (exit `0`):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 2; suggested=4 needs_review=1 skipped=1)
#103   suggested    enhancement   0.84  dup=0  Add CSV export for the morning report
#101   suggested    bug           0.83  dup=0  Crash when saving a filtered report
```

```csv
number,decision,category,confidence,duplicate_count,title
102,suggested,bug,0.83,1,App crashes saving report with Overdue filter
101,suggested,bug,0.83,0,Crash when saving a filtered report
```

`list --state-dir $tmp\state --sort decision` (exit `0`; review-needed first, then suggested, then skipped) and `--sort decision --with-reasons --csv` (exit `0`):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 6; suggested=4 needs_review=1 skipped=1)
#105   needs_review unknown       0.17  dup=0  It broke again
#101   suggested    bug           0.83  dup=0  Crash when saving a filtered report
#102   suggested    bug           0.83  dup=1  App crashes saving report with Overdue filter
#103   suggested    enhancement   0.84  dup=0  Add CSV export for the morning report
#104   suggested    documentation 0.79  dup=0  README quickstart has the wrong binary name
#106   skipped      performance   0.78  dup=0  Triage run takes several minutes on large repositories
```

```csv
number,decision,category,confidence,duplicate_count,title
105,needs_review,unknown,0.17,0,It broke again
106,skipped,performance,0.78,0,Triage run takes several minutes on large repositories
```

`list --search report` (exit `0`, case-insensitive title filter, full-snapshot counts) and
`list --search report --decision suggested --sort confidence --limit 2 --json` (exit `0`):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 3; suggested=4 needs_review=1 skipped=1)
#101   suggested    bug           0.83  dup=0  Crash when saving a filtered report
#102   suggested    bug           0.83  dup=1  App crashes saving report with Overdue filter
#103   suggested    enhancement   0.84  dup=0  Add CSV export for the morning report
```

```json
{
  "source": "fixture C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json",
  "total_issues": 6,
  "shown": 2,
  "suggested": 4,
  "needs_review": 1,
  "skipped": 1,
  "issues": [
    {
      "number": 103,
      "decision": "suggested",
      "category": "enhancement",
      "confidence": 0.8387,
      "duplicate_count": 0,
      "title": "Add CSV export for the morning report"
    },
    {
      "number": 101,
      "decision": "suggested",
      "category": "bug",
      "confidence": 0.8276,
      "duplicate_count": 0,
      "title": "Crash when saving a filtered report"
    }
  ]
}
```

`list --label BUG` (exit `0`, case-insensitive exact-label filter, full-snapshot counts),
`list --label report --json` (exit `0`, exact match yields no rows: `reports`/`reporting`
do not match), and `list --label bug --search crash --sort confidence --limit 1` (exit `0`):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 2; suggested=4 needs_review=1 skipped=1)
#101   suggested    bug           0.83  dup=0  Crash when saving a filtered report
#102   suggested    bug           0.83  dup=1  App crashes saving report with Overdue filter
```

```json
{
  "source": "fixture C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json",
  "total_issues": 6,
  "shown": 0,
  "suggested": 4,
  "needs_review": 1,
  "skipped": 1,
  "issues": []
}
```

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 1; suggested=4 needs_review=1 skipped=1)
#101   suggested    bug           0.83  dup=0  Crash when saving a filtered report
```

`list --state-dir $tmp\state --with-reasons` (exit `0`; only issues with stored review reasons) and `--without-reasons --json` (exit `0`; four suggested issues have none):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 2; suggested=4 needs_review=1 skipped=1)
#105   needs_review unknown       0.17  dup=0  It broke again
#106   skipped      performance   0.78  dup=0  Triage run takes several minutes on large repositories
```

```json
{
  "source": "fixture C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json",
  "total_issues": 6,
  "shown": 4,
  "suggested": 4,
  "needs_review": 1,
  "skipped": 1,
  "issues": [
    {
      "number": 101,
      "decision": "suggested",
      "category": "bug",
      "confidence": 0.8276,
      "duplicate_count": 0,
      "title": "Crash when saving a filtered report"
    },
    {
      "number": 102,
      "decision": "suggested",
      "category": "bug",
      "confidence": 0.8276,
      "duplicate_count": 1,
      "title": "App crashes saving report with Overdue filter"
    },
    {
      "number": 103,
      "decision": "suggested",
      "category": "enhancement",
      "confidence": 0.8387,
      "duplicate_count": 0,
      "title": "Add CSV export for the morning report"
    },
    {
      "number": 104,
      "decision": "suggested",
      "category": "documentation",
      "confidence": 0.7929,
      "duplicate_count": 0,
      "title": "README quickstart has the wrong binary name"
    }
  ]
}
```

`list --state-dir $tmp\state --without-duplicates` (exit `0`; only issues with no verified duplicates) and `--with-duplicates` (exit `0`; only the issue with a duplicate):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 5; suggested=4 needs_review=1 skipped=1)
#101   suggested    bug           0.83  dup=0  Crash when saving a filtered report
#103   suggested    enhancement   0.84  dup=0  Add CSV export for the morning report
#104   suggested    documentation 0.79  dup=0  README quickstart has the wrong binary name
#105   needs_review unknown       0.17  dup=0  It broke again
#106   skipped      performance   0.78  dup=0  Triage run takes several minutes on large repositories
```

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 1; suggested=4 needs_review=1 skipped=1)
#102   suggested    bug           0.83  dup=1  App crashes saving report with Overdue filter
```

`list --state-dir $tmp\state --without-evidence --json` (exit `0`; only issue with no stored evidence citations) and `--with-evidence --decision suggested --limit 2` (exit `0`; evidence filter combined with decision and limit):

```json
{
  "source": "fixture C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json",
  "total_issues": 6,
  "shown": 1,
  "suggested": 4,
  "needs_review": 1,
  "skipped": 1,
  "issues": [
    {
      "number": 105,
      "decision": "needs_review",
      "category": "unknown",
      "confidence": 0.175,
      "duplicate_count": 0,
      "title": "It broke again"
    }
  ]
}
```

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 2; suggested=4 needs_review=1 skipped=1)
#101   suggested    bug           0.83  dup=0  Crash when saving a filtered report
#102   suggested    bug           0.83  dup=1  App crashes saving report with Overdue filter
```

`list --state-dir $tmp\state --min-duplicates 1` (exit `0`; only issue with a verified duplicate suggestion) and `--min-duplicates 2 --json` (exit `0`; no fixture issue has two):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 1; suggested=4 needs_review=1 skipped=1)
#102   suggested    bug           0.83  dup=1  App crashes saving report with Overdue filter
```

```json
{
  "source": "fixture C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json",
  "total_issues": 6,
  "shown": 0,
  "suggested": 4,
  "needs_review": 1,
  "skipped": 1,
  "issues": []
}
```

`list --state-dir $tmp\state --min-duplicates 1 --max-duplicates 1` (exit `0`; closed duplicate-count range) and `--max-duplicates 1 --without-duplicates --json` (exit `0`; combined upper bound excludes the duplicated issue):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 1; suggested=4 needs_review=1 skipped=1)
#102   suggested    bug           0.83  dup=1  App crashes saving report with Overdue filter
```

```json
{
  "source": "fixture C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json",
  "total_issues": 6,
  "shown": 5,
  "suggested": 4,
  "needs_review": 1,
  "skipped": 1,
  "issues": [
    {
      "number": 101,
      "decision": "suggested",
      "category": "bug",
      "confidence": 0.8276,
      "duplicate_count": 0,
      "title": "Crash when saving a filtered report"
    },
    {
      "number": 103,
      "decision": "suggested",
      "category": "enhancement",
      "confidence": 0.8387,
      "duplicate_count": 0,
      "title": "Add CSV export for the morning report"
    },
    {
      "number": 104,
      "decision": "suggested",
      "category": "documentation",
      "confidence": 0.7929,
      "duplicate_count": 0,
      "title": "README quickstart has the wrong binary name"
    },
    {
      "number": 105,
      "decision": "needs_review",
      "category": "unknown",
      "confidence": 0.175,
      "duplicate_count": 0,
      "title": "It broke again"
    },
    {
      "number": 106,
      "decision": "skipped",
      "category": "performance",
      "confidence": 0.7826,
      "duplicate_count": 0,
      "title": "Triage run takes several minutes on large repositories"
    }
  ]
}
```

`list --state-dir $tmp\state --min-reasons 1 --max-reasons 1` (exit `0`; closed reason-count range) and `--min-reasons 2` (exit `0`; issue with three review reasons):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 1; suggested=4 needs_review=1 skipped=1)
#106   skipped      performance   0.78  dup=0  Triage run takes several minutes on large repositories
```

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 1; suggested=4 needs_review=1 skipped=1)
#105   needs_review unknown       0.17  dup=0  It broke again
```

`list --state-dir $tmp\state --sort decision --reverse --limit 3` (exit `0`; sorted then reversed before limiting, full-snapshot counts intact):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 3; suggested=4 needs_review=1 skipped=1)
#106   skipped      performance   0.78  dup=0  Triage run takes several minutes on large repositories
#104   suggested    documentation 0.79  dup=0  README quickstart has the wrong binary name
#103   suggested    enhancement   0.84  dup=0  Add CSV export for the morning report
```

`config` (exit `0`; default configuration shown as TOML, never touching state/logs):

```toml
[classifier]
mode = "rules"
min_confidence = 0.6

[classifier.extra_labels]
bug = []
enhancement = []
documentation = []
performance = []

[classifier.extra_keywords]
bug = []
enhancement = []
documentation = []
performance = []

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
formats = [
    "markdown",
    "json",
]

[performance]
jobs = 1
```

`verify-state --state-dir $tmp\state` (exit `0`):

```text
state: C:\Users\DELL\AppData\Local\Temp\opencode\ns-refresh\state\state.json
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
schema_version: 1
valid: true
checked: 6
without_payload: 0
errors: 0
```

`history --state-dir $tmp\state --limit 3` (exit `0`):

```text
log: C:\Users\DELL\AppData\Local\Temp\opencode\ns-refresh\state\log.jsonl
total_events: 14
count checkpoint_saved: 6
count issue_processed: 6
count run_completed: 1
count run_started: 1
recent (3):
1798014900 run_completed processed=6 reused=0 duplicates_recomputed=0 total_issues=6
1798014900 checkpoint_saved number=#106 total_records=6
1798014900 issue_processed number=#106 classification_reused=false
```

`history --event run_started,run_completed` (exit `0`; recent list filtered, counts full-log):

```text
log: C:\Users\DELL\AppData\Local\Temp\opencode\ns-history-filter\log.jsonl
total_events: 14
count checkpoint_saved: 6
count issue_processed: 6
count run_completed: 1
count run_started: 1
recent (2):
1798015858 run_completed processed=6 reused=0 duplicates_recomputed=0 total_issues=6
1798015858 run_started source=fixture:\\?\C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
```

`history --state-dir $tmp\state --since 2023-11-14T22:15:00Z` (exit `0`; recent list filtered by inclusive cutoff, counts full-log):

```text
log: C:\Users\DELL\AppData\Local\Temp\ns-history-since\state\log.jsonl
total_events: 3
count rate_limited: 1
count run_completed: 1
count run_started: 1
recent (2):
1700002000 run_completed processed=3 reused=0 duplicates_recomputed=0 total_issues=3
1700001000 rate_limited cycle=1 status=403 requested_wait_ms=none wait_ms=100 capped=true message=slow down
```

`history --state-dir $tmp\state --until 2023-11-14T22:30:00Z` (exit `0`; inclusive upper cutoff, counts full-log):

```text
log: C:\Users\DELL\AppData\Local\Temp\ns-history-since\state\log.jsonl
total_events: 3
count rate_limited: 1
count run_completed: 1
count run_started: 1
recent (2):
1700001000 rate_limited cycle=1 status=403 requested_wait_ms=none wait_ms=100 capped=true message=slow down
1700000000 run_started source=fixture:log.json
```

`history --since 2023-11-14T22:05:00Z --until 2023-11-14T22:35:00Z --event rate_limited --json` (exit `0`; inclusive window):

```json
{
  "log_path": "C:\\Users\\DELL\\AppData\\Local\\Temp\\ns-history-since\\state\\log.jsonl",
  "total_events": 3,
  "counts": [
    {
      "event": "rate_limited",
      "count": 1
    },
    {
      "event": "run_completed",
      "count": 1
    },
    {
      "event": "run_started",
      "count": 1
    }
  ],
  "events": [
    {
      "event": "rate_limited",
      "timestamp": 1700001000,
      "summary": "cycle=1 status=403 requested_wait_ms=none wait_ms=100 capped=true message=slow down"
    }
  ]
}
```

`history --state-dir $tmp\state --search "SLOW DOWN"` (exit `0`; case-insensitive summary search, counts full-log):

```text
log: C:\Users\DELL\AppData\Local\Temp\ns-history-since\state\log.jsonl
total_events: 3
count rate_limited: 1
count run_completed: 1
count run_started: 1
recent (1):
1700001000 rate_limited cycle=1 status=403 requested_wait_ms=none wait_ms=100 capped=true message=slow down
```

`history --state-dir $tmp\log --cycle 2` (exit `0`; recent list limited to watch-cycle-2 events while full-log counts stay intact):

```text
log: C:\Users\DELL\AppData\Local\Temp\ns-history-cycle\log.jsonl
total_events: 8
count cycle_completed: 2
count cycle_started: 2
count issue_processed: 1
count rate_limited: 1
count run_completed: 1
count run_started: 1
recent (3):
1700000600 cycle_completed cycle=2 issues_fetched=0 processed=0 reused=0 duplicates_recomputed=0 not_modified=true
1700000500 rate_limited cycle=2 status=403 requested_wait_ms=5000 wait_ms=1000 capped=true message=slow down
1700000400 cycle_started cycle=2 source=fixture:log.json
```

`history --state-dir $tmp\state --exclude-event checkpoint_saved` (exit `0`; recent list omits checkpoint events while full-log counts stay intact):

```text
log: C:\Users\DELL\AppData\Local\Temp\ns-evidence-check\state\log.jsonl
total_events: 14
count checkpoint_saved: 6
count issue_processed: 6
count run_completed: 1
count run_started: 1
recent (8):
1798024821 run_completed processed=6 reused=0 duplicates_recomputed=0 total_issues=6
1798024821 issue_processed number=#106 classification_reused=false
1798024821 issue_processed number=#105 classification_reused=false
1798024821 issue_processed number=#104 classification_reused=false
1798024821 issue_processed number=#103 classification_reused=false
1798024821 issue_processed number=#102 classification_reused=false
1798024821 issue_processed number=#101 classification_reused=false
1798024821 run_started source=fixture:\\?\C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
```

`history --state-dir $tmp\state --issue 103` (exit `0`; recent list limited to issue-linked events while full-log counts stay intact):

```text
log: C:\Users\DELL\AppData\Local\Temp\ns-evidence-check\state\log.jsonl
total_events: 14
count checkpoint_saved: 6
count issue_processed: 6
count run_completed: 1
count run_started: 1
recent (2):
1798024821 checkpoint_saved number=#103 total_records=3
1798024821 issue_processed number=#103 classification_reused=false
```

`history --state-dir $tmp\state --exclude-issue 103 --limit 4` (exit `0`; issue-linked events for #103 omitted while full-log counts stay intact):

```text
log: C:\Users\DELL\AppData\Local\Temp\ns-evidence-check\state\log.jsonl
total_events: 14
count checkpoint_saved: 6
count issue_processed: 6
count run_completed: 1
count run_started: 1
recent (4):
1798024821 run_completed processed=6 reused=0 duplicates_recomputed=0 total_issues=6
1798024821 checkpoint_saved number=#106 total_records=6
1798024821 issue_processed number=#106 classification_reused=false
1798024821 checkpoint_saved number=#105 total_records=5
```

`history --state-dir $tmp\cycle --exclude-cycle 2` (exit `0`; watch-cycle-2 events omitted while full-log counts stay intact):

```text
log: C:\Users\DELL\AppData\Local\Temp\ns-history-cycle\log.jsonl
total_events: 8
count cycle_completed: 2
count cycle_started: 2
count issue_processed: 1
count rate_limited: 1
count run_completed: 1
count run_started: 1
recent (5):
1700001000 run_completed processed=1 reused=0 duplicates_recomputed=0 total_issues=1
1700000300 cycle_completed cycle=1 issues_fetched=1 processed=1 reused=0 duplicates_recomputed=0 not_modified=false
1700000200 issue_processed number=#101 classification_reused=false
1700000100 cycle_started cycle=1 source=fixture:log.json
1700000000 run_started source=fixture:log.json
```

`history --state-dir $tmp\state --exclude-search total_records --limit 3` (exit `0`; summary-matching events omitted while full-log counts stay intact):

```text
log: C:\Users\DELL\AppData\Local\Temp\ns-evidence-check\state\log.jsonl
total_events: 14
count checkpoint_saved: 6
count issue_processed: 6
count run_completed: 1
count run_started: 1
recent (3):
1798024821 run_completed processed=6 reused=0 duplicates_recomputed=0 total_issues=6
1798024821 issue_processed number=#106 classification_reused=false
1798024821 issue_processed number=#105 classification_reused=false
```

`history --since 2023-11-14T22:40:00Z --event run_completed --limit 1 --fail-on-event rate_limited` (exit `3`; gate still inspects full log):

```text
log: C:\Users\DELL\AppData\Local\Temp\ns-history-since\state\log.jsonl
total_events: 3
count rate_limited: 1
count run_completed: 1
count run_started: 1
recent (1):
1700002000 run_completed processed=3 reused=0 duplicates_recomputed=0 total_issues=3
```

`doctor --state-dir $tmp\missing --fail-on-warn` (exit `3`, warning output printed, missing directory not created):

```text
[ok] config: source=built-in defaults; min_confidence=0.60, duplicate_threshold=0.35, max_suggestions=3, report_formats=markdown,json, api_base=https://api.github.com, token_env=GITHUB_TOKEN
[ok] report_formats: valid (markdown,json)
[warn] state_dir: 'C:\Users\DELL\AppData\Local\Temp\ns-doctor-gate-warn\missing' does not exist yet (will be created on first run)
[ok] state: 'C:\Users\DELL\AppData\Local\Temp\ns-doctor-gate-warn\missing\state.json' not present yet (will be created on first run)
[ok] log: 'C:\Users\DELL\AppData\Local\Temp\ns-doctor-gate-warn\missing\log.jsonl' not present yet
[warn] credentials: env var 'GITHUB_TOKEN' is unset or blank (optional for public repos; lower rate limits apply)
```

`report --state-dir $tmp\state --out $tmp\out --check` (exit `0`, no files written).

```text
checked report files in 'C:\Users\DELL\AppData\Local\Temp\opencode\ns-refresh\out' (source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json)
files=2 match=2 missing=0 drift=0
  markdown: match (C:\Users\DELL\AppData\Local\Temp\opencode\ns-refresh\out\report.md)
  json: match (C:\Users\DELL\AppData\Local\Temp\opencode\ns-refresh\out\report.json)
```

`history --state-dir $tmp\state --fail-on-event run_completed --limit 1` (exit `3`, output still printed; gate checks full log):

```text
log: C:\Users\DELL\AppData\Local\Temp\opencode\ns-history-gate\log.jsonl
total_events: 14
count checkpoint_saved: 6
count issue_processed: 6
count run_completed: 1
count run_started: 1
recent (1):
1798017203 run_completed processed=6 reused=0 duplicates_recomputed=0 total_issues=6
```

`report --state-dir $tmp\state --out $tmp\out --check --json` (exit `0`, JSON-only output):

```json
{
  "out_dir": "C:\\Users\\DELL\\AppData\\Local\\Temp\\opencode\\ns-report-json\\out",
  "source": "fixture C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json",
  "files": [
    {
      "format": "markdown",
      "path": "C:\\Users\\DELL\\AppData\\Local\\Temp\\opencode\\ns-report-json\\out\\report.md",
      "status": "match"
    },
    {
      "format": "json",
      "path": "C:\\Users\\DELL\\AppData\\Local\\Temp\\opencode\\ns-report-json\\out\\report.json",
      "status": "match"
    }
  ],
  "all_match": true
}
```

(As documented, `--check` matches only when triage used the canonical absolute
fixture path; a relative `--fixture fixtures/issues.json` later regenerates the
`Source` label as an absolute path and is reported as drift.)

For `diff`, a temporary copy of the fixture with issue `#104` changed to
`"state": "closed"` was triaged into `$tmp\state2` (exit `0`:

`fetched 6 issue(s) ... suggested=3 needs_review=1 skipped=2 duplicate_suggestions=1`).
`diff --from $tmp\state --to $tmp\state2` (exit `0`) and
`diff --from $tmp\state --to $tmp\state2 --change changed --fail-on-change`
(exit `3`, same output printed first):

```text
from: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
to: fixture C:\Users\DELL\AppData\Local\Temp\opencode\ns-refresh\issues-modified.json
versions: from=schema_version:1 pipeline_version=rules-v1/dup-weighted-jaccard-v1 to=schema_version:1 pipeline_version=rules-v1/dup-weighted-jaccard-v1
issues: from=6 to=6
summary: added=0 removed=0 changed=1 unchanged=5
~ #104 changed: decision (title=README quickstart has the wrong binary name)
  decision: suggested -> skipped
```

Cleanup confirmation: `CLEANUP_DONE=True`.

---

## Historical: post-`0.2.0` initial operator smoke (PRs #21-#25, 176-test tree)

> **Historical capture:** This section records the initial post-`0.2.0` tree
> containing PRs #21-#25 (`init`, `report`, `list`, runbook, verification
> scripts) at 176 tests. The current unreleased tree is documented in the
> section above.

Captured on **2026-12-23** on Windows (PowerShell 5.1 + Git Bash) for the
post-`0.2.0` `main` tree containing PRs #21-#25 (`init`, `report`, `list`,
operations runbook, verification scripts), using the same local toolchain
(`rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1 (3acc79c0c 2026-11-05)`).

All generated runtime state/output directories were written outside the
repository under `C:\Users\DELL\AppData\Local\Temp\opencode\ns-post` and deleted
immediately after capture (`CLEANUP_DONE=True`). No generated runtime state is
committed.

### Automated checks (unreleased `main`)

| Command | Exit code | Summary |
| --- | --- | --- |
| `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check.ps1` | `0` | `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked`, and `cargo test --locked` all passed |
| `bash scripts/check.sh` (Git Bash) | `0` | Same four gates passed; all 176 tests passed |
| `bash -n scripts/check.sh` | `0` | Shell syntax clean |
| `bash scripts/check.sh --skip-tests` | `0` | fmt, clippy, and doc gates passed independently of the test run |

### `cargo test` breakdown (unreleased `main`)

| Test target | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Unit tests (`src/lib.rs`) | 75 | 0 | 0 |
| Binary unit tests (`src/main.rs`) | 0 | 0 | 0 |
| `tests/checkpoints.rs` | 4 | 0 | 0 |
| `tests/cli.rs` | 16 | 0 | 0 |
| `tests/config.rs` | 6 | 0 | 0 |
| `tests/edge_cases.rs` | 8 | 0 | 0 |
| `tests/fixtures.rs` | 4 | 0 | 0 |
| `tests/intake.rs` | 11 | 0 | 0 |
| `tests/llm.rs` | 3 | 0 | 0 |
| `tests/ops.rs` | 15 | 0 | 0 |
| `tests/perf.rs` | 6 | 0 | 0 |
| `tests/properties.rs` | 11 | 0 | 0 |
| `tests/snapshots.rs` | 5 | 0 | 0 |
| `tests/triage.rs` | 4 | 0 | 0 |
| `tests/verify_report.rs` | 4 | 0 | 0 |
| `tests/watch.rs` | 4 | 0 | 0 |
| Doc-tests (`night_shift`) | 0 | 0 | 0 |
| **Total** | **176** | **0** | **0** |

### Remote CI verification (unreleased `main`, 2026-12-23)

GitHub Actions CI on `main` run [`51270735517`](https://github.com/Ramya16-20/night-shift/actions/runs/51270735517) (commit `1e8d1fc`, post-release tree) completed with `success`; all jobs passed: `fmt, clippy, doc, test` (`check`), `test (ubuntu-latest)`, `test (windows-latest)`, `test (macos-latest)`, `MSRV (1.88.0)`, `Coverage (llvm-cov)`, and `cargo-deny`.

### Post-release operator command smoke (`init`, `report`, `list`, `explain`, `doctor`)

Run with `$bin = ".\target\debug\night-shift.exe"` and
`$tmp = "C:\Users\DELL\AppData\Local\Temp\opencode\ns-post"`:

```text
wrote configuration template to 'C:\Users\DELL\AppData\Local\Temp\opencode\ns-post\night-shift.toml'
INIT_EXIT=0
note: dry-run performs no GitHub writes
fetched 6 issue(s) from fixture fixtures/issues.json
processed=6 reused=0 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
TRIAGE_EXIT=0
regenerated report from 'C:\Users\DELL\AppData\Local\Temp\opencode\ns-post\state\state.json' (source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json)
issues=6 suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: C:\Users\DELL\AppData\Local\Temp\opencode\ns-post\regen\report.md
report json: C:\Users\DELL\AppData\Local\Temp\opencode\ns-post\regen\report.json
report csv: C:\Users\DELL\AppData\Local\Temp\opencode\ns-post\regen\report.csv
report html: C:\Users\DELL\AppData\Local\Temp\opencode\ns-post\regen\report.html
REPORT_EXIT=0
```

`list --decision skipped` (exit `0`):

```text
source: fixture C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json
issues: 6 (shown 1; suggested=4 needs_review=1 skipped=1)
#106   skipped      performance   0.78  dup=0  Triage run takes several minutes on large repositories
```

`list --json` (exit `0`) began with:

```json
{
  "source": "fixture C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json",
  "total_issues": 6,
  "shown": 6,
  "suggested": 4,
  "needs_review": 1,
  "skipped": 1,
  "issues": [
    {
      "number": 101,
      "decision": "suggested",
      "category": "bug",
```

`explain 105` (exit `0`) and `doctor --config <generated> --fixture fixtures/issues.json --state-dir <state>` (exit `0`) matched the previously captured `0.2.0` expectations (`source=<generated config>`, `state.json` valid with `issues=6`, `log.jsonl` valid with 14 events, `GITHUB_TOKEN` warn in fixture mode). Cleanup confirmed `CLEANUP_DONE=True`.

**Source-label note:** the original triage above was invoked with the relative
path `--fixture fixtures/issues.json`, while `report` reconstructs the `Source`
label from the canonical fingerprint stored in `state.json`. The regenerated
`report.md` therefore differs from the original only on its `Source` line
(`fixture <absolute path>` instead of `fixture fixtures/issues.json`), and
`report.json` differs only in the `source` field. The integration test
`report_regenerates_byte_identical_outputs_without_touching_state` passes an
absolute fixture path and verifies byte-identical `report.md`/`report.json`
outputs plus untouched `state.json`/`log.jsonl`.

---

## 0.2.0 verification (2026-12-23)

> **Historical capture (`v0.2.0` release):** This section records the `v0.2.0`
> release verification (`168` tests) prior to PRs #21-#25. The current
> unreleased tree is documented in the section above.

Captured on **2026-12-23** on Windows (PowerShell 5.1) for `night-shift 0.2.0`
using `rustc 1.100.1 (20ddd0171 2026-11-25)` and `cargo 1.100.1 (3acc79c0c 2026-11-05)`.

All generated runtime state/output directories were written outside the
repository under `C:\Users\DELL\AppData\Local\Temp\opencode\ns-release` and
deleted immediately after capture (`CLEANUP_DONE=True`). No generated runtime
state is committed.

### Automated checks (`0.2.0`)

Exact commands run with `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"` and
`$env:RUSTDOCFLAGS = "-D warnings"`:

| Command | Exit code | Summary |
| --- | --- | --- |
| `cargo check` | `0` | Updated `Cargo.lock` (`night-shift` `0.2.0`); finished cleanly |
| `cargo metadata --no-deps --format-version 1` | `0` | `name=night-shift`, `version=0.2.0`, `rust_version=1.88` |
| `cargo fmt --check` | `0` | Clean |
| `cargo clippy --all-targets -- -D warnings` | `0` | Finished with 0 warnings/errors |
| `cargo doc --no-deps` | `0` | Generated `target\doc\night_shift\index.html` with 0 warnings |
| `cargo test` | `0` | **168 passed; 0 failed; 0 ignored** |
| `cargo run --quiet -- --version` | `0` | `night-shift 0.2.0` |

### `cargo test` breakdown (`0.2.0`)

| Test target | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Unit tests (`src/lib.rs`) | 74 | 0 | 0 |
| Binary unit tests (`src/main.rs`) | 0 | 0 | 0 |
| `tests/checkpoints.rs` | 4 | 0 | 0 |
| `tests/cli.rs` | 16 | 0 | 0 |
| `tests/config.rs` | 6 | 0 | 0 |
| `tests/edge_cases.rs` | 8 | 0 | 0 |
| `tests/fixtures.rs` | 4 | 0 | 0 |
| `tests/intake.rs` | 11 | 0 | 0 |
| `tests/llm.rs` | 3 | 0 | 0 |
| `tests/ops.rs` | 8 | 0 | 0 |
| `tests/perf.rs` | 6 | 0 | 0 |
| `tests/properties.rs` | 11 | 0 | 0 |
| `tests/snapshots.rs` | 5 | 0 | 0 |
| `tests/triage.rs` | 4 | 0 | 0 |
| `tests/verify_report.rs` | 4 | 0 | 0 |
| `tests/watch.rs` | 4 | 0 | 0 |
| Doc-tests (`night_shift`) | 0 | 0 | 0 |
| **Total** | **168** | **0** | **0** |

### Fixture triage, resume, parallel, format, and ops checks (`0.2.0`)

Run using `$bin = ".\target\debug\night-shift.exe"` and
`$tmp = "C:\Users\DELL\AppData\Local\Temp\opencode\ns-release"`:

Clean triage (exit `0`):

```text
note: dry-run performs no GitHub writes
fetched 6 issue(s) from fixture fixtures/issues.json
processed=6 reused=0 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: C:\Users\DELL\AppData\Local\Temp\opencode\ns-release\clean\out\report.md
report json: C:\Users\DELL\AppData\Local\Temp\opencode\ns-release\clean\out\report.json
EXIT_CLEAN=0
```

Interrupted run with `--fail-after 2` (exit `75`):

```text
interrupted: simulated interruption after classifying 2 issue(s) (--fail-after 2) (processed=2 reused=0 duplicates_recomputed=0; state saved in 'C:\Users\DELL\AppData\Local\Temp\opencode\ns-release\resume')
EXIT_FAIL_AFTER=75
report.md exists: False
state.json exists: True
```

Resume from checkpoint (exit `0`):

```text
note: dry-run performs no GitHub writes
fetched 6 issue(s) from fixture fixtures/issues.json
processed=4 reused=2 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: C:\Users\DELL\AppData\Local\Temp\opencode\ns-release\resume\out\report.md
report json: C:\Users\DELL\AppData\Local\Temp\opencode\ns-release\resume\out\report.json
EXIT_RESUME=0
```

Idempotent replay (exit `0`):

```text
note: dry-run performs no GitHub writes
fetched 6 issue(s) from fixture fixtures/issues.json
processed=0 reused=6 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: C:\Users\DELL\AppData\Local\Temp\opencode\ns-release\resume\out\report.md
report json: C:\Users\DELL\AppData\Local\Temp\opencode\ns-release\resume\out\report.json
EXIT_REPLAY=0
```

Byte-for-byte determinism check (clean vs. interrupted + resumed + replayed, and clean vs. `--jobs 2`):

```text
report.md match: True (4C7622CB2797D577DE327B36A82F4646F1BE886707D56002CE03E453EA4E5FFE)
report.json match: True (0B07196D33938660BC9E5D8D6573E7FCD9D9C6FECFEFF431B3EB8065452C459D)
report.md jobs2 match: True (4C7622CB2797D577DE327B36A82F4646F1BE886707D56002CE03E453EA4E5FFE)
report.json jobs2 match: True (0B07196D33938660BC9E5D8D6573E7FCD9D9C6FECFEFF431B3EB8065452C459D)
```

All report formats (`--format markdown,json,csv,html`, exit `0`):

```text
report.csv    1043 bytes
report.html  19025 bytes
report.json   8698 bytes
report.md     3664 bytes
```

`doctor --fixture fixtures/issues.json --state-dir $tmp\clean` (exit `0`):

```text
[ok] config: source=built-in defaults; min_confidence=0.60, duplicate_threshold=0.35, max_suggestions=3, report_formats=markdown,json, api_base=https://api.github.com, token_env=GITHUB_TOKEN
[ok] report_formats: valid (markdown,json)
[ok] state_dir: 'C:\Users\DELL\AppData\Local\Temp\opencode\ns-release\clean' exists and is writable
[ok] state: 'C:\Users\DELL\AppData\Local\Temp\opencode\ns-release\clean\state.json' valid (schema_version=1, pipeline_version=rules-v1/dup-weighted-jaccard-v1, source=fixture:\\?\C:\Users\DELL\OneDrive\Desktop\Night Shift\fixtures\issues.json, issues=6, source matches)
[ok] log: 'C:\Users\DELL\AppData\Local\Temp\opencode\ns-release\clean\log.jsonl' valid (14 event(s))
[warn] credentials: env var 'GITHUB_TOKEN' is unset or blank (optional; not required in fixture mode)
EXIT_DOCTOR=0
```

`explain 105 --state-dir $tmp\clean` (exit `0`):

```text
Issue #105: It broke again
State: open
URL: https://github.com/example/night-shift/issues/105
Decision: needs_review
Category: unknown (confidence: 0.17)
Evidence: none
Duplicate suggestions: none
Review reasons:
  - classification confidence 0.17 is below minimum threshold 0.60
  - classification category is unknown
  - classification has no evidence citations
Hashes: content=b01a42d06aaa basis=943bb694956c
EXIT_EXPLAIN=0
```

`completions bash` (exit `0`):

```text
EXIT_COMPLETIONS=0
completions bash lines: 288 bytes: 9772
```

Cleanup confirmation:

```text
CLEANUP_DONE=True
```

### Benchmark reference

Synthetic dense-vocabulary `DuplicateIndex` benchmark results were measured on
**2026-12-23** with `cargo run --release --example benchmark -- <N>` (1,000 to
10,000 issues; ~24x faster than brute-force reference at `N = 1,000` with
identical suggestions). See [`PERFORMANCE.md`](PERFORMANCE.md) for the full
table and environment details.

### Remote CI and `v0.2.0` release verification (2026-12-23)

GitHub Actions runs observed via the GitHub REST API:

| Workflow | Trigger / ref | Run | Status |
| --- | --- | --- | --- |
| CI | `push` `main` (commit `bd4fd81`) | [`51258410971`](https://github.com/Ramya16-20/night-shift/actions/runs/51258410971) | `completed/success` — `check`, `test-matrix` (Linux/Windows/macOS), `msrv` (`1.88.0`), `coverage`, `deny` |
| Release | `push` tag `v0.2.0` | [`51257709373`](https://github.com/Ramya16-20/night-shift/actions/runs/51257709373) | `completed/success` — all four builds + `Publish GitHub Release` |

The published [v0.2.0 GitHub Release](https://github.com/Ramya16-20/night-shift/releases/tag/v0.2.0) contains:

```text
night-shift-0.2.0-aarch64-apple-darwin.tar.gz
night-shift-0.2.0-x86_64-apple-darwin.tar.gz
night-shift-0.2.0-x86_64-pc-windows-msvc.zip
night-shift-0.2.0-x86_64-unknown-linux-gnu.tar.gz
SHA256SUMS-aarch64-apple-darwin.txt
SHA256SUMS-x86_64-apple-darwin.txt
SHA256SUMS-x86_64-pc-windows-msvc.txt
SHA256SUMS-x86_64-unknown-linux-gnu.txt
```

### Items not executed / pending (`0.2.0`)

- **Omega SDK adapter / Tirion build**: native pure-Rust checkpoints/stages are implemented; external specs are unavailable.
- **SonarQube scan**: scanner/server unavailable; Rust analyzer support unverified.
- **Real six-hour wall-clock watch run**: verified only via short fixture runs and fake-clock unit tests.
- **Live LLM API call**: LLM classifier verified offline with a fake transport only.
- **Local MSRV `1.88.0` / `cargo-deny` / `cargo-llvm-cov`**: tools not installed on the local Windows machine; verified by the GitHub Actions `msrv`, `deny`, and `coverage` jobs above.
- **`cargo-audit`**: not run as a separate tool; CI runs `cargo-deny` `[advisories]` instead.

---

## Historical: 0.1.0 baseline capture (2026-12-22)

> **Historical capture (2026-12-22):** This log captures the Issue 07 baseline
> (`82` tests) prior to PRs #11-#16. See the verification sections above for
> current results.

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
