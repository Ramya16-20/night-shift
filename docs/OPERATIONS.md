# Operations runbook

This runbook covers day-to-day operation of `night-shift` for an overnight or scheduled
read-only triage workflow. Night Shift never writes to GitHub: it fetches issues, classifies
them, suggests duplicates, verifies evidence, and writes deterministic reports for human
review.

For the configuration schema and validation rules see [`CONFIGURATION.md`](CONFIGURATION.md).
For the pipeline and state-file contracts see [`ARCHITECTURE.md`](ARCHITECTURE.md).

## Standard workflow

All commands are read-only with respect to GitHub. `--dry-run` is the expected mode for
every command below.

1. **Bootstrap configuration** (optional; defaults work without a config file):

   ```sh
   night-shift init
   night-shift doctor --state-dir .night-shift
   ```

   `init` writes `night-shift.toml` (or `--output <PATH>`) from the bundled example, creating
   parent directories. It refuses to overwrite an existing file unless `--force` is passed.

2. **Run triage** on a fixture or repository:

   ```sh
   night-shift triage --fixture fixtures/issues.json --dry-run
   night-shift triage --repo owner/name --dry-run
   ```

   Default outputs: `report.md` and `report.json` under `--out` (`.night-shift/out`), with
   `state.json` and `log.jsonl` under `--state-dir` (`.night-shift`).

3. **Review decisions** without re-fetching:

   ```sh
   night-shift list --state-dir .night-shift
   night-shift stats --state-dir .night-shift
   night-shift diff --from .night-shift-before --to .night-shift
   night-shift config --json
   night-shift verify-state --state-dir .night-shift
   night-shift history --state-dir .night-shift --limit 10
   night-shift explain 101 --state-dir .night-shift
   ```

4. **Regenerate reports** after review or for a different format selection:

   ```sh
   night-shift report --state-dir .night-shift --out .night-shift/out --format markdown,json,csv,html
   ```

   `report` is strictly offline: it reconstructs the morning report from saved `state.json`
   payloads without fetching, reclassifying, or modifying `state.json` / `log.jsonl`. The
   `Source` line is rebuilt from the canonical stored fingerprint (`fixture <absolute path>`
   or `github <owner/name>`), so relative `--fixture` runs are normalized to their absolute
   path while GitHub sources and absolute fixture paths reproduce the original report bytes.

## Configuration precedence

Resolution order is **CLI flags > config file > built-in defaults**.

- `--config <PATH>` must point to an existing, valid TOML file.
- Without `--config`, `night-shift.toml` in the current working directory is loaded if present.
- Unknown keys and invalid values fail with exit code `1`.
- `--format` overrides `[report].formats`; `--jobs` overrides `[performance].jobs`.

Keep credentials in environment variables (`GITHUB_TOKEN`, or the variable named by
`github.token_env`; `OPENAI_API_KEY`, or `classifier.llm.api_key_env`). Never place tokens
in `night-shift.toml`, reports, commit history, or shell logs.

## Interruptions and resume

`--fail-after <N>` saves checkpoints and exits `75` after classifying `N` new issues. It is
intended for fault-injection testing and demonstrates resume behavior:

```sh
night-shift triage --fixture fixtures/issues.json --fail-after 2 --dry-run
night-shift triage --fixture fixtures/issues.json --dry-run
```

Re-running with the same `--state-dir` reuses verified outcomes via `content_hash` and
`basis_hash`, and completes the run. A further replay with no input changes is idempotent:
no new classifications are performed and reports remain byte-identical. Do not delete
`state.json` or `log.jsonl` if you need to resume an interrupted run.

`state.json` is replaced atomically (temp file in the same directory, `fsync`, rename), so
a crash during a write must leave either the previous or the new complete snapshot. If
someone reports a partial state file, check for stray `state.json.tmp*` files and inspect
`log.jsonl` for the last completed event before restarting.

## Watch / overnight mode

```sh
night-shift triage --repo owner/name --watch --interval 60s --duration 6h --dry-run
```

