//! Property suite for the search-text tokenizer (ST-2): extraction of
//! arbitrary strings is total, spans stay in-bounds and non-overlapping,
//! positions are dense, and case folding is idempotent. Field-extraction
//! fixtures and corpus invariants (ST-3) live here too.

use itala_kernel::NoteId;
use itala_kernel::vfs_types::VfsPath;
use itala_search::text::{ExtractError, SearchDoc, extract, tokenize};
use proptest::prelude::*;
use smol_str::SmolStr;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn tokenization_total_span_position_consistent(s in ".*") {
        let tokens = tokenize(&s);
        let char_count = s.chars().count();
        for (i, tok) in tokens.iter().enumerate() {
            // Spans are in-bounds, non-empty, and point at the source run.
            prop_assert!(tok.span.end <= char_count);
            prop_assert!(tok.span.start < tok.span.end);
            let slice: String = s
                .chars()
                .skip(tok.span.start)
                .take(tok.span.len())
                .collect();
            prop_assert_eq!(slice.to_lowercase(), tok.text.as_str());
            // Positions are dense from 0.
            prop_assert_eq!(
                tok.position,
                u32::try_from(i).expect("bounded input keeps indices in u32")
            );
            // Folding is idempotent on already-folded token text.
            prop_assert_eq!(tok.text.to_lowercase(), tok.text.as_str());
        }
        // Runs are maximal: consecutive tokens never touch, so nothing
        // alnum was split mid-run and nothing overlaps.
        for pair in tokens.windows(2) {
            prop_assert!(pair[0].span.end < pair[1].span.start);
        }
    }
}

#[test]
fn lowercase_expansion_stays_one_token() {
    // 'İ' folds to "i" + U+0307 (a non-alnum combining mark): the source
    // run is one alnum char pair, so the token keeps the folded text even
    // though it is no longer a single alphanumeric run. Pinned so the
    // run/fold split stays observable.
    let tokens = tokenize("İx");
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].text, "i̇x");
    assert_eq!(tokens[0].span, itala_note::Span::new(0, 2).unwrap());
}

// --- ST-3: extraction policy fixtures --------------------------------------
//
// One named fixture per policy decision (SPEC-search-text: every policy
// lives in `text` and is pinned by a fixture — nowhere else).

/// A conforming note path (`<slug>-<ulid>.md`) with a fresh valid ULID.
fn note_path(name: &str) -> VfsPath {
    VfsPath::new(format!("notes/{name}-{}.md", NoteId::new())).unwrap()
}

fn body_texts(doc: &SearchDoc) -> Vec<String> {
    doc.body.iter().map(|t| t.text.to_string()).collect()
}

#[test]
fn title_frontmatter_wins_over_h1() {
    let text = "---\ntitle: FM Title\n---\n# Heading Title\n\nBody.\n";
    let doc = extract(&note_path("note"), text).unwrap();
    assert_eq!(doc.title.as_deref(), Some("FM Title"));
}

#[test]
fn title_falls_back_to_first_atx_h1() {
    let text = "# First H1\n\n## Sub Heading\n\nBody.\n";
    let doc = extract(&note_path("note"), text).unwrap();
    assert_eq!(doc.title.as_deref(), Some("First H1"));
}

#[test]
fn title_falls_back_to_setext_h1() {
    let text = "Setext Title\n=============\n\nBody.\n";
    let doc = extract(&note_path("note"), text).unwrap();
    assert_eq!(doc.title.as_deref(), Some("Setext Title"));
}

#[test]
fn title_falls_back_to_filename_slug() {
    // No frontmatter, no H1: the human-readable slug of the note filename.
    let doc = extract(&note_path("hello-world"), "Just prose.\n").unwrap();
    assert_eq!(doc.title.as_deref(), Some("hello-world"));
}

#[test]
fn code_blocks_and_code_spans_excluded_from_body() {
    let text = "before `span code` after\n\n```rust\nfn main() {}\n```\n\ntail\n";
    let doc = extract(&note_path("code"), text).unwrap();
    assert_eq!(body_texts(&doc), ["before", "after", "tail"]);
}

#[test]
fn wikilink_display_indexed_target_not() {
    let text = "See [[Real Note|Display Text]] here.\n";
    let doc = extract(&note_path("wiki"), text).unwrap();
    assert_eq!(body_texts(&doc), ["see", "display", "text", "here"]);
}

#[test]
fn wikilink_target_fallback_anchor_not_indexed() {
    let text = "See [[Real Note#Section]] here.\n";
    let doc = extract(&note_path("wiki"), text).unwrap();
    assert_eq!(body_texts(&doc), ["see", "real", "note", "here"]);
}

#[test]
fn link_anchor_indexed_url_not() {
    let text = "Visit [Obsidian](https://obsidian.md) and <https://example.com> now.\n";
    let doc = extract(&note_path("links"), text).unwrap();
    // One "obsidian" (the anchor); the URLs — including the autolink —
    // contribute nothing.
    assert_eq!(body_texts(&doc), ["visit", "obsidian", "and", "now"]);
}

#[test]
fn embed_targets_not_indexed() {
    let text = "Before ![[Embedded Note]] after\n";
    let doc = extract(&note_path("embed"), text).unwrap();
    assert_eq!(body_texts(&doc), ["before", "after"]);
}

