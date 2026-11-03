//! Reconcile-on-open: fresh builds, freshness fast path, change/delete/
//! rename repair, and cross-invocation persistence (GI-1/GI-2).

mod common;

use std::sync::Arc;

use itala_graph::Graph;
use itala_graph::projection::{NoteProjection, ProjectionTarget};
use itala_kernel::graph::GraphStore;
use itala_kernel::test_support::MemoryGraphStore;
use itala_kernel::vfs::into_dyn;
use itala_kernel::{Vfs, into_dyn_graph};

#[tokio::test]
async fn fresh_build_populates_one_projection_per_note() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (alpha_id, _alpha_path) = common::write_note(
        &vfs,
        "Alpha",
        "---\ntitle: Alpha\n---\n\nSee [[beta]] and <https://example.com>.\n",
    )
    .await;
    // A note in a subdirectory: the walk is recursive.
    let id = itala_kernel::NoteId::new();
    let nested = itala_kernel::vfs_types::VfsPath::new(format!("Notes/Ideas/nested-{id}.md"))
        .expect("valid nested path");
    vfs.write(&nested, bytes::Bytes::from_static(b"Just text, no links."))
        .await
        .expect("write nested note");
    common::write_note(&vfs, "Beta", "# Beta\n\n![[alpha]] and #tag\n").await;

    let store = MemoryGraphStore::new();
    let handle = store.clone();
    let graph = Graph::open(into_dyn(vfs), Arc::from(into_dyn_graph(store)))
        .await
        .expect("open");

    // One projection per walked note, keyed by note id.
    assert_eq!(handle.len(), 3);
    let stored = handle.load().await.expect("load store");
    let alpha = stored
        .iter()
        .find(|s| s.note_id == alpha_id)
        .expect("alpha projection stored");

    // The projection decodes to the current schema and carries the raw
    // entries (the mention fields landed in v2, additively).
    let projection = NoteProjection::decode(&alpha.payload).expect("decode alpha projection");
    assert_eq!(
        projection.version,
        itala_graph::projection::PROJECTION_VERSION
    );
    let targets: Vec<_> = projection
        .entries()
        .iter()
        .map(|e| e.target.clone())
        .collect();
    assert_eq!(
        targets,
        vec![
            ProjectionTarget::Wiki {
                note: "beta".into(),
                anchor: None,
            },
            ProjectionTarget::Url("https://example.com".into()),
        ]
    );

    // The open-time pass is retained: a caller can show what open
    // repaired without running another reconcile (which, over the
    // just-repaired state, could only report zeroes).
    let report = graph.last_reconcile();
    assert_eq!(
        (report.kept, report.changed, report.removed),
        (0, 3, 0),
        "fresh build re-extracted every note"
    );
}

#[tokio::test]
async fn unchanged_notes_are_neither_read_nor_re_put() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    common::write_note(&vfs, "Alpha", "Links [[beta]].\n").await;
    common::write_note(&vfs, "Beta", "Links [[alpha]].\n").await;

    let mem = MemoryGraphStore::new();
    let handle = mem.clone();
    let (store, counts) = common::CountingStore::wrap(Arc::from(into_dyn_graph(mem)));
    let (counting_vfs, vfs_counts) = common::CountingVfs::wrap(into_dyn(vfs));

    let graph = Graph::open(Box::new(counting_vfs), Arc::new(store))
        .await
        .expect("open");
    assert_eq!(handle.len(), 2);
    let (puts_baseline, reads_baseline) = (counts.puts(), vfs_counts.reads());
    assert_eq!(puts_baseline, 2, "initial build put every note");
    assert_eq!(reads_baseline, 2, "initial build read every note");

    // Second pass over an unchanged vault: len + mtime match, so the
    // stored checksums are trusted — no reads, no re-puts.
    graph.reconcile().await.expect("second reconcile");
    assert_eq!(counts.puts(), puts_baseline, "fast path must not re-put");
    assert_eq!(
        vfs_counts.reads(),
        reads_baseline,
        "fast path must not read"
    );
    assert_eq!(counts.loads(), 2);
}

