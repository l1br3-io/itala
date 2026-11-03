//! Unlinked mentions: the prose matrix (regions, boundaries, key rules),
//! the lazy recompute triggers (R4), and the projection v1→v2 schema
//! upgrade (GX-1/GX-2).

mod common;

use std::sync::Arc;

use bytes::Bytes;
use itala_graph::projection::{NoteProjection, PROJECTION_VERSION};
use itala_graph::{Graph, Mention};
use itala_kernel::graph::GraphStore;
use itala_kernel::test_support::MemoryGraphStore;
use itala_kernel::vfs::into_dyn;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{NoteId, Vfs, into_dyn_graph};
use itala_note::model::Span;
use proptest::prelude::*;

/// Opens a plain graph over a fresh memory store.
async fn open_plain(vault: &common::VaultDir) -> Graph {
    Graph::open(
        into_dyn(vault.vfs()),
        Arc::from(into_dyn_graph(MemoryGraphStore::new())),
    )
    .await
    .expect("open graph")
}

/// Opens a graph through counting wrappers, exposing the VFS-read and
/// store-put counters (the lazy re-scan is observable as read bursts).
async fn open_counted(
    vault: &common::VaultDir,
) -> (Graph, Arc<common::CallCounts>, Arc<common::CallCounts>) {
    let (store, puts) =
        common::CountingStore::wrap(Arc::from(into_dyn_graph(MemoryGraphStore::new())));
    let (counting_vfs, reads) = common::CountingVfs::wrap(into_dyn(vault.vfs()));
    let graph = Graph::open(Box::new(counting_vfs), Arc::new(store))
        .await
        .expect("open graph");
    (graph, reads, puts)
}

/// The prose a hit's span slices back to (char offsets → substring).
fn slice(text: &str, span: Span) -> String {
    text.chars()
        .skip(span.start)
        .take(span.end - span.start)
        .collect()
}

// ---------------------------------------------------------------------------
// Matrix: what counts as prose
// ---------------------------------------------------------------------------

#[tokio::test]
async fn title_in_prose_is_a_mention_with_exact_span() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, _) =
        common::write_note(&vfs, "Mornings", "---\ntitle: Mornings\n---\n\nQuiet.\n").await;
    let (talker, _) = common::write_note(&vfs, "Talker", "I love Mornings here.\n").await;

    let graph = open_plain(&vault).await;
    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert_eq!(
        mentions,
        vec![Mention {
            source: talker,
            span: Span { start: 7, end: 15 },
        }],
        "Mornings spans chars 7..15 of the talker"
    );
}

#[tokio::test]
async fn sentence_case_variants_match_case_insensitively() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    // Lowercase key, cased prose — and the reverse in a second source.
    let (mornings, _) =
        common::write_note(&vfs, "mornings", "---\ntitle: mornings\n---\n\nQuiet.\n").await;
    let (upper, _) = common::write_note(&vfs, "Upper", "Mornings are great.\n").await;
    let (lower, _) = common::write_note(&vfs, "Lower", "We said mornings twice.\n").await;
    // "mornings" at 8..16 in the second note; keep the assertion
    // slice-based rather than offset-based.

    let graph = open_plain(&vault).await;
    let mentions = graph.mentions(mornings).await.expect("mentions");
    let mut sources: Vec<NoteId> = mentions.iter().map(|m| m.source).collect();
    sources.sort_unstable();
    let mut expected = vec![lower, upper];
    expected.sort_unstable();
    assert_eq!(sources, expected, "both directions match");
    let hit_of = |id: NoteId| {
        mentions
            .iter()
            .find(|m| m.source == id)
            .expect("source hit")
    };
    assert_eq!(
        slice("Mornings are great.\n", hit_of(upper).span),
        "Mornings"
    );
    assert_eq!(
        slice("We said mornings twice.\n", hit_of(lower).span),
        "mornings"
    );
}

