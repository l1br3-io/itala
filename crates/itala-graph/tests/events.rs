//! Event mode: the event matrix, the two-`NoteId` rename reality,
//! idempotency, Lagged recovery, and the `LinksUpdated` publish rules
//! (GI-4).

mod common;

use std::sync::Arc;
use std::time::Duration;

use itala_graph::Graph;
use itala_kernel::test_support::MemoryGraphStore;
use itala_kernel::vfs::into_dyn;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{EventBus, EventSubscriber, KernelEvent, NoteId, Vfs};
use itala_note::links::{LinkTarget, Resolution};
use tokio_util::sync::CancellationToken;

/// Collects `LinksUpdated` ids until `count` of them arrived (timeout
/// 2s), skipping the non-`LinksUpdated` traffic a bus subscriber also
/// sees. Publication order is deterministic (sorted ids), so a count pins
/// exactly one mutation's publications.
///
/// # Panics
/// Panics on timeout or channel closure.
async fn collect_n(sub: &mut EventSubscriber, count: usize) -> Vec<NoteId> {
    let mut got = Vec::new();
    while got.len() < count {
        let received = tokio::time::timeout(Duration::from_secs(2), sub.recv()).await;
        match received {
            Ok(Ok(KernelEvent::LinksUpdated { id })) => got.push(id),
            // The triggering event itself, echoed to all subscribers: skip.
            Ok(Ok(_)) => {}
            other => panic!("unexpected recv: {other:?}"),
        }
    }
    got
}

/// A opened graph (fresh build) plus its counting store handle.
async fn opened(vault: &common::VaultDir) -> (Arc<Graph>, MemoryGraphStore) {
    let mem = MemoryGraphStore::new();
    let handle = mem.clone();
    let graph = Graph::open(
        into_dyn(vault.vfs()),
        Arc::from(itala_kernel::into_dyn_graph(mem)),
    )
    .await
    .expect("open");
    (Arc::new(graph), handle)
}

#[tokio::test]
async fn note_saved_re_extracts_and_publishes_links_updated() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (alpha_id, alpha_path) = common::write_note(&vfs, "Alpha", "Starts empty.\n").await;

    let (graph, _handle) = opened(&vault).await;
    assert!(graph.outgoing(alpha_id).is_empty());

    let bus = EventBus::new();
    let mut sub = bus.subscribe();
    let token = CancellationToken::new();
    let task = Graph::spawn(Arc::clone(&graph), bus.clone(), token.clone());

    // Grow the note (longer body: deterministic freshness change).
    vault
        .vfs()
        .write(
            &alpha_path,
            bytes::Bytes::from("Now links [[beta]].\n".to_owned()),
        )
        .await
        .expect("edit alpha");
    bus.publish(KernelEvent::NoteSaved { id: alpha_id });

    let got = collect_n(&mut sub, 1).await;
    assert_eq!(got, vec![alpha_id], "exactly the changed note");

    let outgoing = graph.outgoing(alpha_id);
    assert_eq!(outgoing.len(), 1);
    assert!(matches!(outgoing[0].target, LinkTarget::Wiki { .. }));

    token.cancel();
    task.await.expect("spawn shuts down cleanly");
}

