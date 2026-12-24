# Omega and Tirion Integration Status

Night Shift's triage core is a read-only Rust CLI. The Node.js orchestration wrapper in
[`integrations/omega/`](../integrations/omega/) built on the official Future AGI
packages (`@future-agi/omega-core`, `@future-agi/omega-sdk`,
`@future-agi/omega-memory` `1.9.0`). The wrapper never writes to GitHub and does
not move triage logic out of Rust.

## 1. Native durable workflow (Issue 05)

The Rust binary provides the durable behavior and remains the single source of
truth for classifications, duplicate detection, citation verification, reports,
state, and exit codes:

- **Explicit pipeline stages (`src/pipeline.rs`)**:
  `intake -> classify -> duplicates -> verify -> report` are exposed as separate
  functions (`stage_intake`, `stage_classify`, `stage_duplicates`,
  `stage_verify`, `stage_report`) plus the checkpointed coordinator
  (`run_pipeline` / `run_with_source`).
- **Durable checkpoint snapshot (`state.json` via `src/state.rs`)**:
  Stores `schema_version`, `pipeline_version`, canonical `source` fingerprint,
  `cursor`, `etag`, and per-issue records (`number`, `content_hash`,
  `basis_hash`, `classification`, `duplicate_suggestions`, and verified
  outcome). Written atomically via temp file in the same directory -> flush ->
  `sync_all` -> rename.
- **Append-only run log (`log.jsonl` via `src/state.rs`)**:
  Records structured JSON Lines events (`run_started`, `run_resumed`,
  `issue_processed`, `checkpoint_saved`, `run_interrupted`, `run_completed`)
  with Unix epoch timestamps.
- **Restart/resume and idempotent replay**:
  Unchanged issues with an unchanged earlier-issue basis reuse stored results
  with zero classifier calls and zero duplicate recomputation. Earlier-issue
  changes invalidate only the duplicate basis for later issues, reusing stored
  classifications.
- **Fault injection (`--fail-after <N>`)**:
  Demo/test-only CLI flag that stops cleanly with exit code `75` after saving
  checkpoints for `N` newly classified issues without writing final reports.

## 2. Omega orchestration wrapper (`integrations/omega/`)

`integrations/omega/` is a small, dependency-pinned Node.js project (`"type":
"module"`, Node 22.18+, verified on Node `24.21.0`/npm `11.19.0`). Its files:

| File | Purpose |
| --- | --- |
| `package.json`, `package-lock.json` | Pins `@future-agi/omega-core`, `@future-agi/omega-sdk`, and `@future-agi/omega-memory` at `1.9.0` |
| `workflow.mjs` | Defines the Omega workflow, registers Night Shift tools, wires the Codex subagent, and saves checkpoints |
| `run.mjs` | CLI entry point for a fresh run or `--resume` from `checkpoint.json` |
| `demo-crash.mjs` | Starts the workflow, terminates it at the start of the morning-brief step, then resumes it in a new process |

### Workflow

The Omega workflow (`night-shift-omega-workflow`) runs these durable steps:

1. `triage` — tool `night_shift_triage` spawns `night-shift triage --dry-run`
   against the JSON fixture and writes `report.json` and `report.md`.
2. `verify` — tool `night_shift_verify_state` spawns
   `night-shift verify-state`.
3. `stats` — tool `night_shift_stats` spawns `night-shift stats`.
4. `morning_brief` — with `--codex`, Omega supervises a Codex CLI
   worker through Omega's `CommandSubagentRunner` + `LocalSandbox` in
   **read-only** sandbox mode. It receives Rust command output and an excerpt
   of the report, which may contain fixture issue text. The default is a
   deterministic offline brief. The Rust reports are authoritative.
5. `final` — outputs the morning handover.

The Rust binary is resolved from `NIGHT_SHIFT_BIN` or the newest local
`target/{debug,release}/night-shift[.exe]`; the Codex binary can be overridden
with `OMEGA_CODEX_BIN`.

### Checkpoints and timestamped logs

`checkpointSaver()` in `workflow.mjs` listens to Omega `AgentWorkflowRunner`
events and writes under the selected run directory (default `runs/omega`):

- `run.log` — JSON Lines with ISO-8601 UTC timestamps for every workflow event,
  plus explicit `omega_run_started`, `omega_resume_requested`,
  `omega_resume_completed`, and error markers.
- `checkpoint.json` — atomically replaced (temp file + rename) after every
  `workflow.checkpointed` event; holds the workflow run id, Omega checkpoint
  (including completed/next nodes and state), and `savedAt`.
