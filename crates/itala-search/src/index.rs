//! The search bounded context: engine lifecycle, reconcile-on-open, and
//! persistence. One idempotent core serves both the short-lived CLI and
//! long-lived subscribers (ADR-0007 posture).
//!
//! The M3 graph context's maintenance model, applied to search: the
//! filesystem is the truth, the store is a cache, and reconciliation
//! repairs any drift between them. [`Search::open`] runs one census pass —
//! stored documents whose source `len` + `mtime` still match are trusted
//! (no re-read, no re-tokenize); everything else is re-extracted from
//! canonical Markdown and re-persisted. The in-memory engine is rebuilt
//! from the live documents on every pass.
//!
//! Lock discipline (the graph's proven shape): queries are synchronous
//! over a `std::sync::RwLock`; mutators do their awaited I/O first and
//! install results in one lock-held compute step — a guard never crosses
//! an `.await`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use bytes::Bytes;
use itala_kernel::search::{DynSearchStore, StoredSearchDoc};
use itala_kernel::vfs::DynVfs;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{Error, EventBus, KernelEvent, NoteId, Result};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::engine::{QuickOpenHit, SearchEngine, SearchHit};
use crate::query::SearchError;
use crate::text::{self, SearchDoc};

/// Where notes live, vault-root relative (the M1 convention).
const NOTES_DIR: &str = "Notes";

/// The payload schema version this build writes (and the maximum it
/// reads).
pub const DOC_PAYLOAD_VERSION: u32 = 1;

/// What one reconciliation pass did — feeds `search stats` output.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReconcileReport {
    /// Notes re-extracted and re-put (changed, missing, or corrupt
    /// payloads).
    pub changed: usize,
    /// Notes trusted via the len+mtime fast path (no read, no put).
    pub kept: usize,
    /// Stored-but-gone ids evicted.
    pub removed: usize,
}

/// A point-in-time size-and-health snapshot of the index — what
/// `search stats` shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchStats {
    /// Indexed documents.
    pub docs: usize,
    /// Distinct terms in the dictionary.
    pub terms: usize,
    /// The most recent full reconcile pass's report (open, `Lagged`
    /// recovery, or rebuild).
    pub last_reconcile: ReconcileReport,
}

/// The persisted payload for one note: its [`SearchDoc`] plus the file
/// metadata captured at index time — the pair the reconcile fast path
/// compares before deciding to re-read.
///
/// Opaque to every store (ADR-0004 §6): this context owns the schema.
/// Evolution is additive-only; a payload stamped with a newer version than
/// this build understands is treated as corrupt and re-derived (canonical
/// Markdown always wins).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchDocRecord {
    /// Schema version; [`DOC_PAYLOAD_VERSION`] when written by this build.
    pub version: u32,
    /// File length in bytes at index time (fast-path key).
    pub len: u64,
    /// File mtime at index time, when the VFS reports one (fast-path key).
    pub modified: Option<OffsetDateTime>,
    /// The extracted search document.
    pub doc: SearchDoc,
}

// Compile-time auto-trait assertion (house pattern): records cross await
// points on the store path.
const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const E: fn() = check::<SearchDocRecord>;
    const _: [(); 0] = [(); {
        let _ = E;
        0
    }];
};

impl SearchDocRecord {
    /// Captures a freshly extracted document with the file metadata the
    /// walk observed.
    #[must_use]
    pub const fn new(doc: SearchDoc, len: u64, modified: Option<OffsetDateTime>) -> Self {
        Self {
            version: DOC_PAYLOAD_VERSION,
            len,
            modified,
            doc,
        }
    }

    /// Serializes the record into the opaque store payload.
    ///
    /// # Errors
    /// [`Error::Config`] if serialization fails (it cannot for this
    /// schema — every field serializes unconditionally).
    pub fn encode(&self) -> Result<Bytes> {
        serde_json::to_vec(self)
            .map(Bytes::from)
            .map_err(|e| Error::config(format!("encode search doc record: {e}")))
    }

    /// Decodes a stored payload back into a record.
    ///
    /// # Errors
    /// [`Error::Config`] on corrupt JSON or a schema version this build
    /// does not know (newer included). Callers treat failure as "not
    /// fresh" and re-derive — the store is a cache.
    pub fn decode(payload: &[u8]) -> Result<Self> {
        let record: Self = serde_json::from_slice(payload)
            .map_err(|e| Error::config(format!("decode search doc record: {e}")))?;
        if record.version > DOC_PAYLOAD_VERSION {
            return Err(Error::config(format!(
                "search doc record version {} is newer than this build understands ({DOC_PAYLOAD_VERSION})",
                record.version
            )));
        }
        Ok(record)
    }
}

/// One note discovered by the metadata walk.
struct WalkedNote {
    id: NoteId,
    path: VfsPath,
    len: u64,
    modified: Option<OffsetDateTime>,
}

