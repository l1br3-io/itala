//! Grammar fixtures for the M4 query language (SE-1): every clause form
//! parses to the expected AST, every typed error is reachable, and
//! arbitrary strings never panic the parser.

use itala_search::query::{Clause, FieldSet, Query, SearchError, parse};
use proptest::prelude::*;
use smol_str::SmolStr;

/// The any-field set: bare terms match title + body + tags.
const fn any() -> FieldSet {
    FieldSet::any()
}

/// The title-only set.
const fn title() -> FieldSet {
    FieldSet::title()
}

/// The tags-only set.
const fn tags() -> FieldSet {
    FieldSet::tags()
}

fn term(fields: FieldSet, term: &str) -> Clause {
    Clause::Term {
        fields,
        term: SmolStr::new(term),
    }
}

fn phrase(fields: FieldSet, words: &[&str]) -> Clause {
    Clause::Phrase {
        fields,
        words: words.iter().map(|w| SmolStr::new(*w)).collect(),
    }
}

fn prefix(fields: FieldSet, p: &str) -> Clause {
    Clause::Prefix {
        fields,
        prefix: SmolStr::new(p),
    }
}

fn file(needle: &str) -> Clause {
    Clause::File {
        needle: SmolStr::new(needle),
    }
}

fn tag(t: &str) -> Clause {
    Clause::Tag {
        tag: SmolStr::new(t),
    }
}

fn parsed(query: &str) -> Vec<Clause> {
    parse(query).expect("fixture queries parse").0
}

#[test]
fn bare_word_is_any_field_term() {
    assert_eq!(parsed("graph"), vec![term(any(), "graph")]);
}

#[test]
fn bare_word_folds_case() {
    // Documents index lowercased tokens; the parser folds query terms to
    // match (same fold as the tokenizer: `str::to_lowercase`).
    assert_eq!(parsed("GrApH"), vec![term(any(), "graph")]);
}

#[test]
fn multiple_bare_words_and_together() {
    assert_eq!(
        parsed("graph resolver"),
        vec![term(any(), "graph"), term(any(), "resolver")]
    );
}

#[test]
fn repeated_whitespace_separates_clauses() {
    assert_eq!(
        parsed("  graph \t resolver\n "),
        vec![term(any(), "graph"), term(any(), "resolver")]
    );
}

#[test]
fn quoted_words_form_a_phrase() {
    assert_eq!(
        parsed("\"graph resolver\""),
        vec![phrase(any(), &["graph", "resolver"])]
    );
}

#[test]
fn phrase_words_fold_case() {
    assert_eq!(
        parsed("\"Graph RESOLVER\""),
        vec![phrase(any(), &["graph", "resolver"])]
    );
}

#[test]
fn trailing_star_forms_a_prefix_clause() {
    assert_eq!(parsed("graph*"), vec![prefix(any(), "graph")]);
}

#[test]
fn star_only_after_a_word_is_the_prefix_operator() {
    // A star anywhere else is an ordinary word character; only a trailing
    // star (after at least one character) triggers prefix expansion.
    assert_eq!(parsed("gr*aph"), vec![term(any(), "gr*aph")]);
}

#[test]
fn title_field_scopes_a_term() {
    assert_eq!(parsed("title:graph"), vec![term(title(), "graph")]);
}

#[test]
fn title_field_scopes_a_phrase() {
    assert_eq!(
        parsed("title:\"graph resolver\""),
        vec![phrase(title(), &["graph", "resolver"])]
    );
}

#[test]
fn title_field_scopes_a_prefix() {
    assert_eq!(parsed("title:graph*"), vec![prefix(title(), "graph")]);
}

#[test]
fn tag_field_term_is_an_exact_tag_match() {
    assert_eq!(parsed("tag:inbox"), vec![tag("inbox")]);
}

#[test]
fn tag_needle_is_normalized_like_extraction_normalizes_tags() {
    // `#` and path separators are stripped, case folded — the same rules
    // `search-text` applies to stored tags, so exact is exact.
    assert_eq!(parsed("tag:#Inbox"), vec![tag("inbox")]);
    assert_eq!(parsed("tag:Deep/Work"), vec![tag("deepwork")]);
}

#[test]
fn tag_field_phrase_scopes_to_the_tags_field() {
    // A multi-word tag search cannot be one exact string; it is a phrase
    // over the tags field's tokens.
    assert_eq!(
        parsed("tag:\"graph theory\""),
        vec![phrase(tags(), &["graph", "theory"])]
    );
}

#[test]
fn tag_field_prefix_scopes_to_the_tags_field() {
    assert_eq!(parsed("tag:graph*"), vec![prefix(tags(), "graph")]);
}

