# Night Shift Triage

## Goal
Triage new GitHub issues overnight: classify them, suggest possible duplicates, and produce a morning report. Start in dry-run mode; a human reviews suggested changes.

## Design
Rust core: issue intake, normalization, result validation, and reporting. Omega agents: classify, verify and report with checkpoints and a log.
Verify Omega SDK support; use a minimal supported adapter to call Rust if necessary. Build with Tirion as the event specifies.

## Ordered issues
01. Scaffold the Rust CLI, fixtures, and README.
02. Add read-only GitHub intake, pagination, rate limits, and fixture mode.
03. Produce structured classifications, confidence, evidence, and duplicate suggestions.
04. Verify results and generate a morning report; route uncertain cases to human review.
05. Integrate Omega checkpoints, restart/resume, and idempotent replay.
06. Add tests, an interrupted-run demo, and a six-hour run log.
07. Add SonarQube checks, documentation, and demo evidence.

## Acceptance
Fixture demo works without credentials; restart avoids duplicate work; reports cite sources and flag uncertainty; tests pass. Record actual checks and run evidence.