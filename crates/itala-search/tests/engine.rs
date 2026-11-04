//! Execution fixtures for the search engine (SE-3+): a hand-built
//! ~10-doc corpus pins exhaustive expected results per clause form — AND
//! intersection, phrase adjacency/gap/field-boundary, prefix expansion,
//! field scoping, file substring, tag exact — plus ghost-free
//! upsert/evict through the public API and typed errors through
//! `search`. Ranking invariants and golden scores (SE-4) and quick-open
//! fixtures (SE-5) live here too.

use std::str::FromStr;

use itala_kernel::NoteId;
use itala_search::query::SearchError;
use itala_search::text::{SearchDoc, tokenize};
use itala_search::{SearchEngine, SearchHit};
use smol_str::SmolStr;

/// Deterministic ids: lexicographic order == numeric order.
fn nid(suffix: u8) -> NoteId {
    NoteId::from_str(&format!("000000000000000000000000{suffix:02}")).unwrap()
}

fn doc(note_id: NoteId, title: Option<&str>, body: &str, tags: &[&str], file: &str) -> SearchDoc {
    SearchDoc {
        note_id,
        title: title.map(SmolStr::new),
        body: tokenize(body),
        tags: tags.iter().map(|t| SmolStr::new(*t)).collect(),
        file: SmolStr::new(file),
    }
}

/// The fixture corpus. Fields chosen so every feature has a
/// distinguishing case (no stemming: "graphs" ≠ "graph").
fn corpus() -> SearchEngine {
    SearchEngine::build([
        doc(
            nid(1),
            Some("Graph Resolver"),
            "The graph resolver links notes",
            &["graph"],
            "notes/graph-resolver",
        ),
        doc(
            nid(2),
            Some("Link Semantics"),
            "Links connect notes in the graph",
            &["links"],
            "notes/link-semantics",
        ),
        doc(
            nid(3),
            None,
            "Vault overview without keywords",
            &[],
            "docs/vault-overview",
        ),
        doc(
            nid(4),
            Some("Graph Theory"),
            "Theory of graphs and notes",
            &["graph theory"],
            "theory/graph-theory",
        ),
        // Title/body split on purpose: "resolver pitfalls" exists as
        // words in the doc but never adjacently within one field.
        doc(
            nid(5),
            Some("Resolver"),
            "Pitfalls and gotchas",
            &["inbox"],
            "notes/resolver-pitfalls",
        ),
        doc(
            nid(6),
            Some("Code Samples"),
            "Snippet samples for tests",
            &["code"],
            "dev/code-samples",
        ),
        doc(
            nid(7),
            Some("Zettelkasten"),
            "graph graph graph density",
            &[],
            "zettel/graph-density",
        ),
        doc(
            nid(8),
            Some("Archive"),
            "Old archived material",
            &["archive"],
            "archive/old",
        ),
        doc(nid(9), Some("Tagged Inbox"), "", &["inbox"], "meta/inbox"),
        doc(nid(10), Some("Graph"), "", &[], "graph"),
    ])
}

/// Sorted note ids of a query's hits (order-independent: ranking order is
/// pinned separately by the SE-4 fixtures).
fn hit_ids(engine: &SearchEngine, query: &str) -> Vec<NoteId> {
    let mut ids: Vec<NoteId> = engine
        .search(query)
        .unwrap_or_else(|e| panic!("fixture query must parse: {e}"))
        .iter()
        .map(|hit| hit.note_id)
        .collect();
    ids.sort_unstable();
    ids
}

fn expect(engine: &SearchEngine, query: &str, expected: &[u8]) {
    let want: Vec<NoteId> = expected.iter().map(|&n| nid(n)).collect();
    assert_eq!(
        hit_ids(engine, query),
        want,
        "unexpected hit set for query {query:?}"
    );
}

fn hit_of(hits: &[SearchHit], id: NoteId) -> &SearchHit {
    hits.iter().find(|h| h.note_id == id).unwrap()
}

// ---------------------------------------------------------------------------
// Bare terms: OR across fields, AND across clauses
// ---------------------------------------------------------------------------

#[test]
fn bare_term_matches_in_any_field() {
    // graph: d1 (title+body+tags), d2 (body), d4 (title+tags),
    // d7 (body), d10 (title). "graphs" in d4's body does not match (no
    // stemming) — that difference is pinned below via matched fields.
    expect(&corpus(), "graph", &[1, 2, 4, 7, 10]);
}