- `checkpoints.jsonl` — append-only checkpoint history.
- `last-result.json` — final workflow status, output, and step names.
- `state/`, `out/` — Rust state and reports.

To run:

```sh
cargo build --locked
cd integrations/omega
npm ci
npm run triage
npm run crash-demo
npm run crash-demo -- --codex
```

Each new run needs a fresh `--run-dir`; interrupted runs accept `--resume`
with their existing directory. The demo always creates its own directory.
See [`integrations/omega/.env.example`](../integrations/omega/.env.example)
for optional binary overrides.

### Watch a repository

From `integrations/omega/`, this starts a six-hour read-only watch against a
public repository and checks for changes about once a minute:

```sh
npm run triage -- --repo owner/name --run-dir ../../runs/omega-overnight --watch-seconds 21600 --interval-seconds 60
```

Omit `--repo` to watch the bundled fixture offline. Rust records timestamped
`cycle_started` and `cycle_completed` events in the run directory's
`state/log.jsonl`; Omega records the start, step transitions and final outcome
in `run.log`. After the watch, Omega verifies state and writes the handover.
If the watch step is interrupted, resume starts a fresh watch window using
the saved Rust state; only a continuous completed run demonstrates six hours
of uninterrupted execution.

The short fixture smoke run reused all six decisions on subsequent cycles.
A separate live smoke run against `Ramya16-20/night-shift` reused all seven
decisions on its second cycle. A later live watch stopped on a truncated gzip
response from GitHub; that session is not six-hour evidence.

### Verified pull-the-plug evidence (2026-12-23)

The timestamped capture is in [`runs/omega-demo/`](../runs/omega-demo/):

| File | Contents |
| --- | --- |
| `crash-demo.log` | Timestamped test driver log, including `SIGKILL`, resume, step counts, and `pull-the-plug verification=PASS` |
| `checkpoints.jsonl` | Checkpoint progression history |

Full results and state are generated locally by the commands above.

Observed results from that run:

- Worker was killed with **`SIGKILL`** (`exit code=null signal=SIGKILL`) after the
  checkpoint with `completed=[input, triage, verify, stats]`,
  `next=[morning_brief]` was saved.
- `node run.mjs --resume` completed with `status=succeeded` and steps
  `input, triage, verify, stats, morning_brief, final`.
- Only **2** workflow steps started after resume (`morning_brief` and `final`).
- The Rust state log still contained exactly **6** `issue_processed` events
  (not 12), proving triage was not repeated.
- Final brief source was `omega-command-subagent:codex`.
- The run triggers Omega's `OMEGA_WORKFLOW_TOOL_JOURNAL_ABSENT` warning because
  no durable tool journal is configured; after resuming, completed tool steps
  are restored from the checkpoint and not re-executed (verified by the step
  and `issue_processed` counts above).

## 3. Tirion build contribution

Tirion CLI `0.6.0.998` edited `integrations/omega/run.mjs` to reject options
that would otherwise be ignored on resume. The edit succeeded and was
verified independently after the session timed out. See
[`EVIDENCE.md`](EVIDENCE.md#tirion-build-session-2026-12-23).

## Hackathon submission checklist (honest status)

The [WeMakeDevs Night Shift hackathon](https://www.wemakedevs.org/hackathons/nightshift)
requires all of the following to qualify:

| Requirement | Current status |
| --- | --- |
| Public GitHub repository with README and run instructions | **Complete** |
| Working read-only overnight triage agents with morning report | **Complete** (Rust triage pipeline + Omega/Codex morning handover) |
| Pull-the-plug restart/resume demonstration | **Complete** (native `--fail-after` resume/replay **and** real Omega `SIGKILL` resume in `runs/omega-demo/`) |
| Tirion build | Verified contribution: resume-argument validation |
| Agents running on Omega | **Complete for short runs** — official Omega SDK workflow + supervised Codex subagent; not a 6-hour run |
| Real unattended ≥6-hour run with timestamped log | **Pending** — requires real wall-clock time; never fabricated |
| SonarQube Cloud quality gate on `main` | [Passed](https://sonarcloud.io/project/overview?id=Ramya16-20_night-shift) on `28b8b70` |
| Demo video ≤3 minutes | [2:33 YouTube demo](https://youtu.be/40BZ08bzE6s) with Tirion's patch, the fixture run, and the Omega restart |
| Tirion/Omega feedback form and project submission | The submission requires a six-hour log; the short demo does not qualify. |
