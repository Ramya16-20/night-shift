# 0005. Report formats and injection safety

- **Status:** Accepted
- **Date:** 2026-12-23

## Context

Operators consume morning triage reports in different ways: reading Markdown in
a terminal/editor, scripting against JSON, importing CSV into spreadsheets, or
browsing a visual summary in a browser. Because issue titles, bodies, URLs, and
labels come from untrusted external users, CSV and HTML outputs introduce
formula-injection and XSS risks.

## Decision

Support four deterministic report formats selected via `--format` or
`[report].formats` (default `["markdown", "json"]`), all sharing
`MorningReport`, sorted ascending by issue number, with no wall-clock
timestamps or random identifiers:

- `report.md` and `report.json`: deterministic Markdown and pretty JSON
  (`schema_version: 1`).
- `report.csv`: plain UTF-8 (no BOM, `\n` line endings). Prefix text cells
  starting with `=`, `+`, `-`, or `@` (after optional leading whitespace) with
  `'` to neutralize spreadsheet formula injection.
- `report.html`: single self-contained file with inline CSS/JS and zero
  external assets. Escape all dynamic text with `escape_html` and render links
  only for `http://` and `https://` URLs.

## Consequences

- Default output files and bytes remain unchanged for existing workflows.
- Opening `report.csv` in a spreadsheet or `report.html` in a browser does not
  execute untrusted formulas, scripts, or unsafe URL schemes.
- `report.html` works completely offline with no CDN or font requests.
