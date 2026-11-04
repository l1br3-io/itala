//! Shared port-conformance suite — every [`DynSearchStore`] backend must
//! pass it.
//!
//! Called from each backend's test target so search-store backends stay
//! interchangeable by construction (mirrors
//! [`graph_conformance::assert_graph_store_conformance`]; architecture doc
//! §7.4).
//!
//! Two checks are exported separately because they need backend-specific
//! drivers: [`assert_payload_opacity`] takes its bytes from a `proptest`
//! runner in the backend's test target, and
//! [`assert_corruption_skips_record`] takes a closure that injects a
//! garbage record through the backend's own storage medium.

use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;

use crate::search::DynSearchStore;
use crate::{NoteId, StoredSearchDoc};

/// Runs the full port-conformance suite for a search-store backend.
///
/// `make_store` must return a **fresh store instance over the same
/// location** on every call: records written through one instance must be
/// visible to the next (the reopen check depends on it). Because every
/// instance then shares one location, the suite resets state through the
/// port's own `clear` between checks to keep them independent.
///
/// # Panics
/// Panics on any contract violation. Intended for test code only.
pub async fn assert_search_store_conformance<F>(make_store: F)
where
    F: Fn() -> Arc<dyn DynSearchStore> + Send + Sync,
{
    reset(&make_store).await;
    assert_empty_store_loads_nothing(&*make_store()).await;

    reset(&make_store).await;
    assert_put_load_round_trip(&*make_store()).await;

    reset(&make_store).await;
    assert_upsert_overwrites(&*make_store()).await;

    reset(&make_store).await;
    assert_remove_evicts(&*make_store()).await;

    reset(&make_store).await;
    assert_clear_discards_everything(&*make_store()).await;

    reset(&make_store).await;
    assert_reopen_persists(&make_store).await;
}

/// Empties the shared location through the port itself.
async fn reset(make_store: &(impl Fn() -> Arc<dyn DynSearchStore> + Send + Sync)) {
    make_store()
        .clear()
        .await
        .expect("clear between conformance checks");
}

/// Empty store → `load` returns an empty vec, not an error.
async fn assert_empty_store_loads_nothing(store: &dyn DynSearchStore) {
    let loaded = store.load().await.expect("load on empty store");
    assert!(loaded.is_empty(), "empty store must load nothing");
}

/// Two distinct notes round-trip with exact fields; payload bytes pass
/// through untouched, including empty and non-UTF-8 payloads.
async fn assert_put_load_round_trip(store: &dyn DynSearchStore) {
    let a = NoteId::new();
    let b = NoteId::new();
    store
        .put(a, [1u8; 32], Bytes::from_static(b"\x00\xffpayload-a"))
        .await
        .expect("put a");
    store.put(b, [2u8; 32], Bytes::new()).await.expect("put b");

    let loaded = store.load().await.expect("load");
    let by_id: HashMap<_, _> = loaded.into_iter().map(|s| (s.note_id, s)).collect();
    assert_eq!(by_id.len(), 2, "both notes must load");
    assert_eq!(
        by_id.get(&a),
        Some(&StoredSearchDoc {
            note_id: a,
            checksum: [1u8; 32],
            payload: Bytes::from_static(b"\x00\xffpayload-a"),
        }),
        "record a must round-trip byte-exact"
    );
    assert_eq!(
        by_id.get(&b),
        Some(&StoredSearchDoc {
            note_id: b,
            checksum: [2u8; 32],
            payload: Bytes::new(),
        }),
        "record b must round-trip with an empty payload"
    );
}

/// A second `put` for the same note replaces the earlier record entirely.
async fn assert_upsert_overwrites(store: &dyn DynSearchStore) {
    let note = NoteId::new();
    store
        .put(note, [1u8; 32], Bytes::from_static(b"v1"))
        .await
        .expect("put v1");
    store
        .put(note, [2u8; 32], Bytes::from_static(b"v2"))
        .await
        .expect("put v2");

    let loaded = store.load().await.expect("load");
    assert_eq!(
        loaded.as_slice(),
        &[StoredSearchDoc {
            note_id: note,
            checksum: [2u8; 32],
            payload: Bytes::from_static(b"v2"),
        }][..],
        "second put must replace the first record entirely"
    );
}

