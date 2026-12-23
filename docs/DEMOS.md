# Night Shift Demos

> **Historical capture (2026-12-22):** The outputs below were captured prior to
> PRs #11-#16 (when the default report formats were `markdown` and `json` only,
> at `night-shift 0.1.0`). For `0.2.0` verification evidence, CLI usage,
> architecture, benchmarks, and CI/release workflows, see
> [`EVIDENCE.md`](EVIDENCE.md), [`../README.md`](../README.md),
> [`ARCHITECTURE.md`](ARCHITECTURE.md), [`PERFORMANCE.md`](PERFORMANCE.md),
> and [`CI_CD.md`](CI_CD.md).

All command outputs below were genuinely captured on Windows (PowerShell 5.1)
from the current debug build (`target\debug\night-shift.exe`, `night-shift 0.1.0`)
using the bundled offline fixture (`fixtures/issues.json`) and a temporary state
directory (`.night-shift-demo`, removed after the run and never committed).

## Prerequisites (PowerShell)

If Cargo is not on `PATH`:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build
$bin = ".\target\debug\night-shift.exe"
```

## 1. Clean fixture triage

```powershell
Remove-Item -Recurse -Force .night-shift-demo -ErrorAction SilentlyContinue
& $bin triage --fixture fixtures/issues.json --state-dir .night-shift-demo/clean --out .night-shift-demo/clean/out --dry-run
Write-Host "EXIT_CODE=$LASTEXITCODE"
```

Captured output:

```text
note: dry-run performs no GitHub writes
fetched 6 issue(s) from fixture fixtures/issues.json
processed=6 reused=0 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: .night-shift-demo/clean/out\report.md
report json: .night-shift-demo/clean/out\report.json
EXIT_CODE=0
```

## 2. Interrupted run (`--fail-after 2`)

```powershell
& $bin triage --fixture fixtures/issues.json --state-dir .night-shift-demo/resume --out .night-shift-demo/resume/out --fail-after 2 --dry-run
Write-Host "EXIT_CODE=$LASTEXITCODE"
Write-Host "report.md exists: $(Test-Path .night-shift-demo/resume/out/report.md)"
Write-Host "state.json exists: $(Test-Path .night-shift-demo/resume/state.json)"
```

Captured output:

```text
interrupted: simulated interruption after classifying 2 issue(s) (--fail-after 2) (processed=2 reused=0 duplicates_recomputed=0; state saved in '.night-shift-demo/resume')
EXIT_CODE=75
report.md exists: False
state.json exists: True
```

The checkpoint snapshot is saved after issues `#101` and `#102`, no final
report is written, and the process exits with code `75`.

## 3. Resume from checkpoint

```powershell
& $bin triage --fixture fixtures/issues.json --state-dir .night-shift-demo/resume --out .night-shift-demo/resume/out --dry-run
Write-Host "EXIT_CODE=$LASTEXITCODE"
```

Captured output:

```text
note: dry-run performs no GitHub writes
fetched 6 issue(s) from fixture fixtures/issues.json
processed=4 reused=2 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: .night-shift-demo/resume/out\report.md
report json: .night-shift-demo/resume/out\report.json
EXIT_CODE=0
```

Only the remaining 4 issues (`#103` through `#106`) are classified; `#101` and `#102`
are reused from `state.json`.

## 4. Idempotent rerun

```powershell
& $bin triage --fixture fixtures/issues.json --state-dir .night-shift-demo/resume --out .night-shift-demo/resume/out --dry-run
Write-Host "EXIT_CODE=$LASTEXITCODE"
```

Captured output:

```text
note: dry-run performs no GitHub writes
fetched 6 issue(s) from fixture fixtures/issues.json
processed=0 reused=6 duplicates_recomputed=0
suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: .night-shift-demo/resume/out\report.md
report json: .night-shift-demo/resume/out\report.json
EXIT_CODE=0
```

## 5. Byte-for-byte comparison against clean run

```powershell
$h1 = (Get-FileHash .night-shift-demo/clean/out/report.md -Algorithm SHA256).Hash
$h2 = (Get-FileHash .night-shift-demo/resume/out/report.md -Algorithm SHA256).Hash
$h3 = (Get-FileHash .night-shift-demo/clean/out/report.json -Algorithm SHA256).Hash
$h4 = (Get-FileHash .night-shift-demo/resume/out/report.json -Algorithm SHA256).Hash
Write-Host "report.md match: $($h1 -eq $h2) ($h1)"
Write-Host "report.json match: $($h3 -eq $h4) ($h3)"
```

Captured output:

```text
report.md match: True (4C7622CB2797D577DE327B36A82F4646F1BE886707D56002CE03E453EA4E5FFE)
report.json match: True (0B07196D33938660BC9E5D8D6573E7FCD9D9C6FECFEFF431B3EB8065452C459D)
```

## 6. Report and run-log inspection

```powershell
Get-Content .night-shift-demo/resume/out/report.md
```

Captured output:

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