#[tokio::test]
async fn edited_note_is_re_extracted_and_report_counts_match() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (alpha_id, alpha_path) = common::write_note(&vfs, "Alpha", "Links [[beta]].\n").await;
    common::write_note(&vfs, "Beta", "No links.\n").await;

    let mem = MemoryGraphStore::new();
    let handle = mem.clone();
    let (store, counts) = common::CountingStore::wrap(Arc::from(into_dyn_graph(mem)));
    let graph = Graph::open(into_dyn(vfs), Arc::new(store))
        .await
        .expect("open");
    let puts_baseline = counts.puts();
    assert_eq!(puts_baseline, 2);

    // Edit alpha through a second adapter over the same root; the longer
    // body defeats mtime granularity (len changes), so detection is
    // deterministic.
    vault
        .vfs()
        .write(
            &alpha_path,
            bytes::Bytes::from("Links [[beta]] and [[gamma]] now.\n".to_owned()),
        )
        .await
        .expect("edit alpha");

    let report = graph.reconcile().await.expect("reconcile");
    assert_eq!(report.changed, 1, "only alpha re-extracted");
    assert_eq!(report.kept, 1, "beta trusted via fast path");
    assert_eq!(report.removed, 0);
    assert_eq!(counts.puts(), puts_baseline + 1);

    // The stored projection carries the edited link set.
    let alpha = handle
        .load()
        .await
        .expect("load store")
        .into_iter()
        .find(|s| s.note_id == alpha_id)
        .expect("alpha projection kept");
    let projection = NoteProjection::decode(&alpha.payload).expect("decode alpha");
    let targets: Vec<_> = projection
        .entries()
        .iter()
        .map(|e| e.target.clone())
        .collect();
    assert_eq!(
        targets,
        vec![
            ProjectionTarget::Wiki {
                note: "beta".into(),
                anchor: None,
            },
            ProjectionTarget::Wiki {
                note: "gamma".into(),
                anchor: None,
            },
        ]
    );
}

#[tokio::test]
async fn deleted_note_is_evicted_from_the_store() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    common::write_note(&vfs, "Alpha", "Links [[beta]].\n").await;
    let (beta_id, beta_path) = common::write_note(&vfs, "Beta", "No links.\n").await;

    let mem = MemoryGraphStore::new();
    let handle = mem.clone();
    let (store, counts) = common::CountingStore::wrap(Arc::from(into_dyn_graph(mem)));
    let graph = Graph::open(into_dyn(vfs), Arc::new(store))
        .await
        .expect("open");
    assert_eq!(handle.len(), 2);

    vault.vfs().remove(&beta_path).await.expect("delete beta");
    let report = graph.reconcile().await.expect("reconcile");
    assert_eq!(report.removed, 1, "stored-but-gone id evicted");
    assert_eq!(report.changed, 0);
    assert_eq!(report.kept, 1);
    assert_eq!(counts.removes(), 1);

    let ids: Vec<_> = handle
        .load()
        .await
        .expect("load store")
        .into_iter()
        .map(|s| s.note_id)
        .collect();
    assert!(!ids.contains(&beta_id), "beta's projection is gone");
}

#[tokio::test]
async fn second_reconcile_over_clean_state_is_a_noop() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    common::write_note(&vfs, "Alpha", "Links [[beta]].\n").await;
    common::write_note(&vfs, "Beta", "Links [[alpha]].\n").await;

    let mem = MemoryGraphStore::new();
    let (store, counts) = common::CountingStore::wrap(Arc::from(into_dyn_graph(mem)));
    let graph = Graph::open(into_dyn(vfs), Arc::new(store))
        .await
        .expect("open");
    let (puts_baseline, removes_baseline) = (counts.puts(), counts.removes());

    let report = graph.reconcile().await.expect("reconcile");
    assert_eq!(
        report,
        itala_graph::ReconcileReport {
            changed: 0,
            kept: 2,
            removed: 0,
        }
    );
    assert_eq!(counts.puts(), puts_baseline, "no store writes");
    assert_eq!(counts.removes(), removes_baseline);
}

#[tokio::test]
async fn reopen_over_files_store_trusts_every_projection() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    common::write_note(&vfs, "Alpha", "Links [[beta]].\n").await;
    common::write_note(&vfs, "Beta", "Links [[alpha]].\n").await;

    // First lifetime: a durable FilesGraphStore under .itala/graph/.
    let files: std::sync::Arc<dyn itala_kernel::graph::DynGraphStore> = Arc::new(
        itala_store_files::FilesGraphStore::new(into_dyn(vault.vfs())),
    );
    let first = Graph::open(into_dyn(vfs), files).await.expect("open");
    drop(first);

    // Reopen with a *fresh* store instance over the same tempdir: every
    // projection must be trusted from disk — zero note reads.
    let (counting_vfs, counts) = common::CountingVfs::wrap(into_dyn(vault.vfs()));
    let fresh: std::sync::Arc<dyn itala_kernel::graph::DynGraphStore> = Arc::new(
        itala_store_files::FilesGraphStore::new(into_dyn(vault.vfs())),
    );
    let graph = Graph::open(Box::new(counting_vfs), fresh)
        .await
        .expect("reopen");
    assert_eq!(counts.reads(), 0, "reopen must not read unchanged notes");

    let report = graph.reconcile().await.expect("reconcile after reopen");
    assert_eq!(
        (report.changed, report.kept, report.removed),
        (0, 2, 0),
        "everything trusted from the persisted projections"
    );
    assert_eq!(counts.reads(), 0);
}
