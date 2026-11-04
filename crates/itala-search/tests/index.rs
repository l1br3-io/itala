//! Lifecycle suite: open/reconcile core, checksum fast path, the four
//! vault states, idempotence, torn-payload repair (SI-1), and event mode —
//! idempotent maintenance, the two-`NoteId` rename, rebuild, and Lagged
//! recovery (SI-2).

mod common;

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use itala_kernel::search::DynSearchStore;
use itala_kernel::test_support::{MemorySearchStore, MemoryVfs};
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{EventBus, KernelEvent, NoteId, SearchStore, Vfs, into_dyn_search};
use itala_search::index::DOC_PAYLOAD_VERSION;
use itala_search::{ReconcileReport, Search, SearchDocRecord};
use tokio_util::sync::CancellationToken;

use common::SharedVfs;

/// The stored record for `id`, decoded.
async fn stored_record(handle: &MemorySearchStore, id: NoteId) -> SearchDocRecord {
    let stored = handle
        .load()
        .await
        .expect("load store")
        .into_iter()
        .find(|s| s.note_id == id)
        .expect("record stored");
    SearchDocRecord::decode(&stored.payload).expect("record decodes")
}

/// The store's whole contents, id-sorted — the state-comparison basis for
/// the idempotence tests.
async fn snapshot(handle: &MemorySearchStore) -> Vec<(NoteId, Bytes)> {
    let mut out: Vec<_> = handle
        .load()
        .await
        .expect("load store")
        .into_iter()
        .map(|s| (s.note_id, s.payload))
        .collect();
    out.sort_by_key(|(id, _)| *id);
    out
}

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

#[tokio::test]
async fn note_saved_reindexes_and_returns_the_event_id() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, alpha_path) = common::write_note(&files, "alpha", "zebra prose\n").await;

    let (search, handle) = common::opened(&files).await;
    files
        .write(
            &alpha_path,
            Bytes::from("zebra prose and quartz veins\n".to_owned()),
        )
        .await
        .expect("edit alpha");

    let ids = search
        .handle_event(KernelEvent::NoteSaved { id: alpha_id })
        .await
        .expect("save handled");
    assert_eq!(ids, vec![alpha_id]);

    let record = stored_record(&handle, alpha_id).await;
    assert!(
        record.doc.body.iter().any(|t| t.text == "quartz"),
        "the event re-extracted the edited note"
    );
}

#[tokio::test]
async fn note_saved_for_unknown_id_discovers_the_new_source() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, _) = common::write_note(&files, "alpha", "zebra prose\n").await;
    let (search, handle) = common::opened(&files).await;
    assert_eq!(handle.len(), 1);

    // A create the census never saw: the save for an unknown id walks and
    // discovers it.
    let (beta_id, _) = common::write_note(&files, "beta", "yak prose\n").await;
    let ids = search
        .handle_event(KernelEvent::NoteSaved { id: beta_id })
        .await
        .expect("save handled");
    assert_eq!(ids, vec![beta_id]);
    assert_eq!(handle.len(), 2, "the new note was indexed and persisted");

    let _ = alpha_id;
}

#[tokio::test]
async fn duplicate_note_saved_is_idempotent() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, alpha_path) = common::write_note(&files, "alpha", "zebra prose\n").await;
    let (search, handle) = common::opened(&files).await;
    files
        .write(
            &alpha_path,
            Bytes::from("zebra prose grown longer\n".to_owned()),
        )
        .await
        .expect("edit alpha");

    search
        .handle_event(KernelEvent::NoteSaved { id: alpha_id })
        .await
        .expect("first save");
    let after_first = snapshot(&handle).await;
    let ids = search
        .handle_event(KernelEvent::NoteSaved { id: alpha_id })
        .await
        .expect("duplicate save");
    assert_eq!(ids, vec![alpha_id]);
    assert_eq!(
        snapshot(&handle).await,
        after_first,
        "duplicate handling changes nothing"
    );
}