#[tokio::test]
async fn substring_continuations_are_not_mentions() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, _) =
        common::write_note(&vfs, "Mornings", "---\ntitle: Mornings\n---\n\nQuiet.\n").await;
    common::write_note(&vfs, "One", "Morningss everywhere.\n").await;
    common::write_note(&vfs, "Two", "demornings also.\n").await;

    let graph = open_plain(&vault).await;
    assert!(
        graph.mentions(mornings).await.expect("mentions").is_empty(),
        "word boundaries reject suffix and infix continuations"
    );
}

#[tokio::test]
async fn code_spans_and_code_blocks_are_not_prose() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, _) =
        common::write_note(&vfs, "Mornings", "---\ntitle: Mornings\n---\n\nQuiet.\n").await;
    let body = "Prose mornings stays.\n\n`mornings` inline.\n\n```rust\nlet mornings = 1;\n```\n";
    let (talker, _) = common::write_note(&vfs, "Talker", body).await;

    let graph = open_plain(&vault).await;
    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert_eq!(mentions.len(), 1, "only the prose occurrence counts");
    assert_eq!(mentions[0].source, talker);
    assert_eq!(slice(body, mentions[0].span), "mornings");
}

#[tokio::test]
async fn link_and_tag_regions_are_not_prose() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, _) =
        common::write_note(&vfs, "Mornings", "---\ntitle: Mornings\n---\n\nQuiet.\n").await;
    let body = "Prose mornings stays.\n\
                [[mornings]] direct.\n\
                [[other|mornings]] display.\n\
                ![[mornings]] embed.\n\
                #mornings tag.\n\
                [mornings](https://example.com) md-link.\n";
    let (talker, _) = common::write_note(&vfs, "Talker", body).await;

    let graph = open_plain(&vault).await;
    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert_eq!(
        mentions.len(),
        1,
        "wikilink, display text, embed, tag, and md-link spans are excluded"
    );
    assert_eq!(mentions[0].source, talker);
    assert_eq!(slice(body, mentions[0].span), "mornings");
}

#[tokio::test]
async fn frontmatter_metadata_is_not_prose() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, _) =
        common::write_note(&vfs, "Mornings", "---\ntitle: Mornings\n---\n\nQuiet.\n").await;
    common::write_note(
        &vfs,
        "Talker",
        "---\ntitle: Talker\ntags: [mornings]\n---\n\nNothing in the body.\n",
    )
    .await;

    let graph = open_plain(&vault).await;
    assert!(
        graph.mentions(mornings).await.expect("mentions").is_empty(),
        "a key inside frontmatter metadata is not a mention"
    );
}

#[tokio::test]
async fn self_mentions_never_count() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, _) = common::write_note(
        &vfs,
        "Mornings",
        "---\ntitle: Mornings\n---\n\nMornings, my own title, in my own prose.\n",
    )
    .await;
    let (talker, _) = common::write_note(&vfs, "Talker", "Also Mornings.\n").await;

    let graph = open_plain(&vault).await;
    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert_eq!(
        mentions.iter().map(|m| m.source).collect::<Vec<_>>(),
        vec![talker],
        "the note's own prose never mentions itself"
    );
}

#[tokio::test]
async fn slug_fallback_covers_hand_authored_notes() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    // No frontmatter: the key is the filename slug "mornings".
    let (mornings, _) = common::write_note(&vfs, "Mornings", "No frontmatter.\n").await;
    let (talker, _) = common::write_note(&vfs, "Talker", "i said mornings once\n").await;

    let graph = open_plain(&vault).await;
    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert_eq!(mentions.len(), 1);
    assert_eq!(mentions[0].source, talker);
}

#[tokio::test]
async fn shared_keys_answer_for_every_note_carrying_the_key() {
    // Pinned semantics (review I1): mention identity is the key STRING,
    // not the note id. Two notes titled "mornings" both see every prose
    // hit of that key — the prose does mention both notes' title.
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (first, _) =
        common::write_note(&vfs, "First", "---\ntitle: mornings\n---\n\nQuiet.\n").await;
    let (second, _) =
        common::write_note(&vfs, "Second", "---\ntitle: mornings\n---\n\nAlso quiet.\n").await;
    let body = "Thinking of mornings again.\n";
    let (talker, _) = common::write_note(&vfs, "Talker", body).await;

    let graph = open_plain(&vault).await;
    for mentioned in [first, second] {
        let mentions = graph.mentions(mentioned).await.expect("mentions");
        assert_eq!(
            mentions,
            vec![Mention {
                source: talker,
                span: Span { start: 12, end: 20 },
            }],
            "every note carrying the shared key sees the same hit"
        );
    }
    // And the span still slices each source note to the exact word.
    let mentions = graph.mentions(first).await.expect("mentions");
    assert_eq!(slice(body, mentions[0].span), "mornings");
}