/// The in-memory derived state.
struct SearchState {
    engine: SearchEngine,
    /// Id → path for the walked world (event maintenance needs the path).
    paths: HashMap<NoteId, VfsPath>,
    /// The report of the last full reconcile pass (open or `Lagged`
    /// recovery). Event-path installs leave it alone: they are not
    /// reconcile passes.
    last_reconcile: ReconcileReport,
}

impl SearchState {
    fn empty() -> Self {
        Self {
            engine: SearchEngine::default(),
            paths: HashMap::new(),
            last_reconcile: ReconcileReport::default(),
        }
    }
}

/// The search context: one vault's indexed state, persisted through a
/// [`DynSearchStore`].
///
/// Cheap to hold behind an `Arc`; all maintenance flows through
/// [`Search::reconcile`] and (M4's event mode) the handlers this context
/// grows next.
pub struct Search {
    vfs: Box<dyn DynVfs>,
    store: Arc<dyn DynSearchStore>,
    state: RwLock<SearchState>,
}

impl Search {
    /// Opens the search context over a vault and reconciles it once (the
    /// CLI's mode): walk `Notes/` metadata, trust stored payloads whose
    /// `len` + `modified` match, and re-extract everything else.
    ///
    /// # Errors
    /// Propagates VFS and store failures; a note whose bytes are not
    /// UTF-8, or whose extraction fails, is skipped with a warning rather
    /// than failing the open.
    pub async fn open(vfs: Box<dyn DynVfs>, store: Arc<dyn DynSearchStore>) -> Result<Self> {
        let search = Self {
            vfs,
            store,
            state: RwLock::new(SearchState::empty()),
        };
        search.reconcile().await?;
        Ok(search)
    }

    /// The idempotent reconciliation core shared by open and `Lagged`
    /// recovery: changed and missing notes are re-extracted and re-put;
    /// stored-but-gone ids are evicted. The in-memory engine is rebuilt
    /// from the live documents.
    ///
    /// A second pass over a clean state reports all zeroes for `changed`
    /// and `removed` and issues no store writes.
    ///
    /// # Errors
    /// Propagates VFS and store failures.
    pub async fn reconcile(&self) -> Result<ReconcileReport> {
        let walked = walk_notes(self.vfs.as_ref()).await?;
        let stored: HashMap<NoteId, StoredSearchDoc> = self
            .store
            .load()
            .await?
            .into_iter()
            .map(|record| (record.note_id, record))
            .collect();

        let mut report = ReconcileReport::default();
        let mut engine = SearchEngine::default();
        let mut paths = HashMap::with_capacity(walked.len());
        for note in &walked {
            paths.insert(note.id, note.path.clone());
            // Fast path: the walk's len + mtime match the record's stored
            // pair, so the stored payload is trusted — no read.
            if let Some(record) = stored.get(&note.id)
                && let Some(fresh) = fresh_record(note, &record.payload)
            {
                report.kept += 1;
                engine.upsert(fresh.doc);
                continue;
            }
            let bytes = self.vfs.read(&note.path).await?;
            if let Some(doc) = self
                .extract_and_put(note.id, &note.path, &bytes, note.len, note.modified)
                .await?
            {
                engine.upsert(doc);
            }
            report.changed += 1;
        }

        // Eviction: ids with a stored document but no walked file —
        // deleted, or renamed away (the id is re-derived from the
        // destination filename).
        let walked_ids: HashSet<NoteId> = walked.iter().map(|note| note.id).collect();
        for id in stored.keys() {
            if !walked_ids.contains(id) {
                self.store.remove(*id).await?;
                report.removed += 1;
            }
        }

        // All awaited I/O is done; install the new world in one lock-held
        // compute step.
        {
            let mut state = self.write_state();
            state.engine = engine;
            state.paths = paths;
            state.last_reconcile = report;
        }
        Ok(report)
    }

    /// The report of the most recent full reconcile pass — the one
    /// [`Search::open`](Self::open) ran, unless
    /// [`reconcile`](Self::reconcile) or [`rebuild`](Self::rebuild) has
    /// run since. Surfaces the real repair numbers without re-running a
    /// pass that, over just-opened state, could only report zeroes.
    #[must_use]
    pub fn last_reconcile(&self) -> ReconcileReport {
        self.read_state().last_reconcile
    }

    /// Drops every stored document and re-derives the whole vault from
    /// canonical Markdown — the explicit repair path for whatever the
    /// len+mtime fast path cannot see (granularity misses, corrupt
    /// records), and the [`KernelEvent::IndexRebuildRequested`] handler.
    /// Publishes nothing (R3: a rebuild must not flood the bus into
    /// `Lagged` storms; live views reconcile).
    ///
    /// # Errors
    /// Propagates VFS and store failures.
    pub async fn rebuild(&self) -> Result<ReconcileReport> {
        self.store.clear().await?;
        self.reconcile().await
    }