#[tokio::test]
async fn note_deleted_evicts_and_duplicate_delete_is_idempotent() {
    let files = Arc::new(MemoryVfs::new());
    common::write_note(&files, "alpha", "zebra prose\n").await;
    let (beta_id, beta_path) = common::write_note(&files, "beta", "yak prose\n").await;
    let (search, handle) = common::opened(&files).await;
    assert_eq!(handle.len(), 2);

    files.remove(&beta_path).await.expect("delete beta");
    let ids = search
        .handle_event(KernelEvent::NoteDeleted { id: beta_id })
        .await
        .expect("delete handled");
    assert_eq!(ids, vec![beta_id]);
    let after_first = snapshot(&handle).await;
    assert_eq!(after_first.len(), 1, "beta evicted from the store");

    let ids = search
        .handle_event(KernelEvent::NoteDeleted { id: beta_id })
        .await
        .expect("duplicate delete");
    assert_eq!(ids, vec![beta_id]);
    assert_eq!(
        snapshot(&handle).await,
        after_first,
        "duplicate handling changes nothing"
    );
}

#[tokio::test]
async fn rename_evicts_the_old_id_and_indexes_the_new_one() {
    let files = Arc::new(MemoryVfs::new());
    let (beta_id, beta_path) = common::write_note(&files, "beta", "yak prose\n").await;
    common::write_note(&files, "alpha", "zebra prose\n").await;
    let (search, handle) = common::opened(&files).await;
    assert_eq!(handle.len(), 2);

    // The two-`NoteId` reality: the destination id is re-derived from the
    // destination filename.
    let moved_id = NoteId::new();
    let moved_path =
        VfsPath::new(format!("Notes/beta-moved-{moved_id}.md")).expect("valid destination");
    files
        .rename(&beta_path, &moved_path)
        .await
        .expect("rename beta");

    let ids = search
        .handle_event(KernelEvent::NoteRenamed {
            from: beta_id,
            to: moved_id,
        })
        .await
        .expect("rename handled");
    assert_eq!(ids, vec![beta_id, moved_id]);

    let snap = snapshot(&handle).await;
    assert_eq!(snap.len(), 2, "one record per live note");
    assert!(
        snap.iter().all(|(id, _)| *id != beta_id),
        "the old id is gone — no ghost record"
    );
    let record = stored_record(&handle, moved_id).await;
    assert!(
        record.doc.file.ends_with(&format!("beta-moved-{moved_id}")),
        "the new id carries the destination file field"
    );

    // Duplicate rename: idempotent.
    let ids = search
        .handle_event(KernelEvent::NoteRenamed {
            from: beta_id,
            to: moved_id,
        })
        .await
        .expect("duplicate rename");
    assert_eq!(ids, vec![beta_id, moved_id]);
    assert_eq!(
        snapshot(&handle).await,
        snap,
        "duplicate handling changes nothing"
    );
}

#[tokio::test]
async fn unrelated_events_are_no_ops() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, _) = common::write_note(&files, "alpha", "zebra prose\n").await;
    let (search, handle) = common::opened(&files).await;
    let before = snapshot(&handle).await;

    // NoteChanged is deliberately unhooked (hot path), as is everything
    // search does not own.
    let ids = search
        .handle_event(KernelEvent::NoteChanged { id: alpha_id })
        .await
        .expect("handled");
    assert!(ids.is_empty());
    let ids = search
        .handle_event(KernelEvent::ConfigChanged {
            key: "editor.tab_width".to_owned(),
        })
        .await
        .expect("handled");
    assert!(ids.is_empty());
    assert_eq!(snapshot(&handle).await, before, "no store writes");
}

#[tokio::test]
async fn index_rebuild_requested_re_derives_every_note() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, _) = common::write_note(&files, "alpha", "zebra prose\n").await;
    let (beta_id, _) = common::write_note(&files, "beta", "yak prose\n").await;
    let (search, handle) = common::opened(&files).await;
    assert_eq!(handle.len(), 2);

    // A torn record: rebuild must clear it away and re-derive everything.
    handle.inject_raw_record(alpha_id, Bytes::from_static(b"\x00 not json"));

    let ids = search
        .handle_event(KernelEvent::IndexRebuildRequested)
        .await
        .expect("rebuild handled");
    let mut expected = vec![alpha_id, beta_id];
    expected.sort();
    assert_eq!(
        ids, expected,
        "a rebuild affects every indexed note — and nothing else"
    );
    assert_eq!(
        search.last_reconcile(),
        ReconcileReport {
            changed: 2,
            kept: 0,
            removed: 0,
        },
        "rebuild = clear + full re-extraction"
    );
    let snap = snapshot(&handle).await;
    assert_eq!(snap.len(), 2, "the torn record is gone");
    for (id, payload) in snap {
        assert!(
            SearchDocRecord::decode(&payload)
                .expect("record decodes")
                .doc
                .note_id
                == id
        );
    }

    // Duplicate rebuild request: idempotent.
    search
        .handle_event(KernelEvent::IndexRebuildRequested)
        .await
        .expect("duplicate rebuild");
    assert_eq!(snapshot(&handle).await.len(), 2);
}

