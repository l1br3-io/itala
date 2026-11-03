//! The note link graph: raw projections persisted, resolved edges derived
//! per census generation. Canonical Markdown always wins over the store.
//!
//! This is the M3 bounded context ([`Graph`]): it walks `Notes/`, extracts
//! every note's links into a versioned [`projection::NoteProjection`],
//! persists those raw projections through the kernel's graph-store port,
//! and derives the resolved [`edges::EdgeMap`] in memory from
//! `(all raw projections, census)` — never persisted. Unlinked
//! [`mentions`] ride the same projections: keys are matched in prose at
//! extraction time, and key-census changes re-scan lazily on the next
//! [`Graph::mentions`] query. The store is a cache; the filesystem is the
//! truth, and reconciliation repairs any drift between them.
//!
//! Lock discipline: queries are synchronous over a `std::sync::RwLock`
//! (the async [`Graph::mentions`] resolves its lazy re-scan first, then
//! reads state); mutators do their awaited I/O first and install results
//! in one lock-held compute step — a guard never crosses an `.await`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod edges;
pub mod mentions;
pub mod projection;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use bytes::Bytes;
use itala_kernel::graph::{DynGraphStore, StoredNoteLinks};
use itala_kernel::link_lookup::LinkOccurrence;
use itala_kernel::vfs::DynVfs;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{Error, EventBus, KernelEvent, NoteId, Result};
use itala_note::links::LinkIndex;
use itala_note::model::Span;
use itala_note::naming::{note_id_from_path, slug_from_path};
use itala_note::parse::SyntaxModel;
use itala_note::resolver::NoteCensus;
use time::OffsetDateTime;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