/// `remove` evicts exactly the named note, and is idempotent for absent
/// notes (the reconcile path evicts ids that may never have been indexed).
async fn assert_remove_evicts(store: &dyn DynSearchStore) {
    let a = NoteId::new();
    let b = NoteId::new();
    store
        .put(a, [1u8; 32], Bytes::from_static(b"a"))
        .await
        .expect("put a");
    store
        .put(b, [2u8; 32], Bytes::from_static(b"b"))
        .await
        .expect("put b");

    store.remove(a).await.expect("remove a");
    let loaded = store.load().await.expect("load");
    assert_eq!(loaded.len(), 1);
    assert_eq!(
        loaded[0].note_id, b,
        "only the removed note's record is gone"
    );

    store
        .remove(NoteId::new())
        .await
        .expect("remove of an absent note must not error");
}

/// `clear` discards every record and the store stays usable afterwards.
async fn assert_clear_discards_everything(store: &dyn DynSearchStore) {
    store
        .put(NoteId::new(), [1u8; 32], Bytes::from_static(b"x"))
        .await
        .expect("put");

    store.clear().await.expect("clear");
    let loaded = store.load().await.expect("load after clear");
    assert!(loaded.is_empty(), "clear must discard every record");

    let note = NoteId::new();
    store
        .put(note, [3u8; 32], Bytes::from_static(b"after"))
        .await
        .expect("put after clear");
    assert_eq!(
        store.load().await.expect("load").len(),
        1,
        "store must stay usable after clear"
    );
}

/// A fresh store instance over the same location loads exactly what was
/// put through the previous instance.
async fn assert_reopen_persists<F>(make_store: &F)
where
    F: Fn() -> Arc<dyn DynSearchStore> + Send + Sync,
{
    let note = NoteId::new();
    {
        let first = make_store();
        first
            .put(note, [7u8; 32], Bytes::from_static(b"persisted"))
            .await
            .expect("put through first instance");
    }
    let second = make_store();
    let loaded = second.load().await.expect("load from reopened store");
    assert_eq!(
        loaded.as_slice(),
        &[StoredSearchDoc {
            note_id: note,
            checksum: [7u8; 32],
            payload: Bytes::from_static(b"persisted"),
        }][..],
        "a fresh store over the same location must load what was put"
    );
}

/// Asserts payload opacity for caller-chosen bytes: `put` → `load` returns
/// the exact same bytes, whatever they are.
///
/// The given store must be empty (no pre-existing records). Drive this
/// from a `proptest` runner in the backend's test target so the
/// arbitrary-byte domain stays in dev-dependency land.
///
/// # Panics
/// Panics on any contract violation. Intended for test code only.
pub async fn assert_payload_opacity(store: &dyn DynSearchStore, payload: &Bytes) {
    let note = NoteId::new();
    store
        .put(note, [5u8; 32], payload.clone())
        .await
        .expect("put");

    let loaded = store.load().await.expect("load");
    assert_eq!(
        loaded.as_slice(),
        &[StoredSearchDoc {
            note_id: note,
            checksum: [5u8; 32],
            payload: payload.clone(),
        }][..],
        "payload bytes must round-trip untouched"
    );
}

/// Asserts the record-level corruption policy: with healthy records plus
/// one injected garbage record, `load` skips the garbage (with a warning)
/// and returns exactly the healthy records.
///
/// The given store must be empty (no pre-existing records).
/// `inject_garbage` must place one unparseable record into the backend's
/// own storage medium — a raw map entry, a garbage file on the VFS, … —
/// not through the port.
///
/// # Panics
/// Panics on any contract violation. Intended for test code only.
pub async fn assert_corruption_skips_record<F, Fut>(store: &dyn DynSearchStore, inject_garbage: F)
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let a = NoteId::new();
    let b = NoteId::new();
    store
        .put(a, [1u8; 32], Bytes::from_static(b"alpha"))
        .await
        .expect("put a");
    store
        .put(b, [2u8; 32], Bytes::from_static(b"beta"))
        .await
        .expect("put b");

    inject_garbage().await;

    let mut loaded = store.load().await.expect("load with garbage present");
    loaded.sort_by(|x, y| x.note_id.cmp(&y.note_id));
    let mut expected = vec![
        StoredSearchDoc {
            note_id: a,
            checksum: [1u8; 32],
            payload: Bytes::from_static(b"alpha"),
        },
        StoredSearchDoc {
            note_id: b,
            checksum: [2u8; 32],
            payload: Bytes::from_static(b"beta"),
        },
    ];
    expected.sort_by(|x, y| x.note_id.cmp(&y.note_id));
    assert_eq!(
        loaded, expected,
        "load must skip the garbage record and return the healthy ones"
    );
}
