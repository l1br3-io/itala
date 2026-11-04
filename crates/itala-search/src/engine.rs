//! The in-memory inverted index over [`SearchDoc`]s.
//!
//! Term dictionary, per-field postings per note, and the doc table the
//! engine answers from. Pure and synchronous — no I/O, no async, no
//! clock; lifecycle (build/reconcile/events) belongs to the search
//! context.
//!
//! Invariants (pinned by the tests below and the execution fixtures in
//! `tests/engine.rs`):
//!
//! - **Ghost-free** — `upsert` replaces a note's postings wholesale and
//!   `evict` removes them; content that is gone never matches again.
//! - Postings are keyed `term → note → field → positions`, with notes
//!   sorted by [`NoteId`] (`BTreeMap`) and positions ascending.
//! - Title and tags are tokenized at index time with the same tokenizer
//!   extraction uses; the field-local position is the token's index.
//! - Body tokens are trusted to carry dense ascending positions per the
//!   [`SearchDoc`] contract (the engine does not re-validate).

use std::collections::BTreeMap;

use itala_kernel::NoteId;
use smol_str::SmolStr;

use crate::query::Field;
use crate::text::{SearchDoc, tokenize};

/// Positions of one term in one document, per field, ascending.
#[derive(Debug, Default)]
pub(crate) struct FieldPositions {
    /// Title-field positions.
    pub(crate) title: Vec<u32>,
    /// Body-field positions.
    pub(crate) body: Vec<u32>,
    /// Tags-field positions.
    pub(crate) tags: Vec<u32>,
}

impl FieldPositions {
    /// Whether no field carries a position.
    pub(crate) const fn is_empty(&self) -> bool {
        self.title.is_empty() && self.body.is_empty() && self.tags.is_empty()
    }

    /// Drops the positions of `field`.
    fn clear(&mut self, field: Field) {
        *self.positions_mut(field) = Vec::new();
    }

    const fn positions_mut(&mut self, field: Field) -> &mut Vec<u32> {
        match field {
            Field::Title => &mut self.title,
            Field::Body => &mut self.body,
            Field::Tags => &mut self.tags,
        }
    }
}

/// The doc-table row: a note's verbatim document plus its index-time
/// derived views (tokenized title/tags, field lengths).
#[derive(Debug)]
pub(crate) struct DocEntry {
    /// The document as extracted (title/file/tags verbatim; body tokens
    /// carry the source spans snippets are cut from).
    pub(crate) doc: SearchDoc,
    /// Title tokens, lowercased; the index is the field-local position.
    pub(crate) title_tokens: Vec<SmolStr>,
    /// Tags tokens (each tag tokenized, concatenated); the index is the
    /// field-local position.
    pub(crate) tags_tokens: Vec<SmolStr>,
    /// Per-field token counts (`[title, body, tags]`) — BM25 length norms.
    pub(crate) lens: [u64; 3],
}

impl DocEntry {
    fn new(doc: SearchDoc) -> Self {
        let title_tokens = doc
            .title
            .as_deref()
            .map(|t| {
                tokenize(t)
                    .into_iter()
                    .map(|token| token.text)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let tags_tokens = doc
            .tags
            .iter()
            .flat_map(|tag| tokenize(tag).into_iter().map(|token| token.text))
            .collect::<Vec<_>>();
        let lens = [
            u64::try_from(title_tokens.len()).unwrap_or(u64::MAX),
            u64::try_from(doc.body.len()).unwrap_or(u64::MAX),
            u64::try_from(tags_tokens.len()).unwrap_or(u64::MAX),
        ];
        Self {
            doc,
            title_tokens,
            tags_tokens,
            lens,
        }
    }
}

/// The inverted index. All queries are answered from memory;
/// `search-index` persists and rehydrates the underlying documents.
#[derive(Debug, Default)]
pub struct SearchEngine {
    /// Doc table: note → derived views.
    pub(crate) docs: BTreeMap<NoteId, DocEntry>,
    /// Term dictionary: term → note → per-field positions. A `BTreeMap`
    /// so prefix queries are a range scan and postings iterate in
    /// `NoteId` order.
    pub(crate) terms: BTreeMap<SmolStr, BTreeMap<NoteId, FieldPositions>>,
    /// Summed per-field token counts across the corpus (avgdl basis).
    pub(crate) total_len: [u64; 3],
}

// Compile-time auto-trait assertion (house pattern): the engine is held
// by the search context across await points.
const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const E: fn() = check::<SearchEngine>;
    const _: [(); 0] = [(); {
        let _ = E;
        0
    }];
};

impl SearchEngine {
    /// Builds an index over `docs`. Later duplicates for the same note
    /// replace earlier ones (same as [`SearchEngine::upsert`]).
    #[must_use]
    pub fn build(docs: impl IntoIterator<Item = SearchDoc>) -> Self {
        let mut engine = Self::default();
        for doc in docs {
            engine.upsert(doc);
        }
        engine
    }

