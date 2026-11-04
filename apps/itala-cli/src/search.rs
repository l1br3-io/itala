//! Search commands: ranked full-text queries, quick-open, maintenance
//! (M4).
//!
//! Handlers render; the search context answers. Every command opens a
//! session through [`crate::open_session`] (vault + reconciled graph and
//! search indexes) exactly once per invocation; the reconcile-on-open
//! pass is what keeps a short-lived CLI current — no subscriber pump
//! (the graph family's short-lived posture). Snippets and titles are
//! note-derived text, so every emission is sanitized for a
//! one-hit-per-line surface (the M2 C1 lesson, flattened: newlines
//! become spaces).

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Subcommand;

use itala_kernel::NoteId;
use itala_kernel::vfs_types::VfsPath;
use itala_note::Span;
use itala_search::{Search, SearchHit};
use itala_vault::Vault;

use crate::graph::{NoteTexts, note_paths};

/// Default hit display cap (`--limit` overrides; ordering stays the
/// engine's).
const DEFAULT_LIMIT: usize = 20;
/// Quick-open display cap.
const FIND_LIMIT: usize = 10;

/// Maintenance subcommands under `itala search`.
#[derive(Debug, Subcommand)]
pub enum SearchAction {
    /// Discard the search index and rebuild it from canonical Markdown.
    Rebuild,
    /// Index statistics plus the last reconcile report.
    Stats,
}

/// Dispatches `itala search`: a ranked query (the positional) or one of
/// the maintenance subcommands.
pub async fn handle_search(
    root: PathBuf,
    query: Option<String>,
    limit: Option<usize>,
    action: Option<SearchAction>,
) -> Result<()> {
    if query.is_none() && action.is_none() {
        eprintln!("error: a query or subcommand is required (see `itala search --help`)");
        std::process::exit(2);
    }
    let session = crate::open_session(&root).await?;
    match action {
        Some(SearchAction::Rebuild) => rebuild(&session.search).await,
        Some(SearchAction::Stats) => {
            stats(&session.search);
            Ok(())
        }
        None => {
            let query = query.expect("guarded above");
            let limit = limit.unwrap_or(DEFAULT_LIMIT);
            run_query(&session.vault, &session.search, &query, limit).await
        }
    }
}

/// Dispatches `itala find`: quick-open over the search index.
pub async fn handle_find(root: PathBuf, fuzzy: String) -> Result<()> {
    let session = crate::open_session(&root).await?;
    run_find(&session.search, &fuzzy);
    Ok(())
}

/// `itala search rebuild`: discard the store and re-derive the whole
/// vault from canonical Markdown — the explicit repair path for what
/// the len+mtime fast path cannot see.
async fn rebuild(index: &Search) -> Result<()> {
    let report = index.rebuild().await.context("search rebuild failed")?;
    println!(
        "rebuilt: kept {}, changed {}, removed {}",
        report.kept, report.changed, report.removed
    );
    Ok(())
}

/// `itala search stats`: index counts plus the reconcile pass the open
/// ran — the numbers the user actually saw, without a re-run that could
/// only report zeroes (the graph family's `stats` shape).
fn stats(index: &Search) {
    let snapshot = index.stats();
    println!("docs: {}", snapshot.docs);
    println!("terms: {}", snapshot.terms);
    println!(
        "reconcile: kept {}, changed {}, removed {}",
        snapshot.last_reconcile.kept,
        snapshot.last_reconcile.changed,
        snapshot.last_reconcile.removed
    );
}

/// `itala search <query>`: ranked hits, top `limit`, one per line as
/// `path: [matched] snippet`. Queries pass through to the grammar
/// untouched; a parse failure is a typed usage error (exit 2); empty
/// results print nothing (exit 0).
async fn run_query(vault: &Vault, index: &Search, query: &str, limit: usize) -> Result<()> {
    let hits = match index.search(query) {
        Ok(hits) => hits,
        Err(e) => {
            eprintln!("error: invalid query {query:?}: {e}");
            std::process::exit(2);
        }
    };
    if hits.is_empty() {
        return Ok(());
    }
    let paths = note_paths(vault).await?;
    let mut texts = NoteTexts::new(vault);
    for hit in hits.into_iter().take(limit) {
        println!("{}", hit_line(&mut texts, &paths, &hit).await);
    }
    Ok(())
}

/// `itala find <fuzzy>`: quick-open lines `file — title` (the title when
/// the document carries one), top [`FIND_LIMIT`]. Total — an unmatchable
/// needle prints nothing.
fn run_find(index: &Search, fuzzy: &str) {
    for hit in index.find(fuzzy).into_iter().take(FIND_LIMIT) {
        let mut line = String::new();
        push_flat(&mut line, &hit.file);
        if let Some(title) = &hit.title {
            line.push_str(" — ");
            push_flat(&mut line, title);
        }
        println!("{line}");
    }
}

/// One hit line: `path: snippet` — the source slice from the first to
/// the last matched body span, matched spans wrapped in `[...]`. Hits
/// that matched only in title/tags/file carry no body spans and render
/// as the bare path (the path is the payload, `graph orphans`-style).
/// The path is flattened like snippet text: externally created files
/// can carry control bytes or newlines in their names.
async fn hit_line(
    texts: &mut NoteTexts<'_>,
    paths: &HashMap<NoteId, VfsPath>,
    hit: &SearchHit,
) -> String {
    let Some(path) = paths.get(&hit.note_id) else {
        // Post-reconcile the worlds agree; drift still deserves a line.
        return hit.note_id.to_string();
    };
    let mut line = String::new();
    push_flat(&mut line, &path.to_string());
    if hit.snippet.is_empty() {
        return line;
    }
    let Some(text) = texts.get(hit.note_id, path).await else {
        return line;
    };
    line.push_str(": ");
    push_snippet(&mut line, text, &hit.snippet);
    line
}

/// Appends the snippet: sanitized source text spanning the first to the
/// last matched span, each matched span bracketed and the gap text
/// between spans included verbatim (flattened).
fn push_snippet(out: &mut String, text: &str, spans: &[Span]) {
    let Some(first) = spans.first() else {
        return;
    };
    let mut cursor = first.start;
    for span in spans {
        if span.start > cursor {
            push_flat(out, &slice_chars(text, cursor, span.start));
        }
        out.push('[');
        push_flat(out, &slice_chars(text, span.start, span.end));
        out.push(']');
        cursor = span.end;
    }
}

/// Slices `text` by char offsets — the engine's span coordinate system.
/// Total on out-of-range input (`skip`/`take` never panic on drift).
fn slice_chars(text: &str, from: usize, to: usize) -> String {
    text.chars()
        .skip(from)
        .take(to.saturating_sub(from))
        .collect()
}

/// Appends note-derived text flattened for one-line output: every
/// control byte except tab is dropped, and newlines become spaces (the
/// renderer's sanitizer rule, plus the one-hit-per-line guarantee).
fn push_flat(out: &mut String, text: &str) {
    out.extend(text.chars().filter_map(|c| match c {
        '\n' | '\r' => Some(' '),
        '\t' => Some('\t'),
        c if c.is_control() => None,
        c => Some(c),
    }));
}
