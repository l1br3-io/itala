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
    let _graph = Graph::open(into_dyn(vfs), Arc::from(into_dyn_graph(store)))
        .await
        .expect("open");

    // One projection per walked note, keyed by note id.
    assert_eq!(handle.len(), 3);
    let stored = handle.load().await.expect("load store");
    let alpha = stored
        .iter()
        .find(|s| s.note_id == alpha_id)
        .expect("alpha projection stored");

    // The projection decodes to schema v1 and carries the raw entries.
    let projection = NoteProjection::decode(&alpha.payload).expect("decode alpha projection");
    assert_eq!(projection.version, 1);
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
}

#[tokio::test]
async fn unchanged_notes_are_neither_read_nor_re_put() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    common::write_note(&vfs, "Alpha", "Links [[beta]].\n").await;
    common::write_note(&vfs, "Beta", "Links [[alpha]].\n").await;

    let mem = MemoryGraphStore::new();
    let handle = mem.clone();
    let (store, counts) = common::CountingStore::wrap(mem);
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