#[tokio::test]
async fn keys_shorter_than_three_chars_are_suppressed() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (ab, _) = common::write_note(&vfs, "Ab", "---\ntitle: Ab\n---\n\nQuiet.\n").await;
    common::write_note(&vfs, "Talker", "totally ab ok\n").await;

    let graph = open_plain(&vault).await;
    assert!(
        graph.mentions(ab).await.expect("mentions").is_empty(),
        "the noise floor drops keys under 3 chars"
    );
}

#[tokio::test]
async fn headings_count_as_prose_in_v1() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, _) =
        common::write_note(&vfs, "Mornings", "---\ntitle: Mornings\n---\n\nQuiet.\n").await;
    let body = "## mornings\n\nLater.\n";
    let (talker, _) = common::write_note(&vfs, "Talker", body).await;

    let graph = open_plain(&vault).await;
    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert_eq!(mentions.len(), 1, "headings are prose to the scanner");
    assert_eq!(mentions[0].source, talker);
    assert_eq!(slice(body, mentions[0].span), "mornings");
}

#[tokio::test]
async fn non_ascii_keys_match_across_case() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (cafe, _) = common::write_note(&vfs, "Café", "---\ntitle: Café\n---\n\nQuiet.\n").await;
    let (talker, _) = common::write_note(&vfs, "Talker", "we drink café noir\n").await;

    let graph = open_plain(&vault).await;
    let mentions = graph.mentions(cafe).await.expect("mentions");
    assert_eq!(mentions.len(), 1, "case folding covers non-ASCII keys");
    assert_eq!(mentions[0].source, talker);
}

#[tokio::test]
async fn mentions_never_count_as_edges_for_orphans() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, _) =
        common::write_note(&vfs, "Mornings", "---\ntitle: Mornings\n---\n\nQuiet.\n").await;
    let (talker, _) = common::write_note(&vfs, "Talker", "Thinking of Mornings.\n").await;

    let graph = open_plain(&vault).await;
    assert_eq!(graph.mentions(mornings).await.expect("mentions").len(), 1);
    let mut orphans = graph.orphans();
    orphans.sort_unstable();
    let mut expected = vec![mornings, talker];
    expected.sort_unstable();
    assert_eq!(orphans, expected, "a mention is not an incoming edge");
}

// ---------------------------------------------------------------------------
// Schema: v1 payloads load tolerantly and recompute (GX-1)
// ---------------------------------------------------------------------------

/// Builds a graph-index-era v1 payload: no key, no mentions, with the
/// fast-path metadata of the file as it exists now.
async fn v1_payload(vfs: &itala_vfs_fs::LocalFsVfs, path: &VfsPath) -> Bytes {
    let meta = vfs.stat(path).await.expect("stat note");
    let v1 = serde_json::json!({
        "version": 1,
        "len": meta.len,
        "modified": serde_json::to_value(meta.modified).expect("mtime serializes"),
        "entries": [],
    });
    Bytes::from(serde_json::to_vec(&v1).expect("serialize v1 payload"))
}

