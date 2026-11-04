//! Quick-open fuzzy matching (fzf-class heuristics, simplified and
//! pinned by `tests/engine.rs`): a case-insensitive greedy subsequence
//! match, scored with integer bonuses.
//!
//! Score components (all pinned by fixtures — changing any constant
//! changes the pinned orderings):
//!
//! - `+16` per matched char,
//! - `+8` when the match is consecutive with the previous matched char,
//! - `+12` when the matched char sits at a word boundary (target start,
//!   or right after `/`, `-`, `_`, a space, or `.`),
//! - `−1` per skipped target char between matches (gap penalty),
//! - `+max(0, 64 − target_len)` (shorter-target bonus).
//!
//! An empty needle matches everything with score 0.

/// Base score per matched char.
const MATCH: i64 = 16;
/// Bonus for a match consecutive with the previous one.
const CONSECUTIVE: i64 = 8;
/// Bonus when the matched char sits at a word boundary.
const BOUNDARY: i64 = 12;
/// Penalty per skipped target char between matches.
const GAP: i64 = 1;
/// Shorter-target bonus base (`max(0, 64 − target_len)` added).
const SHORT_TARGET_BASE: i64 = 64;

/// Chars whose successor counts as a word boundary.
const SEPARATORS: [char; 5] = ['/', '-', '_', ' ', '.'];

/// Scores `needle` (already lowercased) against `target` (folded here):
/// `Some(score)` when every needle char appears in order (subsequence),
/// `None` otherwise.
///
/// Greedy left-to-right scan — the standard simplified-fuzzy approach:
/// each needle char binds to its first occurrence after the previous
/// match.
#[must_use]
pub(crate) fn score(needle_lower: &str, target: &str) -> Option<i64> {
    if needle_lower.is_empty() {
        return Some(0);
    }
    let target: Vec<char> = target.to_lowercase().chars().collect();
    let mut score = 0_i64;
    let mut search_from = 0_usize;
    let mut prev: Option<usize> = None;
    for nc in needle_lower.chars() {
        let pos = target[search_from..].iter().position(|&c| c == nc)? + search_from;
        score -= gap_cost(pos - search_from);
        score += MATCH;
        if prev.is_some_and(|p| pos == p + 1) {
            score += CONSECUTIVE;
        }
        if pos == 0 || SEPARATORS.contains(&target[pos - 1]) {
            score += BOUNDARY;
        }
        prev = Some(pos);
        search_from = pos + 1;
    }
    score += SHORT_TARGET_BASE.saturating_sub(len_as_i64(&target));
    Some(score)
}

/// Gap penalty for `skipped` target chars between two matches.
fn gap_cost(skipped: usize) -> i64 {
    i64::try_from(skipped)
        .unwrap_or(i64::MAX)
        .saturating_mul(GAP)
}

/// Target length as `i64`, saturating at `i64::MAX` (only feeds the
/// saturating shorter-target bonus).
fn len_as_i64(chars: &[char]) -> i64 {
    i64::try_from(chars.len()).unwrap_or(i64::MAX)
}
