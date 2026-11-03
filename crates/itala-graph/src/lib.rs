//! The note link graph: raw projections persisted, resolved edges derived
//! per census generation. Canonical Markdown always wins over the store.
//!
//! This is the M3 bounded context ([`Graph`]): it walks `Notes/`, extracts
//! every note's links into a versioned [`projection::NoteProjection`],
//! persists those raw projections through the kernel's graph-store port,
//! and — from GI-3 — derives the resolved edge map in memory from
//! `(all raw entries, census)`. The store is a cache; the filesystem is
//! the truth, and reconciliation repairs any drift between them.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod projection;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bytes::Bytes;
use itala_kernel::graph::{DynGraphStore, StoredNoteLinks};
use itala_kernel::vfs::DynVfs;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{Error, NoteId, Result};
use itala_note::links::LinkIndex;
use itala_note::naming::note_id_from_path;
use itala_note::parse::SyntaxModel;
use time::OffsetDateTime;

/// Where notes live, vault-root relative (the M1 convention).
const NOTES_DIR: &str = "Notes";

/// One note discovered by the metadata walk.
struct WalkedNote {
    id: NoteId,
    path: VfsPath,
    len: u64,
    modified: Option<OffsetDateTime>,
}

/// The note link graph context: one vault's extracted and (later) resolved
/// link state, persisted through a [`DynGraphStore`].
///
/// Cheap to hold behind an `Arc`; all mutation flows through
/// [`Graph::reconcile`], [`Graph::handle_event`], and [`Graph::rebuild`].
pub struct Graph {
    vfs: Box<dyn DynVfs>,
    store: Arc<dyn DynGraphStore>,
}

impl Graph {
    /// Opens the graph over a vault and reconciles it once (the CLI's
    /// mode): walk `Notes/` metadata, trust stored checksums whose `len` +
    /// `modified` match, and re-extract everything else.
    ///
    /// # Errors
    /// Propagates VFS and store failures; a note whose bytes are not UTF-8
    /// is skipped with a warning rather than failing the open.
    pub async fn open(vfs: Box<dyn DynVfs>, store: Arc<dyn DynGraphStore>) -> Result<Self> {
        let graph = Self { vfs, store };
        graph.reconcile().await?;
        Ok(graph)
    }

    /// The idempotent reconciliation core shared by open and `Lagged`
    /// recovery: changed and missing notes are re-extracted and re-put;
    /// stored-but-gone ids are evicted.
    ///
    /// A second pass over a clean state reports all zeroes for `changed`
    /// and `removed` and issues no store writes.
    ///
    /// # Errors
    /// Propagates VFS and store failures.
    pub async fn reconcile(&self) -> Result<ReconcileReport> {
        let walked = walk_notes(self.vfs.as_ref()).await?;
        let stored: HashMap<NoteId, StoredNoteLinks> = self
            .store
            .load()
            .await?
            .into_iter()
            .map(|record| (record.note_id, record))
            .collect();

        let mut report = ReconcileReport::default();
        for note in &walked {
            // Fast path: the walk's len + mtime match the projection's
            // recorded pair, so the stored checksum is trusted — no read.
            if let Some(record) = stored.get(&note.id)
                && is_fresh(note, &record.payload)
            {
                report.kept += 1;
                continue;
            }
            let bytes = self.vfs.read(&note.path).await?;
            let Some(text) = std::str::from_utf8(&bytes).map_err(|_| ()).ok() else {
                // The vault reads notes as UTF-8; a stray binary file with
                // a conforming name is junk, not a reason to fail the walk.
                tracing::warn!(path = %note.path, "skipping non-UTF-8 note in graph reconcile");
                continue;
            };
            let checksum = *blake3::hash(&bytes).as_bytes();
            let index = extract_index(text);
            let projection =
                projection::NoteProjection::from_link_index(&index, note.len, note.modified)?;
            self.store
                .put(note.id, checksum, projection.encode()?)
                .await?;
            report.changed += 1;
        }

        // Eviction: ids with a stored projection but no walked file —
        // deleted, or renamed away (the id is re-derived from the
        // destination filename).
        let walked_ids: HashSet<NoteId> = walked.iter().map(|note| note.id).collect();
        for id in stored.keys() {
            if !walked_ids.contains(id) {
                self.store.remove(*id).await?;
                report.removed += 1;
            }
        }
        Ok(report)
    }
}

/// What one reconciliation pass did — feeds `graph stats` output.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReconcileReport {
    /// Notes re-extracted and re-put (changed, missing, or corrupt
    /// projections).
    pub changed: usize,
    /// Notes trusted via the len+mtime fast path (no read, no put).
    pub kept: usize,
    /// Stored-but-gone ids evicted.
    pub removed: usize,
}

/// Freshness test for the fast path: the payload decodes and its recorded
/// `len` + `modified` match the walk's values.
fn is_fresh(note: &WalkedNote, payload: &Bytes) -> bool {
    projection::NoteProjection::decode(payload)
        .map(|p| p.len == note.len && p.modified == note.modified)
        .unwrap_or(false)
}

/// Walks `Notes/` recursively, collecting conforming note files (`.md`
/// extension plus a ULID segment — the same rule as the vault's
/// `list_notes`). The result is path-sorted for deterministic census order.
async fn walk_notes(vfs: &dyn DynVfs) -> Result<Vec<WalkedNote>> {
    let root = VfsPath::new(NOTES_DIR)?;
    let mut out = Vec::new();
    walk_recursive(vfs, &root, &mut out).await?;
    out.sort_by(|a, b| a.path.as_str().cmp(b.path.as_str()));
    Ok(out)
}

/// Recursive walk helper. Mirrors the vault: a missing `Notes/` dir is an
/// empty vault; directories recurse; non-conforming files are skipped.
async fn walk_recursive(vfs: &dyn DynVfs, dir: &VfsPath, out: &mut Vec<WalkedNote>) -> Result<()> {
    let entries = match vfs.list(dir).await {
        Ok(entries) => entries,
        Err(Error::NotFound { .. }) => return Ok(()), // empty vault: no Notes/ yet
        Err(e) => return Err(e),
    };
    for entry in entries {
        if entry.metadata.is_dir {
            Box::pin(walk_recursive(vfs, &entry.path, out)).await?;
        } else if is_note_file(&entry.path)
            && let Ok(id) = note_id_from_path(&entry.path)
        {
            out.push(WalkedNote {
                id,
                path: entry.path,
                len: entry.metadata.len,
                modified: entry.metadata.modified,
            });
        }
    }
    Ok(())
}

/// Whether a walked file is a note by extension (ASCII case-insensitive
/// `.md`, exactly the vault's rule).
fn is_note_file(path: &VfsPath) -> bool {
    std::path::Path::new(path.as_str())
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
}

/// Extracts one note's raw link index.
///
/// Panics never in practice: parse only fails on engine timeouts, which
/// Itala never sets — the same stance as the vault's rewrite path.
fn extract_index(text: &str) -> LinkIndex {
    let model = SyntaxModel::parse(text)
        .expect("parse only fails on engine timeouts, which Itala never sets");
    LinkIndex::extract(&model, text)
}