- `--watch` polls until `--cycles`, `--duration`, or Ctrl+C.
- `--interval` accepts `ms`, `s`, `m`, `h`, or plain seconds.
- The saved cursor/ETag is reused between cycles; unchanged GitHub responses (`304`) do not
  create new report content.
- Rate limits (`403`/`429`) are handled with bounded retry/backoff; check `log.jsonl` events
  and the next run's output if a cycle is delayed.
- `--fail-after` applies to watch cycles as well; when the limit is reached the run checkpoints
  and exits `75`. For normal overnight runs, leave `--fail-after` unset and stop with Ctrl+C.



## Exit codes

| Code | Meaning |
| ---: | --- |
| `0` | Success, including `doctor` with only `warn` checks. |
| `1` | Runtime, intake, config validation, incompatible/missing state, report regeneration error, missing `explain` issue, or `doctor` failure. |
| `2` | CLI misuse (unknown flag, invalid enum/duration/cycles/jobs value, conflicting `--fixture`/`--repo`). |
| `75` | Simulated interruption from `--fail-after <N>`. |

## State directory and backup

Typical contents of `--state-dir`:

| File | Notes |
| --- | --- |
| `state.json` | Atomic checkpoint snapshot; source fingerprint, cursor/etag, per-issue `content_hash`, `basis_hash`, classification, duplicates, verified outcome, and stored issue payload. |
| `log.jsonl` | Append-only JSON Lines event log with Unix epoch timestamps. |
| `llm-cache.json` | Optional cache written only for successful LLM classifications when `classifier.llm.cache = true`. |

Back up the whole state directory with the application stopped (or after a run completes):

```sh
cp -r .night-shift .night-shift.backup
```

To start a clean run (for example after changing classifier/duplicate configuration), use a
new directory instead of editing `state.json` by hand:

```sh
night-shift triage --fixture fixtures/issues.json --state-dir .night-shift-next --out .night-shift-next/out --dry-run
```

### Schema and pipeline compatibility

- `state.json` carries `schema_version` (currently `1`) and `pipeline_version`.
- An incompatible `schema_version` is rejected by `triage`, `report`, `list`, `explain`, and
  `doctor` with exit `1` and a clear message.
- Non-default classifier/LLM/duplicate settings append `/cfg-<hash>` to `pipeline_version`;
  reusing a checkpoint made under different settings fails with exit `1` rather than mixing
  stale outcomes. Use a fresh `--state-dir`.
- Records written before stored issue payloads were added have no `issue` field. `list`
  renders them with `(issue payload not stored)`, while `report` requires payloads and exits
  `1` listing the affected issue numbers; re-run `triage` to refresh the snapshot.

## Diagnostics

```sh
night-shift doctor --config night-shift.toml --state-dir .night-shift --fixture fixtures/issues.json
night-shift doctor --online --state-dir .night-shift
night-shift doctor --json
```

`config` prints the validated effective configuration as TOML (or JSON with `--json`)
without reading or writing state, and never prints secret values (only env-var names).

`verify-state` checks `state.json` offline: schema version, record/issue number alignment,
recomputed `content_hash` from stored payloads, and the ascending `basis_hash` chain.
Legacy records without stored payloads are counted in `without_payload` and skip the
payload hash check. It prints `valid: false` with error rows and exits `1` when corruption
is detected, without modifying state or logs. Add `--strict` to treat legacy
records without stored issue payloads as `missing_payload` errors (exit `1`),
which is useful before gating CI on full payload coverage.