#[tokio::test]
async fn lagged_triggers_exactly_one_full_reconcile() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, _) = common::write_note(&files, "alpha", "zebra prose\n").await;
    let (beta_id, _) = common::write_note(&files, "beta", "yak prose\n").await;
    let (gamma_id, _) = common::write_note(&files, "gamma", "ibex prose\n").await;

    let mem = MemorySearchStore::new();
    let handle = mem.clone();
    let (store, counts) = common::CountingStore::wrap(Arc::from(into_dyn_search(mem)));
    let search = Arc::new(
        Search::open(SharedVfs::boxed(Arc::clone(&files)), Arc::new(store))
            .await
            .expect("open"),
    );
    assert_eq!(counts.loads(), 1, "open reconciled once");
    assert_eq!(handle.len(), 3);

    let bus = EventBus::with_capacity(1);
    let token = CancellationToken::new();
    let task = Search::spawn(Arc::clone(&search), &bus, token.clone());

    // Three saves published without an intervening await: on the
    // current-thread test runtime the pump cannot drain between them, and
    // capacity 1 keeps only the newest — the pump's first recv is a
    // Lagged (ADR-0007), which must recover via one full reconcile.
    bus.publish(KernelEvent::NoteSaved { id: alpha_id });
    bus.publish(KernelEvent::NoteSaved { id: beta_id });
    bus.publish(KernelEvent::NoteSaved { id: gamma_id });

    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while counts.loads() < 2 {
        assert!(
            std::time::Instant::now() < deadline,
            "the Lagged recovery reconcile never ran"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Let the trailing (newest) save settle, then pin the count: the
    // store loads exactly once per reconcile pass.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(counts.loads(), 2, "exactly one recovery reconcile");
    assert_eq!(handle.len(), 3, "recovery re-censused the whole vault");

    token.cancel();
    task.await.expect("spawn shuts down cleanly");
}

#[tokio::test]
async fn rebuild_through_the_bus_publishes_no_per_note_events() {
    let files = Arc::new(MemoryVfs::new());
    common::write_note(&files, "alpha", "zebra prose\n").await;
    common::write_note(&files, "beta", "yak prose\n").await;
    common::write_note(&files, "gamma", "ibex prose\n").await;
    let (search, _handle) = common::opened(&files).await;

    // A settled state: one extra reconcile makes the open-time report
    // indistinguishable from a no-op ({changed: 0, kept: 3}), so the
    // rebuild's {changed: 3, kept: 0} signature is unambiguous.
    search.reconcile().await.expect("settle");
    assert_eq!(search.last_reconcile().changed, 0);

    let search = Arc::new(search);
    let bus = EventBus::new();
    let mut sub = bus.subscribe();
    let token = CancellationToken::new();
    let task = Search::spawn(Arc::clone(&search), &bus, token.clone());

    bus.publish(KernelEvent::IndexRebuildRequested);

    // Wait for the rebuild to land (its report signature), then prove the
    // subscriber saw nothing but the request itself: search is a terminal
    // consumer, and a rebuild must never flood the bus per note (R3).
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while search.last_reconcile().changed != 3 {
        assert!(
            std::time::Instant::now() < deadline,
            "the rebuild never ran"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        sub.recv().await.expect("the request itself"),
        KernelEvent::IndexRebuildRequested
    );
    let received = tokio::time::timeout(Duration::from_millis(50), sub.recv()).await;
    assert!(
        received.is_err(),
        "rebuild published per-note events: {received:?}"
    );

    token.cancel();
    task.await.expect("spawn shuts down cleanly");
}