### #103 Add CSV export for the morning report
- Issue: https://github.com/example/night-shift/issues/103
- Proposed label/category: `enhancement` (confidence: 0.84)
- Evidence:
  - [#103](https://github.com/example/night-shift/issues/103) `labels`: "enhancement"
  - [#103](https://github.com/example/night-shift/issues/103) `title`: "Add"
  - [#103](https://github.com/example/night-shift/issues/103) `title`: "export"
  - [#103](https://github.com/example/night-shift/issues/103) `body`: "would help"

### #104 README quickstart has the wrong binary name
- Issue: https://github.com/example/night-shift/issues/104
- Proposed label/category: `documentation` (confidence: 0.79)
- Evidence:
  - [#104](https://github.com/example/night-shift/issues/104) `labels`: "documentation"
  - [#104](https://github.com/example/night-shift/issues/104) `title`: "README"
  - [#104](https://github.com/example/night-shift/issues/104) `title`: "quickstart"
  - [#104](https://github.com/example/night-shift/issues/104) `body`: "quickstart"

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

Run log (`.night-shift-demo/resume/log.jsonl`):

```powershell
Get-Content .night-shift-demo/resume/log.jsonl
```

Captured output:

```jsonl
{"event":"run_started","timestamp":1797954973,"source":"fixture:\\\\?\\C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json"}
{"event":"issue_processed","timestamp":1797954973,"number":101,"classification_reused":false}
{"event":"checkpoint_saved","timestamp":1797954973,"number":101,"total_records":1}
{"event":"issue_processed","timestamp":1797954973,"number":102,"classification_reused":false}
{"event":"checkpoint_saved","timestamp":1797954973,"number":102,"total_records":2}
{"event":"run_interrupted","timestamp":1797954973,"processed":2,"reused":0,"reason":"simulated interruption after classifying 2 issue(s) (--fail-after 2)"}
{"event":"run_started","timestamp":1797954973,"source":"fixture:\\\\?\\C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json"}
{"event":"run_resumed","timestamp":1797954973,"source":"fixture:\\\\?\\C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json","existing_records":2}
{"event":"issue_processed","timestamp":1797954973,"number":103,"classification_reused":false}
{"event":"checkpoint_saved","timestamp":1797954973,"number":103,"total_records":3}
{"event":"issue_processed","timestamp":1797954973,"number":104,"classification_reused":false}
{"event":"checkpoint_saved","timestamp":1797954973,"number":104,"total_records":4}
{"event":"issue_processed","timestamp":1797954973,"number":105,"classification_reused":false}
{"event":"checkpoint_saved","timestamp":1797954973,"number":105,"total_records":5}
{"event":"issue_processed","timestamp":1797954973,"number":106,"classification_reused":false}
{"event":"checkpoint_saved","timestamp":1797954973,"number":106,"total_records":6}
{"event":"run_completed","timestamp":1797954973,"processed":4,"reused":2,"duplicates_recomputed":0,"total_issues":6}
{"event":"run_started","timestamp":1797954974,"source":"fixture:\\\\?\\C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json"}
{"event":"run_resumed","timestamp":1797954974,"source":"fixture:\\\\?\\C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json","existing_records":6}
{"event":"run_completed","timestamp":1797954974,"processed":0,"reused":6,"duplicates_recomputed":0,"total_issues":6}
```

## 7. Short watch-mode smoke demo (2 cycles)

```powershell
& $bin triage --fixture fixtures/issues.json --watch --interval 10ms --cycles 2 --state-dir .night-shift-demo/watch --out .night-shift-demo/watch/out --dry-run
Write-Host "EXIT_CODE=$LASTEXITCODE"
Get-Content .night-shift-demo/watch/log.jsonl | Select-String -Pattern '"event":"cycle_'
```

Captured output:

```text
note: dry-run performs no GitHub writes
watch completed (cycles_completed) for fixture fixtures/issues.json
cycles=2 processed=6 reused=6 duplicates_recomputed=0 rate_limit_retries=0 elapsed_ms=213
last_issues_fetched=6 suggested=4 needs_review=1 skipped=1 duplicate_suggestions=1
report markdown: .night-shift-demo/watch/out\report.md
report json: .night-shift-demo/watch/out\report.json
EXIT_CODE=0

{"event":"cycle_started","timestamp":1797954975,"cycle":1,"source":"fixture:\\\\?\\C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json"}
{"event":"cycle_completed","timestamp":1797954975,"cycle":1,"issues_fetched":6,"processed":6,"reused":0,"duplicates_recomputed":0,"not_modified":false}
{"event":"cycle_started","timestamp":1797954975,"cycle":2,"source":"fixture:\\\\?\\C:\\Users\\DELL\\OneDrive\\Desktop\\Night Shift\\fixtures\\issues.json"}
{"event":"cycle_completed","timestamp":1797954975,"cycle":2,"issues_fetched":6,"processed":0,"reused":6,"duplicates_recomputed":0,"not_modified":false}
```

Clean up the temporary demo directory when finished:

```powershell
Remove-Item -Recurse -Force .night-shift-demo -ErrorAction SilentlyContinue
```

## 8. Six-hour overnight watch command

Offline fixture harness command:

```powershell
night-shift triage --fixture fixtures/issues.json --watch --interval 60s --duration 6h --state-dir .night-shift
```

For a live GitHub repository (read-only), replace `--fixture fixtures/issues.json`
with `--repo owner/name` (optionally setting `GITHUB_TOKEN` in the environment).
Logs are appended to `.night-shift/log.jsonl`, checkpoints are saved atomically
to `.night-shift/state.json`, and reports are regenerated in `.night-shift/out/`.

> **Pending:** No real six-hour wall-clock run or live-repository overnight log
> has been executed yet (requires a real overnight session and, for a live
> repo, GitHub credentials). The watch loop harness above is verified only via
> short fixture runs and fake-clock unit tests.
