//! Query fixtures: outgoing/backlinks across resolution layers, embed
//! edges, ambiguity surfacing, orphan definition, and census-change edge
//! recomputation (GI-3).

mod common;

use std::sync::Arc;
use std::time::Duration;

use itala_graph::edges::UnresolvedReason;
use itala_graph::{Graph, OutgoingLink};
use itala_kernel::graph::DynGraphStore;
use itala_kernel::test_support::MemoryGraphStore;
use itala_kernel::vfs::into_dyn;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{NoteId, Vfs};
use itala_note::links::{LinkTarget, Resolution};
use tokio_util::sync::CancellationToken;

/// The fixture graph (six notes):
///
/// ```text
/// alpha   → beta (slug + stem), nonexistent (missing), <https://ext.io>
/// beta    → ![[alpha]] (embed), tuesday-2 (stem)
/// gamma   → [[tuesday]] (ambiguous: two slug candidates)
/// tue-1   → gamma (slug)
/// tue-2   → (nothing outgoing)
/// delta   → tuesday-1 (stem)     … nobody links delta: the orphan
/// ```
struct Fixture {
    vault: common::VaultDir,
    graph: Graph,
    alpha: NoteId,
    beta: NoteId,
    beta_path: VfsPath,
    gamma: NoteId,
    tuesday1: NoteId,
    tuesday1_path: VfsPath,
    tuesday2: NoteId,
    tuesday2_path: VfsPath,
    delta: NoteId,
}

/// The filename stem of a convention note (`beta-01JPT…`), for stem-layer
/// links.
fn stem_of(path: &VfsPath) -> String {
    path.file_name()
        .expect("note path has a filename")
        .strip_suffix(".md")
        .expect("convention notes are .md")
        .to_owned()
}

async fn fixture() -> Fixture {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (tuesday1, tuesday1_path) = common::write_note(&vfs, "Tuesday", "-> [[gamma]].\n").await;
    let (tuesday2, tuesday2_path) =
        common::write_note(&vfs, "Tuesday", "Nothing outgoing.\n").await;
    let tue1_stem = stem_of(&tuesday1_path);
    let tue2_stem = stem_of(&tuesday2_path);
    let (beta, beta_path) = common::write_note(
        &vfs,
        "Beta",
        &format!("Embeds ![[alpha]]. And [[{tue2_stem}]].\n"),
    )
    .await;
    let beta_stem = stem_of(&beta_path);
    let (alpha, _) = common::write_note(
        &vfs,
        "Alpha",
        &format!("See [[beta]], [[{beta_stem}]] and [[nonexistent]]. Plus <https://ext.io>.\n"),
    )
    .await;
    let (gamma, _) = common::write_note(&vfs, "Gamma", "Picks [[tuesday]].\n").await;
    let (delta, _) = common::write_note(&vfs, "Delta", &format!("Refs [[{tue1_stem}]].\n")).await;

    let store: Arc<dyn DynGraphStore> = Arc::new(itala_store_files::FilesGraphStore::new(
        into_dyn(vault.vfs()),
    ));
    let graph = Graph::open(into_dyn(vfs), store).await.expect("open");
    Fixture {
        vault,
        graph,
        alpha,
        beta,
        beta_path,
        gamma,
        tuesday1,
        tuesday1_path,
        tuesday2,
        tuesday2_path,
        delta,
    }
}

#[tokio::test]
async fn outgoing_covers_all_resolution_layers() {
    let f = fixture().await;
    let outgoing = f.graph.outgoing(f.alpha);
    let to_beta = outgoing
        .iter()
        .filter(|l| l.resolution == Resolution::Note(f.beta_path.clone()))
        .count();
    assert_eq!(to_beta, 2, "slug layer and stem layer both resolve beta");
    assert_eq!(
        outgoing
            .iter()
            .filter(|l| l.resolution == Resolution::Missing)
            .count(),
        1,
        "[[nonexistent]] is Missing"
    );
    assert_eq!(
        outgoing
            .iter()
            .filter(|l| l.resolution == Resolution::External)
            .count(),
        1,
        "the md-link destination is External"
    );
    // Spans slice back to the exact source syntax.
    let slug_link = outgoing
        .iter()
        .find(|l| matches!(&l.target, LinkTarget::Wiki { note, .. } if note == "beta"))
        .expect("slug-layer link present");
    assert_eq!(slug_link.span.start, 4);
    assert_eq!(slug_link.span.end, 12, "[[beta]] spans chars 4..12");
}

