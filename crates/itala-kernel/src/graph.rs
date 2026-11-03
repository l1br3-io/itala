//! The [`GraphStore`] port: per-note derived link-state persistence.
//!
//! Each [`crate::NoteId`] may have one stored link projection — the graph
//! context's serialized view of the note's outgoing links — plus the BLAKE3
//! checksum of the note content at index time. That checksum is the
//! reconcile-on-open freshness key: when it differs from the note's current
//! checksum, the stored projection is stale and gets re-derived.
//!
//! ## Payload opacity
//!
//! Payloads are **opaque**: the graph context owns their schema and the
//! store never interprets them (ADR-0004 §6 rejects a generic
//! structured-store trait for exactly this reason). The store persists
//! bytes plus a checksum — nothing more — mirroring
//! [`crate::history::HistoryStore`].
//!
//! ## Dual-trait pattern
//!
//! Mirroring [`crate::history::HistoryStore`] /
//! [`crate::history::DynHistoryStore`] (ADR-0003): a native-async
//! [`GraphStore`] for static dispatch, plus an object-safe [`DynGraphStore`]
//! shadow built with `#[async_trait]` for runtime dispatch (used by the
//! graph context and CLI wiring that hold `Arc<dyn DynGraphStore>`).
//! Bridge with [`into_dyn_graph`].
//!
//! This port lands as part of ADR-0004 §1 (M3).

use async_trait::async_trait;
use bytes::Bytes;

use crate::{NoteId, Result};

/// One stored link projection, as returned by [`GraphStore::load`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredNoteLinks {
    /// The note this projection belongs to.
    pub note_id: NoteId,
    /// BLAKE3 checksum of the canonical Markdown at index time — the
    /// reconcile-on-open freshness key.
    pub checksum: [u8; 32],
    /// Opaque serialized projection (context-defined schema; the store
    /// never interprets it).
    pub payload: Bytes,
}

// Compile-time auto-trait assertion.
const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const E: fn() = check::<StoredNoteLinks>;
    const _: [(); 0] = [(); {
        let _ = E;
        0
    }];
};

/// The native-async graph-store port — for monomorphized/static dispatch.
///
/// Implement on a storage backend. For runtime dispatch (e.g. holding an
/// arbitrary backend behind a trait object), wrap it with
/// [`into_dyn_graph`].
pub trait GraphStore: Send + Sync {
    /// Upserts one note's projection: a later `put` for the same
    /// [`NoteId`] replaces the earlier record entirely.
    fn put(
        &self,
        note_id: NoteId,
        checksum: [u8; 32],
        payload: Bytes,
    ) -> impl std::future::Future<Output = Result<()>> + Send;

    /// Evicts one note's projection (note deleted, or renamed away).
    ///
    /// Removing a note with no stored projection is not an error — the
    /// reconcile path evicts ids that may never have been indexed.
    fn remove(&self, note_id: NoteId) -> impl std::future::Future<Output = Result<()>> + Send;

    /// Loads every stored projection (empty store → empty vec).
    fn load(&self) -> impl std::future::Future<Output = Result<Vec<StoredNoteLinks>>> + Send;

    /// Discards every stored projection. The rebuild path — this is
    /// derived state, safe to drop and re-derive (ADR-0004 §5).
    fn clear(&self) -> impl std::future::Future<Output = Result<()>> + Send;
}

/// Object-safe shadow of [`GraphStore`], built with `#[async_trait]` for
/// runtime dispatch as `Box<dyn DynGraphStore>` / `Arc<dyn DynGraphStore>`.
///
/// Method signatures mirror [`GraphStore`] exactly. Use [`into_dyn_graph`]
/// to bridge a concrete [`GraphStore`] into a `Box<dyn DynGraphStore>`.
#[async_trait]
pub trait DynGraphStore: Send + Sync {
    /// Upserts one note's projection. See [`GraphStore::put`].
    async fn put(&self, note_id: NoteId, checksum: [u8; 32], payload: Bytes) -> Result<()>;

    /// Evicts one note's projection. See [`GraphStore::remove`].
    async fn remove(&self, note_id: NoteId) -> Result<()>;

    /// Loads every stored projection. See [`GraphStore::load`].
    async fn load(&self) -> Result<Vec<StoredNoteLinks>>;

    /// Discards every stored projection. See [`GraphStore::clear`].
    async fn clear(&self) -> Result<()>;
}

/// Adapter that bridges any [`GraphStore`] into a [`DynGraphStore`] object.
pub struct IntoDynGraph<G: GraphStore> {
    inner: G,
}

/// Wraps a concrete [`GraphStore`] into a boxed [`DynGraphStore`] for
/// runtime dispatch.
///
/// The implementor must be `'static` (no borrowed state).
///
/// ```
/// use bytes::Bytes;
/// use itala_kernel::graph::{DynGraphStore, GraphStore, into_dyn_graph};
/// use itala_kernel::{NoteId, Result};
///
/// struct MyStore;
/// impl GraphStore for MyStore {
///     async fn put(&self, _n: NoteId, _c: [u8; 32], _p: Bytes) -> Result<()> { Ok(()) }
///     async fn remove(&self, _n: NoteId) -> Result<()> { Ok(()) }
///     async fn load(&self) -> Result<Vec<itala_kernel::graph::StoredNoteLinks>> { Ok(Vec::new()) }
///     async fn clear(&self) -> Result<()> { Ok(()) }
/// }
///
/// let _dyn: Box<dyn DynGraphStore> = into_dyn_graph(MyStore);
/// ```
#[must_use]
pub fn into_dyn_graph<G: GraphStore + 'static>(store: G) -> Box<dyn DynGraphStore> {
    Box::new(IntoDynGraph { inner: store })
}

#[async_trait]
impl<G: GraphStore> DynGraphStore for IntoDynGraph<G> {
    async fn put(&self, note_id: NoteId, checksum: [u8; 32], payload: Bytes) -> Result<()> {
        self.inner.put(note_id, checksum, payload).await
    }
    async fn remove(&self, note_id: NoteId) -> Result<()> {
        self.inner.remove(note_id).await
    }
    async fn load(&self) -> Result<Vec<StoredNoteLinks>> {
        self.inner.load().await
    }
    async fn clear(&self) -> Result<()> {
        self.inner.clear().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dyn_port_is_object_safe() {
        fn _accepts_dyn(_: &dyn DynGraphStore) {}
        let _ = _accepts_dyn;
    }
}