    /// Applies one kernel event to the index — the event-mode core the
    /// [`spawn`](Self::spawn) helper pumps the bus into.
    ///
    /// Returns the ids whose documents changed. Handlers are idempotent —
    /// duplicates are valid (best-effort delivery, ADR-0007).
    /// `NoteChanged` is deliberately ignored (hot path, editor milestone),
    /// as is everything search does not own.
    ///
    /// # Errors
    /// Propagates VFS and store failures.
    pub async fn handle_event(&self, event: KernelEvent) -> Result<Vec<NoteId>> {
        match event {
            KernelEvent::NoteSaved { id } => self.on_saved(id).await,
            KernelEvent::NoteDeleted { id } => self.on_deleted(id).await,
            KernelEvent::NoteRenamed { from, to } => self.on_renamed(from, to).await,
            KernelEvent::IndexRebuildRequested => {
                self.rebuild().await?;
                Ok(self.indexed_ids())
            }
            _ => Ok(Vec::new()),
        }
    }

    /// Spawns the event-mode subscriber: a task that pumps the bus into
    /// [`Search::handle_event`], falls back to a full
    /// [`Search::reconcile`] on `Lagged` (ADR-0007), and stops when
    /// `token` is cancelled. `await` the join handle to confirm shutdown.
    ///
    /// Search is a terminal consumer — the pump publishes nothing, so the
    /// bus is borrowed only to subscribe. The subscription is created
    /// synchronously, so every event published after this call returns is
    /// received.
    pub fn spawn(
        search: Arc<Self>,
        bus: &EventBus,
        token: CancellationToken,
    ) -> tokio::task::JoinHandle<()> {
        let mut subscriber = bus.subscribe();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = token.cancelled() => break,
                    received = subscriber.recv() => match received {
                        Ok(event) => {
                            if let Err(e) = search.handle_event(event).await {
                                tracing::warn!(error = %e, "search event handler failed");
                            }
                        }
                        Err(RecvError::Lagged(skipped)) => {
                            tracing::warn!(skipped, "search subscriber lagged: full reconcile");
                            if let Err(e) = search.reconcile().await {
                                tracing::warn!(error = %e, "search lagged reconcile failed");
                            }
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
            }
        })
    }

    /// `NoteSaved`: re-extract the note at its known path; an unknown id
    /// (a create, or a save racing the census) triggers a light metadata
    /// re-walk that discovers it.
    async fn on_saved(&self, id: NoteId) -> Result<Vec<NoteId>> {
        let known = self.read_state().paths.get(&id).cloned();
        if let Some(path) = known {
            if let Some(doc) = self.refresh_note(id, &path).await? {
                self.install_doc(id, path, doc);
            } else {
                // Vanished or unextractable between event and handling:
                // fall back to eviction semantics.
                self.evict(id).await?;
            }
        } else {
            self.discover_new().await?;
        }
        Ok(vec![id])
    }

    /// `NoteDeleted`: evict the document from the engine and the store.
    async fn on_deleted(&self, id: NoteId) -> Result<Vec<NoteId>> {
        self.evict(id).await?;
        Ok(vec![id])
    }

    /// `NoteRenamed { from, to }`: the two-`NoteId` reality. `from` is
    /// evicted; a light walk discovers the destination (its id is
    /// re-derived from the destination filename) and every other walked
    /// note the index does not yet hold.
    async fn on_renamed(&self, from: NoteId, to: NoteId) -> Result<Vec<NoteId>> {
        self.evict(from).await?;
        self.discover_new().await?;
        Ok(vec![from, to])
    }

    /// Stats, reads, extracts, and persists one note at `path`. `None`
    /// when the file is gone or unextractable (callers decide what that
    /// means for their flow).
    async fn refresh_note(&self, id: NoteId, path: &VfsPath) -> Result<Option<SearchDoc>> {
        let meta = match self.vfs.stat(path).await {
            Ok(meta) => meta,
            Err(Error::NotFound { .. }) => return Ok(None),
            Err(e) => return Err(e),
        };
        let bytes = self.vfs.read(path).await?;
        self.extract_and_put(id, path, &bytes, meta.len, meta.modified)
            .await
    }

    /// Indexes every walked note the index does not currently hold (the
    /// light discovery pass behind saves of unknown ids and renames).
    async fn discover_new(&self) -> Result<()> {
        let known: HashSet<NoteId> = self.read_state().paths.keys().copied().collect();
        for note in walk_notes(self.vfs.as_ref()).await? {
            if known.contains(&note.id) {
                continue;
            }
            let WalkedNote { id, path, .. } = note;
            if let Some(doc) = self.refresh_note(id, &path).await? {
                self.install_doc(id, path, doc);
            }
        }
        Ok(())
    }

    /// Evicts one note from the engine and the store; its path goes too.
    /// Evicting an unknown id is a no-op (mirrors the store's remove).
    async fn evict(&self, id: NoteId) -> Result<()> {
        self.store.remove(id).await?;
        {
            let mut state = self.write_state();
            state.engine.evict(id);
            state.paths.remove(&id);
        }
        Ok(())
    }

    /// Installs one fresh document: engine upsert plus the walked path.
    fn install_doc(&self, id: NoteId, path: VfsPath, doc: SearchDoc) {
        let mut state = self.write_state();
        state.engine.upsert(doc);
        state.paths.insert(id, path);
    }

    /// Every indexed id, sorted (the affected set a rebuild reports).
    fn indexed_ids(&self) -> Vec<NoteId> {
        self.read_state().engine.docs.keys().copied().collect()
    }

    /// Runs a query against the in-memory index: clauses resolve to
    /// per-note match sets, intersect with AND, and come back ranked by
    /// BM25-weighted score (ties by [`NoteId`]). Delegates to the engine;
    /// execution is synchronous and total once parsed.
    ///
    /// # Errors
    /// The typed [`SearchError`] of every parse failure; execution itself
    /// is total.
    pub fn search(&self, query: &str) -> std::result::Result<Vec<SearchHit>, SearchError> {
        self.read_state().engine.search(query)
    }

    /// Quick-open: fuzzy subsequence match over each document's `file`
    /// and `title`, ranked (ties by [`NoteId`]). Delegates to the engine;
    /// total — an unmatchable needle yields an empty vec, never an error.
    #[must_use]
    pub fn find(&self, needle: &str) -> Vec<QuickOpenHit> {
        self.read_state().engine.find(needle)
    }

    /// Size-and-health snapshot: indexed documents, dictionary size, and
    /// the last full reconcile pass's report — the one
    /// [`Search::open`](Self::open) ran, unless
    /// [`reconcile`](Self::reconcile) or [`rebuild`](Self::rebuild) has
    /// run since (the D2 surfacing lesson: the numbers the user actually
    /// saw, without a re-run that, over just-opened state, could only
    /// report zeroes).
    #[must_use]
    pub fn stats(&self) -> SearchStats {
        let state = self.read_state();
        SearchStats {
            docs: state.engine.doc_count(),
            terms: state.engine.term_count(),
            last_reconcile: state.last_reconcile,
        }
    }

    /// Reads, extracts, and persists one note's fresh document. `None`
    /// when the note is junk — non-UTF-8 bytes, or an extraction failure
    /// (broken frontmatter) — which is skipped with a warning, not a walk
    /// failure.
    async fn extract_and_put(
        &self,
        id: NoteId,
        path: &VfsPath,
        bytes: &Bytes,
        len: u64,
        modified: Option<OffsetDateTime>,
    ) -> Result<Option<SearchDoc>> {
        let record = if let Ok(text) = std::str::from_utf8(bytes) {
            match text::extract(path, text) {
                Ok(doc) => SearchDocRecord::new(doc, len, modified),
                // The vault reads notes as UTF-8 Markdown; a note that
                // cannot be extracted is junk, not a reason to fail the
                // pass — the next pass retries it.
                Err(e) => {
                    tracing::warn!(path = %path, error = %e, "skipping unextractable note in search reconcile");
                    return Ok(None);
                }
            }
        } else {
            tracing::warn!(path = %path, "skipping non-UTF-8 note in search reconcile");
            return Ok(None);
        };
        let checksum = *blake3::hash(bytes).as_bytes();
        self.store.put(id, checksum, record.encode()?).await?;
        Ok(Some(record.doc))
    }

    /// Read guard that survives lock poisoning (state mutation is
    /// panic-free, so poisoning cannot indicate corruption).
    fn read_state(&self) -> RwLockReadGuard<'_, SearchState> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Write guard that survives lock poisoning (see [`Self::read_state`]).
    fn write_state(&self) -> RwLockWriteGuard<'_, SearchState> {
        self.state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Fast-path result: the decoded record when its stored `len` +
/// `modified` match the walk's values, else `None` (decode failures are
/// "not fresh" — the store is a cache).
fn fresh_record(note: &WalkedNote, payload: &Bytes) -> Option<SearchDocRecord> {
    let record = SearchDocRecord::decode(payload).ok()?;
    (record.len == note.len && record.modified == note.modified).then_some(record)
}

/// Walks `Notes/` recursively, collecting conforming note files (`.md`
/// extension plus a ULID segment — the same rule as the vault's
/// `list_notes`). The result is path-sorted for deterministic order.
///
/// The graph context walks identically; the duplication is deliberate —
/// search and graph are sibling contexts and neither imports the other.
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
            && let Ok(id) = itala_note::naming::note_id_from_path(&entry.path)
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