#[tokio::test]
async fn rename_evicts_old_id_discovers_new_and_reresolves_others() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (beta_id, beta_path) = common::write_note(&vfs, "Beta", "Beta body.\n").await;
    let (alpha_id, _) = common::write_note(&vfs, "Alpha", "Sees [[beta]].\n").await;

    let (graph, handle) = opened(&vault).await;
    // Precondition: alpha's slug link resolves at beta.
    assert_eq!(
        graph
            .outgoing(alpha_id)
            .iter()
            .filter(|l| l.resolution == Resolution::Note(beta_path.clone()))
            .count(),
        1
    );

    // Move beta to a different slug + ULID: the two-NoteId reality — the
    // id is re-derived from the destination filename.
    let moved_id = NoteId::new();
    let moved_path =
        VfsPath::new(format!("Notes/beta-moved-{moved_id}.md")).expect("valid destination path");
    vault
        .vfs()
        .rename(&beta_path, &moved_path)
        .await
        .expect("rename beta");

    let bus = EventBus::new();
    let mut sub = bus.subscribe();
    let token = CancellationToken::new();
    let task = Graph::spawn(Arc::clone(&graph), bus.clone(), token.clone());

    bus.publish(KernelEvent::NoteRenamed {
        from: beta_id,
        to: moved_id,
    });
    let mut got = collect_n(&mut sub, 3).await;
    got.sort_unstable();
    let mut expected = vec![beta_id, moved_id, alpha_id];
    expected.sort_unstable();
    assert_eq!(
        got, expected,
        "the two event ids plus every note whose resolution flipped"
    );

    // Old id gone, new id present.
    assert!(graph.outgoing(beta_id).is_empty());
    assert_eq!(graph.resolver().note_id_for(&moved_path), Some(moved_id));
    assert_eq!(graph.note_count(), 2);
    // Alpha's [[beta]] no longer resolves (the slug changed).
    assert_eq!(
        graph
            .outgoing(alpha_id)
            .iter()
            .filter(|l| l.resolution == Resolution::Missing)
            .count(),
        1
    );
    // The store holds exactly the walked world.
    assert_eq!(handle.len(), 2);

    token.cancel();
    task.await.expect("spawn shuts down cleanly");
}

#[tokio::test]
async fn note_deleted_rebuilds_census_and_unwraps_ambiguity() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (tuesday1, tuesday1_path) = common::write_note(&vfs, "Tuesday", "First.\n").await;
    let (tuesday2, tuesday2_path) = common::write_note(&vfs, "Tuesday", "Second.\n").await;
    let (gamma_id, _) = common::write_note(&vfs, "Gamma", "Picks [[tuesday]].\n").await;

    let (graph, handle) = opened(&vault).await;
    assert_eq!(graph.unresolved_count(), 1, "[[tuesday]] is ambiguous");

    let bus = EventBus::new();
    let mut sub = bus.subscribe();
    let token = CancellationToken::new();
    let task = Graph::spawn(Arc::clone(&graph), bus.clone(), token.clone());

    bus.publish(KernelEvent::NoteDeleted { id: tuesday1 });
    let mut got = collect_n(&mut sub, 3).await;
    got.sort_unstable();
    let mut expected = vec![tuesday1, gamma_id, tuesday2];
    expected.sort_unstable();
    assert_eq!(
        got, expected,
        "the deleted id, the re-resolved gamma, and tuesday-2 (whose backlink pane gained its first edge)"
    );

    // gamma's link flipped to the survivor; the ambiguity is gone.
    assert_eq!(graph.unresolved_count(), 0);
    assert_eq!(
        graph
            .outgoing(gamma_id)
            .iter()
            .filter(|l| l.resolution == Resolution::Note(tuesday2_path.clone()))
            .count(),
        1
    );
    assert!(graph.outgoing(tuesday1).is_empty());
    assert_eq!(handle.len(), 2, "tuesday-1's projection evicted");
    let _ = tuesday1_path;

    token.cancel();
    task.await.expect("spawn shuts down cleanly");
}

#[tokio::test]
async fn duplicate_note_saved_is_idempotent() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (alpha_id, _) = common::write_note(&vfs, "Alpha", "Links [[beta]].\n").await;
    common::write_note(&vfs, "Beta", "Links [[alpha]].\n").await;

    let (graph, _handle) = opened(&vault).await;
    let before = (
        graph.outgoing(alpha_id),
        graph.backlinks(alpha_id),
        graph.unresolved(),
        graph.note_count(),
    );

    // Same event twice: identical state, no error, duplicate-published
    // ids allowed.
    graph
        .handle_event(KernelEvent::NoteSaved { id: alpha_id })
        .await
        .expect("first save");
    graph
        .handle_event(KernelEvent::NoteSaved { id: alpha_id })
        .await
        .expect("duplicate save");

    assert_eq!(
        (
            graph.outgoing(alpha_id),
            graph.backlinks(alpha_id),
            graph.unresolved(),
            graph.note_count(),
        ),
        before,
        "duplicate handling changes nothing"
    );
}

