# 0007. Offline operator commands and exit-code gates

- **Status:** Accepted
- **Date:** 2026-12-23

## Context

After a triage run, operators and CI pipelines need to inspect saved checkpoint
state, regenerate reports deterministically, compare snapshots, and enforce
simple policy gates without refetching GitHub or mutating stored state. A mix
of interactive text output, machine-readable JSON, and ad-hoc exit codes would
make automation brittle and risk accidental writes or network calls.

## Decision

Provide post-release operator subcommands that are offline and read-only with
respect to `state.json` and `log.jsonl`, and never contact GitHub:

- `report` regenerates deterministic reports from `state.json` (writing only
  selected report files under `--out`); `report --check` compares expected
  bytes with existing files without creating directories or writing, prints
  per-format `match`/`missing`/`drift` status, and supports `--json`.
- `list` inspects stored decisions with filters (`--decision`, `--category`,
  `--search`, `--label`, `--limit`, `--min-confidence`, `--max-confidence`, `--with-evidence`,
  `--without-evidence`, `--with-reasons`, `--without-reasons`, `--min-reasons`, `--max-reasons`, `--with-duplicates`,
  `--without-duplicates`, `--min-duplicates`, `--max-duplicates`), ordering
  (`--sort number|confidence|duplicates|decision`, `--reverse`), and JSON/CSV output while always
  reporting full-snapshot decision counts.
- `stats` summarizes decisions, categories, evidence, duplicates, and review
  reasons; `diff --from <DIR> --to <DIR>` compares two snapshots; `config`
  prints validated effective configuration; `verify-state` recomputes content
  hashes and the ordered basis-hash chain (with `--strict` requiring stored
  payloads); `history` summarizes `log.jsonl` event counts and recent events
  (with `--event`, `--exclude-event`, `--since`, `--until`, `--search`, `--exclude-search`, `--issue`, `--exclude-issue`, `--cycle`, `--exclude-cycle`, `--limit`, and `--json`). `init` writes a starter config
  file when explicitly requested, and `doctor` checks readiness.

Policy gates print normal output first and then exit with code `3`:
`stats --fail-if-needs-review`, `stats --fail-if-empty`, `stats --fail-if-missing-evidence`,
`stats --fail-if-duplicates`, `stats --fail-if-review-reasons`,
`stats --fail-if-skipped`,
`diff --fail-on-change`, `report --check`, `history --fail-on-event`, and
`doctor --fail-on-warn` (warnings only; fatal checks still exit `1`).
Runtime, validation, incompatible-state, and integrity failures exit `1`
(`verify-state` prints its report before exiting `1` on integrity errors);
CLI misuse exits `2`; simulated interruption via `--fail-after` exits `75`.

## Consequences

- CI can gate on review need, empty snapshots, snapshot drift, report drift, or
  unexpected log events using a single documented exit code (`3`).
- All operator commands can be exercised in offline tests and reused against
  saved fixtures or workspace state without network access.
- Default triage behavior, reports, and state remain byte-identical; the new
  commands only observe existing state and logs, except for explicitly
  requested report regeneration and starter-config writes.