#[tokio::test]
async fn v1_payloads_load_report_no_mentions_recompute_and_upgrade() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, mornings_path) =
        common::write_note(&vfs, "Mornings", "---\ntitle: Mornings\n---\n\nQuiet.\n").await;
    let (talker, talker_path) = common::write_note(&vfs, "Talker", "I love Mornings here.\n").await;

    // Seed the store the way graph-index left it: v1 payloads whose len +
    // mtime still match, so the open fast path keeps them.
    let store = MemoryGraphStore::new();
    let handle = store.clone();
    for (id, path) in [(mornings, &mornings_path), (talker, &talker_path)] {
        store
            .put(id, [0; 32], v1_payload(&vfs, path).await)
            .await
            .expect("seed v1 record");
    }

    let (counting_vfs, reads) = common::CountingVfs::wrap(into_dyn(vault.vfs()));
    let (counting_store, puts) = common::CountingStore::wrap(Arc::from(into_dyn_graph(store)));
    let graph = Graph::open(Box::new(counting_vfs), Arc::new(counting_store))
        .await
        .expect("open over v1 payloads");
    assert_eq!(
        reads.reads(),
        0,
        "v1 payloads are fresh: fast path keeps them"
    );
    assert_eq!(puts.puts(), 0, "no re-puts during open");

    // The first query recomputes and answers. The v1 payloads resolved to
    // slug keys until their first read revealed the title, so this query
    // pays two convergence passes (slug census, then title census).
    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert_eq!(mentions.len(), 1);
    assert_eq!(mentions[0].source, talker);
    assert_eq!(reads.reads(), 4, "two passes over 2 notes");
    assert_eq!(puts.puts(), 4, "both passes persist their v2 upgrades");

    // The store now holds v2 payloads carrying hits.
    let stored = handle.load().await.expect("load store");
    let talker_record = stored
        .iter()
        .find(|s| s.note_id == talker)
        .expect("talker projection stored");
    let projection = NoteProjection::decode(&talker_record.payload).expect("decode upgraded");
    assert_eq!(projection.version, PROJECTION_VERSION);
    assert_eq!(projection.mentions.len(), 1);
    // Memory stays flat, in the store as in memory: hits are persisted,
    // body text never is.
    let stored_json = std::str::from_utf8(&talker_record.payload).expect("payload is json");
    assert!(
        !stored_json.contains("I love Mornings"),
        "prose bytes never reach the store"
    );

    // And the second query is clean: zero further I/O.
    let again = graph.mentions(mornings).await.expect("mentions again");
    assert_eq!(again.len(), 1);
    assert_eq!(reads.reads(), 4, "clean state re-scans nothing");
    assert_eq!(puts.puts(), 4);
}

// ---------------------------------------------------------------------------
// Triggers: the lazy dirty-flag discipline (GX-2 / R4)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn plain_body_edit_rescans_only_the_edited_note() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    // No frontmatter anywhere: the slug census the fresh build scans
    // against is already the final one, so the opened graph is clean.
    let (mornings, _) = common::write_note(&vfs, "Mornings", "Just text.\n").await;
    let (talker, talker_path) = common::write_note(&vfs, "Talker", "Nothing yet.\n").await;

    let (graph, reads, puts) = open_counted(&vault).await;
    assert_eq!(reads.reads(), 2, "the initial build read every note");
    assert!(
        graph.mentions(mornings).await.expect("mentions").is_empty() && reads.reads() == 2,
        "a clean titleless vault needs no re-scan on first query"
    );

    // Body edit through a second adapter (len changes: deterministic).
    vault
        .vfs()
        .write(
            &talker_path,
            Bytes::from("Thinking of mornings again.\n".to_owned()),
        )
        .await
        .expect("edit talker");
    graph
        .handle_event(itala_kernel::KernelEvent::NoteSaved { id: talker })
        .await
        .expect("handle save");
    assert_eq!(reads.reads(), 3, "the save read exactly one note");
    assert_eq!(puts.puts(), 3, "the save re-put exactly one projection");

    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert_eq!(mentions.len(), 1, "extraction-time scan answered the query");
    assert_eq!(reads.reads(), 3, "no full re-scan for a plain body edit");
    assert_eq!(
        puts.puts(),
        3,
        "no re-put: only the edited note's hits changed"
    );
}

