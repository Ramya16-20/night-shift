# 0004. Exact weighted-Jaccard duplicate index

- **Status:** Accepted
- **Date:** 2026-12-23

## Context

Comparing every issue against all strictly earlier issues with a naive loop
scales quadratically and becomes slow on repositories with thousands of issues.
However, approximate hashing (e.g., MinHash/LSH) would sacrifice determinism,
miss borderline matches, or complicate verification against existing tests.

## Decision

Implement `DuplicateIndex` (`src/duplicates.rs`) as an exact incremental
inverted index over normalized weighted terms (title `2.0`, body-only `1.0`).
Candidate generation applies mathematically sound pruning derived from
weighted Jaccard (`J = S / (W_A + W_B - S)`):

- weight-ratio bounds (`t * W_A <= W_B <= W_A / t`),
- rarest-first prefix filtering, and
- upper-bound numerator pruning,

using a conservative `0.00006` margin to account for 4-decimal score rounding.
Survivors are scored with the exact original similarity and evidence logic.

## Consequences

- Output matches the brute-force reference identically (same pairs, scores,
  order, and verbatim evidence quotes).
- On a synthetic 1,000-issue dense-vocabulary benchmark (`docs/PERFORMANCE.md`),
  `DuplicateIndex` ran ~24x faster than brute force (`339.33 ms` vs
  `8,132.32 ms`).
- Because posting lists can still be long on very dense vocabularies, worst-case
  runtime remains related to shared-term postings rather than strictly linear.
