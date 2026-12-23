//! Synthetic benchmark for [`night_shift::duplicates::DuplicateIndex`].
//!
//! Usage:
//!   cargo run --release --example benchmark -- [N]
//!
//! `N` defaults to 5000. Output reports total wall-clock milliseconds and the
//! number of duplicate suggestions emitted. For small `N` (<= 1000), also
//! reports an exact brute-force baseline timing for comparison.

use std::collections::BTreeMap;
use std::env;
use std::time::Instant;

use night_shift::duplicates::{
    compute_similarity, DuplicateIndex, DUPLICATE_THRESHOLD, MAX_DUPLICATE_SUGGESTIONS,
};
use night_shift::model::Issue;

const DEFAULT_COUNT: usize = 5000;
const BRUTE_FORCE_LIMIT: usize = 1000;

const VOCAB: &[&str] = &[
    "crash",
    "panic",
    "saving",
    "report",
    "overdue",
    "filter",
    "export",
    "csv",
    "json",
    "html",
    "timeout",
    "database",
    "backup",
    "sync",
    "memory",
    "leak",
    "latency",
    "slow",
    "startup",
    "login",
    "token",
    "header",
    "pagination",
    "rate",
    "limit",
    "readme",
    "typo",
    "guide",
    "quickstart",
    "config",
    "toml",
    "checkpoint",
    "resume",
    "watch",
    "interval",
    "windows",
    "path",
    "unicode",
    "button",
    "modal",
    "search",
    "index",
    "queue",
    "worker",
    "thread",
    "retry",
    "backoff",
    "cache",
    "etag",
    "cursor",
];

fn lcg_next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state
}

fn generate_issues(count: usize, seed: u64) -> Vec<Issue> {
    let mut rng = seed;
    let mut issues: Vec<Issue> = Vec::with_capacity(count);
    for idx in 0..count {
        let number = (idx as u64) + 1;
        // Inject occasional near-duplicates so threshold >= 0.35 finds real pairs.
        let (title, body) = if idx >= 10 && idx % 25 == 0 {
            let src = &issues[idx - 10];
            (
                format!("{} again", src.title),
                format!("{} Same issue seen.", src.body),
            )
        } else {
            let title_len = 3 + (lcg_next(&mut rng) % 4) as usize;
            let body_len = 8 + (lcg_next(&mut rng) % 16) as usize;
            let mut t_words = Vec::with_capacity(title_len);
            for _ in 0..title_len {
                t_words.push(VOCAB[(lcg_next(&mut rng) as usize) % VOCAB.len()]);
            }
            let mut b_words = Vec::with_capacity(body_len);
            for _ in 0..body_len {
                b_words.push(VOCAB[(lcg_next(&mut rng) as usize) % VOCAB.len()]);
            }
            (t_words.join(" "), b_words.join(" "))
        };
        issues.push(Issue {
            number,
            title,
            body,
            state: "open".to_string(),
            author: "bench-bot".to_string(),
            labels: Vec::new(),
            created_at: "2026-01-15T00:00:00Z".to_string(),
            updated_at: "2026-01-15T00:00:00Z".to_string(),
            comments: 0,
            html_url: format!("https://github.com/example/bench/issues/{number}"),
        });
    }
    issues
}

fn brute_force_pair_count(issues: &[Issue], threshold: f64, max_per_issue: usize) -> usize {
    let mut total = 0usize;
    for (idx, target) in issues.iter().enumerate() {
        let mut hits: BTreeMap<u64, f64> = BTreeMap::new();
        for cand in &issues[..idx] {
            let (sim, shared) = compute_similarity(target, cand);
            if !shared.is_empty() && sim >= threshold {
                hits.insert(cand.number, sim);
            }
        }
        total += hits.len().min(max_per_issue);
    }
    total
}

fn main() {
    let count: usize = env::args()
        .nth(1)
        .and_then(|arg| arg.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_COUNT);

    let issues = generate_issues(count, 0x5EED_2026_1222_0001);

    let start = Instant::now();
    let mut index = DuplicateIndex::new();
    let mut suggestion_count = 0usize;
    for issue in &issues {
        let suggestions = index.suggest(issue, DUPLICATE_THRESHOLD, MAX_DUPLICATE_SUGGESTIONS);
        suggestion_count += suggestions.len();
        index.add(issue);
    }
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

    println!(
        "duplicate_index: n={count} threshold={DUPLICATE_THRESHOLD} max_per_issue={MAX_DUPLICATE_SUGGESTIONS} time_ms={elapsed_ms:.2} suggestions={suggestion_count}"
    );

    if count <= BRUTE_FORCE_LIMIT {
        let bf_start = Instant::now();
        let bf_count =
            brute_force_pair_count(&issues, DUPLICATE_THRESHOLD, MAX_DUPLICATE_SUGGESTIONS);
        let bf_ms = bf_start.elapsed().as_secs_f64() * 1000.0;
        println!(
            "brute_force_ref: n={count} threshold={DUPLICATE_THRESHOLD} max_per_issue={MAX_DUPLICATE_SUGGESTIONS} time_ms={bf_ms:.2} suggestions={bf_count}"
        );
    }
}