    /// Upserts one document: a later upsert for the same [`NoteId`]
    /// replaces the earlier postings **wholesale** — old terms never
    /// linger as ghost hits.
    pub fn upsert(&mut self, doc: SearchDoc) {
        let note_id = doc.note_id;
        if let Some(old) = self.docs.remove(&note_id) {
            self.remove_postings(note_id, &old);
        }
        let entry = DocEntry::new(doc);
        self.index_postings(note_id, &entry);
        for i in 0..3 {
            self.total_len[i] = self.total_len[i].saturating_add(entry.lens[i]);
        }
        self.docs.insert(note_id, entry);
    }

    /// Evicts one note from the doc table and every posting. Evicting a
    /// note that is not indexed is a no-op (mirrors the store's remove).
    pub fn evict(&mut self, note_id: NoteId) {
        if let Some(old) = self.docs.remove(&note_id) {
            self.remove_postings(note_id, &old);
        }
    }

    /// Indexes every (term, field, position) of `entry` under `note_id`.
    fn index_postings(&mut self, note_id: NoteId, entry: &DocEntry) {
        for (field, tokens) in [
            (Field::Title, &entry.title_tokens),
            (Field::Tags, &entry.tags_tokens),
        ] {
            for (index, term) in tokens.iter().enumerate() {
                let position = u32::try_from(index).unwrap_or(u32::MAX);
                self.terms
                    .entry(term.clone())
                    .or_default()
                    .entry(note_id)
                    .or_default()
                    .positions_mut(field)
                    .push(position);
            }
        }
        for token in &entry.doc.body {
            self.terms
                .entry(token.text.clone())
                .or_default()
                .entry(note_id)
                .or_default()
                .body
                .push(token.position);
        }
    }

