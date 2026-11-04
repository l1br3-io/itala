//! `graph` subcommands: the link-graph surface (M3).
//!
//! Handlers render; the graph context answers. Every command opens a
//! session through [`crate::open_session`] (vault + reconciled graph,
//! lookup injected), and every note-derived emission is sanitized — the
//! same [`crate::doc::push_sanitized`] the renderer uses (M2 C1 lesson).
//! The CLI never mutates the graph beyond `rebuild`.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Subcommand;

use itala_graph::{Graph, UnresolvedReason};
use itala_kernel::NoteId;
use itala_kernel::vfs_types::VfsPath;
use itala_note::links::{LinkTarget, Resolution};
use itala_note::model::Span;
use itala_vault::Vault;

/// Link-graph queries and maintenance.
#[derive(Debug, Subcommand)]
pub enum GraphAction {
    /// Notes linking to `<note>`: incoming resolved edges with snippets.
    Backlinks {
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
        /// Note path (e.g. `Notes/x-<ulid>.md`) or ULID.
        note: String,
    },
    /// `<note>`'s outgoing links with resolution status.
    Links {
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
        /// Note path (e.g. `Notes/x-<ulid>.md`) or ULID.
        note: String,
    },
    /// Unlinked prose mentions of `<note>`'s key.
    Mentions {
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
        /// Note path (e.g. `Notes/x-<ulid>.md`) or ULID.
        note: String,
    },
    /// Vault-wide missing and ambiguous links.
    Unresolved {
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
    },
    /// Notes with zero resolved incoming edges.
    Orphans {
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
    },
    /// Index counts plus a reconcile report.
    Stats {
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
    },
    /// Clear the graph store and re-index from canonical Markdown.
    Rebuild {
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
    },
}

/// Dispatches a `graph` subcommand.
pub async fn handle_graph(action: GraphAction) -> Result<()> {
    // Every variant carries the vault flag; hoist it so the session opens
    // exactly once before dispatch.
    let vault_path = match &action {
        GraphAction::Backlinks { vault, .. }
        | GraphAction::Links { vault, .. }
        | GraphAction::Mentions { vault, .. }
        | GraphAction::Unresolved { vault }
        | GraphAction::Orphans { vault }
        | GraphAction::Stats { vault }
        | GraphAction::Rebuild { vault } => vault.clone(),
    };
    let session = crate::open_session(&vault_path).await?;
    let vault = &*session.vault;
    let graph = &session.graph;
    match action {
        GraphAction::Backlinks { note, .. } => backlinks(vault, graph, &note).await,
        GraphAction::Links { note, .. } => links(vault, graph, &note).await,
        GraphAction::Mentions { note, .. } => mentions(vault, graph, &note).await,
        GraphAction::Unresolved { .. } => unresolved(vault, graph).await,
        GraphAction::Orphans { .. } => orphans(vault, graph).await,
        GraphAction::Stats { .. } => {
            stats(graph);
            Ok(())
        }
        GraphAction::Rebuild { .. } => rebuild(graph).await,
    }
}

/// `graph backlinks`: incoming resolved edges as `source: snippet` lines.
async fn backlinks(vault: &Vault, graph: &Graph, note: &str) -> Result<()> {
    let id = crate::resolve_note_id(vault, note).await?;
    let backlinks = graph.backlinks(id);
    if backlinks.is_empty() {
        println!("(no backlinks)");
        return Ok(());
    }
    let paths = note_paths(vault).await?;
    let mut texts = NoteTexts::new(vault);
    for bl in backlinks {
        println!(
            "{}",
            occurrence_line(&mut texts, &paths, bl.source, &bl.span).await
        );
    }
    Ok(())
}

/// `graph links`: outgoing links with per-link resolution status.
async fn links(vault: &Vault, graph: &Graph, note: &str) -> Result<()> {
    let id = crate::resolve_note_id(vault, note).await?;
    let outgoing = graph.outgoing(id);
    if outgoing.is_empty() {
        println!("(no links)");
        return Ok(());
    }
    for link in outgoing {
        let mut line = String::new();
        push_target(&mut line, &link.target);
        line.push_str(" → ");
        line.push_str(&status(&link.target, &link.resolution));
        println!("{line}");
    }
    Ok(())
}

/// `graph mentions`: unlinked prose references as `source: snippet` lines.
async fn mentions(vault: &Vault, graph: &Graph, note: &str) -> Result<()> {
    let id = crate::resolve_note_id(vault, note).await?;
    let mentions = graph.mentions(id).await.context("mention scan failed")?;
    if mentions.is_empty() {
        println!("(no mentions)");
        return Ok(());
    }
    let paths = note_paths(vault).await?;
    let mut texts = NoteTexts::new(vault);
    for mention in mentions {
        println!(
            "{}",
            occurrence_line(&mut texts, &paths, mention.source, &mention.span).await
        );
    }
    Ok(())
}

/// `graph unresolved`: vault-wide missing and ambiguous links.
async fn unresolved(vault: &Vault, graph: &Graph) -> Result<()> {
    let unresolved = graph.unresolved();
    if unresolved.is_empty() {
        println!("(no unresolved links)");
        return Ok(());
    }
    let paths = note_paths(vault).await?;
    for link in unresolved {
        let source = paths
            .get(&link.source)
            .map_or_else(|| link.source.to_string(), ToString::to_string);
        let reason = match &link.reason {
            UnresolvedReason::Missing => "missing".to_string(),
            UnresolvedReason::Ambiguous { candidates } => {
                format!("ambiguous: {}", join_paths(candidates))
            }
        };
        let mut line = format!("{source}: ");
        push_target(&mut line, &link.target);
        println!("{line} ({reason})");
    }
    Ok(())
}