#[test]
fn multi_term_queries_and_together() {
    expect(&corpus(), "graph notes", &[1, 2, 4]);
}

#[test]
fn and_intersection_can_be_empty() {
    expect(&corpus(), "graph zzzz", &[]);
}

#[test]
fn matched_fields_report_where_the_term_hit() {
    let hits = corpus().search("graph").unwrap();
    let d1 = hit_of(&hits, nid(1));
    assert!(d1.matched.title && d1.matched.body && d1.matched.tags);
    let d2 = hit_of(&hits, nid(2));
    assert!(d2.matched.body && !d2.matched.title && !d2.matched.tags);
    let d4 = hit_of(&hits, nid(4));
    // "graphs" (body) ≠ "graph": d4 matches title + tags only.
    assert!(d4.matched.title && d4.matched.tags && !d4.matched.body);
    let d10 = hit_of(&hits, nid(10));
    assert!(d10.matched.title && !d10.matched.body && !d10.matched.tags);
}

// ---------------------------------------------------------------------------
// Phrases: adjacent ordinals within one field
// ---------------------------------------------------------------------------

#[test]
fn phrase_requires_adjacent_positions() {
    // d1 body "The graph resolver …": graph@1 resolver@2 — adjacent.
    // d1 title "Graph Resolver" matches too.
    expect(&corpus(), "\"graph resolver\"", &[1]);
}

#[test]
fn phrase_with_a_gap_does_not_match() {
    // d1 body: the@0 graph@1 resolver@2 — "the resolver" needs
    // resolver@1. Nothing else holds both words.
    expect(&corpus(), "\"the resolver\"", &[]);
}

#[test]
fn phrase_never_matches_across_field_boundaries() {
    // d5 has "resolver" in the title and "pitfalls" in the body; the
    // phrase exists as words but never adjacently within one field.
    expect(&corpus(), "\"resolver pitfalls\"", &[]);
}

#[test]
fn phrase_matches_multi_word_tags_via_tag_field_phrase() {
    // d4's single tag "graph theory" tokenizes to graph@0 theory@1 in
    // the tags field.
    expect(&corpus(), "tag:\"graph theory\"", &[4]);
}

// ---------------------------------------------------------------------------
// Prefix: term-dictionary range expansion
// ---------------------------------------------------------------------------

#[test]
fn prefix_expands_over_the_term_dictionary() {
    // resol* → "resolver": d1 (title, body), d5 (title).
    expect(&corpus(), "resol*", &[1, 5]);
}

#[test]
fn prefix_matches_longer_forms_the_bare_term_misses() {
    // graph* expands to "graphs" too, so d4 now also matches in body.
    let hits = corpus().search("graph*").unwrap();
    let d4 = hit_of(&hits, nid(4));
    assert!(d4.matched.body, "graphs in d4 body matches via prefix");
}

#[test]
fn prefix_with_no_expansion_is_empty() {
    expect(&corpus(), "zz*", &[]);
}

// ---------------------------------------------------------------------------
// Field scoping
// ---------------------------------------------------------------------------

#[test]
fn title_scope_restricts_matching_to_titles() {
    // Bare "graph" is {1,2,4,7,10}; title-only is {1,4,10} (drops the
    // body-only matches d2, d7).
    expect(&corpus(), "title:graph", &[1, 4, 10]);
}

#[test]
fn tag_scope_is_exact_on_the_normalized_string() {
    // d1's tag list holds "graph"; d4's holds the single tag
    // "graph theory" — exact means d4 does not match `tag:graph`.
    expect(&corpus(), "tag:graph", &[1]);
}

#[test]
fn tag_scope_matches_inbox_tags() {
    expect(&corpus(), "tag:inbox", &[5, 9]);
}

#[test]
fn file_scope_is_case_insensitive_substring() {
    expect(&corpus(), "file:notes", &[1, 2, 5]);
    expect(&corpus(), "file:Notes", &[1, 2, 5]);
}

#[test]
fn file_scope_substring_matches_any_path_segment() {
    expect(&corpus(), "file:graph", &[1, 4, 7, 10]);
}

#[test]
fn file_only_match_carries_an_empty_matched_field_set() {
    let hits = corpus().search("file:notes").unwrap();
    assert!(hits.iter().all(|h| h.matched.is_empty()));
}

