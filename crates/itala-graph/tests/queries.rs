//! Query fixtures: outgoing/backlinks across resolution layers, embed
//! edges, ambiguity surfacing, orphan definition, and census-change edge
//! recomputation (GI-3).

mod common;

use std::sync::Arc;

use itala_graph::edges::UnresolvedReason;
use itala_graph::{Graph, OutgoingLink};
use itala_kernel::graph::DynGraphStore;
use itala_kernel::vfs::into_dyn;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{NoteId, Vfs};
use itala_note::links::{LinkTarget, Resolution};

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