#[test]
fn file_field_is_a_substring_needle() {
    assert_eq!(parsed("file:notes"), vec![file("notes")]);
}

#[test]
fn file_needle_folds_case_but_keeps_punctuation() {
    // `file:` is a substring filter, not a token query: the needle is
    // matched verbatim (case-insensitively) against the path. A star is
    // a literal path character, not an operator.
    assert_eq!(parsed("file:Notes/Hello"), vec![file("notes/hello")]);
    assert_eq!(parsed("file:arc*"), vec![file("arc*")]);
}

#[test]
fn file_field_phrase_keeps_spaces_verbatim() {
    // Paths can contain spaces; a quoted file needle carries them.
    assert_eq!(parsed("file:\"my notes\""), vec![file("my notes")]);
}

#[test]
fn mixed_queries_and_all_clause_kinds() {
    assert_eq!(
        parsed("title:graph \"link resolver\" tag:inbox file:notes/ graph*"),
        vec![
            term(title(), "graph"),
            phrase(any(), &["link", "resolver"]),
            tag("inbox"),
            file("notes/"),
            prefix(any(), "graph"),
        ]
    );
}

#[test]
fn clauses_of_every_kind_combine_in_one_query() {
    // Field-scoped and bare forms interleave freely; the AND is across
    // all of them.
    let q = Query::parse("resolver title:search*").expect("parses");
    assert_eq!(
        q,
        Query(vec![term(any(), "resolver"), prefix(title(), "search")])
    );
}

#[test]
fn parsed_query_round_trips_through_serde() {
    // Query is serializable for stats/debugging (spec): parse → JSON →
    // the identical AST.
    let q = Query::parse("title:graph \"a b\" tag:x file:y z*").expect("parses");
    let json = serde_json::to_string(&q).expect("serializes");
    let back: Query = serde_json::from_str(&json).expect("deserializes");
    assert_eq!(q, back);
}

// ---------------------------------------------------------------------------
// Typed errors
// ---------------------------------------------------------------------------

#[test]
fn empty_query_is_typed() {
    assert_eq!(parse(""), Err(SearchError::EmptyQuery));
    assert_eq!(parse("   \t "), Err(SearchError::EmptyQuery));
}

#[test]
fn unterminated_phrase_is_typed() {
    assert_eq!(parse("\"graph"), Err(SearchError::UnterminatedPhrase));
    assert_eq!(parse("a \"graph b"), Err(SearchError::UnterminatedPhrase));
}

#[test]
fn bare_star_is_typed() {
    assert_eq!(parse("*"), Err(SearchError::BareStar));
    assert_eq!(parse("a *"), Err(SearchError::BareStar));
}

#[test]
fn unknown_field_is_typed_and_names_the_field() {
    assert_eq!(
        parse("body:graph"),
        Err(SearchError::UnknownField(SmolStr::new("body")))
    );
    // A colon mid-word always means a field prefix — colons are never
    // ordinary term characters (predictable: `http://x` is an
    // UnknownField, not a silent token split).
    assert_eq!(
        parse("http://example"),
        Err(SearchError::UnknownField(SmolStr::new("http")))
    );
}

#[test]
fn empty_phrase_is_typed() {
    assert_eq!(parse("\"\""), Err(SearchError::EmptyPhrase));
}

#[test]
fn field_without_a_term_is_typed() {
    assert_eq!(parse("title:"), Err(SearchError::EmptyTerm));
    assert_eq!(parse("graph title:"), Err(SearchError::EmptyTerm));
}

#[test]
fn every_error_renders_as_a_message() {
    // The CLI renders errors as user-facing text: every variant has a
    // non-empty Display.
    for err in [
        SearchError::EmptyQuery,
        SearchError::UnterminatedPhrase,
        SearchError::BareStar,
        SearchError::EmptyPhrase,
        SearchError::EmptyTerm,
        SearchError::UnknownField(SmolStr::new("nope")),
    ] {
        assert!(!err.to_string().is_empty());
    }
}

// ---------------------------------------------------------------------------
// Totality: the parser never panics
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn arbitrary_queries_parse_or_error_typed(s in ".*") {
        // Totality: any string either parses or returns a typed error —
        // never a panic.
        let _ = parse(&s);
    }

    #[test]
    fn parsed_queries_always_serialize(s in ".*") {
        // Whatever parses is serializable (stats/debugging contract).
        if let Ok(q) = parse(&s) {
            let json = serde_json::to_string(&q).expect("query serializes");
            let back: Query = serde_json::from_str(&json).expect("query deserializes");
            prop_assert_eq!(q, back);
        }
    }
}
