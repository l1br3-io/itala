//! The note link graph: raw projections persisted, resolved edges derived
//! per census generation. Canonical Markdown always wins over the store.
//!
//! This is the M3 bounded context ([`Graph`]): it walks `Notes/`, extracts
//! every note's links into a versioned [`projection::NoteProjection`],
//! persists those raw projections through the kernel's graph-store port,
//! and derives the resolved [`edges::EdgeMap`] in memory from
//! `(all raw projections, census)` — never persisted. The store is a
//! cache; the filesystem is the truth, and reconciliation repairs any
//! drift between them.
//!
//! Lock discipline: queries are synchronous over a `std::sync::RwLock`;
//! mutators do their awaited I/O first and install results in one
//! lock-held compute step — a guard never crosses an `.await`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod edges;
pub mod projection;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use bytes::Bytes;
use itala_kernel::graph::{DynGraphStore, StoredNoteLinks};
use itala_kernel::vfs::DynVfs;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{Error, NoteId, Result};
use itala_note::links::LinkIndex;
use itala_note::naming::note_id_from_path;
use itala_note::parse::SyntaxModel;
use itala_note::resolver::NoteCensus;
use time::OffsetDateTime;

pub use edges::{Backlink, OutgoingLink, UnresolvedLink, UnresolvedReason};

/// Where notes live, vault-root relative (the M1 convention).
const NOTES_DIR: &str = "Notes";

/// One note discovered by the metadata walk.
struct WalkedNote {
    id: NoteId,
    path: VfsPath,
    len: u64,
    modified: Option<OffsetDateTime>,
}

/// The in-memory derived state: what the walked vault plus its raw
/// projections currently resolve to.
struct GraphState {
    census: Arc<NoteCensus>,
    /// The walked set, path-sorted (deterministic iteration everywhere).
    order: Vec<(NoteId, VfsPath)>,
    /// Id → path for backlink/orphan lookups.
    paths: HashMap<NoteId, VfsPath>,
    /// The live raw projections (decodes of everything the store holds).
    projections: HashMap<NoteId, projection::NoteProjection>,
    /// Bumped whenever the census (the walked note set) changes.
    generation: u64,
    edges: edges::EdgeMap,
}

impl GraphState {
    fn empty() -> Self {
        Self {
            census: Arc::new(NoteCensus::from_notes([])),
            order: Vec::new(),
            paths: HashMap::new(),
            projections: HashMap::new(),
            generation: 0,
            edges: edges::EdgeMap::default(),
        }
    }

    /// Installs a freshly walked world: rebuilds the census (bumping the
    /// generation when it changed), then recomputes the edge map.
    fn install(
        &mut self,
        order: Vec<(NoteId, VfsPath)>,
        projections: HashMap<NoteId, projection::NoteProjection>,
    ) {
        let census = NoteCensus::from_notes(order.iter().map(|(id, path)| (*id, path)));
        if census != *self.census {
            self.generation += 1;
        }
        self.paths = order.iter().cloned().collect();
        self.projections = projections;
        self.edges = edges::EdgeMap::build(&order, &self.projections, &census);
        self.census = Arc::new(census);
        self.order = order;
    }
}

/// The note link graph context: one vault's extracted and resolved link
/// state, persisted through a [`DynGraphStore`].
///
/// Cheap to hold behind an `Arc`; all mutation flows through
/// [`Graph::reconcile`], [`Graph::handle_event`], and [`Graph::rebuild`].
pub struct Graph {
    vfs: Box<dyn DynVfs>,
    store: Arc<dyn DynGraphStore>,
    state: RwLock<GraphState>,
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
        let graph = Self {
            vfs,
            store,
            state: RwLock::new(GraphState::empty()),
        };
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
        let mut live: HashMap<NoteId, projection::NoteProjection> =
            HashMap::with_capacity(walked.len());
        for note in &walked {
            // Fast path: the walk's len + mtime match the projection's
            // recorded pair, so the stored checksum is trusted — no read.
            if let Some(record) = stored.get(&note.id)
                && let Some(fresh) = fresh_projection(note, &record.payload)
            {
                report.kept += 1;
                live.insert(note.id, fresh);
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
            let fresh =
                projection::NoteProjection::from_link_index(&index, note.len, note.modified)?;
            self.store.put(note.id, checksum, fresh.encode()?).await?;
            live.insert(note.id, fresh);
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

        // All awaited I/O is done; install the new world in one
        // lock-held compute step.
        let order: Vec<(NoteId, VfsPath)> = walked.into_iter().map(|n| (n.id, n.path)).collect();
        self.write_state().install(order, live);
        Ok(report)
    }

    /// One note's outgoing links, span-ordered (empty for unknown ids).
    #[must_use]
    pub fn outgoing(&self, note: NoteId) -> Vec<OutgoingLink> {
        self.read_state().edges.outgoing(note)
    }

    /// The resolved incoming edges at `note` — wikilinks and embeds alike
    /// (embeds count). Each backlink's span slices into the *source*
    /// note's text; display text and context are recovered by the caller.
    #[must_use]
    pub fn backlinks(&self, note: NoteId) -> Vec<Backlink> {
        let state = self.read_state();
        let Some(path) = state.paths.get(&note) else {
            return Vec::new();
        };
        state.edges.backlinks(path)
    }

    /// Every unresolved note-shaped link (wikilinks and embeds only),
    /// walked order, with `Missing` and `Ambiguous` distinguished.
    #[must_use]
    pub fn unresolved(&self) -> Vec<UnresolvedLink> {
        self.read_state().edges.unresolved()
    }

    /// Notes with zero resolved incoming edges, path-ordered. Embeds
    /// count; mentions (M4 surface, not yet built) will not.
    #[must_use]
    pub fn orphans(&self) -> Vec<NoteId> {
        let state = self.read_state();
        state
            .order
            .iter()
            .filter(|(_, path)| !state.edges.has_incoming(path))
            .map(|(id, _)| *id)
            .collect()
    }

    /// A snapshot of the resolver for callers (move rewrites,
    /// completions). Cheap: clones an [`Arc`] over an immutable census.
    #[must_use]
    pub fn resolver(&self) -> Arc<NoteCensus> {
        Arc::clone(&self.read_state().census)
    }

    /// How many notes the walked vault holds.
    #[must_use]
    pub fn note_count(&self) -> usize {
        self.read_state().order.len()
    }

    /// Total resolved edges across the vault.
    #[must_use]
    pub fn resolved_edge_count(&self) -> usize {
        self.read_state().edges.resolved_edge_count()
    }

    /// How many unresolved note-shaped links the vault holds.
    #[must_use]
    pub fn unresolved_count(&self) -> usize {
        self.read_state().edges.unresolved_count()
    }

    /// Read guard that survives lock poisoning (state mutation is
    /// panic-free, so poisoning cannot indicate corruption).
    fn read_state(&self) -> RwLockReadGuard<'_, GraphState> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Write guard that survives lock poisoning (see [`Self::read_state`]).
    fn write_state(&self) -> RwLockWriteGuard<'_, GraphState> {
        self.state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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

/// Fast-path result: the decoded projection when its recorded `len` +
/// `modified` match the walk's values, else `None`.
fn fresh_projection(note: &WalkedNote, payload: &Bytes) -> Option<projection::NoteProjection> {
    let fresh = projection::NoteProjection::decode(payload).ok()?;
    (fresh.len == note.len && fresh.modified == note.modified).then_some(fresh)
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
