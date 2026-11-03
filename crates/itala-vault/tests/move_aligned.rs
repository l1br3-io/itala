//! Aligned move rewrites over a real injected graph (GM-2/GM-3).
//!
//! The rewrite set is the resolver's resolve set: a link is rewritten iff
//! it currently resolves to the moved note, and it is rewritten to the
//! new slug (or the new stem, when the slug is ambiguous) so it keeps
//! resolving. Without an injected lookup the vault keeps the M1
//! exact-slug scan, pinned separately at the bottom.

use std::sync::Arc;

use bytes::Bytes;
use itala_graph::Graph;
use itala_kernel::NoteId;
use itala_kernel::graph::DynGraphStore;
use itala_kernel::link_lookup::{LinkOccurrence, LinkOccurrenceLookup};
use itala_kernel::test_support::MemoryGraphStore;
use itala_kernel::vfs::into_dyn;
use itala_kernel::vfs_types::VfsPath;
use itala_note::naming::slugify;
use itala_vault::Vault;
use itala_vfs_fs::LocalFsVfs;

/// A shared graph handle boxed as the vault's lookup: the vault holds the
/// injection while the test keeps the `Arc` for assertions.
struct SharedGraph(Arc<Graph>);

impl LinkOccurrenceLookup for SharedGraph {
    fn occurrences_of(&self, note_path: &VfsPath) -> Vec<LinkOccurrence> {
        self.0.occurrences_of(note_path)
    }
}

/// A vault plus a real reconciled `Graph` over the same root.
struct IndexedVault {
    _dir: tempfile::TempDir,
    vault: Vault,
    graph: Arc<Graph>,
}

impl IndexedVault {
    /// Re-walks and re-derives the index (the test stands in for the CLI's
    /// event wiring: nothing subscribes the graph to the vault's bus).
    async fn reindex(&self) {
        self.graph.reconcile().await.expect("reconcile");
    }

    /// Reads a note file back as UTF-8 text.
    async fn body_of(&self, path: &VfsPath) -> String {
        let bytes = self.vault.vfs().read(path).await.expect("read note");
        String::from_utf8(bytes.to_vec()).expect("note body is UTF-8")
    }
}

/// An empty vault with a fresh, injected graph index.
async fn indexed_vault() -> IndexedVault {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = Vault::init(into_dyn(LocalFsVfs::new(dir.path()).unwrap()))
        .await
        .unwrap();
    let store: Arc<dyn DynGraphStore> =
        Arc::from(itala_kernel::into_dyn_graph(MemoryGraphStore::new()));
    let graph = Arc::new(
        Graph::open(into_dyn(LocalFsVfs::new(dir.path()).unwrap()), store)
            .await
            .unwrap(),
    );
    vault.set_link_lookup(Box::new(SharedGraph(Arc::clone(&graph))));
    IndexedVault {
        _dir: dir,
        vault,
        graph,
    }
}

/// A plain vault with no injected lookup — the M1 fallback fixture.
async fn standalone_vault() -> (tempfile::TempDir, Vault) {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::init(into_dyn(LocalFsVfs::new(dir.path()).unwrap()))
        .await
        .unwrap();
    (dir, vault)
}

/// Writes a raw note under the `Notes/` convention, returning id and path.
async fn write_note(vault: &Vault, title: &str, body: &str) -> (NoteId, VfsPath) {
    let id = NoteId::new();
    let path = VfsPath::new(format!("Notes/{}-{id}.md", slugify(title))).unwrap();
    vault
        .vfs()
        .write(&path, Bytes::from(body.to_owned()))
        .await
        .unwrap();
    (id, path)
}

/// A fresh destination path for a move (`Notes/<slug>-<ulid>.md`).
fn dest_path(slug: &str) -> VfsPath {
    VfsPath::new(format!("Notes/{slug}-{}.md", NoteId::new())).unwrap()
}

