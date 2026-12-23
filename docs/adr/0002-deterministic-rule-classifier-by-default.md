# 0002. Deterministic rule classifier by default

- **Status:** Accepted
- **Date:** 2026-12-23

## Context

Overnight triage needs reproducible behavior, clear auditability, and zero
mandatory external API keys or network dependencies. Users must be able to run
the CLI and test suite completely offline, and inspect why any issue received a
label.

## Decision

Use the deterministic, offline `RuleClassifier` (`src/classify.rs`) as the
default backend (`classifier.mode = "rules"`). It scores `bug`, `performance`,
`documentation`, and `enhancement` using explicit named weights over labels,
title, and body, breaks ties in fixed `CATEGORY_ORDER`, caps confidence strictly
below `1.0` (`MAX_CONFIDENCE = 0.98`), emits `unknown` when signals are too
weak, and attaches up to 4 verbatim evidence quotes.

Additive customization is supported via `night-shift.toml`
(`extra_labels`, `extra_keywords`, `min_confidence`). External LLM
classification is strictly opt-in (see [ADR 0006](0006-opt-in-llm-classifier-with-fallback.md)).

## Consequences

- Default runs require no credentials, no network calls, and incur zero API cost.
- Given identical inputs and config, classifications and reports are byte-identical.
- Nuanced or ambiguous issues without clear rules are conservatively routed to
  human review instead of being misclassified silently.