#[test]
fn field_scoped_clauses_combine_with_bare_clauses() {
    expect(&corpus(), "resolver tag:inbox", &[5]);
    expect(&corpus(), "title:graph tag:inbox", &[]);
}

// ---------------------------------------------------------------------------
// Maintenance: ghost-free through the public API
// ---------------------------------------------------------------------------

#[test]
fn upsert_overwrite_leaves_no_ghost_hits() {
    let mut engine = SearchEngine::build([doc(nid(1), None, "alpha", &[], "a")]);
    expect(&engine, "alpha", &[1]);
    engine.upsert(doc(nid(1), None, "beta", &[], "a"));
    expect(&engine, "alpha", &[]);
    expect(&engine, "beta", &[1]);
}

#[test]
fn evict_then_search_is_empty() {
    let mut engine = SearchEngine::build([doc(nid(1), None, "alpha", &[], "a")]);
    engine.evict(nid(1));
    expect(&engine, "alpha", &[]);
    expect(&engine, "file:a", &[]);
}

// ---------------------------------------------------------------------------
// Empty index and typed errors through search
// ---------------------------------------------------------------------------

#[test]
fn empty_index_returns_empty_for_every_clause_form() {
    let engine = SearchEngine::default();
    for query in [
        "graph",
        "\"graph resolver\"",
        "gr*",
        "file:notes",
        "tag:graph",
        "graph tag:inbox file:x",
    ] {
        assert!(engine.search(query).unwrap().is_empty(), "{query}");
    }
}

#[test]
fn parse_errors_surface_typed_through_search() {
    let engine = corpus();
    assert_eq!(engine.search(""), Err(SearchError::EmptyQuery));
    assert_eq!(engine.search("*"), Err(SearchError::BareStar));
    assert_eq!(
        engine.search("body:graph"),
        Err(SearchError::UnknownField(SmolStr::new("body")))
    );
    assert_eq!(
        engine.search("\"unterminated"),
        Err(SearchError::UnterminatedPhrase)
    );
}

// ---------------------------------------------------------------------------
// Ranking: BM25 (k1 = 1.2, b = 0.75), weights title×3 / tags×3 / body×1
// ---------------------------------------------------------------------------

#[test]
fn same_query_twice_returns_identical_hits() {
    let engine = corpus();
    assert_eq!(
        engine.search("graph").unwrap(),
        engine.search("graph").unwrap()
    );
}

#[test]
fn hits_are_ordered_score_desc_then_note_id() {
    // Filter-only query: every score is 0.0, so the NoteId tie-break is
    // the visible order.
    let hits = corpus().search("file:notes").unwrap();
    let ids: Vec<NoteId> = hits.iter().map(|h| h.note_id).collect();
    assert_eq!(ids, vec![nid(1), nid(2), nid(5)]);
    assert!(hits.iter().all(|h| h.score == 0.0));
}

#[test]
fn title_hit_outranks_body_only_hit() {
    let hits = corpus().search("graph").unwrap();
    let pos = |id: u8| hits.iter().position(|h| h.note_id == nid(id)).unwrap();
    // d10: one title token. d7: three body occurrences. Title ×3 wins.
    assert!(
        pos(10) < pos(7),
        "d10 (title) must outrank d7 (body-only): {hits:?}"
    );
}

#[test]
fn more_occurrences_outrank_fewer() {
    let engine = SearchEngine::build([
        doc(nid(1), None, "graph", &[], "a"),
        doc(nid(2), None, "graph graph", &[], "b"),
    ]);
    let hits = engine.search("graph").unwrap();
    assert_eq!(hits[0].note_id, nid(2));
    assert!(hits[1].score < hits[0].score);
}

#[test]
fn phrases_and_filters_are_not_signals() {
    // The phrase matches d1 but contributes no score (spec: phrases are
    // filters, not signals).
    let hits = corpus().search("\"graph resolver\"").unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].score <= 0.0, "phrases never add score");
}

#[test]
fn prefix_clauses_score_through_their_expansions() {
    // d4's body holds "graphs", which only the prefix expansion matches;
    // the expansion is a scoring term, so d4's body now contributes.
    let hits = corpus().search("graph*").unwrap();
    let d4 = hit_of(&hits, nid(4));
    assert!(d4.matched.body);
    assert!(d4.score > 0.0);
}

