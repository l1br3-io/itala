//! Lifecycle suite: open/reconcile core, checksum fast path, the four
//! vault states, idempotence, and torn-payload repair (SI-1).

mod common;

use std::sync::Arc;

use bytes::Bytes;
use itala_kernel::search::DynSearchStore;
use itala_kernel::test_support::{MemorySearchStore, MemoryVfs};
use itala_kernel::{NoteId, SearchStore, Vfs, into_dyn_search};
use itala_search::index::DOC_PAYLOAD_VERSION;
use itala_search::{ReconcileReport, Search, SearchDocRecord};

use common::SharedVfs;

#[tokio::test]
async fn open_on_empty_vault_yields_zero_report_and_empty_store() {
    let files = Arc::new(MemoryVfs::new());
    let (search, handle) = common::opened(&files).await;
    assert_eq!(search.last_reconcile(), ReconcileReport::default());
    assert_eq!(handle.len(), 0);
}

#[tokio::test]
async fn fresh_build_extracts_persists_and_reports_every_note() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, alpha_path) =
        common::write_note(&files, "alpha", "---\ntitle: Alpha\n---\n\nzebra prose\n").await;
    common::write_note(&files, "beta", "# Beta\n\nyak prose\n").await;

    let (search, handle) = common::opened(&files).await;
    assert_eq!(
        search.last_reconcile(),
        ReconcileReport {
            changed: 2,
            kept: 0,
            removed: 0,
        },
        "fresh build re-extracted every note"
    );
    assert_eq!(handle.len(), 2);

    let alpha = handle
        .load()
        .await
        .expect("load store")
        .into_iter()
        .find(|s| s.note_id == alpha_id)
        .expect("alpha stored");
    // The stored checksum is the BLAKE3 of the canonical bytes at index time.
    let bytes = files.read(&alpha_path).await.expect("read alpha");
    assert_eq!(alpha.checksum, *blake3::hash(&bytes).as_bytes());
    // The payload is this context's schema: a versioned record wrapping
    // the extracted document plus the fast-path metadata.
    let record = SearchDocRecord::decode(&alpha.payload).expect("decode alpha record");
    assert_eq!(record.version, DOC_PAYLOAD_VERSION);
    assert_eq!(record.doc.note_id, alpha_id);
    assert_eq!(record.doc.title.as_deref(), Some("Alpha"));
    assert_eq!(record.len, u64::try_from(bytes.len()).expect("len fits"));
}

#[tokio::test]
async fn reopen_trusts_unchanged_sources_without_reading() {
    let files = Arc::new(MemoryVfs::new());
    common::write_note(&files, "alpha", "zebra prose\n").await;
    common::write_note(&files, "beta", "yak prose\n").await;

    let mem = MemorySearchStore::new();
    let store: Arc<dyn DynSearchStore> = Arc::from(into_dyn_search(mem));
    let (vfs1, counts1) = common::CountingVfs::wrap(SharedVfs::boxed(Arc::clone(&files)));
    let _first = Search::open(Box::new(vfs1), Arc::clone(&store))
        .await
        .expect("first open");
    assert_eq!(counts1.reads(), 2, "first open read every note");

    // Reopen with a fresh VFS view over the same files and the same store:
    // every stored len+mtime pair matches, so nothing is re-read.
    let (vfs2, counts2) = common::CountingVfs::wrap(SharedVfs::boxed(Arc::clone(&files)));
    let second = Search::open(Box::new(vfs2), store).await.expect("reopen");
    assert_eq!(counts2.reads(), 0, "fast path must not read sources");
    assert_eq!(
        second.last_reconcile(),
        ReconcileReport {
            changed: 0,
            kept: 2,
            removed: 0,
        }
    );
}

#[tokio::test]
async fn open_re_extracts_edited_source_and_persists_fresh_payload() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, alpha_path) = common::write_note(&files, "alpha", "zebra prose\n").await;
    common::write_note(&files, "beta", "yak prose\n").await;

    let mem = MemorySearchStore::new();
    let handle = mem.clone();
    let store: Arc<dyn DynSearchStore> = Arc::from(into_dyn_search(mem));
    let _ = Search::open(SharedVfs::boxed(Arc::clone(&files)), Arc::clone(&store))
        .await
        .expect("first open");

    // External edit through a second view: the longer body changes len, so
    // detection is deterministic even where mtimes are absent.
    files
        .write(
            &alpha_path,
            Bytes::from("zebra prose and quartz veins\n".to_owned()),
        )
        .await
        .expect("edit alpha");

    let second = Search::open(SharedVfs::boxed(Arc::clone(&files)), store)
        .await
        .expect("reopen");
    assert_eq!(
        second.last_reconcile(),
        ReconcileReport {
            changed: 1,
            kept: 1,
            removed: 0,
        }
    );

    let alpha = handle
        .load()
        .await
        .expect("load store")
        .into_iter()
        .find(|s| s.note_id == alpha_id)
        .expect("alpha still stored");
    let bytes = files.read(&alpha_path).await.expect("read alpha");
    assert_eq!(
        alpha.checksum,
        *blake3::hash(&bytes).as_bytes(),
        "fresh payload re-put with the new checksum"
    );
    let record = SearchDocRecord::decode(&alpha.payload).expect("decode alpha");
    assert!(record.doc.body.iter().any(|t| t.text == "quartz"));
}