#[tokio::test]
async fn backlinks_span_and_sources_include_embeds() {
    let f = fixture().await;
    // alpha → beta twice.
    let beta_links = f.graph.backlinks(f.beta);
    assert_eq!(beta_links.len(), 2);
    assert!(beta_links.iter().all(|b| b.source == f.alpha));
    assert!(
        beta_links
            .iter()
            .all(|b| b.resolution == Resolution::Note(f.beta_path.clone()))
    );
    // beta's embed counts as an incoming edge for alpha.
    let alpha_links = f.graph.backlinks(f.alpha);
    assert_eq!(alpha_links.len(), 1, "only beta's embed points at alpha");
    assert_eq!(alpha_links[0].source, f.beta);
}

#[tokio::test]
async fn unresolved_distinguishes_missing_from_ambiguous() {
    let f = fixture().await;
    let unresolved = f.graph.unresolved();
    assert_eq!(unresolved.len(), 2, "alpha's miss and gamma's ambiguity");
    let missing = unresolved
        .iter()
        .find(|u| u.source == f.alpha)
        .expect("alpha's missing link surfaces");
    assert!(matches!(missing.reason, UnresolvedReason::Missing));
    let ambiguous = unresolved
        .iter()
        .find(|u| u.source == f.gamma)
        .expect("gamma's ambiguity surfaces");
    match &ambiguous.reason {
        UnresolvedReason::Ambiguous { candidates } => {
            // Both Tuesday notes are candidates.
            let mut expected = vec![f.tuesday1_path.clone(), f.tuesday2_path.clone()];
            let mut got = candidates.clone();
            expected.sort();
            got.sort();
            assert_eq!(got, expected);
        }
        UnresolvedReason::Missing => panic!("expected Ambiguous, got Missing"),
    }
}

#[tokio::test]
async fn orphans_are_notes_without_resolved_incoming_edges() {
    let f = fixture().await;
    assert_eq!(f.graph.orphans(), vec![f.delta]);
}

#[tokio::test]
async fn resolver_snapshot_maps_paths_to_ids() {
    let f = fixture().await;
    let resolver = f.graph.resolver();
    assert_eq!(resolver.note_id_for(&f.beta_path), Some(f.beta));
}

#[tokio::test]
async fn counts_match_the_fixture() {
    let f = fixture().await;
    assert_eq!(f.graph.note_count(), 6);
    // alpha→beta ×2, beta→alpha, beta→tue-2, tue-1→gamma, delta→tue-1.
    assert_eq!(f.graph.resolved_edge_count(), 6);
    assert_eq!(f.graph.unresolved_count(), 2);
}

#[tokio::test]
async fn census_change_recomputes_other_notes_resolutions() {
    let f = fixture().await;
    // Delete one Tuesday: gamma's [[tuesday]] is now unique and resolves
    // to the survivor; delta's stem link to the deleted file goes Missing.
    f.vault
        .vfs()
        .remove(&f.tuesday1_path)
        .await
        .expect("delete tuesday-1");
    let report = f.graph.reconcile().await.expect("reconcile");
    assert_eq!(report.removed, 1);

    // gamma's link flipped to the survivor.
    let tue2_backlinks = f.graph.backlinks(f.tuesday2);
    assert!(tue2_backlinks.iter().any(|b| b.source == f.gamma));
    // delta's stem link is now unresolved (alongside alpha's miss).
    let unresolved = f.graph.unresolved();
    assert_eq!(unresolved.len(), 2);
    let delta_miss = unresolved
        .iter()
        .find(|u| u.source == f.delta)
        .expect("delta's link went Missing");
    assert!(matches!(delta_miss.reason, UnresolvedReason::Missing));
    // The survivor is no longer an orphan; delta still is — and so is
    // gamma now, whose only incoming edge lived in the deleted note.
    // The deleted note's queries are empty.
    assert_eq!(f.graph.orphans(), vec![f.delta, f.gamma]);
    assert!(f.graph.outgoing(f.tuesday1).is_empty());
}

/// Compile-time pin: the query API stays synchronous (guards never cross
/// an `.await`).
#[test]
fn queries_are_synchronous() {
    fn assert_sync<T>(_: T)
    where
        T: Fn(&Graph, NoteId) -> Vec<OutgoingLink>,
    {
    }
    assert_sync(Graph::outgoing);
}

// ---------------------------------------------------------------------------
// GI-5: rebuild() + budgets
// ---------------------------------------------------------------------------

/// Recorded 2026-11-03 (dev machine, debug build): full build of a
/// 1000-note vault ≈ 133 ms; warm backlinks over it ≈ 4.6 µs (run with
/// `--nocapture` to re-measure). Bounds are ~10x the observed cost so
/// `just test` never flakes on timing.
const THOUSAND_NOTE_BUILD_BUDGET: Duration = Duration::from_millis(1500);
const WARM_BACKLINKS_BUDGET: Duration = Duration::from_micros(50);

