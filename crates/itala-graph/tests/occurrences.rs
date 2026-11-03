//! `LinkOccurrenceLookup` fixtures: what the graph reports as "currently
//! resolving to this note" — every resolution layer, exact char spans,
//! self-links in, ambiguity and misses out (GM-1).

mod common;

use std::sync::Arc;

use itala_graph::Graph;
use itala_kernel::NoteId;
use itala_kernel::Vfs;
use itala_kernel::graph::DynGraphStore;
use itala_kernel::link_lookup::{LinkOccurrence, LinkOccurrenceLookup};
use itala_kernel::test_support::MemoryGraphStore;
use itala_kernel::vfs::into_dyn;
use itala_kernel::vfs_types::VfsPath;

struct Fixture {
    vault: common::VaultDir,
    graph: Graph,
    alpha: NoteId,
    alpha_path: VfsPath,
    beta: NoteId,
    beta_path: VfsPath,
    tuesday1_path: VfsPath,
}

/// The filename stem of a convention note (`beta-01JPT…`), for the
/// stem-layer link.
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
    // beta: the queried target, carrying a self-link.
    let (beta, beta_path) = common::write_note(&vfs, "Beta", "Self: [[beta]].\n").await;
    let beta_stem = stem_of(&beta_path);
    let beta_file = beta_path.file_name().expect("note path has a filename");
    // alpha reaches beta through every layer, plus an unresolved miss and a
    // tag (neither may ever surface as an occurrence). Bodies are ASCII, so
    // char offsets equal byte offsets and spans slice directly.
    let body = format!(
        "See [[beta]], [[{beta_stem}]], [[Notes/{beta_file}]], ![[beta]], [[beta#head]]. Miss [[nope]] and #tag.\n"
    );
    let (alpha, alpha_path) = common::write_note(&vfs, "Alpha", &body).await;
    // Duplicate slugs: gamma's [[tuesday]] is Ambiguous and resolves to
    // neither candidate — a non-occurrence for both.
    let (_tuesday1, tuesday1_path) = common::write_note(&vfs, "Tuesday", "one\n").await;
    let (_tuesday2, _tuesday2_path) = common::write_note(&vfs, "Tuesday", "two\n").await;
    let (_gamma, _) = common::write_note(&vfs, "Gamma", "Picks [[tuesday]].\n").await;

    let store: Arc<dyn DynGraphStore> =
        Arc::from(itala_kernel::into_dyn_graph(MemoryGraphStore::new()));
    let graph = Graph::open(into_dyn(vfs), store).await.expect("open");
    Fixture {
        vault,
        graph,
        alpha,
        alpha_path,
        beta,
        beta_path,
        tuesday1_path,
    }
}

impl Fixture {
    /// Reads a note body back as UTF-8 text.
    async fn body_of(&self, path: &VfsPath) -> String {
        let bytes = self.vault.vfs().read(path).await.expect("read note");
        String::from_utf8(bytes.to_vec()).expect("note body is UTF-8")
    }
}

#[tokio::test]
async fn occurrences_cover_every_resolution_layer_and_spans_slice_back() {
    let f = fixture().await;
    let alpha_body = f.body_of(&f.alpha_path).await;
    let beta_stem = stem_of(&f.beta_path);
    let beta_file = f.beta_path.file_name().expect("note path has a filename");

    let occurrences = f.graph.occurrences_of(&f.beta_path);
    let from_alpha: Vec<&LinkOccurrence> = occurrences
        .iter()
        .filter(|o| o.note_id == f.alpha)
        .collect();
    assert_eq!(
        from_alpha.len(),
        5,
        "slug, stem, path, embed, heading-anchored"
    );
    assert!(
        from_alpha.iter().all(|o| o.path == f.alpha_path),
        "every alpha occurrence carries alpha's path"
    );

    // Each span slices back to the exact source construct, `!` included on
    // the embed.
    let mut constructs: Vec<&str> = from_alpha
        .iter()
        .map(|o| &alpha_body[o.start..o.end])
        .collect();
    constructs.sort_unstable();
    let mut expected = vec![
        "[[beta]]".to_owned(),
        format!("[[{beta_stem}]]"),
        format!("[[Notes/{beta_file}]]"),
        "![[beta]]".to_owned(),
        "[[beta#head]]".to_owned(),
    ];
    expected.sort();
    assert_eq!(constructs, expected);
}

#[tokio::test]
async fn occurrences_include_the_notes_own_self_links() {
    let f = fixture().await;
    let beta_body = f.body_of(&f.beta_path).await;
    let occurrences = f.graph.occurrences_of(&f.beta_path);
    let self_occurrence = occurrences
        .iter()
        .find(|o| o.note_id == f.beta)
        .expect("beta's self-link is an occurrence of beta");
    assert_eq!(self_occurrence.path, f.beta_path);
    assert_eq!(
        &beta_body[self_occurrence.start..self_occurrence.end],
        "[[beta]]"
    );
}

#[tokio::test]
async fn ambiguous_and_missing_targets_are_never_occurrences() {
    let f = fixture().await;
    // gamma's [[tuesday]] is Ambiguous: it resolves to neither candidate.
    assert!(
        f.graph.occurrences_of(&f.tuesday1_path).is_empty(),
        "an ambiguous link is no note's occurrence"
    );
    // And nobody unresolved shows up in beta's occurrence set: 5 alpha
    // layers + 1 beta self-link is the complete answer.
    assert_eq!(f.graph.occurrences_of(&f.beta_path).len(), 6);
}

#[tokio::test]
async fn occurrences_are_path_then_span_ordered() {
    let f = fixture().await;
    let occurrences = f.graph.occurrences_of(&f.beta_path);
    let keys: Vec<(String, usize)> = occurrences
        .iter()
        .map(|o| (o.path.as_str().to_owned(), o.start))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted, "deterministic (path, span) order");
    // Spans within one source are disjoint and increasing.
    let starts: Vec<usize> = occurrences
        .iter()
        .filter(|o| o.note_id == f.alpha)
        .map(|o| o.start)
        .collect();
    let mut disjoint = starts.clone();
    disjoint.dedup();
    assert_eq!(starts, disjoint);
    assert_eq!(starts, {
        let mut s = starts.clone();
        s.sort_unstable();
        s
    });
}

#[tokio::test]
async fn unknown_target_yields_empty() {
    let f = fixture().await;
    let unknown = VfsPath::new("Notes/nowhere-01JPTULIDULIDULIDULIDUL.md").unwrap();
    assert!(f.graph.occurrences_of(&unknown).is_empty());
}
