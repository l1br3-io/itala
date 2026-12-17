//! [`MemorySearchStore`] — a reference in-memory implementation of the
//! [`SearchStore`](crate::search::SearchStore) port.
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

use crate::search::{SearchStore, StoredSearchDoc};
use crate::{Error, NoteId, Result};

/// Serialized record shape — the memory analogue of a backend's on-disk
/// file. Private on purpose: each backend owns its record encoding.
#[derive(serde::Serialize, serde::Deserialize)]
struct SearchRecord {
    note_id: String,
    checksum: [u8; 32],
    payload: Vec<u8>,
}

impl SearchRecord {
    fn from_stored(stored: &StoredSearchDoc) -> Self {
        Self {
            note_id: stored.note_id.to_string(),
            checksum: stored.checksum,
            payload: stored.payload.to_vec(),
        }
    }

    fn to_stored(&self) -> Result<StoredSearchDoc> {
        Ok(StoredSearchDoc {
            note_id: self
                .note_id
                .parse()
                .map_err(|e| Error::invalid_id(format!("note id parse: {e}")))?,
            checksum: self.checksum,
            payload: Bytes::from(self.payload.clone()),
        })
    }
}

/// In-memory search store: a cloneable handle over one shared record set.
#[derive(Clone, Default)]
pub struct MemorySearchStore {
    records: Arc<Mutex<HashMap<NoteId, Bytes>>>,
}

impl MemorySearchStore {
    /// Creates an empty in-memory search store.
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

impl SearchStore for MemorySearchStore {
    // GOTCHA: no body here awaits, so these are plain functions that return a
    // finished future. An `async fn` without `.await` draws
    // clippy::unused_async_trait_impl, which the workspace denies.
    fn put(
        &self,
        note_id: NoteId,
        checksum: [u8; 32],
        payload: Bytes,
    ) -> impl Future<Output = Result<()>> {
        let stored = StoredSearchDoc {
            note_id,
            checksum,
            payload,
        };
        let result = serde_json::to_vec(&SearchRecord::from_stored(&stored))
            .map(|raw| {
                self.records
                    .lock()
                    .expect("records lock")
                    .insert(note_id, Bytes::from(raw));
            })
            .map_err(|e| Error::config(format!("serialize search record: {e}")));
        std::future::ready(result)
    }

    fn remove(&self, note_id: NoteId) -> impl Future<Output = Result<()>> {
        self.records.lock().expect("records lock").remove(&note_id);
        std::future::ready(Ok(()))
    }

    fn load(&self) -> impl Future<Output = Result<Vec<StoredSearchDoc>>> {
        let records = self.records.lock().expect("records lock");
        let mut out = Vec::with_capacity(records.len());
        for (key, raw) in records.iter() {
            match serde_json::from_slice::<SearchRecord>(raw) {
                Ok(record) => match record.to_stored() {
                    Ok(stored) => out.push(stored),
                    Err(e) => {
                        tracing::warn!(note_id = %key, error = %e, "skipping corrupt search record");
                    }
                },
                Err(e) => {
                    tracing::warn!(note_id = %key, error = %e, "skipping corrupt search record");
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
        let store = MemorySearchStore::new();
        let note = NoteId::new();
        store
            .put(note, [1u8; 32], Bytes::from_static(b"opaque"))
            .await
            .unwrap();
        let loaded = store.load().await.unwrap();
        assert_eq!(
            loaded.as_slice(),
            &[StoredSearchDoc {
                note_id: note,
                checksum: [1u8; 32],
                payload: Bytes::from_static(b"opaque"),
            }][..]
        );
    }

    #[tokio::test]
    async fn clone_shares_location() {
        let base = MemorySearchStore::new();
        base.put(NoteId::new(), [0u8; 32], Bytes::new())
            .await
            .unwrap();
        let reopened = base.clone();
        assert_eq!(reopened.load().await.unwrap().len(), 1);
    }
}