    /// Removes every posting `entry` contributed for `note_id`; terms and
    /// note rows whose postings become empty are dropped (ghost-free).
    fn remove_postings(&mut self, note_id: NoteId, entry: &DocEntry) {
        for i in 0..3 {
            self.total_len[i] = self.total_len[i].saturating_sub(entry.lens[i]);
        }
        for (field, terms) in [
            (Field::Title, distinct(&entry.title_tokens)),
            (Field::Tags, distinct(&entry.tags_tokens)),
            (
                Field::Body,
                distinct(
                    &entry
                        .doc
                        .body
                        .iter()
                        .map(|t| &t.text)
                        .cloned()
                        .collect::<Vec<_>>(),
                ),
            ),
        ] {
            for term in terms {
                if let Some(postings) = self.terms.get_mut(&term) {
                    if let Some(positions) = postings.get_mut(&note_id) {
                        positions.clear(field);
                        if positions.is_empty() {
                            postings.remove(&note_id);
                        }
                    }
                    if postings.is_empty() {
                        self.terms.remove(&term);
                    }
                }
            }
        }
    }
}

/// Distinct terms of a field's token list, in first-seen order (order is
/// irrelevant to removal; first-seen keeps it deterministic).
fn distinct(tokens: &[SmolStr]) -> Vec<SmolStr> {
    let mut seen: Vec<SmolStr> = Vec::new();
    for token in tokens {
        if !seen.contains(token) {
            seen.push(token.clone());
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    /// Deterministic ids: lexicographic order == numeric order.
    fn nid(suffix: u8) -> NoteId {
        NoteId::from_str(&format!("000000000000000000000000{suffix:02}")).unwrap()
    }

    fn doc(
        note_id: NoteId,
        title: Option<&str>,
        body: &str,
        tags: &[&str],
        file: &str,
    ) -> SearchDoc {
        SearchDoc {
            note_id,
            title: title.map(SmolStr::new),
            body: tokenize(body),
            tags: tags.iter().map(|t| SmolStr::new(*t)).collect(),
            file: SmolStr::new(file),
        }
    }

    #[test]
    fn build_indexes_terms_per_field_with_positions() {
        let engine = SearchEngine::build([doc(
            nid(1),
            Some("Graph Resolver"),
            "The graph links notes",
            &["graph"],
            "notes/graph-resolver",
        )]);
        let postings = engine.terms.get(SmolStr::new("graph").as_str()).unwrap();
        let positions = postings.get(&nid(1)).unwrap();
        assert_eq!(positions.title, vec![0]);
        assert_eq!(positions.body, vec![1]); // "The graph links notes": the=0
        assert_eq!(positions.tags, vec![0]);
        // A term present in exactly one field.
        let links = engine.terms.get("links").unwrap();
        assert_eq!(links.get(&nid(1)).unwrap().body, vec![2]);
        assert!(links.get(&nid(1)).unwrap().title.is_empty());
    }

    #[test]
    fn title_and_tags_are_tokenized_into_their_fields() {
        let engine = SearchEngine::build([doc(
            nid(1),
            Some("Some Note"),
            "prose",
            &["graph theory"],
            "n",
        )]);
        let some = engine.terms.get("some").unwrap().get(&nid(1)).unwrap();
        assert_eq!(some.title, vec![0]);
        assert!(some.body.is_empty());
        let theory = engine.terms.get("theory").unwrap().get(&nid(1)).unwrap();
        assert_eq!(theory.tags, vec![1]);
    }

    #[test]
    fn postings_iterate_in_note_id_order() {
        let engine = SearchEngine::build([
            doc(nid(3), None, "shared", &[], "c"),
            doc(nid(1), None, "shared", &[], "a"),
            doc(nid(2), None, "shared", &[], "b"),
        ]);
        let ids: Vec<NoteId> = engine.terms["shared"].keys().copied().collect();
        assert_eq!(ids, vec![nid(1), nid(2), nid(3)]);
    }

    #[test]
    fn upsert_replaces_terms_wholesale() {
        let mut engine = SearchEngine::build([doc(nid(1), None, "alpha beta", &[], "a")]);
        engine.upsert(doc(nid(1), None, "beta gamma", &[], "a"));
        // The old term is gone entirely (sole posting removed → term
        // dropped from the dictionary): no ghost hits.
        assert!(!engine.terms.contains_key("alpha"));
        // The retained term was not duplicated.
        assert_eq!(engine.terms["beta"][&nid(1)].body, vec![0]);
        // The new term is indexed.
        assert_eq!(engine.terms["gamma"][&nid(1)].body, vec![1]);
    }

    #[test]
    fn upsert_same_doc_twice_does_not_duplicate() {
        let d = doc(nid(1), Some("Graph"), "graph", &["graph"], "a");
        let mut engine = SearchEngine::build([d.clone()]);
        engine.upsert(d);
        let positions = &engine.terms["graph"][&nid(1)];
        assert_eq!(positions.title, vec![0]);
        assert_eq!(positions.body, vec![0]);
        assert_eq!(positions.tags, vec![0]);
        assert_eq!(engine.docs.len(), 1);
    }

    #[test]
    fn evict_removes_the_doc_from_every_posting() {
        let mut engine = SearchEngine::build([
            doc(nid(1), Some("Graph"), "graph shared", &["graph"], "a"),
            doc(nid(2), None, "shared", &[], "b"),
        ]);
        engine.evict(nid(1));
        assert!(!engine.docs.contains_key(&nid(1)));
        // "graph" was only note 1 → the term disappears.
        assert!(!engine.terms.contains_key("graph"));
        // "shared" keeps note 2 only.
        assert_eq!(
            engine.terms["shared"].keys().copied().collect::<Vec<_>>(),
            vec![nid(2)]
        );
    }

    #[test]
    fn evict_unknown_note_is_a_noop() {
        let mut engine = SearchEngine::build([doc(nid(1), None, "alpha", &[], "a")]);
        engine.evict(nid(9));
        assert_eq!(engine.docs.len(), 1);
        assert!(engine.terms.contains_key("alpha"));
    }

    #[test]
    fn total_field_len_tracks_upsert_and_evict() {
        let mut engine =
            SearchEngine::build([doc(nid(1), Some("One Two"), "body text", &["t"], "a")]);
        assert_eq!(engine.total_len[0], 2); // "One Two" → 2 title tokens
        assert_eq!(engine.total_len[1], 2); // "body text" → 2 body tokens
        assert_eq!(engine.total_len[2], 1); // 1 tag token
        engine.upsert(doc(nid(1), None, "solo", &[], "a"));
        assert_eq!(engine.total_len, [0, 1, 0]);
        engine.evict(nid(1));
        assert_eq!(engine.total_len, [0, 0, 0]);
    }

    #[test]
    fn empty_engine_has_no_docs_or_terms() {
        let engine = SearchEngine::default();
        assert!(engine.docs.is_empty());
        assert!(engine.terms.is_empty());
        assert_eq!(engine.total_len, [0, 0, 0]);
    }
}
