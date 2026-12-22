# Security Policy

## Supported versions

| Version | Supported |
| --- | --- |
| `0.1.x` | Yes |
| `< 0.1.0` | No |

## Reporting a vulnerability

Please **do not** report security vulnerabilities through public GitHub issues.

Report vulnerabilities privately using GitHub Security Advisories:

- <https://github.com/Ramya16-20/night-shift/security/advisories/new>

When reporting, include:

- The affected version or commit
- Steps to reproduce (using an offline fixture where possible)
- The potential impact and any suggested mitigation

## Security design and scope

- **Read-only by design:** Night Shift contains no GitHub write code. It performs only read-only `GET` requests against the GitHub REST API (or reads local offline JSON fixtures) and writes local state and report files.
- **Token handling:** When `GITHUB_TOKEN` is provided in the environment, it is sent only to `https://api.github.com` and is never logged or written to `state.json`, `log.jsonl`, `report.md`, or `report.json`.
- **Untrusted issue content:** Issue titles, bodies, labels, and URLs fetched from fixtures or GitHub are treated strictly as data—they are normalized, scored, quoted, and rendered, never executed as commands or code.
- **Memory safety:** `#![forbid(unsafe_code)]` is enforced in both crate roots (`src/lib.rs`, `src/main.rs`) and via `[lints.rust]` in `Cargo.toml`.

## Out of scope

- Findings that depend solely on features not implemented here (for example, external GitHub write bots, LLM integrations, or unconfigured third-party services).
- Missing SonarQube or remote CI runs, which are documented as pending in [`docs/QUALITY.md`](docs/QUALITY.md).
