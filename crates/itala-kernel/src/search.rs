//! Durable, rebuildable persistence for the search context's per-note
//! search document (ADR-0004 §1, M4). Payloads are opaque: the context
//! owns their schema; the store never interprets them.
//!
//! Each [`crate::NoteId`] may have one stored search document — the search
//! context's serialized tokenized view of the note (title, body, tags,
//! filename terms with positions) — plus the BLAKE3 checksum of the note
//! content at index time. That checksum is the reconcile-on-open freshness
//! key: when it differs from the note's current checksum, the stored
//! document is stale and gets re-derived.
//!
//! ## Payload opacity
//!
//! Payloads are **opaque**: the search context owns their schema and the
//! store never interprets them (ADR-0004 §6 rejects a generic
//! structured-store trait for exactly this reason). The store persists
//! bytes plus a checksum — nothing more — a structural twin of
//! [`crate::graph::GraphStore`].
//!
//! ## Dual-trait pattern
//!
//! Mirroring [`crate::history::HistoryStore`] /
//! [`crate::history::DynHistoryStore`] (ADR-0003) and
//! [`crate::graph::GraphStore`] / [`crate::graph::DynGraphStore`]: a
//! native-async [`SearchStore`] for static dispatch, plus an object-safe
//! [`DynSearchStore`] shadow built with `#[async_trait]` for runtime
//! dispatch (used by the search context and CLI wiring that hold
//! `Arc<dyn DynSearchStore>`). Bridge with [`into_dyn_search`].
//!
//! This port lands as part of ADR-0004 §1 (M4).

use async_trait::async_trait;
use bytes::Bytes;

use crate::{NoteId, Result};

/// One stored search document, as returned by [`SearchStore::load`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSearchDoc {
    /// The note this document belongs to.
    pub note_id: NoteId,
    /// BLAKE3 checksum of the canonical Markdown at index time — the
    /// reconcile-on-open freshness key.
    pub checksum: [u8; 32],
    /// Opaque serialized search document (context-defined schema; the
    /// store never interprets it).
    pub payload: Bytes,
}

// Compile-time auto-trait assertion.
const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const E: fn() = check::<StoredSearchDoc>;
    const _: [(); 0] = [(); {
        let _ = E;
        0
    }];
};

/// The native-async search-store port — for monomorphized/static dispatch.
///
/// Implement on a storage backend. For runtime dispatch (e.g. holding an
/// arbitrary backend behind a trait object), wrap it with
/// [`into_dyn_search`].
pub trait SearchStore: Send + Sync {
    /// Upserts one note's search document: a later `put` for the same
    /// [`NoteId`] replaces the earlier record entirely.
    fn put(
        &self,
        note_id: NoteId,
        checksum: [u8; 32],
        payload: Bytes,
    ) -> impl std::future::Future<Output = Result<()>> + Send;

    /// Evicts one note's search document (note deleted, or renamed away).
    ///
    /// Removing a note with no stored document is not an error — the
    /// reconcile path evicts ids that may never have been indexed.
    fn remove(&self, note_id: NoteId) -> impl std::future::Future<Output = Result<()>> + Send;

    /// Loads every stored document (empty store → empty vec).
    fn load(&self) -> impl std::future::Future<Output = Result<Vec<StoredSearchDoc>>> + Send;

    /// Discards every stored document. The rebuild path — this is derived
    /// state, safe to drop and re-derive (ADR-0004 §5).
    fn clear(&self) -> impl std::future::Future<Output = Result<()>> + Send;
}

/// Object-safe shadow of [`SearchStore`], built with `#[async_trait]` for
/// runtime dispatch as `Box<dyn DynSearchStore>` / `Arc<dyn DynSearchStore>`.
///
/// Method signatures mirror [`SearchStore`] exactly. Use [`into_dyn_search`]
/// to bridge a concrete [`SearchStore`] into a `Box<dyn DynSearchStore>`.
#[async_trait]
pub trait DynSearchStore: Send + Sync {
    /// Upserts one note's search document. See [`SearchStore::put`].
    async fn put(&self, note_id: NoteId, checksum: [u8; 32], payload: Bytes) -> Result<()>;

    /// Evicts one note's search document. See [`SearchStore::remove`].
    async fn remove(&self, note_id: NoteId) -> Result<()>;

    /// Loads every stored document. See [`SearchStore::load`].
    async fn load(&self) -> Result<Vec<StoredSearchDoc>>;

    /// Discards every stored document. See [`SearchStore::clear`].
    async fn clear(&self) -> Result<()>;
}

/// Adapter that bridges any [`SearchStore`] into a [`DynSearchStore`] object.
pub struct IntoDynSearch<S: SearchStore> {
    inner: S,
}

/// Wraps a concrete [`SearchStore`] into a boxed [`DynSearchStore`] for
/// runtime dispatch.
///
/// The implementor must be `'static` (no borrowed state).
///
/// ```
/// use bytes::Bytes;
/// use itala_kernel::search::{DynSearchStore, SearchStore, into_dyn_search};
/// use itala_kernel::{NoteId, Result};
///
/// struct MyStore;
/// impl SearchStore for MyStore {
///     async fn put(&self, _n: NoteId, _c: [u8; 32], _p: Bytes) -> Result<()> { Ok(()) }
///     async fn remove(&self, _n: NoteId) -> Result<()> { Ok(()) }
///     async fn load(&self) -> Result<Vec<itala_kernel::search::StoredSearchDoc>> { Ok(Vec::new()) }
///     async fn clear(&self) -> Result<()> { Ok(()) }
/// }
///
/// let _dyn: Box<dyn DynSearchStore> = into_dyn_search(MyStore);
/// ```
#[must_use]
pub fn into_dyn_search<S: SearchStore + 'static>(store: S) -> Box<dyn DynSearchStore> {
    Box::new(IntoDynSearch { inner: store })
}

#[async_trait]
impl<S: SearchStore> DynSearchStore for IntoDynSearch<S> {
    async fn put(&self, note_id: NoteId, checksum: [u8; 32], payload: Bytes) -> Result<()> {
        self.inner.put(note_id, checksum, payload).await
    }
    async fn remove(&self, note_id: NoteId) -> Result<()> {
        self.inner.remove(note_id).await
    }
    async fn load(&self) -> Result<Vec<StoredSearchDoc>> {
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
        fn _accepts_dyn(_: &dyn DynSearchStore) {}
        let _ = _accepts_dyn;
    }
}