#[tokio::test]
async fn open_indexes_source_added_since_last_open() {
    let files = Arc::new(MemoryVfs::new());
    common::write_note(&files, "alpha", "zebra prose\n").await;

    let mem = MemorySearchStore::new();
    let handle = mem.clone();
    let store: Arc<dyn DynSearchStore> = Arc::from(into_dyn_search(mem));
    let _ = Search::open(SharedVfs::boxed(Arc::clone(&files)), Arc::clone(&store))
        .await
        .expect("first open");
    assert_eq!(handle.len(), 1);

    let (beta_id, _beta_path) = common::write_note(&files, "beta", "yak prose\n").await;
    let second = Search::open(SharedVfs::boxed(Arc::clone(&files)), store)
        .await
        .expect("reopen");
    assert_eq!(
        second.last_reconcile(),
        ReconcileReport {
            changed: 1,
            kept: 1,
            removed: 0,
        }
    );
    let ids: Vec<NoteId> = handle
        .load()
        .await
        .expect("load store")
        .into_iter()
        .map(|s| s.note_id)
        .collect();
    assert!(ids.contains(&beta_id), "the added note is persisted");
}

#[tokio::test]
async fn open_evicts_stored_doc_whose_source_is_gone() {
    let files = Arc::new(MemoryVfs::new());
    common::write_note(&files, "alpha", "zebra prose\n").await;
    let (beta_id, beta_path) = common::write_note(&files, "beta", "yak prose\n").await;

    let mem = MemorySearchStore::new();
    let handle = mem.clone();
    let store: Arc<dyn DynSearchStore> = Arc::from(into_dyn_search(mem));
    let _ = Search::open(SharedVfs::boxed(Arc::clone(&files)), Arc::clone(&store))
        .await
        .expect("first open");
    assert_eq!(handle.len(), 2);

    files.remove(&beta_path).await.expect("delete beta");
    let second = Search::open(SharedVfs::boxed(Arc::clone(&files)), store)
        .await
        .expect("reopen");
    assert_eq!(
        second.last_reconcile(),
        ReconcileReport {
            changed: 0,
            kept: 1,
            removed: 1,
        }
    );
    let ids: Vec<NoteId> = handle
        .load()
        .await
        .expect("load store")
        .into_iter()
        .map(|s| s.note_id)
        .collect();
    assert!(!ids.contains(&beta_id), "the deleted note is evicted");
}

#[tokio::test]
async fn second_reconcile_over_clean_state_reports_zero_deltas() {
    let files = Arc::new(MemoryVfs::new());
    common::write_note(&files, "alpha", "zebra prose\n").await;
    common::write_note(&files, "beta", "yak prose\n").await;

    let mem = MemorySearchStore::new();
    let (store, counts) = common::CountingStore::wrap(Arc::from(into_dyn_search(mem)));
    let search = Search::open(SharedVfs::boxed(Arc::clone(&files)), Arc::new(store))
        .await
        .expect("open");
    let (puts, removes) = (counts.puts(), counts.removes());

    let report = search.reconcile().await.expect("second reconcile");
    assert_eq!(
        report,
        ReconcileReport {
            changed: 0,
            kept: 2,
            removed: 0,
        }
    );
    assert_eq!(counts.puts(), puts, "no store writes");
    assert_eq!(counts.removes(), removes);
}

#[tokio::test]
async fn corrupt_stored_payload_is_skipped_and_re_derived() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, _alpha_path) = common::write_note(&files, "alpha", "zebra prose\n").await;
    common::write_note(&files, "beta", "yak prose\n").await;

    let (_search, handle) = common::opened(&files).await;
    assert_eq!(handle.len(), 2);

    // A torn record: the store's own corruption policy skips it on load
    // (with a warning), so alpha looks unindexed and is re-derived.
    handle.inject_raw_record(alpha_id, Bytes::from_static(b"\x00 not json"));

    let second = Search::open(
        SharedVfs::boxed(Arc::clone(&files)),
        Arc::from(into_dyn_search(handle.clone())),
    )
    .await
    .expect("reopen");
    assert_eq!(
        second.last_reconcile(),
        ReconcileReport {
            changed: 1,
            kept: 1,
            removed: 0,
        }
    );
    assert_eq!(handle.len(), 2, "the torn record was replaced");
    let alpha = handle
        .load()
        .await
        .expect("load store")
        .into_iter()
        .find(|s| s.note_id == alpha_id)
        .expect("alpha re-derived");
    assert!(
        SearchDocRecord::decode(&alpha.payload).is_ok(),
        "the re-derived payload decodes"
    );
}
