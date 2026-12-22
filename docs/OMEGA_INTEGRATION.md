# Omega and Tirion Integration Status

## What is implemented natively (Issue 05)

No verified Omega SDK or Tirion build specification is available in this
environment. Night Shift does **not** fake an Omega SDK integration or introduce
non-Rust code.

Instead, Issue 05 implements the equivalent durable workflow behavior natively
in pure Rust:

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

## What remains pending

- **External Omega SDK adapter**: Connecting `stage_intake`, `stage_classify`,
  `stage_duplicates`, `stage_verify`, and `stage_report` to an official Omega
  Rust SDK/runtime once verified API documentation is provided.
- **Tirion build integration**: Configuring Tirion build definitions once
  official Tirion specs and environment support are available.