#[tokio::test]
async fn lagged_recovery_reconciles_to_fresh_build_state() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (alpha_id, _) = common::write_note(&vfs, "Alpha", "Links [[beta]].\n").await;
    let (beta_id, beta_path) = common::write_note(&vfs, "Beta", "Backs [[alpha]].\n").await;

    let (lagged, _handle) = opened(&vault).await;

    // Mutations the subscriber never saw (a Lagged storm's worth).
    vault
        .vfs()
        .write(
            &beta_path,
            bytes::Bytes::from("Rewritten, now links [[gamma]].\n".to_owned()),
        )
        .await
        .expect("edit beta off-bus");
    let (extra_id, _) = common::write_note(&vfs, "Extra", "Also [[beta]].\n").await;

    // Lagged recovery = full reconcile.
    lagged.reconcile().await.expect("recovery reconcile");

    // A fresh build over the same vault is the reference state.
    let (fresh, _fresh_handle) = opened(&vault).await;

    for graph in [&lagged, &fresh] {
        assert_eq!(graph.note_count(), 3);
        assert_eq!(graph.unresolved().len(), 1, "[[gamma]] missing");
        assert_eq!(
            graph.backlinks(beta_id).len(),
            2,
            "alpha and Extra link beta"
        );
    }
    assert_eq!(
        lagged.outgoing(alpha_id),
        fresh.outgoing(alpha_id),
        "recovered state equals fresh build"
    );
    assert_eq!(lagged.outgoing(extra_id), fresh.outgoing(extra_id));
    assert_eq!(lagged.orphans(), fresh.orphans());
    assert_eq!(lagged.resolver(), fresh.resolver());
}

#[tokio::test]
async fn reconcile_publishes_no_links_updated() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    common::write_note(&vfs, "Alpha", "Links [[beta]].\n").await;
    common::write_note(&vfs, "Beta", "Links [[alpha]].\n").await;

    let (graph, _handle) = opened(&vault).await;
    let bus = EventBus::new();
    let mut sub = bus.subscribe();
    let token = CancellationToken::new();
    let _task = Graph::spawn(Arc::clone(&graph), bus.clone(), token.clone());

    // A no-op reconcile must not publish anything: broadcast delivery is
    // immediate, so anything published would already be buffered — a
    // short quiet window proves silence.
    graph.reconcile().await.expect("reconcile");
    let received = tokio::time::timeout(Duration::from_millis(50), sub.recv()).await;
    assert!(
        received.is_err(),
        "reconcile published something: {received:?}"
    );

    token.cancel();
}

#[tokio::test]
async fn note_changed_is_ignored() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (alpha_id, _) = common::write_note(&vfs, "Alpha", "Links [[beta]].\n").await;
    let (beta_id, _) = common::write_note(&vfs, "Beta", "Links [[alpha]].\n").await;

    let (graph, _handle) = opened(&vault).await;
    let bus = EventBus::new();
    let mut sub = bus.subscribe();
    let token = CancellationToken::new();
    let task = Graph::spawn(Arc::clone(&graph), bus.clone(), token.clone());

    // NoteChanged first, then a real save: when the save's publication
    // arrives, the ignored event has already been processed and produced
    // nothing.
    bus.publish(KernelEvent::NoteChanged { id: alpha_id });
    bus.publish(KernelEvent::NoteSaved { id: beta_id });
    let got = collect_n(&mut sub, 1).await;
    assert_eq!(got, vec![beta_id], "NoteChanged produced no publication");

    token.cancel();
    task.await.expect("spawn shuts down cleanly");
}