/// `graph orphans`: notes with zero resolved incoming edges, one per line.
async fn orphans(vault: &Vault, graph: &Graph) -> Result<()> {
    let orphans = graph.orphans();
    if orphans.is_empty() {
        println!("(no orphans)");
        return Ok(());
    }
    let paths = note_paths(vault).await?;
    for id in orphans {
        if let Some(path) = paths.get(&id) {
            println!("{path}");
        }
    }
    Ok(())
}

/// `graph stats`: index counts plus the reconcile pass `Graph::open`
/// ran. The repair numbers (changed, removed) are only observable at
/// open — a fresh pass over the just-repaired state would report
/// nothing but zeroes.
fn stats(graph: &Graph) {
    let report = graph.last_reconcile();
    println!("notes: {}", graph.note_count());
    println!("resolved links: {}", graph.resolved_edge_count());
    println!("unresolved links: {}", graph.unresolved_count());
    println!(
        "reconcile: kept {}, changed {}, removed {}",
        report.kept, report.changed, report.removed
    );
}

/// `graph rebuild`: clear the store and re-index from canonical Markdown.
async fn rebuild(graph: &Graph) -> Result<()> {
    let report = graph.rebuild().await.context("rebuild failed")?;
    println!(
        "rebuilt: kept {}, changed {}, removed {}",
        report.kept, report.changed, report.removed
    );
    Ok(())
}

/// One occurrence line: `source-path: sanitized-span-snippet`. Backlinks
/// and mentions share the shape (the span slices into the source note).
async fn occurrence_line(
    texts: &mut NoteTexts<'_>,
    paths: &HashMap<NoteId, VfsPath>,
    source: NoteId,
    span: &Span,
) -> String {
    // Without a known path there is no text to slice either.
    let Some(path) = paths.get(&source) else {
        return format!("{source}: ");
    };
    let mut line = format!("{path}: ");
    if let Some(text) = texts.get(source, path).await {
        let sliced: String = text
            .chars()
            .skip(span.start)
            .take(span.end - span.start)
            .collect();
        crate::doc::push_sanitized(&mut line, &sliced);
    }
    line
}

/// Per-command text cache for occurrence lines: one read per source
/// note, however many links or mentions it contributes. Shared with the
/// search handlers (the same one-read-per-note discipline).
pub struct NoteTexts<'v> {
    vault: &'v Vault,
    texts: HashMap<NoteId, Option<String>>,
}

impl<'v> NoteTexts<'v> {
    pub fn new(vault: &'v Vault) -> Self {
        Self {
            vault,
            texts: HashMap::new(),
        }
    }

    /// The source note's whole text, memoized by id (a failed read is
    /// cached too — a broken note is not retried per occurrence).
    pub async fn get(&mut self, id: NoteId, path: &VfsPath) -> Option<&str> {
        // entry().or_insert_with cannot hold the await; probe, then fill.
        if !self.texts.contains_key(&id) {
            let text = note_text(self.vault, path).await;
            self.texts.insert(id, text);
        }
        self.texts.get(&id)?.as_deref()
    }
}

/// id → path over the vault's note list (post-reconcile the graph's world
/// and the vault's agree; the vault is the canonical source for display).
/// Shared with the search handlers.
pub async fn note_paths(vault: &Vault) -> Result<HashMap<NoteId, VfsPath>> {
    let notes = vault.list_notes().await.context("list_notes failed")?;
    Ok(notes.into_iter().map(|meta| (meta.id, meta.path)).collect())
}

/// A note file's whole text — spans index into the file, frontmatter
/// included. `None` when unreadable or not UTF-8 (drift; reconcile
/// repairs).
async fn note_text(vault: &Vault, path: &VfsPath) -> Option<String> {
    let bytes = vault.vfs().read(path).await.ok()?;
    String::from_utf8(bytes.to_vec()).ok()
}

/// Pushes the target rendered back into wiki syntax, sanitized (target
/// text is note-derived). The `|display` part is not carried by
/// extraction, so it is lost here; URLs and tags render verbatim.
fn push_target(out: &mut String, target: &LinkTarget) {
    let (bang, note, anchor) = match target {
        LinkTarget::Wiki { note, anchor } => ("", note, anchor),
        LinkTarget::Embed { note, anchor } => ("!", note, anchor),
        LinkTarget::Url(url) => return crate::doc::push_sanitized(out, url),
        LinkTarget::Tag(tag) => {
            out.push('#');
            return crate::doc::push_sanitized(out, tag);
        }
        // Future extraction kinds carry text this CLI does not know; a
        // placeholder keeps the line visible without guessing.
        _ => return out.push('?'),
    };
    out.push_str(bang);
    out.push_str("[[");
    crate::doc::push_sanitized(out, note);
    if let Some(anchor) = anchor {
        out.push('#');
        crate::doc::push_sanitized(out, anchor);
    }
    out.push_str("]]");
}

/// The status text for a resolution verdict (paths and candidates are
/// vault-derived, not note text; tags are their own kind).
fn status(target: &LinkTarget, resolution: &Resolution) -> String {
    match (target, resolution) {
        (LinkTarget::Tag(_), _) => "tag".to_string(),
        (_, Resolution::Note(path)) => path.to_string(),
        (_, Resolution::Ambiguous { candidates }) => {
            format!("ambiguous ({})", join_paths(candidates))
        }
        (_, Resolution::External) => "external".to_string(),
        (_, Resolution::Missing) => "missing".to_string(),
        (_, _) => "other".to_string(),
    }
}

/// Comma-joins candidate paths for ambiguity listings.
fn join_paths(paths: &[VfsPath]) -> String {
    paths
        .iter()
        .map(VfsPath::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}