/// The filename stem of a convention note, for stem-layer links.
fn stem_of(path: &VfsPath) -> String {
    path.file_name()
        .unwrap()
        .strip_suffix(".md")
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn path_and_stem_layer_links_rewrite_to_the_new_slug() {
    let f = indexed_vault().await;
    let (_alpha, alpha_path) = write_note(&f.vault, "Alpha", "the target\n").await;
    let alpha_stem = stem_of(&alpha_path);
    let alpha_file = alpha_path.file_name().unwrap();
    let (_referrer, referrer_path) = write_note(
        &f.vault,
        "Referrer",
        &format!("Path [[Notes/{alpha_file}]] and stem [[{alpha_stem}]].\n"),
    )
    .await;
    f.reindex().await;

    let report = f
        .vault
        .move_note(&alpha_path, &dest_path("tuesday"))
        .await
        .unwrap();
    assert_eq!(report.rewritten, vec![referrer_path.clone()]);
    // M1 never looked at the path or stem layers; alignment rewrites both,
    // to the (unique) new slug.
    assert_eq!(
        f.body_of(&referrer_path).await,
        format!("Path [[tuesday]] and stem [[tuesday]].\n")
    );
}

#[tokio::test]
async fn duplicate_slug_destination_emits_the_stem_fallback() {
    let f = indexed_vault().await;
    let (_tue_a, tue_a_path) = write_note(&f.vault, "Tuesday", "one\n").await;
    let (_tue_b, _tue_b_path) = write_note(&f.vault, "Tuesday", "two\n").await;
    let tue_a_stem = stem_of(&tue_a_path);
    let (_referrer, referrer_path) =
        write_note(&f.vault, "Referrer", &format!("Stem [[{tue_a_stem}]].\n")).await;
    f.reindex().await;

    // The destination keeps the shared slug "tuesday": a bare
    // `[[tuesday]]` would be ambiguous, so the ULID-unique stem is emitted.
    let dest = dest_path("tuesday");
    f.vault.move_note(&tue_a_path, &dest).await.unwrap();
    let expected = format!("Stem [[{}]].\n", stem_of(&dest));
    assert_eq!(f.body_of(&referrer_path).await, expected);
}

#[tokio::test]
async fn anchors_display_and_embed_markers_are_preserved() {
    let f = indexed_vault().await;
    let (_alpha, alpha_path) = write_note(&f.vault, "Alpha", "the target\n").await;
    let (_referrer, referrer_path) = write_note(
        &f.vault,
        "Referrer",
        "Block [[alpha#^blk]], display [[alpha|the a]], embed ![[alpha]].\n",
    )
    .await;
    f.reindex().await;

    f.vault
        .move_note(&alpha_path, &dest_path("tuesday"))
        .await
        .unwrap();
    assert_eq!(
        f.body_of(&referrer_path).await,
        "Block [[tuesday#^blk]], display [[tuesday|the a]], embed ![[tuesday]].\n"
    );
}

#[tokio::test]
async fn multibyte_prose_splices_at_char_boundaries() {
    let f = indexed_vault().await;
    let (_alpha, alpha_path) = write_note(&f.vault, "Alpha", "the target\n").await;
    let (_referrer, referrer_path) = write_note(
        &f.vault,
        "Referrer",
        "看看 [[alpha]] 这边，还有 ![[alpha]] 嵌入。\n",
    )
    .await;
    f.reindex().await;

    f.vault
        .move_note(&alpha_path, &dest_path("tuesday"))
        .await
        .unwrap();
    // Occurrence spans are char offsets; the splice must land on byte
    // boundaries and keep every surrounding multibyte byte intact.
    assert_eq!(
        f.body_of(&referrer_path).await,
        "看看 [[tuesday]] 这边，还有 ![[tuesday]] 嵌入。\n"
    );
}

#[tokio::test]
async fn without_a_lookup_the_fallback_scan_stays_m1() {
    let (_dir, vault) = standalone_vault().await;
    let (_alpha, alpha_path) = write_note(&vault, "Alpha", "the target\n").await;
    let alpha_file = alpha_path.file_name().unwrap();
    let (_referrer, referrer_path) = write_note(
        &vault,
        "Referrer",
        &format!("Slug [[alpha]] and path [[Notes/{alpha_file}]].\n"),
    )
    .await;

    vault
        .move_note(&alpha_path, &dest_path("tuesday"))
        .await
        .unwrap();
    // M1 semantics: the slug-layer link rewrites, the path-layer link —
    // which M1 never matched — stays as written.
    assert_eq!(
        String::from_utf8(vault.vfs().read(&referrer_path).await.unwrap().to_vec()).unwrap(),
        format!("Slug [[tuesday]] and path [[Notes/{alpha_file}]].\n")
    );
}

// ---------------------------------------------------------------------------
// Divergence pins (GM-3): where alignment deliberately differs from M1.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn heading_anchor_rewrites() {
    // The named M1 divergence: M1's scanner kept the anchor glued to the
    // match key, so [[alpha#head]] never matched a rename of `alpha`.
    // Resolution is note-level, so alignment includes it — and the anchor
    // rides along.
    let f = indexed_vault().await;
    let (_alpha, alpha_path) = write_note(&f.vault, "Alpha", "the target\n").await;
    let (_referrer, referrer_path) =
        write_note(&f.vault, "Referrer", "See [[alpha#head]].\n").await;
    f.reindex().await;

    f.vault
        .move_note(&alpha_path, &dest_path("tuesday"))
        .await
        .unwrap();
    assert_eq!(f.body_of(&referrer_path).await, "See [[tuesday#head]].\n");
}