`history` parses `log.jsonl` offline, summarizes event counts by type, and lists the most
recent events newest-first (`--limit`, default 20) with control-character-sanitized
one-line summaries. `--event <EVENT>` (comma-separated or repeated) filters only the
recent event list by event type, `--since <RFC3339>` filters it to events at or after
an inclusive RFC3339 cutoff, and `--until <RFC3339>` limits it to events at or before an
inclusive cutoff (timezone offsets accepted; combine with `--since` for a time window)
while `total_events` and `counts` remain full-log. `--search <TEXT>` filters the recent
list by case-insensitive substring match against rendered summaries, `--issue <N>`
limits it to issue-linked events (`issue_processed`/`checkpoint_saved`) for that issue
number, `--exclude-issue <N>` removes those issue-linked events for that number from the
recent list and wins over `--issue`, and `--cycle <N>` (`>= 1`) limits it to watch-cycle events
(`cycle_started`/`cycle_completed`/`rate_limited`) for that cycle; `--exclude-cycle <N>`
removes those watch-cycle events for that cycle number from the recent list and wins
over `--cycle`; `--exclude-search <TEXT>` removes events whose rendered summary contains
that text (case-insensitive) from the recent list and wins over `--search`; `--exclude-event
<EVENT>` (comma-separated or repeated) removes matching event types from the recent list
and wins over `--event`. All combine with other filters. `--fail-on-event <EVENT>` (comma-separated or repeated) is a CI gate that checks the full
log and exits `3` after printing output when any matching event type is present, regardless
of `--event`/`--exclude-event`/`--since`/`--until`/`--search`/`--exclude-search`/`--issue`/`--exclude-issue`/`--cycle`/`--exclude-cycle`/`--limit` filters; it is useful for failing pipelines on `rate_limited` or
`run_interrupted` logs.
Malformed lines fail with the 1-based line number.

`doctor` checks configuration, report formats, state-directory writability, state-source
compatibility, `log.jsonl` parseability, and token env-var presence without printing secret
values. It never creates a missing state directory. Add `--online` only when you want a
read-only `GET <api_base>/rate_limit` connectivity check. Text output replaces control
characters in check names/details with spaces so status lines stay one per check;
`--json` emits raw details escaped by JSON. `--fail-on-warn` prints normal output and
exits `3` when any check is `warn` (fatal `fail` still exits `1`), useful for strict CI
readiness without changing the default warning exit code `0`.

`explain <NUMBER>` reads only `state.json` and prints the decision, category, confidence,
verbatim evidence, duplicate suggestions, review reasons, and short content/basis hashes.
Text output replaces control characters in free-form stored fields (title, state, issue
and evidence-source URLs, review reasons) with spaces so terminal output cannot be
manipulated. Add `--json` for machine-readable output preserving the raw stored strings
escaped by JSON.

`report` regenerates reports from saved state offline. Add `--check` to compare expected
bytes with existing files under `--out`: it prints `match`/`missing`/`drift` per format,
does not create the directory or rewrite files, and exits `3` when any file is missing or
different (exit `0` when all match). With `--check --json`, the same result is emitted as a
single JSON object (`out_dir`, `source`, `files`, `all_match`) with the same exit code;
`--json` without `--check` is rejected by CLI validation.

`list` prints stored decisions sorted by issue number; combine `--decision`, `--category`,
`--search <TEXT>` (case-insensitive substring over stored titles),
`--label <LABEL>` (case-insensitive exact-label match), `--min-confidence`,
`--max-confidence` (inclusive upper confidence bound; combine with `--min-confidence`
for a closed range),
`--with-evidence` / `--without-evidence` (classification evidence presence; mutually
exclusive), `--with-reasons` / `--without-reasons` (stored review reason presence; mutually
exclusive; `--without-reasons` also conflicts with `--min-reasons`),
`--min-reasons <N>` (at least N stored review reasons) and `--max-reasons <N>` (at most N
stored review reasons, `>= 1`; combine for a closed range, where an inverted range yields
an empty list), `--with-duplicates`, `--without-duplicates` (verified duplicate presence;
mutually exclusive; `--without-duplicates` also conflicts with `--min-duplicates`),
`--min-duplicates <N>` (at least N verified duplicate suggestions) and
`--max-duplicates <N>` (at most N verified duplicate suggestions, `>= 1`; combine with
`--min-duplicates` for a closed range, where an inverted range yields an empty list),
`--sort number|confidence|duplicates|decision`, `--reverse` (flip the sorted row order
before `--limit`), and
`--limit` to narrow or prioritize rows while keeping full-snapshot decision counts in the
header. `--sort confidence` lists highest-confidence issues first, `--sort duplicates`
lists issues with the most verified duplicate suggestions first, and `--sort decision`
orders review-needed issues first, then suggested, then skipped; all tie-break by
issue number and apply `--limit` after sorting. Records without stored payloads never
match `--search` or `--label`.
`--csv` exports the filtered rows with header `number,decision,category,confidence,duplicate_count,title`
and neutralizes text cells starting with `=`, `+`, `-`, or `@` via a leading apostrophe.