#[tokio::test]
async fn title_edit_marks_dirty_and_one_lazy_rescan_answers() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, mornings_path) =
        common::write_note(&vfs, "Mornings", "---\ntitle: Mornings\n---\n\nQuiet.\n").await;
    let (_talker, _) = common::write_note(&vfs, "Talker", "I love Mornings here.\n").await;

    let (graph, reads, _puts) = open_counted(&vault).await;
    assert_eq!(reads.reads(), 2);
    // First query: the title census differs from the slug census the build
    // scanned against, so one lazy re-scan runs.
    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert_eq!(mentions.len(), 1);
    assert_eq!(reads.reads(), 4, "exactly one full re-scan");

    // Retitle Mornings → Evenings.
    vault
        .vfs()
        .write(
            &mornings_path,
            Bytes::from("---\ntitle: Evenings\n---\n\nQuiet.\n".to_owned()),
        )
        .await
        .expect("retitle");
    graph
        .handle_event(itala_kernel::KernelEvent::NoteSaved { id: mornings })
        .await
        .expect("handle retitle save");
    assert_eq!(reads.reads(), 5, "the save read exactly one note");

    // A new talker of the new key joins the vault.
    let (evening_talker, _) = common::write_note(&vfs, "Fan", "Evenings rock.\n").await;
    graph
        .handle_event(itala_kernel::KernelEvent::NoteSaved { id: evening_talker })
        .await
        .expect("handle create save");
    assert_eq!(reads.reads(), 6);

    // One lazy re-scan reflects old key gone / new key present.
    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert_eq!(
        mentions.iter().map(|m| m.source).collect::<Vec<_>>(),
        vec![evening_talker],
        "old-key talker dropped, new-key talker present"
    );
    assert_eq!(reads.reads(), 9, "exactly one full re-scan over 3 notes");

    // Clean again: the next query is answered from the projections.
    let again = graph.mentions(mornings).await.expect("mentions again");
    assert_eq!(again.len(), 1);
    assert_eq!(reads.reads(), 9);
}

#[tokio::test]
async fn burst_of_creates_costs_no_eager_scans_then_one_rescan() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, _) = common::write_note(&vfs, "Mornings", "Just text.\n").await;
    common::write_note(&vfs, "Talker", "Nothing yet.\n").await;

    let (graph, reads, puts) = open_counted(&vault).await;
    assert_eq!(reads.reads(), 2);

    // Three creates through the event path: each save reads only the new
    // note — never a full mention re-scan (R4's storm guard). Slugs are
    // 3+ chars so each create really does grow the key census.
    for slug in ["alpha", "bravo", "charlie"] {
        let (id, _) = common::write_note(&vfs, slug, "Blank.\n").await;
        graph
            .handle_event(itala_kernel::KernelEvent::NoteSaved { id })
            .await
            .expect("handle create save");
    }
    assert_eq!(reads.reads(), 5, "5 notes read total: zero eager scans");
    assert_eq!(puts.puts(), 5, "each create put only its own projection");

    // The next query pays exactly one re-scan over the whole vault.
    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert!(mentions.is_empty());
    assert_eq!(reads.reads(), 10, "one full re-scan of 5 notes");
    assert_eq!(puts.puts(), 10, "the re-scan re-stamps every projection");

    let again = graph.mentions(mornings).await.expect("mentions again");
    assert!(again.is_empty());
    assert_eq!(reads.reads(), 10);
}

