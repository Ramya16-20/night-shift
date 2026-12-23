# 0008. CLI output hygiene for stored untrusted text

- **Status:** Accepted
- **Date:** 2026-12-23

## Context

Issue titles, URLs, review reasons, and checkpoint metadata originate from
untrusted repository content and can contain control characters such as ESC,
BEL, TAB, CR, or LF. Tampered or legacy state files can also introduce such
characters into fields that operators inspect in terminal output. Printing
them raw could inject terminal escape sequences, spoof status lines, or make
one record look like several records. CSV exports face a related
spreadsheet-formula risk.

## Decision

Keep clean inputs byte-identical while sanitizing terminal-facing text:

- `list`, `explain`, and `doctor` text renderers replace control characters in
  free-form fields with spaces via `sanitize_inline_title` before printing.
  `explain` covers issue title/state, issue URL, review reasons, and
  evidence-source URLs; `doctor` covers check names and details so each check
  remains one line.
- Machine-readable `--json` outputs serialize raw stored values with
  `serde_json` escaping rather than modifying stored data.
- `list --csv` (and `report.csv`) neutralize text cells beginning with `=`,
  `+`, `-`, or `@` by prefixing `'` so spreadsheet software does not evaluate
  them as formulas. List rows use LF line endings and deterministic column
  order.
- Evidence quotes printed by `explain` use Rust debug escaping, keeping
  newlines and control characters visible without breaking layout.

## Consequences

- Stored data and default reports/state are never rewritten by presentation
  layers; consumers needing exact values can use `--json`.
- Terminal output from inspection commands is line-oriented and resistant to
  escape-sequence injection from fixture or checkpoint content.
- Regression tests tamper stored fields with control characters and assert
  both sanitized text output and raw JSON preservation.