#[tokio::test]
async fn rebuild_leaves_state_equal_to_a_fresh_build() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (t1, _) = common::write_note(&vfs, "Tuesday", "One.\n").await;
    let (t2, t2_path) = common::write_note(&vfs, "Tuesday", "Two.\n").await;
    let (gamma, _) = common::write_note(&vfs, "Gamma", "Picks [[tuesday]].\n").await;
    let (delta, _) = common::write_note(&vfs, "Delta", "Orphaned.\n").await;

    let mem = MemoryGraphStore::new();
    let handle = mem.clone();
    let graph = Graph::open(into_dyn(vfs), Arc::from(itala_kernel::into_dyn_graph(mem)))
        .await
        .expect("open");

    // Corrupt one record: rebuild is the documented repair for anything
    // the len+mtime fast path cannot see.
    handle.inject_raw_record(gamma, bytes::Bytes::from_static(b"garbage"));
    graph.rebuild().await.expect("rebuild");

    let fresh = Graph::open(
        into_dyn(vault.vfs()),
        Arc::from(itala_kernel::into_dyn_graph(MemoryGraphStore::new())),
    )
    .await
    .expect("fresh open");

    assert_eq!(graph.note_count(), fresh.note_count());
    assert_eq!(graph.resolved_edge_count(), fresh.resolved_edge_count());
    assert_eq!(graph.unresolved(), fresh.unresolved());
    assert_eq!(graph.orphans(), fresh.orphans());
    assert_eq!(graph.resolver(), fresh.resolver());
    for id in [t1, t2, gamma, delta] {
        assert_eq!(graph.outgoing(id), fresh.outgoing(id), "outgoing for {id}");
        assert_eq!(
            graph.backlinks(id),
            fresh.backlinks(id),
            "backlinks for {id}"
        );
    }
    assert_eq!(graph.backlinks(t2).len(), 0, "ambiguous link backs nobody");
    let _ = t2_path;
}

#[tokio::test]
async fn rebuild_publishes_no_links_updated() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    common::write_note(&vfs, "Alpha", "Links [[beta]].\n").await;
    common::write_note(&vfs, "Beta", "Links [[alpha]].\n").await;

    let mem = MemoryGraphStore::new();
    let graph = Arc::new(
        Graph::open(into_dyn(vfs), Arc::from(itala_kernel::into_dyn_graph(mem)))
            .await
            .expect("open"),
    );
    let bus = itala_kernel::EventBus::new();
    let mut sub = bus.subscribe();
    let token = CancellationToken::new();
    let _task = Graph::spawn(Arc::clone(&graph), bus.clone(), token.clone());

    // Rebuild re-puts every note; none of that may reach the bus (R3).
    graph.rebuild().await.expect("rebuild");
    let received = tokio::time::timeout(std::time::Duration::from_millis(50), sub.recv()).await;
    assert!(
        received.is_err(),
        "rebuild published something: {received:?}"
    );

    token.cancel();
}

#[tokio::test]
async fn builds_and_queries_a_thousand_note_vault_within_budgets() {
    // 1000 notes, each linking the next by stem (a ring: everything
    // resolves, everything has exactly one backlink).
    const N: usize = 1000;
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let mut paths = Vec::with_capacity(N);
    for _ in 0..N {
        let (id, path) = common::write_note(&vfs, "Ring", "-\n").await;
        paths.push((id, path));
    }
    for (i, (_, path)) in paths.iter().enumerate() {
        let next = &paths[(i + 1) % N];
        let next_stem = next
            .1
            .file_name()
            .and_then(|n| n.strip_suffix(".md"))
            .expect("convention stem");
        vfs.write(
            path,
            bytes::Bytes::from(format!("Ring {i}, sees [[{next_stem}]].\n")),
        )
        .await
        .expect("fill note");
    }

    let start = std::time::Instant::now();
    let graph = Graph::open(
        into_dyn(vfs),
        Arc::from(itala_kernel::into_dyn_graph(MemoryGraphStore::new())),
    )
    .await
    .expect("open 1000-note vault");
    let build = start.elapsed();
    eprintln!("budget: full build of {N} notes: {build:?}");

    // Sanity on the ring itself: every note has exactly one backlink.
    assert_eq!(graph.note_count(), N);
    assert_eq!(graph.resolved_edge_count(), N);

    let start = std::time::Instant::now();
    let backlinks = graph.backlinks(paths[42].0);
    let query = start.elapsed();
    eprintln!("budget: warm backlinks over {N} notes: {query:?}");
    assert_eq!(backlinks.len(), 1);

    assert!(
        build < THOUSAND_NOTE_BUILD_BUDGET,
        "full build {build:?} exceeded budget {THOUSAND_NOTE_BUILD_BUDGET:?}"
    );
    assert!(
        query < WARM_BACKLINKS_BUDGET,
        "warm backlinks {query:?} exceeded budget {WARM_BACKLINKS_BUDGET:?}"
    );
}