#[tokio::test]
async fn rename_rekeys_the_mention_census() {
    let vault = common::VaultDir::new();
    let vfs = vault.vfs();
    let (mornings, mornings_path) = common::write_note(&vfs, "Mornings", "Just text.\n").await;
    let (talker, talker_path) = common::write_note(&vfs, "Talker", "i said mornings once\n").await;

    let (graph, reads, _puts) = open_counted(&vault).await;
    assert_eq!(reads.reads(), 2);
    let mentions = graph.mentions(mornings).await.expect("mentions");
    assert_eq!(mentions.len(), 1, "slug key mentioned");
    assert_eq!(reads.reads(), 2, "clean titleless vault: no re-scan");

    // Move to a new slug + ULID (the two-NoteId reality).
    let moved_id = NoteId::new();
    let moved_path =
        VfsPath::new(format!("Notes/evenings-{moved_id}.md")).expect("valid destination");
    vfs.rename(&mornings_path, &moved_path)
        .await
        .expect("rename note");
    graph
        .handle_event(itala_kernel::KernelEvent::NoteRenamed {
            from: mornings,
            to: moved_id,
        })
        .await
        .expect("handle rename");
    assert_eq!(reads.reads(), 3, "the rename read exactly the moved note");

    // Old key gone, new key not yet mentioned anywhere.
    assert!(
        graph.mentions(mornings).await.expect("old id").is_empty(),
        "the evicted id resolves to no key"
    );
    assert_eq!(reads.reads(), 5, "one lazy re-scan over the 2-note vault");
    assert!(
        graph.mentions(moved_id).await.expect("new id").is_empty(),
        "nobody says evenings yet"
    );
    assert_eq!(reads.reads(), 5, "clean again");

    // The talker picks up the new slug; the query reflects it without
    // another full re-scan (census stable since the re-key).
    vault
        .vfs()
        .write(
            &talker_path,
            Bytes::from("now evenings instead\n".to_owned()),
        )
        .await
        .expect("edit talker");
    graph
        .handle_event(itala_kernel::KernelEvent::NoteSaved { id: talker })
        .await
        .expect("handle save");
    let mentions = graph.mentions(moved_id).await.expect("mentions");
    assert_eq!(mentions.len(), 1, "the new slug is mentioned");
    assert_eq!(reads.reads(), 6, "only the edited note was read");
}

// ---------------------------------------------------------------------------
// Scan-level properties (GX-1)
// ---------------------------------------------------------------------------

/// An alphabet biased toward mention-shaped content, with multibyte and
/// case-folded characters to exercise boundary handling.
fn mention_text() -> impl Strategy<Value = String> {
    let alphabet = "Morning mornings Café café 日 a-b_ \n`#[]!|x"
        .chars()
        .collect::<Vec<_>>();
    proptest::collection::vec(proptest::sample::select(alphabet), 0..200)
        .prop_map(|chars| chars.into_iter().collect())
}

fn key_subset() -> impl Strategy<Value = Vec<smol_str::SmolStr>> {
    let all: Vec<smol_str::SmolStr> = vec![
        "Mornings".into(),
        "mornings".into(),
        "ab".into(),
        "café".into(),
        "日曜日".into(),
    ];
    any::<u8>().prop_map(move |mask| {
        all.iter()
            .enumerate()
            .filter(|(i, _)| mask >> i & 1 == 1)
            .map(|(_, k)| k.clone())
            .collect()
    })
}

proptest! {
    #[test]
    fn scan_is_deterministic_key_order_independent_and_char_aligned(
        text in mention_text(),
        keys in key_subset(),
    ) {
        let model = itala_note::parse::SyntaxModel::parse(&text)
            .expect("parse only fails on engine timeouts, which Itala never sets");
        let hits = itala_graph::mentions::scan(&text, &model, &keys, "");
        let again = itala_graph::mentions::scan(&text, &model, &keys, "");
        prop_assert_eq!(&hits, &again);

        let mut flipped = keys;
        flipped.reverse();
        let shuffled = itala_graph::mentions::scan(&text, &model, &flipped, "");
        prop_assert_eq!(&hits, &shuffled, "output depends on the key set, not its order");

        for hit in &hits {
            let matched: String = text
                .chars()
                .skip(hit.span.start)
                .take(hit.span.end - hit.span.start)
                .collect();
            prop_assert_eq!(
                matched.to_lowercase(),
                hit.key.to_lowercase(),
                "hit spans slice back to the key, never splitting a char"
            );
            let before = text.chars().nth(hit.span.start.wrapping_sub(1));
            if let Some(before) = before {
                prop_assert!(
                    !(before.is_alphanumeric() || before == '_'),
                    "word boundary before the hit"
                );
            }
            let after = text.chars().nth(hit.span.end);
            if let Some(after) = after {
                prop_assert!(
                    !(after.is_alphanumeric() || after == '_'),
                    "word boundary after the hit"
                );
            }
        }
    }
}