`stats` summarizes saved state offline: total issues, decision counts, category counts in
fixed order, evidence coverage (`with_evidence`/`without_evidence`), issues with verified
duplicate suggestions, issues with review reasons, and stored schema/pipeline versions. Add
`--json` for machine-readable aggregates. `diff --from <DIR> --to <DIR>` compares two
snapshots offline and reports added, removed, and changed issues (decision, category,
confidence, verified duplicate candidates) in ascending issue-number order, with `--json`
emitting the same summary and per-issue fields. Neither `list`, `stats`, `diff`, nor `explain`
modifies `state.json` or `log.jsonl`; both snapshots may point at the same directory to verify
stability. For CI-style gates, `stats --fail-if-needs-review` exits `3` after printing
normal output when any issue needs review, `stats --fail-if-empty` exits `3` after printing
normal output when the snapshot contains zero issues, and
`stats --fail-if-missing-evidence` exits `3` after printing normal output when any issue has
no classification evidence citations, and `stats --fail-if-duplicates` exits `3` after
printing normal output when any issue has verified duplicate suggestions, and
`stats --fail-if-review-reasons` exits `3` after printing normal output when any issue
has stored review reasons, `stats --fail-if-skipped` exits `3` after printing normal output
when any issue was skipped (all stats gates may be combined), and
`diff --fail-on-change` exits `3` after
printing normal output when issues were added, removed, or changed. Add `--change added`
(or `removed`/`changed`) to `diff` to limit per-issue rows to one kind; summary counts still
describe the whole comparison, and `--fail-on-change` evaluates the filtered rows when
`--change` is set.

## Troubleshooting

| Symptom | Likely cause | Action |
| --- | --- | --- |
| `configuration file ...` parse/validation error | Unknown key, invalid URL/threshold, or malformed TOML. | Fix the file; `night-shift doctor --config <PATH>` reports the same validation error. |
| Exit `1` mentioning `schema_version` | `state.json` from an incompatible version. | Use a fresh `--state-dir` or restore a compatible backup. |
| Exit `1` mentioning `pipeline_version` / configuration mismatch | Config changed since the checkpoint was created. | Use a fresh `--state-dir` for the new configuration. |
| `report` exits `1` with missing stored issue payloads | Legacy `state.json` without `issue` records. | Re-run `triage` against the same source to refresh state, then retry `report`. |
| `no state found at ...` | Commands run before any triage or wrong `--state-dir`. | Run `triage` first or pass the correct `--state-dir`. |
| Exit `2` | CLI flag typo or invalid value. | Check `night-shift <command> --help`. |
| Exit `75` | Expected simulated interruption from `--fail-after`. | Re-run the same command to resume. |
| GitHub `401`/`403`/`429` or rate-limit errors | Missing/expired token, insufficient scope, or rate limit. | Verify `GITHUB_TOKEN` (or `github.token_env`), wait for reset, or reduce scope with `--since`/`--max-issues`. |
| LLM mode falls back or routes to review | Missing key, endpoint error, invalid response, or cached response failed validation. | Check `doctor`, verify the env var and `classifier.llm` settings; `hybrid` falls back to rules, `llm` routes to review. |

## Secret hygiene checklist

- Tokens are read only from named environment variables and sent only to the matching
  `https://` origin; redirects never forward `Authorization`.
- `doctor` prints only whether a token variable is set, never its value.
- Reports and `log.jsonl` must not contain credentials; if a token is ever pasted into a
  config file or issue text, rotate it immediately and remove it from the file/history.
- Do not commit `.night-shift/` or `.night-shift-demo/`; both are git-ignored.
- When sharing diagnostic output, prefer `doctor --json` and redact repository names if
  they are sensitive.
