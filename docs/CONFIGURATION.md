# Configuration

Night Shift supports an optional validated TOML configuration file (`night-shift.toml`).
With no configuration file present (or when all values match built-in defaults),
behavior, report bytes, and checkpoint state format remain identical to the default CLI.

See [`../night-shift.example.toml`](../night-shift.example.toml) for a commented template.

## Precedence and discovery

`night-shift doctor` uses the same config discovery and validation rules as `triage`,
reporting either the loaded file path or `"built-in defaults"`, and checking existing
`state.json` compatibility against the loaded configuration's `pipeline_version`.

Precedence from highest to lowest:

1. **CLI flags** (for example `--fixture`, `--repo`, `--state-dir`, `--out`, `--format`, `--jobs`, `--max-issues`, `--since`, `--watch`)
2. **Configuration file**
   - When `--config <PATH>` is passed, that file **must** exist, parse, and pass validation (exit code `1` otherwise).
   - When `--config` is omitted, Night Shift auto-loads `night-shift.toml` from the current working directory if present.
   - If neither is provided and `night-shift.toml` does not exist, built-in defaults are used.
3. **Built-in defaults**

Unknown top-level or nested keys and malformed TOML are rejected with an error
that includes the config file path (exit code `1`). CLI flag misuse remains exit code `2`.

## Schema

All tables and structs use `#[serde(default, deny_unknown_fields)]`.

### `[classifier]`

| Key | Type | Default | Notes |
| --- | --- | --- | --- |
| `min_confidence` | float | `0.6` | Minimum confidence required for `suggested` routing (finite, `0.0..=1.0`). |
| `extra_labels` | table | empty | Additional labels per category (`bug`, `enhancement`, `documentation`, `performance`). |
| `extra_keywords` | table | empty | Additional strong keywords or multi-word phrases per category. |

Allowed keys inside `[classifier.extra_labels]` and `[classifier.extra_keywords]` are
strictly `bug`, `enhancement`, `documentation`, and `performance`. Any other key (such as
`unknown`) is rejected.

Matching behavior:

- **Extra labels** are trimmed and matched case-insensitively with the standard label weight.
- **Extra keywords** containing whitespace are matched as case-insensitive multi-word phrases;
  single-word keywords use the existing stemmed strong-term matcher.
- Duplicate entries matching built-in rules are ignored so signals are never double-scored.
- All emitted evidence quotes remain verbatim substrings of the issue.

### `[duplicates]`

| Key | Type | Default | Notes |
| --- | --- | --- | --- |
| `threshold` | float | `0.35` | Minimum weighted-Jaccard similarity score (finite, `0.0..=1.0`). Used for both suggestion generation and verification. |
| `max_suggestions` | integer | `3` | Maximum duplicate suggestions emitted per issue (`1..=100`). |

### `[github]`

| Key | Type | Default | Notes |
| --- | --- | --- | --- |
| `api_base` | string | `"https://api.github.com"` | HTTPS GitHub REST API base URL (no whitespace, control chars, backslashes, userinfo, query, or fragment). |
| `token_env` | string | `"GITHUB_TOKEN"` | Name of the environment variable read for the optional API token. |

### `[report]`

| Key | Type | Default | Notes |
| --- | --- | --- | --- |
| `formats` | array of strings | `["markdown", "json"]` | Allowed values: `markdown`, `json`, `csv`, `html`. Case-insensitive and deduplicated; empty or unknown values fail with exit code `1`. |

CLI override: pass `--format <FORMAT>` on `triage` using a comma-separated list
(`--format csv,html`) and/or repeated flags (`--format csv --format html`). Precedence is
`--format` > `[report].formats` > default `["markdown", "json"]`. Invalid `--format`
values exit with code `1` and list the allowed format names.

Notes on report outputs:

- Only selected formats are written and printed as `report <format>: <path>` summary lines;
  stale files from earlier runs in the same `--out` directory are not deleted or claimed.
- Report format selection does not affect `state.json` `pipeline_version`.
- `report.csv` uses plain UTF-8 without a BOM and `\n` line endings. Any text cell starting
  with `=`, `+`, `-`, or `@` (after optional leading whitespace/tab) is prefixed with `'`
  to guard against spreadsheet formula injection.
- `report.html` is a single self-contained file with inline CSS/JS (no external assets),
  HTML-escaped dynamic text, `http://`/`https://`-only links, and no wall-clock timestamps.

### `[performance]`

| Key | Type | Default | Notes |
| --- | --- | --- | --- |
| `jobs` | integer | `1` | Worker thread count for classification (`1` = sequential, `0` = auto via `available_parallelism()` capped at `64`, max `64`). |

CLI override: pass `--jobs <N>` on `triage` (`0..=64`; values above `64` exit with code `2`).
Precedence is `--jobs` > `[performance].jobs` > default `1`.

Notes on parallel classification:

- Parallel classification only runs when effective jobs `> 1` **and** `--fail-after` is not set.
- Only issues requiring a fresh classification (new issues or changed `content_hash`) are
  dispatched to the bounded `std::thread::scope` worker pool; checkpoint saves, duplicate
  indexing, verification, and report generation still execute sequentially in ascending issue
  number order so outputs remain byte-identical to `--jobs 1`.
- `performance.jobs` does not affect `state.json` `pipeline_version`.

## Validation rules

- `classifier.min_confidence` and `duplicates.threshold` must be finite and within `0.0..=1.0`.
- `duplicates.max_suggestions` must be within `1..=100`.
- `performance.jobs` must be within `0..=64`.
- Entries in `extra_labels` and `extra_keywords` must not be empty or whitespace-only.
- `github.api_base` must be a valid `https://` URL with a non-empty host, no userinfo (`@`),
  no whitespace/control/backslash characters, and no `?` query or `#` fragment.
- `github.token_env` must be non-empty and match `[A-Za-z_][A-Za-z0-9_]*`.
- `report.formats` must be non-empty and contain only `markdown`, `json`, `csv`, or `html`
  (matched case-insensitively and deduplicated).

## GitHub Enterprise and token environment variables

To target a GitHub Enterprise Server instance without hardcoding secrets in the config file:

```toml
[github]
api_base = "https://github.example.com/api/v3"
token_env = "GHE_TOKEN"
```

- Night Shift reads the token from the environment variable named by `token_env`.
  Unset, empty, or whitespace-only values are treated as no token.
- The `Authorization: Bearer <token>` header is sent **only** when the request URL origin
  (scheme, host, and port with default `:443`) matches the configured `api_base` origin.
- Pagination links pointing to a different origin are rejected with an error before any
  request is sent.
- HTTP redirects never forward `Authorization` headers (`RedirectAuthHeaders::Never`).
- Checkpoint `state.json` source fingerprints stay `github:<owner/name>` for the default
  `https://api.github.com` host and include the custom base URL for other hosts
  (`github:<api_base>:<owner/name>`).

## Checkpoint compatibility

When `classifier` and `duplicates` settings match built-in defaults, `state.json` stores
the existing `pipeline_version` (`rules-v1/dup-weighted-jaccard-v1`). When any
classification rule, confidence threshold, or duplicate threshold/cap differs from the
defaults, Night Shift appends a deterministic SHA-256 prefix (`/cfg-<hex>`) to
`pipeline_version`.

If an existing `state.json` was created with a different configuration, Night Shift fails
with exit code `1` and instructs you to use a fresh `--state-dir` rather than silently
reusing stale verified outcomes.