#[test]
fn golden_scores_pin_the_constants() {
    // Two one-token docs, the term in different fields. Full derivation
    // (k1 = 1.2, b = 0.75; weights title 3 / body 1):
    //
    //   N = 2, df_title = df_body = 1, avg_title = avg_body = 0.5
    //   idf = ln(1 + (2 − 1 + 0.5)/(1 + 0.5)) = ln 2
    //   tf norm = 1·(k1+1) / (1 + k1·(1 − b + b·dl/avg)) with dl = 1:
    //          = 2.2 / (1 + 1.2·(0.25 + 1.5)) = 2.2/3.1
    //
    //   score_A = 3 · ln 2 · 2.2/3.1   (title hit)
    //   score_B = 1 · ln 2 · 2.2/3.1   (body hit)
    //
    // The values move if k1, b, or a field weight drifts.
    let engine = SearchEngine::build([
        doc(nid(1), Some("Graph"), "", &[], "a"),
        doc(nid(2), None, "graph", &[], "b"),
    ]);
    let hits = engine.search("graph").unwrap();
    assert_eq!(hits[0].note_id, nid(1));
    assert_eq!(hits[1].note_id, nid(2));
    let golden = std::f64::consts::LN_2 * (2.2 / 3.1);
    assert!(3.0_f64.mul_add(-golden, hits[0].score).abs() < 1e-12);
    assert!((hits[1].score - golden).abs() < 1e-12);
}

// ---------------------------------------------------------------------------
// Snippets (SE-4): source char spans of the winning window's matches
// ---------------------------------------------------------------------------

#[test]
fn snippet_spans_the_matched_body_tokens() {
    let hits = corpus().search("graph resolver").unwrap();
    let d1 = hit_of(&hits, nid(1));
    // d1 body "The graph resolver links notes": matched tokens graph@1,
    // resolver@2; the whole 5-token body fits the window, so the snippet
    // is exactly those tokens' source spans.
    let body = tokenize("The graph resolver links notes");
    assert_eq!(d1.snippet, vec![body[1].span, body[2].span]);
}

#[test]
fn snippet_picks_the_densest_window() {
    // alpha @0, seventeen fillers, alpha alpha @18/@19: the trailing
    // cluster (2 matches in a 16-token window) beats the leading one.
    let body_text = format!("alpha {}alpha alpha", "filler ".repeat(17));
    let engine = SearchEngine::build([doc(nid(1), None, &body_text, &[], "a")]);
    let hits = engine.search("alpha").unwrap();
    let tokens = tokenize(&body_text);
    assert_eq!(tokens.len(), 20);
    assert_eq!(hits[0].snippet, vec![tokens[18].span, tokens[19].span]);
}

#[test]
fn title_or_tag_only_hits_have_no_snippet() {
    // Neither d5's nor d9's body contains "inbox"; tag matches carry no
    // source spans.
    let hits = corpus().search("tag:inbox").unwrap();
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|h| h.snippet.is_empty()));
}

// ---------------------------------------------------------------------------
// Quick-open (SE-5): fuzzy subsequence over file + title, best of the two
// ---------------------------------------------------------------------------

#[test]
fn find_matches_subsequence_over_file_and_title() {
    // "gres" ⊂ title "Graph Resolver" and ⊂ file "notes/graph-resolver"
    // (d1); also ⊂ file "zettel/graph-density" (d7: g r…e…s).
    let hits = corpus().find("gres");
    assert_eq!(
        hits.iter().map(|h| h.note_id).collect::<Vec<_>>(),
        vec![nid(1), nid(7)]
    );
}

#[test]
fn find_is_case_insensitive() {
    let hits = corpus().find("GRES");
    assert_eq!(
        hits.iter().map(|h| h.note_id).collect::<Vec<_>>(),
        vec![nid(1), nid(7)]
    );
}

#[test]
fn find_carries_verbatim_file_and_title() {
    let hits = corpus().find("ib");
    // d9: "ib" ⊂ "meta/inbox" (file) and ⊂ "Tagged Inbox" (title); no
    // other doc holds the subsequence in either target.
    assert_eq!(
        hits.iter().map(|h| h.note_id).collect::<Vec<_>>(),
        vec![nid(9)]
    );
    assert_eq!(hits[0].file, "meta/inbox");
    assert_eq!(hits[0].title, Some(SmolStr::new("Tagged Inbox")));
}

