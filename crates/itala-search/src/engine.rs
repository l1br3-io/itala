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

use std::collections::{BTreeMap, BTreeSet};

use itala_kernel::NoteId;
use itala_note::Span;
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

use crate::fuzzy;
use crate::query::{Clause, Field, FieldSet, Query, SearchError};
use crate::rank;
use crate::text::{SearchDoc, tokenize};

/// Slot of a field in the length tables (per-doc lens, corpus totals).
pub(crate) const fn field_index(field: Field) -> usize {
    match field {
        Field::Title => 0,
        Field::Body => 1,
        Field::Tags => 2,
    }
}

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

    /// The positions of `field`, ascending.
    pub(crate) fn positions(&self, field: Field) -> &[u32] {
        match field {
            Field::Title => &self.title,
            Field::Body => &self.body,
            Field::Tags => &self.tags,
        }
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
    /// Lowercased `file` for case-insensitive substring matching.
    pub(crate) file_lower: SmolStr,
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
        let file_lower = SmolStr::from(doc.file.to_lowercase());
        Self {
            doc,
            title_tokens,
            tags_tokens,
            file_lower,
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

/// One quick-open result: where to jump. Ranked by fuzzy score (ties by
/// `NoteId`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickOpenHit {
    /// The matched note.
    pub note_id: NoteId,
    /// Verbatim vault-relative path (extension stripped) — the jump
    /// target.
    pub file: SmolStr,
    /// Verbatim display title, when the document has one.
    pub title: Option<SmolStr>,
}

/// One query result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    /// The matched note.
    pub note_id: NoteId,
    /// Union of the token fields that matched (any clause). Filter-only
    /// clauses (`file:`, and exact `tag:` matches count as a tags hit)
    /// leave the fields they filtered on out of this set — a pure
    /// `file:` query returns hits with an empty set.
    pub matched: FieldSet,
    /// BM25-weighted score over the scoring clauses (terms and prefixes;
    /// phrases and filters are not signals, per the M4 spec). Identical
    /// index + query → identical scores.
    pub score: f64,
    /// Source char spans of the snippet window's matched body tokens
    /// (title/tags matches carry no source spans, so hits that matched
    /// only there have an empty snippet).
    pub snippet: Vec<Span>,
}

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

    /// How many documents the index holds.
    #[must_use]
    pub fn doc_count(&self) -> usize {
        self.docs.len()
    }

    /// How many distinct terms the dictionary holds (stats surfacing).
    #[must_use]
    pub fn term_count(&self) -> usize {
        self.terms.len()
    }

    /// Runs `query` against the index: clauses resolve to per-note match
    /// sets, intersect with AND, and come back as hits (ranked by
    /// BM25-weighted score, ties by `NoteId`). Identical index + query →
    /// identical result.
    ///
    /// # Errors
    ///
    /// The typed [`SearchError`] of every parse failure; execution
    /// itself is total.
    pub fn search(&self, query: &str) -> Result<Vec<SearchHit>, SearchError> {
        let query = Query::parse(query)?;
        // Accumulated intersection: note → union of matched fields.
        let mut acc: Option<BTreeMap<NoteId, FieldSet>> = None;
        for clause in &query.0 {
            if acc.as_ref().is_some_and(BTreeMap::is_empty) {
                break; // AND with nothing matches nothing.
            }
            let resolved = self.resolve_clause(clause);
            acc = Some(match acc {
                None => resolved,
                Some(prev) => prev
                    .into_iter()
                    .filter_map(|(note, mut matched)| {
                        let clause_matched = resolved.get(&note)?;
                        for field in Field::ALL {
                            if clause_matched.contains(field) {
                                matched.insert(field);
                            }
                        }
                        Some((note, matched))
                    })
                    .collect(),
            });
        }
        let entries: Vec<(NoteId, FieldSet)> = acc.unwrap_or_default().into_iter().collect();
        let notes: Vec<NoteId> = entries.iter().map(|(note, _)| *note).collect();
        let scores = self.score_all(&query, &notes);
        let highlights = self.highlight_terms(&query);
        let mut hits = entries
            .into_iter()
            .zip(scores)
            .map(|((note_id, matched), score)| {
                let entry = &self.docs[&note_id]; // keys of `acc` are doc ids
                SearchHit {
                    score,
                    snippet: rank::snippet(&entry.doc.body, &highlights),
                    note_id,
                    matched,
                }
            })
            .collect::<Vec<_>>();
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.note_id.cmp(&b.note_id))
        });
        Ok(hits)
    }

    /// Quick-open: fuzzy subsequence match (case-insensitive) over each
    /// doc's `file` and `title`, scored by the better of the two, ranked
    /// (ties by `NoteId`). Body is deliberately not searched — quick-open
    /// is filename/title jump; body wants [`SearchEngine::search`]. An
    /// empty needle matches every doc.
    #[must_use]
    pub fn find(&self, needle: &str) -> Vec<QuickOpenHit> {
        let needle_lower = needle.to_lowercase();
        let mut scored = Vec::with_capacity(self.docs.len());
        for (note_id, entry) in &self.docs {
            let best = fuzzy::score(&needle_lower, &entry.doc.file).max(
                entry
                    .doc
                    .title
                    .as_deref()
                    .and_then(|title| fuzzy::score(&needle_lower, title)),
            );
            if let Some(score) = best {
                scored.push((
                    score,
                    QuickOpenHit {
                        note_id: *note_id,
                        file: entry.doc.file.clone(),
                        title: entry.doc.title.clone(),
                    },
                ));
            }
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.note_id.cmp(&b.1.note_id)));
        scored.into_iter().map(|(_, hit)| hit).collect()
    }

    /// Per-note summed BM25-weighted scores under `query`, aligned with
    /// `notes`: terms and
    ///
    /// Batch form: document frequencies are computed once per (term,
    /// field) — never per note — so scoring stays linear in hits.
    fn score_all(&self, query: &Query, notes: &[NoteId]) -> Vec<f64> {
        let mut scores = vec![0.0; notes.len()];
        for clause in &query.0 {
            match clause {
                Clause::Term { fields, term } => {
                    self.add_term_scores(term, *fields, notes, &mut scores);
                }
                Clause::Prefix { fields, prefix } => {
                    for (term, _) in self.terms.range(prefix.clone()..) {
                        if !term.starts_with(prefix.as_str()) {
                            break;
                        }
                        self.add_term_scores(term, *fields, notes, &mut scores);
                    }
                }
                Clause::Phrase { .. } | Clause::File { .. } | Clause::Tag { .. } => {}
            }
        }
        scores
    }

    /// Adds the weighted BM25 contribution of `term` in every field of
    /// `fields` to each note's score slot.
    #[expect(
        clippy::cast_precision_loss,
        reason = "corpus/token counts stay far below 2^52"
    )]
    fn add_term_scores(
        &self,
        term: &SmolStr,
        fields: FieldSet,
        notes: &[NoteId],
        scores: &mut [f64],
    ) {
        let Some(postings) = self.terms.get(term) else {
            return;
        };
        let doc_count = self.docs.len();
        for field in fields.iter() {
            let i = field_index(field);
            let avg_len = self.total_len[i] as f64 / doc_count as f64;
            // Document frequency of the term in this field: one scan of
            // the postings, shared by every note.
            let doc_freq = postings
                .values()
                .filter(|positions| !positions.positions(field).is_empty())
                .count();
            for (slot, note) in notes.iter().enumerate() {
                let Some(positions) = postings.get(note) else {
                    continue;
                };
                let tf = positions.positions(field).len();
                if tf == 0 {
                    continue;
                }
                let Some(entry) = self.docs.get(note) else {
                    continue;
                };
                // A plain product then sum, not `mul_add`: `mul_add` rounds
                // once, which moves scores in their last bits, and on x86_64
                // it is a call into libm for every posting.
                let weighted = rank::weight(field)
                    * rank::bm25(
                        tf as u64,
                        entry.lens[i],
                        avg_len,
                        doc_count as u64,
                        doc_freq as u64,
                    );
                scores[slot] += weighted;
            }
        }
    }

    /// Body-token texts worth highlighting for `query`: term and phrase
    /// words plus prefix expansions (regardless of clause scope — the
    /// snippet highlights wherever the words landed in the body).
    fn highlight_terms(&self, query: &Query) -> BTreeSet<SmolStr> {
        let mut out = BTreeSet::new();
        for clause in &query.0 {
            match clause {
                Clause::Term { term, .. } => {
                    out.insert(term.clone());
                }
                Clause::Phrase { words, .. } => {
                    out.extend(words.iter().cloned());
                }
                Clause::Prefix { prefix, .. } => {
                    for (term, _) in self.terms.range(prefix.clone()..) {
                        if !term.starts_with(prefix.as_str()) {
                            break;
                        }
                        out.insert(term.clone());
                    }
                }
                Clause::File { .. } | Clause::Tag { .. } => {}
            }
        }
        out
    }

    /// Resolves one clause to its per-note match set (fields that
    /// matched; filter-only clauses contribute empty field sets).
    fn resolve_clause(&self, clause: &Clause) -> BTreeMap<NoteId, FieldSet> {
        let mut out = BTreeMap::new();
        match clause {
            Clause::Term { fields, term } => {
                if let Some(postings) = self.terms.get(term) {
                    for (note, positions) in postings {
                        let mut matched = FieldSet::default();
                        for field in fields.iter() {
                            if !positions.positions(field).is_empty() {
                                matched.insert(field);
                            }
                        }
                        if !matched.is_empty() {
                            out.insert(*note, matched);
                        }
                    }
                }
            }
            Clause::Phrase { fields, words } => self.resolve_phrase(*fields, words, &mut out),
            Clause::Prefix { fields, prefix } => {
                for (term, postings) in self.terms.range(prefix.clone()..) {
                    if !term.starts_with(prefix.as_str()) {
                        break;
                    }
                    for (note, positions) in postings {
                        let matched = out.entry(*note).or_default();
                        for field in fields.iter() {
                            if !positions.positions(field).is_empty() {
                                matched.insert(field);
                            }
                        }
                    }
                }
                // A prefix only counts where some expanded term matched a
                // requested field; empty field sets never count.
                out.retain(|_, matched| !matched.is_empty());
            }
            Clause::File { needle } => {
                for (note, entry) in &self.docs {
                    if entry.file_lower.contains(needle.as_str()) {
                        out.insert(*note, FieldSet::default());
                    }
                }
            }
            Clause::Tag { tag } => {
                for (note, entry) in &self.docs {
                    if entry.doc.tags.iter().any(|t| t == tag) {
                        out.entry(*note).or_default().insert(Field::Tags);
                    }
                }
            }
        }
        out
    }

    /// Phrase resolution: for each field in `fields`, seed candidate
    /// starts from the first word's positions and retain starts `p`
    /// where word `i` sits at `p + i`.
    fn resolve_phrase(
        &self,
        fields: FieldSet,
        words: &[SmolStr],
        out: &mut BTreeMap<NoteId, FieldSet>,
    ) {
        let Some(first_postings) = self.terms.get(&words[0]) else {
            return;
        };
        for field in fields.iter() {
            for (note, positions) in first_postings {
                let mut starts: Vec<u32> = positions.positions(field).to_vec();
                if starts.is_empty() {
                    continue;
                }
                for (index, word) in words.iter().enumerate().skip(1) {
                    let Some(next) = self.terms.get(word).and_then(|p| p.get(note)) else {
                        starts.clear();
                        break;
                    };
                    let offset = u32::try_from(index).unwrap_or(u32::MAX);
                    let next_positions = next.positions(field);
                    starts.retain(|&p| next_positions.binary_search(&(p + offset)).is_ok());
                    if starts.is_empty() {
                        break;
                    }
                }
                if !starts.is_empty() {
                    out.entry(*note).or_default().insert(field);
                }
            }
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
        assert_eq!(links.get(&nid(1)).unwrap().title, [] as [u32; 0]);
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
        assert_eq!(some.body, [] as [u32; 0]);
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
