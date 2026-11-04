//! Search commands: ranked full-text queries, quick-open, maintenance
//! (M4).
//!
//! Handlers render; the search context answers. Every command opens a
//! session through [`crate::open_session`] (vault + reconciled graph and
//! search indexes) exactly once per invocation; the reconcile-on-open
//! pass is what keeps a short-lived CLI current — no subscriber pump
//! (the graph family's short-lived posture).

use std::path::PathBuf;

use anyhow::Result;
use clap::Subcommand;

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
    // SC-1 wires the session and dispatch; SC-2 implements the query
    // handler and SC-3 the maintenance handlers.
    let _ = (&session.search, &query, &limit, &action);
    Ok(())
}

/// Dispatches `itala find`: quick-open over the search index.
pub async fn handle_find(root: PathBuf, fuzzy: String) -> Result<()> {
    let session = crate::open_session(&root).await?;
    // SC-1 wires the session; SC-2 implements the fuzzy handler.
    let _ = (&session.search, &fuzzy);
    Ok(())
}