#[test]
fn image_alt_text_not_indexed() {
    // Policy: images are not links — alt text stays out of prose search
    // (code/asset search is out of M4 scope; revisit with a `code:` field).
    let text = "Pic ![alt text](pic.png) end\n";
    let doc = extract(&note_path("img"), text).unwrap();
    assert_eq!(body_texts(&doc), ["pic", "end"]);
}

#[test]
fn tags_merge_frontmatter_and_inline_normalized() {
    let text = "---\ntags: [Project/Active, Café]\n---\n\n#t has #inline and #Project/Active\n";
    let doc = extract(&note_path("tags"), text).unwrap();
    assert_eq!(doc.tags, ["projectactive", "café", "t", "inline"]);
}

#[test]
fn heading_list_and_quote_prose_indexed_with_dense_positions() {
    let text = "# Title Words\n\n- list item prose\n\n> quoted prose\n";
    let doc = extract(&note_path("prose"), text).unwrap();
    assert_eq!(
        body_texts(&doc),
        ["title", "words", "list", "item", "prose", "quoted", "prose"]
    );
    // Positions are dense across the whole body field (0..n), not per block.
    for (i, tok) in doc.body.iter().enumerate() {
        assert_eq!(
            tok.position,
            u32::try_from(i).expect("fixture body fits u32")
        );
    }
}

#[test]
fn hyphenated_body_slug_splits_across_tokens() {
    let doc = extract(&note_path("slug"), "Check some-note here.\n").unwrap();
    assert_eq!(body_texts(&doc), ["check", "some", "note", "here"]);
}

#[test]
fn cjk_body_is_one_run_per_segment() {
    let doc = extract(&note_path("cjk"), "これはテストです。\n").unwrap();
    assert_eq!(body_texts(&doc), ["これはテストです"]);
}

#[test]
fn token_spans_slice_back_to_source() {
    let text = "The **quick** brown\n";
    let doc = extract(&note_path("spans"), text).unwrap();
    let quick = &doc.body[1];
    assert_eq!(quick.text, "quick");
    let slice: String = text
        .chars()
        .skip(quick.span.start)
        .take(quick.span.len())
        .collect();
    assert_eq!(slice, "quick");
}

#[test]
fn file_field_is_path_without_extension() {
    let id = NoteId::new();
    let path = VfsPath::new(format!("notes/sub/hello-{id}.md")).unwrap();
    let doc = extract(&path, "Body.\n").unwrap();
    assert_eq!(doc.file, format!("notes/sub/hello-{id}"));
    // The id is derived from the path, not the text.
    assert_eq!(doc.note_id, id);
}

#[test]
fn empty_note_falls_back_to_slug_title() {
    let doc = extract(&note_path("empty"), "").unwrap();
    assert_eq!(doc.title.as_deref(), Some("empty"));
    assert_eq!(doc.body, []);
    assert_eq!(doc.tags, [] as [SmolStr; 0]);
}

#[test]
fn path_without_ulid_is_typed_error() {
    let path = VfsPath::new("notes/plain.md").unwrap();
    assert!(matches!(
        extract(&path, "Body.\n"),
        Err(ExtractError::Path(_))
    ));
}

#[test]
fn invalid_frontmatter_is_typed_error() {
    let text = "---\njust-a-scalar\n---\nbody\n";
    assert!(matches!(
        extract(&note_path("bad-fm"), text),
        Err(ExtractError::Frontmatter(_))
    ));
}

#[test]
fn corpus_extraction_is_total_and_consistent() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../itala-note/tests/corpus");
    let mut files = 0;
    for entry in std::fs::read_dir(dir).expect("corpus dir exists") {
        let entry = entry.expect("readable entry");
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "md") {
            continue;
        }
        files += 1;
        let text = std::fs::read_to_string(&path).expect("corpus files are UTF-8");
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let doc = extract(&note_path(&name), &text)
            .unwrap_or_else(|e| panic!("{name}: extraction failed: {e}"));
        let char_count = text.chars().count();

        // Positions dense over the body field.
        for (i, tok) in doc.body.iter().enumerate() {
            assert_eq!(
                tok.position,
                u32::try_from(i).unwrap_or_else(|_| panic!("{name}: body overflows u32")),
                "{name}: positions must be dense"
            );
            // Spans in bounds and slice back to the source run.
            assert!(tok.span.end <= char_count, "{name}: span out of bounds");
            let slice: String = text
                .chars()
                .skip(tok.span.start)
                .take(tok.span.len())
                .collect();
            assert_eq!(
                slice.to_lowercase(),
                tok.text.as_str(),
                "{name}: span/text mismatch"
            );
        }
        // Body spans never overlap and never touch (maximal runs).
        for pair in doc.body.windows(2) {
            assert!(
                pair[0].span.end < pair[1].span.start,
                "{name}: overlapping body spans"
            );
        }
        // Tags are normalized: lowercase, no `#`, no path separators.
        for tag in &doc.tags {
            assert!(tag.chars().all(|c| c != '#' && c != '/' && c != '\\'));
            assert_eq!(tag.to_lowercase(), tag.as_str());
        }
    }
    assert!(
        files >= 10,
        "expected the itala-note corpus, found {files} files"
    );
}
