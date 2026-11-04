//! Integration round-trips on `MemoryVfs` + `MemorySearchStore`: open →
//! mutate (events or external edits) → query reflects the change, plus
//! the context's query-surface delegation smoke (SI-3).

mod common;

use std::sync::Arc;

use bytes::Bytes;
use itala_kernel::test_support::MemoryVfs;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{KernelEvent, NoteId, Vfs};
use itala_search::{ReconcileReport, SearchError, SearchHit};

/// The hit ids, in ranked order.
fn hit_ids(hits: &[SearchHit]) -> Vec<NoteId> {
    hits.iter().map(|h| h.note_id).collect()
}

#[tokio::test]
async fn saved_new_note_becomes_queryable() {
    let files = Arc::new(MemoryVfs::new());
    let (search, _handle) = common::opened(&files).await;
    assert!(search.search("quartz").expect("query").is_empty());

    let (id, _path) = common::write_note(&files, "gem", "quartz crystals\n").await;
    search
        .handle_event(KernelEvent::NoteSaved { id })
        .await
        .expect("save handled");

    assert_eq!(hit_ids(&search.search("quartz").expect("query")), vec![id]);
}

#[tokio::test]
async fn edited_note_queries_reflect_the_new_body() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, alpha_path) = common::write_note(&files, "alpha", "zebra prose\n").await;
    let (search, _handle) = common::opened(&files).await;
    assert_eq!(
        hit_ids(&search.search("zebra").expect("query")),
        vec![alpha_id]
    );

    files
        .write(&alpha_path, Bytes::from("ibex prose now\n".to_owned()))
        .await
        .expect("edit alpha");
    search
        .handle_event(KernelEvent::NoteSaved { id: alpha_id })
        .await
        .expect("save handled");

    assert_eq!(
        hit_ids(&search.search("ibex").expect("query")),
        vec![alpha_id]
    );
    assert!(
        search.search("zebra").expect("query").is_empty(),
        "the old term is gone — no ghost hits"
    );
}

#[tokio::test]
async fn renamed_note_queries_hit_only_the_new_id() {
    let files = Arc::new(MemoryVfs::new());
    let (beta_id, beta_path) = common::write_note(&files, "beta", "yak prose\n").await;
    common::write_note(&files, "alpha", "zebra prose\n").await;
    let (search, _handle) = common::opened(&files).await;

    // The two-`NoteId` reality: the destination id is re-derived from the
    // destination filename.
    let moved_id = NoteId::new();
    let moved_path =
        VfsPath::new(format!("Notes/beta-moved-{moved_id}.md")).expect("valid destination");
    files
        .rename(&beta_path, &moved_path)
        .await
        .expect("rename beta");
    search
        .handle_event(KernelEvent::NoteRenamed {
            from: beta_id,
            to: moved_id,
        })
        .await
        .expect("rename handled");

    assert_eq!(
        hit_ids(&search.search("yak").expect("query")),
        vec![moved_id],
        "the new id answers; the old id does not"
    );

    // Quick-open sees the destination file too.
    let opens = search.find("beta-moved");
    assert_eq!(opens.len(), 1, "one hit: {opens:?}");
    assert_eq!(opens[0].note_id, moved_id);
    assert!(opens[0].file.ends_with(&format!("beta-moved-{moved_id}")));
}

#[tokio::test]
async fn deleted_note_leaves_no_ghost_hits() {
    let files = Arc::new(MemoryVfs::new());
    common::write_note(&files, "alpha", "zebra prose\n").await;
    let (beta_id, beta_path) = common::write_note(&files, "beta", "yak prose\n").await;
    let (search, _handle) = common::opened(&files).await;
    assert_eq!(search.stats().docs, 2);

    files.remove(&beta_path).await.expect("delete beta");
    search
        .handle_event(KernelEvent::NoteDeleted { id: beta_id })
        .await
        .expect("delete handled");

    assert!(
        search.search("yak").expect("query").is_empty(),
        "no ghost hits after deletion"
    );
    assert_eq!(search.stats().docs, 1);
}

#[tokio::test]
async fn external_edit_reconciles_then_queries_reflect_it() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, alpha_path) = common::write_note(&files, "alpha", "zebra prose\n").await;
    let (search, _handle) = common::opened(&files).await;

    // An edit behind the context's back: no event, so nothing changed yet.
    files
        .write(
            &alpha_path,
            Bytes::from("zebra prose plus ibex suffix\n".to_owned()),
        )
        .await
        .expect("edit alpha");
    assert!(
        search.search("ibex").expect("query").is_empty(),
        "external edits are unseen until reconcile"
    );

    let report = search.reconcile().await.expect("reconcile");
    assert_eq!(
        report,
        ReconcileReport {
            changed: 1,
            kept: 0,
            removed: 0,
        }
    );
    assert_eq!(
        hit_ids(&search.search("ibex").expect("query")),
        vec![alpha_id]
    );
    assert_eq!(search.stats().last_reconcile, report);
}

#[tokio::test]
async fn query_surface_delegation_happy_paths_and_typed_errors() {
    let files = Arc::new(MemoryVfs::new());
    let (alpha_id, _path) = common::write_note(
        &files,
        "alpha",
        "---\ntitle: Alpha Note\n---\n\nzebra prose #inbox\n",
    )
    .await;
    let (search, _handle) = common::opened(&files).await;

    // search: one happy path per operator shape — a bare term and a field
    // filter — and the canonical typed error.
    assert_eq!(
        hit_ids(&search.search("zebra").expect("query")),
        vec![alpha_id]
    );
    assert_eq!(
        hit_ids(&search.search("title:alpha").expect("query")),
        vec![alpha_id]
    );
    assert_eq!(
        search.search("\"unterminated"),
        Err(SearchError::UnterminatedPhrase)
    );

    // find: total — matches, or emptiness, never an error.
    let opens = search.find("alp");
    assert_eq!(opens.len(), 1, "one hit: {opens:?}");
    assert_eq!(opens[0].note_id, alpha_id);
    assert_eq!(opens[0].title.as_deref(), Some("Alpha Note"));
    assert!(search.find("zzzz").is_empty());
}

#[tokio::test]
async fn stats_exposes_the_open_time_report() {
    let files = Arc::new(MemoryVfs::new());
    common::write_note(&files, "alpha", "zebra prose\n").await;
    common::write_note(&files, "beta", "yak prose\n").await;
    let (search, _handle) = common::opened(&files).await;

    // The open-time pass is surfaced as-is — the D2 lesson: the numbers
    // the user actually saw, without a re-run that could only zeroes.
    let open_time = ReconcileReport {
        changed: 2,
        kept: 0,
        removed: 0,
    };
    let stats = search.stats();
    assert_eq!(stats.docs, 2);
    assert_eq!(stats.last_reconcile, open_time);
    assert!(stats.terms >= 2, "term dictionary is populated");

    // A later pass replaces the report.
    search.reconcile().await.expect("reconcile");
    assert_eq!(
        search.stats().last_reconcile,
        ReconcileReport {
            changed: 0,
            kept: 2,
            removed: 0,
        }
    );
}
