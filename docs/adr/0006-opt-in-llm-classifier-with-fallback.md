# 0006. Opt-in LLM classifier with fallback

- **Status:** Accepted
- **Date:** 2026-12-23

## Context

Rule-based classification is fast and deterministic, but some repositories want
optional semantic classification from an OpenAI-compatible `/chat/completions`
API. Adding an LLM must not weaken offline defaults, expose secrets, trust
arbitrary issue text as instructions, or bypass evidence verification.

## Decision

Implement `LlmClassifier` (`src/llm.rs`) as an opt-in backend controlled by
`classifier.mode`:

- `"rules"` (default): offline rule classifier; no LLM calls.
- `"hybrid"`: call the configured HTTPS `/chat/completions` endpoint; fall back
  to `RuleClassifier` on missing key, transport/HTTP error, or invalid output.
- `"llm"`: call the LLM endpoint; return `unknown` with confidence `0.0` on
  failure so verification routes the issue to human review.

Security and correctness constraints:

- Read API keys only from `classifier.llm.api_key_env` (default
  `OPENAI_API_KEY`), enforce HTTPS origin validation and
  `RedirectAuthHeaders::Never`, never log keys, and redact them from error
  excerpts.
- JSON-serialize issue content as untrusted data under a fixed system prompt.
- Parse responses with `#[serde(deny_unknown_fields)]`, filter evidence to
  verbatim quotes, and always pass results through `src/verify.rs`.
- Cache only valid parsed responses atomically in `<state-dir>/llm-cache.json`
  keyed by SHA-256 of `(api_base, model, prompt_version, content_hash)`; never
  cache errors or fallbacks, and re-validate cache hits against the issue.

## Consequences

- Default users see zero behavioral change and no extra credentials required.
- LLM outages, malformed JSON, or prompt injection attempts cannot bypass
  verification or poison the cache.
- The LLM path is verified offline with a scripted fake transport
  (`tests/llm.rs`); live API behavior still requires user verification against
  their chosen provider.