pub use edges::{Backlink, OutgoingLink, UnresolvedLink, UnresolvedReason};
pub use mentions::{KeyCensus, Mention};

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
    /// The mention key census (title else slug) over the walked world.
    mention_census: mentions::KeyCensus,
    /// Whether any projection's mention hits predate the current key
    /// census (stale stamp) — the lazy re-scan trigger.
    mentions_dirty: bool,
    /// The report of the last full reconcile pass (open, `Lagged`
    /// recovery, or `rebuild`). Event-path installs leave it alone:
    /// they are not reconcile passes.
    last_reconcile: ReconcileReport,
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
            mention_census: mentions::KeyCensus::default(),
            mentions_dirty: false,
            last_reconcile: ReconcileReport::default(),
        }
    }

    /// Installs a freshly walked world: rebuilds the census (bumping the
    /// generation when it changed), recomputes the edge map, and rebuilds
    /// the mention key census — marking mentions dirty whenever any
    /// projection's hits were scanned against a different census (which
    /// is also every v1 payload: never scanned).
    fn install(
        &mut self,
        order: Vec<(NoteId, VfsPath)>,
        projections: HashMap<NoteId, projection::NoteProjection>,
    ) {
        let census = NoteCensus::from_notes(order.iter().map(|(id, path)| (*id, path)));
        if census != *self.census {
            self.generation += 1;
        }
        let mention_census = mentions::KeyCensus::build(order.iter().filter_map(|(id, path)| {
            let key = projections
                .get(id)
                .map_or_else(|| slug_from_path(path), |p| p.mention_key(path));
            key.map(|key| (*id, key))
        }));
        self.mentions_dirty = order.iter().any(|(id, _)| {
            projections
                .get(id)
                .is_some_and(|p| p.mention_scan != Some(mention_census.fingerprint()))
        });
        self.paths = order.iter().cloned().collect();
        self.projections = projections;
        self.edges = edges::EdgeMap::build(&order, &self.projections, &census);
        self.census = Arc::new(census);
        self.mention_census = mention_census;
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

        // The then-current key census for extraction-time mention scans:
        // whatever the store still knows about each walked note's key
        // (stored title, else the slug). On a warm reopen this is the
        // last session's final census, so body-only edits stay clean.
        let scan_census = mentions::KeyCensus::build(walked.iter().filter_map(|note| {
            let key = stored
                .get(&note.id)
                .and_then(|record| projection::NoteProjection::decode(&record.payload).ok())
                .and_then(|p| p.mention_key(&note.path))
                .or_else(|| slug_from_path(&note.path));
            key.map(|key| (note.id, key))
        }));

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
            if let Some(fresh) = self
                .store_projection(
                    note.id,
                    &note.path,
                    &bytes,
                    note.len,
                    note.modified,
                    &scan_census,
                )
                .await?
            {
                live.insert(note.id, fresh);
            }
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
        {
            let mut state = self.write_state();
            state.install(order, live);
            state.last_reconcile = report;
        }
        Ok(report)
    }

    /// The report of the most recent full reconcile pass — the one
    /// [`Graph::open`](Self::open) ran, unless [`reconcile`](Self::reconcile)
    /// or [`rebuild`](Self::rebuild) has run since. Surfaces the real
    /// repair numbers without re-running a pass that, over just-opened
    /// state, could only report zeroes.
    pub fn last_reconcile(&self) -> ReconcileReport {
        self.read_state().last_reconcile
    }

    /// Drops every stored projection and re-derives the whole vault from
    /// canonical Markdown — the explicit repair path for whatever the
    /// len+mtime fast path cannot see (granularity misses, corrupt
    /// records). Publishes nothing (R3: a 10k-note rebuild must not flood
    /// the 1024-capacity bus into `Lagged` storms; live views reconcile).
    ///
    /// # Errors
    /// Propagates VFS and store failures.
    pub async fn rebuild(&self) -> Result<ReconcileReport> {
        self.store.clear().await?;
        self.reconcile().await
    }

    /// Applies one kernel event to the graph — the event-mode core the
    /// [`spawn`](Self::spawn) helper pumps the bus into.
    ///
    /// Returns the ids whose link state changed (outgoing or backlinks)
    /// plus the event's own ids; the caller publishes
    /// [`KernelEvent::LinksUpdated`] per id. Handlers are idempotent —
    /// duplicates are valid (best-effort delivery, ADR-0007).
    /// `NoteChanged` is deliberately ignored (hot path, editor milestone).
    ///
    /// # Errors
    /// Propagates VFS and store failures.
    pub async fn handle_event(&self, event: KernelEvent) -> Result<Vec<NoteId>> {
        match event {
            KernelEvent::NoteSaved { id } => self.on_saved(id).await,
            KernelEvent::NoteDeleted { id } => self.on_deleted(id).await,
            KernelEvent::NoteRenamed { from, to } => self.on_renamed(from, to).await,
            // NoteChanged is deliberately unhooked (hot path, editor
            // milestone), as is everything the graph does not own.
            _ => Ok(Vec::new()),
        }
    }

    /// Spawns the event-mode subscriber: a task that pumps the bus into
    /// [`Graph::handle_event`], publishes `LinksUpdated { id }` for every
    /// changed id, falls back to a full [`Graph::reconcile`] on `Lagged`
    /// (ADR-0007), and stops when `token` is cancelled. `await` the join
    /// handle to confirm shutdown.
    ///
    /// The subscription is created synchronously, so every event
    /// published after this call returns is received.
    pub fn spawn(
        graph: Arc<Self>,
        bus: EventBus,
        token: CancellationToken,
    ) -> tokio::task::JoinHandle<()> {
        let mut subscriber = bus.subscribe();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = token.cancelled() => break,
                    received = subscriber.recv() => match received {
                        Ok(event) => match graph.handle_event(event).await {
                            Ok(changed) => {
                                for id in changed {
                                    bus.publish(KernelEvent::LinksUpdated { id });
                                }
                            }
                            Err(e) => {
                                tracing::warn!(error = %e, "graph event handler failed");
                            }
                        },
                        Err(RecvError::Lagged(skipped)) => {
                            tracing::warn!(skipped, "graph subscriber lagged: full reconcile");
                            if let Err(e) = graph.reconcile().await {
                                tracing::warn!(error = %e, "graph lagged reconcile failed");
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
        let before = self.snapshot();
        let scan_census = self.read_state().mention_census.clone();
        let (mut order, mut projections) = self.current_world();
        let known = order
            .iter()
            .find(|(nid, _)| *nid == id)
            .map(|(_, path)| path.clone());
        if let Some(path) = known {
            if let Some(fresh) = self.refresh_note(id, &path, &scan_census).await? {
                projections.insert(id, fresh);
            } else {
                // Vanished between event and handling: fall back to
                // eviction semantics.
                self.store.remove(id).await?;
                order.retain(|(nid, _)| *nid != id);
                projections.remove(&id);
            }
        } else {
            let walked = walk_notes(self.vfs.as_ref()).await?;
            order = walked.iter().map(|n| (n.id, n.path.clone())).collect();
            for (nid, path) in &order {
                if !projections.contains_key(nid)
                    && let Some(fresh) = self.refresh_note(*nid, path, &scan_census).await?
                {
                    projections.insert(*nid, fresh);
                }
            }
        }
        Ok(self.install_and_diff(&before, order, projections, [id]))
    }

    /// `NoteDeleted`: evict the projection and rebuild the census.
    async fn on_deleted(&self, id: NoteId) -> Result<Vec<NoteId>> {
        let before = self.snapshot();
        let (mut order, mut projections) = self.current_world();
        self.store.remove(id).await?;
        order.retain(|(nid, _)| *nid != id);
        projections.remove(&id);
        Ok(self.install_and_diff(&before, order, projections, [id]))
    }

    /// `NoteRenamed { from, to }`: the two-`NoteId` reality. `from` is
    /// evicted; a light walk discovers the destination (its id is
    /// re-derived from the destination filename); the census and every
    /// affected edge are recomputed.
    async fn on_renamed(&self, from: NoteId, to: NoteId) -> Result<Vec<NoteId>> {
        let before = self.snapshot();
        let scan_census = self.read_state().mention_census.clone();
        let (mut order, mut projections) = self.current_world();
        self.store.remove(from).await?;
        order.retain(|(nid, _)| *nid != from);
        projections.remove(&from);
        let walked = walk_notes(self.vfs.as_ref()).await?;
        order = walked.iter().map(|n| (n.id, n.path.clone())).collect();
        for note in &walked {
            if !projections.contains_key(&note.id)
                && let Some(fresh) = self.refresh_note(note.id, &note.path, &scan_census).await?
            {
                projections.insert(note.id, fresh);
            }
        }
        Ok(self.install_and_diff(&before, order, projections, [from, to]))
    }

    /// Stats, reads, extracts, and persists one note at `path`. `None`
    /// when the file is gone or not UTF-8 (callers decide what that
    /// means for their flow).
    async fn refresh_note(
        &self,
        id: NoteId,
        path: &VfsPath,
        scan_census: &mentions::KeyCensus,
    ) -> Result<Option<projection::NoteProjection>> {
        let meta = match self.vfs.stat(path).await {
            Ok(meta) => meta,
            Err(Error::NotFound { .. }) => return Ok(None),
            Err(e) => return Err(e),
        };
        let bytes = self.vfs.read(path).await?;
        self.store_projection(id, path, &bytes, meta.len, meta.modified, scan_census)
            .await
    }

    /// Hashes, extracts, and persists one note's fresh projection, mention
    /// hits included — scanned against `scan_census`, the census current
    /// when extraction began. `None` when the bytes are not UTF-8 — junk,
    /// not a walk failure.
    async fn store_projection(
        &self,
        id: NoteId,
        path: &VfsPath,
        bytes: &Bytes,
        len: u64,
        modified: Option<OffsetDateTime>,
        scan_census: &mentions::KeyCensus,
    ) -> Result<Option<projection::NoteProjection>> {
        let Some(text) = std::str::from_utf8(bytes).map_err(|_| ()).ok() else {
            // The vault reads notes as UTF-8; a stray binary file with a
            // conforming name is junk, not a reason to fail the walk.
            tracing::warn!(path = %path, "skipping non-UTF-8 note in graph reconcile");
            return Ok(None);
        };
        let checksum = *blake3::hash(bytes).as_bytes();
        // One parse feeds both extractions — the mention scan reuses the
        // link index's model instead of re-parsing.
        let model = parse_model(text);
        let index = LinkIndex::extract(&model, text);
        let own_key = mentions::note_key(text, path);
        let hits = mentions::scan(
            text,
            &model,
            scan_census.keys(),
            own_key.as_deref().unwrap_or_default(),
        );
        let fresh = projection::NoteProjection::from_extraction(
            &index,
            own_key,
            hits,
            Some(scan_census.fingerprint()),
            len,
            modified,
        )?;
        self.store.put(id, checksum, fresh.encode()?).await?;
        Ok(Some(fresh))
    }

    /// Pre-mutation world snapshot for publication diffing.
    fn snapshot(&self) -> Snapshot {
        let state = self.read_state();
        Snapshot {
            paths: state.paths.clone(),
            edges: state.edges.clone(),
        }
    }

    /// Clones the walked set and live projections for an event mutation.
    fn current_world(
        &self,
    ) -> (
        Vec<(NoteId, VfsPath)>,
        HashMap<NoteId, projection::NoteProjection>,
    ) {
        let state = self.read_state();
        (state.order.clone(), state.projections.clone())
    }

    /// Installs the post-mutation world and returns the sorted, deduped
    /// union of link-state changes and `mutated` (the event's own ids).
    fn install_and_diff(
        &self,
        before: &Snapshot,
        order: Vec<(NoteId, VfsPath)>,
        projections: HashMap<NoteId, projection::NoteProjection>,
        mutated: impl IntoIterator<Item = NoteId>,
    ) -> Vec<NoteId> {
        let changed = {
            let mut state = self.write_state();
            state.install(order, projections);
            let changed = link_state_changed(before, &state);
            drop(state); // release before returning into caller flows
            changed
        };
        let mut ids: Vec<NoteId> = changed.into_iter().chain(mutated).collect();
        ids.sort();
        ids.dedup();
        ids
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
    /// count; mentions never do — they are a different relation, surfaced
    /// by [`Self::mentions`].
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

    /// Notes whose prose mentions `note`'s key without linking it, walked
    /// order, spans slicing into each source note's text.
    ///
    /// Mention identity is the key string, not the note id: when several
    /// notes share a key — the same frontmatter `title`, or the same
    /// slug fallback — every prose hit of that key is returned for EACH
    /// of them, since the prose does mention every note carrying that
    /// title. Spans still slice into each source note's own text.
    ///
    /// Recompute is lazy (R4): key-census changes — title edits, renames,
    /// creates — mark the index dirty and nothing else; the first call
    /// after that performs exactly one full re-scan before answering,
    /// while plain body edits were already answered by their
    /// extraction-time scan. Concurrent calls may race and re-scan more
    /// than once; results stay correct. Mentions never count as edges
    /// ([`Self::orphans`] ignores them).
    ///
    /// # Errors
    /// Propagates VFS and store failures from the lazy re-scan.
    pub async fn mentions(&self, note: NoteId) -> Result<Vec<Mention>> {
        // One pass can discover a different census than it scanned
        // against: v1 payloads resolve to slugs until their first read
        // reveals a title, and un-reconciled drift behaves alike. The
        // pass installs the fresh keys, so a second pass scans against
        // them and converges (absent concurrent writes; further drift
        // defers to the next query rather than looping).
        for _ in 0..2 {
            if !self.read_state().mentions_dirty {
                break;
            }
            self.rescan_mentions().await?;
        }
        let out = {
            let state = self.read_state();
            let Some(key) = state.mention_census.key_of(note) else {
                return Ok(Vec::new());
            };
            let mut out = Vec::new();
            for (id, _) in &state.order {
                // Self-mentions cannot appear: the scan skips the
                // source's own key, so no id==note guard is needed here.
                let Some(projection) = state.projections.get(id) else {
                    continue;
                };
                for hit in &projection.mentions {
                    if hit.key == *key {
                        out.push(Mention {
                            source: *id,
                            span: Span {
                                start: hit.span.start,
                                end: hit.span.end,
                            },
                        });
                    }
                }
            }
            drop(state); // release the read guard before returning
            out
        };
        Ok(out)
    }

    /// The lazy full re-scan behind a dirty mention index: re-reads every
    /// walked note, re-derives its projection against the current key
    /// census, and re-puts it — v1 payloads upgrade to v2 here. Vanished
    /// or non-UTF-8 notes keep their previous projection; the next
    /// reconcile repairs those ids.
    ///
    /// # Errors
    /// Propagates VFS and store failures.
    async fn rescan_mentions(&self) -> Result<()> {
        let (order, census) = {
            let state = self.read_state();
            (state.order.clone(), state.mention_census.clone())
        };
        let mut fresh = HashMap::with_capacity(order.len());
        for (id, path) in &order {
            let meta = match self.vfs.stat(path).await {
                Ok(meta) => meta,
                Err(Error::NotFound { .. }) => continue, // drift; reconcile repairs
                Err(e) => return Err(e),
            };
            let bytes = self.vfs.read(path).await?;
            if let Some(projection) = self
                .store_projection(*id, path, &bytes, meta.len, meta.modified, &census)
                .await?
            {
                fresh.insert(*id, projection);
            }
        }
        let (order, mut projections) = self.current_world();
        for (id, projection) in fresh {
            projections.insert(id, projection);
        }
        self.write_state().install(order, projections);
        Ok(())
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

impl itala_kernel::link_lookup::LinkOccurrenceLookup for Graph {
    fn occurrences_of(&self, note_path: &VfsPath) -> Vec<LinkOccurrence> {
        // Sync read of the edge map: one lock scope, no I/O, nothing held
        // across a caller's awaits. The incoming lists hold exactly the
        // links (any layer) whose resolution is this path.
        let mut out: Vec<LinkOccurrence> = {
            let state = self.read_state();
            state
                .edges
                .backlinks(note_path)
                .iter()
                .filter_map(|backlink| {
                    let path = state.paths.get(&backlink.source)?;
                    Some(LinkOccurrence {
                        note_id: backlink.source,
                        path: path.clone(),
                        start: backlink.span.start,
                        end: backlink.span.end,
                    })
                })
                .collect()
        };
        out.sort_by(|a, b| {
            a.path
                .as_str()
                .cmp(b.path.as_str())
                .then(a.start.cmp(&b.start))
        });
        out
    }
}

/// Pre-mutation world snapshot: what publication diffing compares against.
struct Snapshot {
    paths: HashMap<NoteId, VfsPath>,
    edges: edges::EdgeMap,
}

/// Ids whose link state (outgoing or backlinks) differed between the
/// pre-mutation snapshot and the installed state.
fn link_state_changed(before: &Snapshot, state: &GraphState) -> Vec<NoteId> {
    before
        .paths
        .keys()
        .chain(state.paths.keys())
        .copied()
        .collect::<HashSet<_>>()
        .into_iter()
        .filter(|id| {
            before.edges.outgoing(*id) != state.edges.outgoing(*id)
                || backlinks_of(&before.paths, &before.edges, *id)
                    != backlinks_of(&state.paths, &state.edges, *id)
        })
        .collect()
}

/// Backlinks for a note id resolved through a paths map.
fn backlinks_of(
    paths: &HashMap<NoteId, VfsPath>,
    edges: &edges::EdgeMap,
    id: NoteId,
) -> Vec<Backlink> {
    paths
        .get(&id)
        .map(|path| edges.backlinks(path))
        .unwrap_or_default()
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

/// Parses one note into the typed syntax model shared by link extraction
/// and the mention scan.
///
/// Panics never in practice: parse only fails on engine timeouts, which
/// Itala never sets — the same stance as the vault's rewrite path.
fn parse_model(text: &str) -> SyntaxModel {
    SyntaxModel::parse(text).expect("parse only fails on engine timeouts, which Itala never sets")
}