#[tokio::test]
async fn pure_move_slug_link_untouched() {
    // The other named divergence pin: same filename, one folder deeper.
    // The slug-layer link still resolves, and the emitted new slug is that
    // same slug — so the splice is an identity and the file is never
    // written. Path/stem links rewrite to the new slug, exactly as the
    // aligned matrix specifies.
    let f = indexed_vault().await;
    let (_alpha, alpha_path) = write_note(&f.vault, "Alpha", "the target\n").await;
    let alpha_stem = stem_of(&alpha_path);
    let (_referrer, referrer_path) = write_note(
        &f.vault,
        "Referrer",
        &format!(
            "Slug [[alpha]], stem [[{alpha_stem}]], path [[{}]].\n",
            alpha_path.as_str()
        ),
    )
    .await;
    f.reindex().await;

    let dest = VfsPath::new(format!("Notes/sub/{}", alpha_path.file_name().unwrap())).unwrap();
    let report = f.vault.move_note(&alpha_path, &dest).await.unwrap();
    assert_eq!(report.rewritten, vec![referrer_path.clone()]);
    assert_eq!(
        f.body_of(&referrer_path).await,
        "Slug [[alpha]], stem [[alpha]], path [[alpha]].\n"
    );
}

#[tokio::test]
async fn moved_note_self_links_rewrite_at_the_destination() {
    // M1's scan skipped the moved note entirely; the resolve set includes
    // the note's own self-links, served at `to` once the file lands there.
    let f = indexed_vault().await;
    let (_alpha, alpha_path) = write_note(&f.vault, "Alpha", "Self [[alpha]] loop.\n").await;
    f.reindex().await;

    let dest = dest_path("tuesday");
    let report = f.vault.move_note(&alpha_path, &dest).await.unwrap();
    assert_eq!(report.rewritten, vec![dest.clone()]);
    assert_eq!(f.body_of(&dest).await, "Self [[tuesday]] loop.\n");
}

#[tokio::test]
async fn emoji_and_cjk_links_rewrite_byte_exact_at_depth() {
    // Four-byte emoji before, between, and after every construct, with a
    // block anchor and an emoji-bearing display part: each splice must
    // land on a char boundary and everything outside the targets stays
    // byte-exact.
    let f = indexed_vault().await;
    let (_alpha, alpha_path) = write_note(&f.vault, "Alpha", "the target\n").await;
    let (_referrer, referrer_path) = write_note(
        &f.vault,
        "Referrer",
        "🎉開始 [[alpha#^blk]] 中文 ![[alpha|✨展示✨]] 中間 [[alpha]] 結尾🎊\n",
    )
    .await;
    f.reindex().await;

    f.vault
        .move_note(&alpha_path, &dest_path("tuesday"))
        .await
        .unwrap();
    assert_eq!(
        f.body_of(&referrer_path).await,
        "🎉開始 [[tuesday#^blk]] 中文 ![[tuesday|✨展示✨]] 中間 [[tuesday]] 結尾🎊\n"
    );
}

#[tokio::test]
async fn post_move_reconcile_picks_up_rewritten_files() {
    // The ordering contract: move_note rewrites files and publishes
    // NoteRenamed; the graph's next reconcile (its event handler, or a
    // later open) re-derives the rewritten notes via the mtime fast path —
    // no ordering coupling. The graph-index event suite covers the
    // NoteRenamed flow itself; this pins the vault↔index round trip.
    let f = indexed_vault().await;
    let (_alpha, alpha_path) = write_note(&f.vault, "Alpha", "the target\n").await;
    let (_referrer, referrer_path) = write_note(&f.vault, "Referrer", "See [[alpha]].\n").await;
    f.reindex().await;

    let dest = dest_path("tuesday");
    f.vault.move_note(&alpha_path, &dest).await.unwrap();
    f.reindex().await;

    assert!(
        f.graph.occurrences_of(&alpha_path).is_empty(),
        "the old path resolves nothing after the move"
    );
    let occurrences = f.graph.occurrences_of(&dest);
    assert_eq!(occurrences.len(), 1);
    assert_eq!(occurrences[0].path, referrer_path);
    // The re-derived span slices back to the rewritten construct.
    let body = f.body_of(&referrer_path).await;
    assert_eq!(
        &body[occurrences[0].start..occurrences[0].end],
        "[[tuesday]]"
    );
}