#[test]
fn find_tight_substring_outranks_scattered_subsequence() {
    let engine = SearchEngine::build([
        // "gs" is a consecutive boundary-started substring of "GS Notes"
        // (16+12) + (16+8) + shorter-target bonus.
        doc(nid(1), Some("GS Notes"), "", &[], "x1"),
        // "gs" matches scattered in "Graph Semantics" (gap 5 before s,
        // which lands on a word boundary — still loses).
        doc(nid(2), Some("Graph Semantics"), "", &[], "y2"),
    ]);
    let hits = engine.find("gs");
    assert_eq!(hits.len(), 2);
    assert_eq!(
        hits[0].note_id,
        nid(1),
        "tight substring beats scattered subsequence: {hits:?}"
    );
}

#[test]
fn find_gap_penalty_orders_fewer_gaps_first() {
    let engine = SearchEngine::build([
        // "ga" adjacent (gap 0) in "Gap Chart".
        doc(nid(1), Some("Gap Chart"), "", &[], "x1"),
        // "ga" with one skipped char in "Grand Canyon".
        doc(nid(2), Some("Grand Canyon"), "", &[], "y2"),
    ]);
    let hits = engine.find("ga");
    assert_eq!(hits.len(), 2);
    assert_eq!(
        hits[0].note_id,
        nid(1),
        "smaller gap scores higher: {hits:?}"
    );
}

#[test]
fn find_shorter_target_bonus_orders_shorter_first() {
    let engine = SearchEngine::build([
        doc(nid(1), Some("Go"), "", &[], "x1"),
        doc(nid(2), Some("Graphite"), "", &[], "y2"),
    ]);
    let hits = engine.find("g");
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].note_id, nid(1), "same match, shorter target wins");
}

#[test]
fn find_no_match_returns_empty() {
    assert!(corpus().find("zzzqqq").is_empty());
}

#[test]
fn find_empty_needle_matches_everything_in_note_id_order() {
    let hits = corpus().find("");
    let ids: Vec<NoteId> = hits.iter().map(|h| h.note_id).collect();
    assert_eq!(ids, (1..=10).map(nid).collect::<Vec<_>>());
}

#[test]
fn find_is_deterministic() {
    assert_eq!(corpus().find("gr"), corpus().find("gr"));
}

#[test]
fn quick_open_hits_are_serializable() {
    let hits = corpus().find("gres");
    let json = serde_json::to_string(&hits).unwrap();
    let back: Vec<itala_search::QuickOpenHit> = serde_json::from_str(&json).unwrap();
    assert_eq!(hits, back);
}

// ---------------------------------------------------------------------------
// Perf smoke (recorded, not gated): 10 k docs vs the 200 ms §8 budget
// ---------------------------------------------------------------------------

#[test]
#[ignore = "perf smoke: recorded in tasks/search-engine.md, not a gate"]
fn perf_smoke_10k_docs() {
    let docs: Vec<SearchDoc> = (0..10_000u32)
        .map(|i| {
            doc(
                NoteId::from_str(&format!("{i:026}")).unwrap(),
                Some(&format!("Note {i} about graphs")),
                &format!("Body text number {i} discussing graph resolver links and notes"),
                &["graph"],
                &format!("notes/note-{i}"),
            )
        })
        .collect();

    let t0 = std::time::Instant::now();
    let engine = SearchEngine::build(docs);
    let build = t0.elapsed();

    let queries = [
        "graph",
        "graph resolver",
        "\"graph resolver\"",
        "gr*",
        "file:note-99",
        "tag:graph",
        "graph tag:graph file:notes",
    ];
    let mut worst = std::time::Duration::ZERO;
    for q in queries {
        let t = std::time::Instant::now();
        let hits = engine.search(q).unwrap();
        let dt = t.elapsed();
        assert!(!hits.is_empty());
        worst = worst.max(dt);
    }

    let t = std::time::Instant::now();
    let opens = engine.find("note");
    let find_dt = t.elapsed();
    assert!(!opens.is_empty());

    println!(
        "perf smoke: build 10k docs = {build:?}, worst query = {worst:?}, find = {find_dt:?} (budget: 200 ms/query)"
    );
}
