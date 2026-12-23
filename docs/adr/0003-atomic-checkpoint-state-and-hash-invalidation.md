# 0003. Atomic checkpoint state and hash invalidation

- **Status:** Accepted
- **Date:** 2026-12-23

## Context

Overnight runs can be interrupted by process crashes, rate limits, user
cancellation, or simulated fault injection (`--fail-after`). Restarting from
scratch wastes work and risks inconsistent reports if configuration or source
data changed between runs.

## Decision

Persist durable state in two files inside `--state-dir` (`src/state.rs`):

- `state.json`: written atomically via temp file in the same directory -> flush
  -> `sync_all` -> rename. Tracks `schema_version` (`1`), `pipeline_version`,
  canonical `source` fingerprint, `cursor`, `etag`, and per-issue records.
- `log.jsonl`: append-only JSON Lines event log with Unix epoch timestamps.

Each issue record stores a SHA-256 `content_hash` and a `basis_hash` over all
strictly earlier `(number, content_hash)` pairs. Unchanged issues reuse stored
classifications and duplicate outcomes; earlier-issue edits reuse stored
classifications and recompute only duplicates and verification. Non-default
triage settings append `/cfg-<16-hex>` to `pipeline_version`, and incompatible
state fails cleanly with exit code `1`.

## Consequences

- Crashes or `--fail-after` interruptions (exit `75`) never leave a partially
  written `state.json`.
- Resume avoids redundant classification, and idempotent reruns perform zero
  duplicate work.
- Changing source, schema, or triage rules never silently mixes stale outcomes;
  users must supply a fresh `--state-dir`.
