# Performance Notes

This document records the duplicate-detection index design and measured
synthetic benchmark results for `night-shift` (measured 2026-12-23 on the
`DuplicateIndex` implementation released in `0.2.0`).

## Duplicate index design

`DuplicateIndex` (`src/duplicates.rs`) is an exact incremental inverted index
used by the triage pipeline and by the public duplicate-suggestion helpers:

- Each indexed issue stores its normalized weighted term map (`title = 2.0`,
  `body-only = 1.0`) and its total weight.
- An inverted map `term -> [(issue_index, weight)]` lets a query visit only
  candidates sharing at least one term.
- Candidate generation uses mathematically sound pruning derived from weighted
  Jaccard `J = S / (W_A + W_B - S)`:
  - **Weight ratio**: `J >= t` requires `t * W_A <= W_B <= W_A / t`.
  - **Prefix filter**: `J >= t` requires `S >= t * W_A`; therefore any true
    match shares at least one term in the query's rarest-first prefix whose
    remaining suffix weight is below `t * W_A`.
  - **Numerator bound**: for touched candidates, the shared prefix weight plus
    the remaining query suffix weight is a sound upper bound on `S`; candidates
    whose upper-bound similarity is below `t` are dropped.
- The index applies a conservative `0.00006` pruning margin below the requested
  threshold so the final 4-decimal rounding in `similarity_from_maps` can never
  cause a true rounded match to be dropped.
- Survivors are scored with the original `similarity_from_maps`, evidence
  collection, deterministic sorting, and per-issue cap, so results are
  identical to the brute-force reference (including ordering, evidence quotes,
  duplicate issue numbers, and defensive thresholds such as `0.0`, `1.0`,
  `NaN`, and infinities).

The incremental index is used in `src/pipeline.rs` across resume/replay runs,
so duplicate work is not repeated when `state.json` checkpoints are reused.

## Parallel classification

`triage --jobs <N>` (or `[performance].jobs` in `night-shift.toml`) optionally
classifies issues that need a fresh classification with a bounded
`std::thread::scope` worker pool (default `1`, `0` = auto up to `64`, max `64`).
Checkpoint writes, duplicate indexing, verification, and report generation stay
sequential in ascending issue-number order, so reports and `state.json` are
byte-identical to `--jobs 1`. Parallel preclassification is disabled when
`--fail-after` is set to preserve interruption semantics.

## Measured synthetic benchmark

Environment:

- Date: 2026-12-23
- OS: Windows (PowerShell 5.1)
- Toolchain: `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1 (3acc79c0c 2026-11-05)`
- Build profile: `--release` (`lto = "thin"`, `codegen-units = 1`, `strip = true`)
- Command: `cargo run --release --example benchmark -- <N>` (run with
  `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"`)

The benchmark deterministically generates `N` synthetic issues over a dense
50-word vocabulary using a fixed LCG seed, so many pairs share terms and the
index has to score a non-trivial number of near-neighbours. `brute_force_ref`
is only run for `N <= 1000` as a correctness/timing baseline.

| Issues (`N`) | `DuplicateIndex` time | Duplicate suggestions | Brute-force reference |
| ---: | ---: | ---: | --- |
| 1,000 | 339.33 ms | 868 | 8,132.32 ms (868) |
| 2,000 | 1,010.45 ms | 2,920 | not run |
| 5,000 | 6,219.35 ms | 11,430 | not run |
| 10,000 | 28,468.42 ms | 26,418 | not run |

At `N = 1,000` the index is roughly 24x faster than the brute-force baseline on
this machine while returning identical suggestions. Because the synthetic
vocabulary is intentionally dense, the worst case remains roughly quadratic in
the number of shared-term postings; real repositories with larger vocabularies
and rarer terms benefit more from the inverted index. Timings are
environment-specific and should be re-measured with the command above on new
hardware.

## Correctness coverage

- `src/duplicates.rs` unit tests compare `DuplicateIndex` against a brute-force
  reference on the fixture issues across thresholds `0.0`, `0.1`, `0.35`,
  `0.5`, `0.9`, `1.0`, multiple `max_per_issue` values, order-independent input,
  incremental adds, and defensive/edge thresholds, plus 150 synthetic issues
  across seven thresholds.
- `tests/perf.rs` compares 200 synthetic issues against a brute-force reference
  with exact pair map equality, runs a 600-issue incremental sanity check, and
  verifies `--jobs 2` produces byte-identical reports/state to `--jobs 1` while
  classifying each needed issue once.
