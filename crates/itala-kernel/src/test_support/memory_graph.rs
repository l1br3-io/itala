//! [`MemoryGraphStore`] — a reference in-memory implementation of the
//! [`GraphStore`](crate::graph::GraphStore) port.
//!
//! Backed by a shared, mutex-guarded map of *serialized* records, so the
//! backend exercises the same record-level code shape as a real adapter:
//! cloning the handle yields a fresh store over the same "location" (the
//! port-conformance reopen contract), and garbage records can be injected
//! for the corruption check. Intended for fast unit tests throughout the
//! kernel and downstream crates.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use bytes::Bytes;

use crate::graph::{GraphStore, StoredNoteLinks};
use crate::{Error, NoteId, Result};

/// Serialized record shape — the memory analogue of a backend's on-disk
/// file. Private on purpose: each backend owns its record encoding.
#[derive(serde::Serialize, serde::Deserialize)]
struct GraphRecord {
    note_id: String,
    checksum: [u8; 32],
    payload: Vec<u8>,
}

impl GraphRecord {
    fn from_stored(stored: &StoredNoteLinks) -> Self {
        Self {
            note_id: stored.note_id.to_string(),
            checksum: stored.checksum,
            payload: stored.payload.to_vec(),
        }
    }

    fn to_stored(&self) -> Result<StoredNoteLinks> {
        Ok(StoredNoteLinks {
            note_id: self
                .note_id
                .parse()
                .map_err(|e| Error::invalid_id(format!("note id parse: {e}")))?,
            checksum: self.checksum,
            payload: Bytes::from(self.payload.clone()),
        })
    }
}

/// In-memory graph store: a cloneable handle over one shared record set.
#[derive(Clone, Default)]
pub struct MemoryGraphStore {
    records: Arc<Mutex<HashMap<NoteId, Bytes>>>,
}

impl MemoryGraphStore {
    /// Creates an empty in-memory graph store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of stored records.
    ///
    /// # Panics
    /// Panics if the internal lock is poisoned (another task panicked while
    /// holding it).
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.lock().expect("records lock").len()
    }

    /// Returns `true` if there are no stored records.
    ///
    /// # Panics
    /// Panics if the internal lock is poisoned (see [`Self::len`]).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Test hook: overwrites the raw record stored for `note_id` with
    /// arbitrary bytes, bypassing serialization.
    ///
    /// Exists so the shared port-conformance corruption check can inject a
    /// garbage record without a filesystem.
    ///
    /// # Panics
    /// Panics if the internal lock is poisoned (see [`Self::len`]).
    pub fn inject_raw_record(&self, note_id: NoteId, raw: Bytes) {
        self.records
            .lock()
            .expect("records lock")
            .insert(note_id, raw);
    }
}

impl GraphStore for MemoryGraphStore {
    // GOTCHA: no body here awaits, so these are plain functions that return a
    // finished future. An `async fn` without `.await` draws
    // clippy::unused_async_trait_impl, which the workspace denies.
    fn put(
        &self,
        note_id: NoteId,
        checksum: [u8; 32],
        payload: Bytes,
    ) -> impl Future<Output = Result<()>> {
        let stored = StoredNoteLinks {
            note_id,
            checksum,
            payload,
        };
        let result = serde_json::to_vec(&GraphRecord::from_stored(&stored))
            .map(|raw| {
                self.records
                    .lock()
                    .expect("records lock")
                    .insert(note_id, Bytes::from(raw));
            })
            .map_err(|e| Error::config(format!("serialize graph record: {e}")));
        std::future::ready(result)
    }

    fn remove(&self, note_id: NoteId) -> impl Future<Output = Result<()>> {
        self.records.lock().expect("records lock").remove(&note_id);
        std::future::ready(Ok(()))
    }

    fn load(&self) -> impl Future<Output = Result<Vec<StoredNoteLinks>>> {
        let records = self.records.lock().expect("records lock");
        let mut out = Vec::with_capacity(records.len());
        for (key, raw) in records.iter() {
            match serde_json::from_slice::<GraphRecord>(raw) {
                Ok(record) => match record.to_stored() {
                    Ok(stored) => out.push(stored),
                    Err(e) => {
                        tracing::warn!(note_id = %key, error = %e, "skipping corrupt graph record");
                    }
                },
                Err(e) => {
                    tracing::warn!(note_id = %key, error = %e, "skipping corrupt graph record");
                }
            }
        }
        // Guard has a significant Drop — release it at last use.
        drop(records);
        std::future::ready(Ok(out))
    }

    fn clear(&self) -> impl Future<Output = Result<()>> {
        self.records.lock().expect("records lock").clear();
        std::future::ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn put_load_round_trip() {
        let store = MemoryGraphStore::new();
        let note = NoteId::new();
        store
            .put(note, [1u8; 32], Bytes::from_static(b"opaque"))
            .await
            .unwrap();
        let loaded = store.load().await.unwrap();
        assert_eq!(
            loaded.as_slice(),
            &[StoredNoteLinks {
                note_id: note,
                checksum: [1u8; 32],
                payload: Bytes::from_static(b"opaque"),
            }][..]
        );
    }

    #[tokio::test]
    async fn clone_shares_location() {
        let base = MemoryGraphStore::new();
        base.put(NoteId::new(), [0u8; 32], Bytes::new())
            .await
            .unwrap();
        let reopened = base.clone();
        assert_eq!(reopened.load().await.unwrap().len(), 1);
    }
}
