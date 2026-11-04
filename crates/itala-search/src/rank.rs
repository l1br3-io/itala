//! BM25 scoring, fixed field weights, and snippet selection.
//!
//! Constants are code, not config (SPEC-search-engine): they change
//! golden scores together. Classic BM25 with `k1 = 1.2`, `b = 0.75`,
//! computed per field and combined with fixed weights title×3, tags×3,
//! body×1. Phrases and filter clauses (`file:`, `tag:`) are filters, not
//! signals — they never contribute score.

use std::collections::BTreeSet;

use itala_note::Span;
use smol_str::SmolStr;

use crate::query::Field;
use crate::text::Token;

/// BM25 term-frequency saturation. Classic constant; golden scores in
/// `tests/engine.rs` depend on it.
pub const K1: f64 = 1.2;

/// BM25 length-normalization strength. Classic constant; golden scores
/// in `tests/engine.rs` depend on it.
pub const B: f64 = 0.75;

/// Tokens per snippet window. The window with the most matched tokens
/// (ties → earliest) wins; its matched tokens' source spans are the
/// snippet.
pub const SNIPPET_WINDOW_TOKENS: usize = 16;

/// Fixed per-field score weight (title×3, tags×3, body×1 — spec
/// constants; goldens depend on them).
pub(crate) const fn weight(field: Field) -> f64 {
    match field {
        Field::Title | Field::Tags => 3.0,
        Field::Body => 1.0,
    }
}

/// BM25 contribution of one term in one field of one document:
/// `idf · tf·(k1+1)/(tf + k1·(1 − b + b·dl/avgdl))`, with
/// `idf = ln(1 + (N − df + 0.5)/(df + 0.5))` computed per field.
///
/// Zero for a zero term frequency or a zero average field length (a
/// field no document has cannot score).
#[expect(
    clippy::cast_precision_loss,
    reason = "corpus/token counts stay far below 2^52"
)]
pub(crate) fn bm25(tf: u64, doc_len: u64, avg_len: f64, doc_count: u64, doc_freq: u64) -> f64 {
    if tf == 0 || avg_len <= 0.0 || doc_count == 0 {
        return 0.0;
    }
    let n = doc_count as f64;
    let df = doc_freq as f64;
    let idf = ((n - df + 0.5) / (df + 0.5)).ln_1p();
    let tf = tf as f64;
    let norm = K1 * (1.0 - B + B * (doc_len as f64) / avg_len);
    idf * (tf * (K1 + 1.0)) / (tf + norm)
}

/// Picks the snippet: the [`SNIPPET_WINDOW_TOKENS`] window of the body
/// holding the most tokens whose text is in `terms` (ties → earliest
/// window), returning those tokens' source char spans. An empty result
/// means no body token matched (title/tags-only hits carry no source
/// spans).
#[must_use]
pub(crate) fn snippet(body: &[Token], terms: &BTreeSet<SmolStr>) -> Vec<Span> {
    if body.is_empty() {
        return Vec::new();
    }
    let window = SNIPPET_WINDOW_TOKENS.min(body.len());
    let is_match = |token: &Token| terms.contains(&token.text);

    // Slide the window, keeping the densest start (earliest on ties:
    // only a strictly greater count replaces the incumbent).
    let mut count = body[..window].iter().filter(|t| is_match(t)).count();
    let mut best_start = 0usize;
    let mut best_count = count;
    for start in 1..=(body.len() - window) {
        if is_match(&body[start - 1]) {
            count -= 1;
        }
        if is_match(&body[start + window - 1]) {
            count += 1;
        }
        if count > best_count {
            best_count = count;
            best_start = start;
        }
    }
    if best_count == 0 {
        return Vec::new();
    }
    body[best_start..best_start + window]
        .iter()
        .filter(|t| is_match(t))
        .map(|t| t.span)
        .collect()
}
