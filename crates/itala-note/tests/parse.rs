//! doc-parse tests (M2): smoke, spike evidence, corpus snapshots,
//! incremental equivalence.

use std::fs;

use itala_note::model::Span;
use itala_note::parse::{ParsedDocument, SyntaxModel};
use itala_note::split::split_frontmatter;

/// DP-1 smoke: the two-pass engine (block + inline) parses a short markdown
/// document and the containment walk sees through both layers.
#[test]
fn smoke_parses_block_and_inline_layers() {
    let doc = ParsedDocument::parse("# Hello\n\nSome *text* and `code`.\n")
        .expect("parse must produce a tree with no timeout set");

    assert!(
        doc.contains_kind("document"),
        "root node must be `document`"
    );
    assert!(
        doc.contains_kind("code_span"),
        "inline pass must surface `code_span` nodes"
    );
    assert!(
        doc.contains_kind("emphasis"),
        "inline pass must surface `emphasis` nodes"
    );
    assert!(doc.named_node_count() >= 3);
}

/// DP-1 spike verdict (a), recorded as a canary: the published
/// tree-sitter-markdown grammar ships with the Obsidian extensions
/// (`wiki_link`, `tag`) compiled OUT — they are generation-time toggles
/// (`EXTENSION_*` env vars read by `common/common.js` when the parser is
/// generated, not at cargo build time). If this test ever fails after a
/// grammar bump, the extensions became available and ADR-0009's fallback
/// choice must be revisited.
#[test]
fn spike_grammar_has_no_wiki_link_or_tag_nodes() {
    let wikilink = ParsedDocument::parse("See [[Note]] and [[Note|display]].\n")
        .expect("parse must produce a tree");
    assert!(
        !wikilink.contains_kind("wiki_link"),
        "grammar must not emit `wiki_link` nodes (ADR-0009 fallback basis)"
    );

    let embed = ParsedDocument::parse("Embed: ![[Note.png]]\n").expect("parse must produce a tree");
    assert!(
        !embed.contains_kind("wiki_link"),
        "embed syntax must not surface as `wiki_link` either"
    );

    let tag = ParsedDocument::parse("Tagged #inbox here.\n").expect("parse must produce a tree");
    assert!(
        !tag.contains_kind("tag"),
        "grammar must not emit `tag` nodes (ADR-0009 fallback basis)"
    );
}

// ---------------------------------------------------------------------------
// DP-2: typed SyntaxModel — corpus snapshots + frontmatter hand-off
// ---------------------------------------------------------------------------

/// Every corpus fixture, one snapshot each. The fixtures bound the DP-2
/// construct set: headings (atx + setext), emphasis/strong, code spans,
/// fenced code with info strings, indented code, ordered/unordered/task
/// lists, blockquotes (incl. nested), pipe tables, links/images, paragraphs,
/// multibyte content, and the frontmatter hand-off.
const FIXTURES: &[&str] = &[
    "headings",
    "emphasis",
    "code",
    "lists",
    "blockquote",
    "table",
    "links-images",
    "multibyte",
    "frontmatter",
];

fn corpus(name: &str) -> String {
    let path = format!("tests/corpus/{name}.md");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

/// Parses a corpus fixture and asserts the hand-off invariant first.
fn parse_corpus(name: &str) -> (String, SyntaxModel) {
    let text = corpus(name);
    let model = SyntaxModel::parse(&text).expect("parse must produce a tree");
    assert_no_frontmatter_overlap(&text, &model);
    (text, model)
}

/// Frontmatter hand-off, asserted on every fixture: tree-sitter sees the
/// body only, so no syntax span may reach into the frontmatter block
/// (frontmatter length accounted in whole-document char offsets).
fn assert_no_frontmatter_overlap(text: &str, model: &SyntaxModel) {
    let split = split_frontmatter(text);
    if split.frontmatter.is_some() {
        let fm_chars = text[..split.body_range.start].chars().count();
        for node in model.nodes() {
            assert!(
                node.span.start >= fm_chars,
                "node {node:?} reaches into the frontmatter block ({fm_chars} chars)"
            );
        }
    }
}

/// Slices `text` by char offsets, mirroring the model's coordinate system.
fn char_slice(text: &str, span: &Span) -> String {
    text.chars().skip(span.start).take(span.len()).collect()
}

#[test]
fn corpus_snapshots() {
    for &name in FIXTURES {
        let (_, model) = parse_corpus(name);
        insta::assert_yaml_snapshot!(name, model);
    }
}

/// Universal span sanity on every fixture: spans stay within the document
/// and slice back to non-empty source text (a wrong byte→char conversion
/// would slice across char boundaries and produce different text).
#[test]
fn all_corpus_spans_are_valid_char_ranges() {
    for name in FIXTURES {
        let (text, model) = parse_corpus(name);
        let total_chars = text.chars().count();
        assert!(
            model.nodes().iter().any(|n| !n.span.is_empty()),
            "{name}: model should contain non-empty spans"
        );
        for node in model.nodes() {
            assert!(
                node.span.end <= total_chars,
                "{name}: node {node:?} ends past the document ({total_chars} chars)"
            );
            let sliced = char_slice(&text, &node.span);
            assert!(
                !sliced.is_empty(),
                "{name}: node {node:?} sliced to empty text"
            );
        }
    }
}

/// Pins the byte→char conversion on multibyte text: selected constructs must
/// slice back to their exact source text in whole-document coordinates,
/// including after a multibyte frontmatter block.
#[test]
fn multibyte_spans_slice_back_to_source() {
    let (text, model) = parse_corpus("multibyte");
    let heading = model
        .nodes()
        .iter()
        .find(|n| matches!(n.kind, itala_note::parse::SyntaxKind::Heading { .. }))
        .expect("multibyte fixture has a heading");
    // Block-node spans include their trailing newline (faithful to the
    // grammar); inline spans do not.
    assert_eq!(char_slice(&text, &heading.span), "# 中文标题 ✨\n");

    let code = model
        .nodes()
        .iter()
        .find(|n| n.kind == itala_note::parse::SyntaxKind::CodeSpan)
        .expect("multibyte fixture has a code span");
    assert_eq!(char_slice(&text, &code.span), "`代码片段`");

    // The frontmatter fixture carries multibyte YAML: the shift accounting
    // must place the first body construct exactly at its source line.
    let (fm_text, fm_model) = parse_corpus("frontmatter");
    let heading = fm_model
        .nodes()
        .iter()
        .find(|n| matches!(n.kind, itala_note::parse::SyntaxKind::Heading { level: 1 }))
        .expect("frontmatter fixture has an h1");
    assert_eq!(char_slice(&fm_text, &heading.span), "# After frontmatter\n");
    let cjk = fm_model
        .nodes()
        .iter()
        .find(|n| matches!(n.kind, itala_note::parse::SyntaxKind::Heading { level: 2 }))
        .expect("frontmatter fixture has an h2");
    assert_eq!(char_slice(&fm_text, &cjk.span), "## 中文見出し\n");
}

/// Fenced code info strings survive into the typed model; indented code
/// reports an empty info string.
#[test]
fn code_block_info_strings() {
    let (text, model) = parse_corpus("code");
    let blocks: Vec<_> = model
        .nodes()
        .iter()
        .filter(|n| matches!(n.kind, itala_note::parse::SyntaxKind::CodeBlock { .. }))
        .collect();
    assert_eq!(blocks.len(), 3, "fenced+info, fenced bare, indented");
    match &blocks[0].kind {
        itala_note::parse::SyntaxKind::CodeBlock { info } => {
            assert_eq!(info, "rust");
            assert!(char_slice(&text, &blocks[0].span).starts_with("```rust"));
        }
        other => panic!("expected CodeBlock, got {other:?}"),
    }
    match &blocks[1].kind {
        itala_note::parse::SyntaxKind::CodeBlock { info } => assert_eq!(info, ""),
        other => panic!("expected CodeBlock, got {other:?}"),
    }
    match &blocks[2].kind {
        itala_note::parse::SyntaxKind::CodeBlock { info } => {
            assert_eq!(info, "");
            assert!(char_slice(&text, &blocks[2].span).starts_with("    indented"));
        }
        other => panic!("expected CodeBlock, got {other:?}"),
    }
}

/// List ordering is carried on the kind, not left to consumers to re-derive.
#[test]
fn list_items_report_ordering() {
    let (_, model) = parse_corpus("lists");
    let ordered: Vec<bool> = model
        .nodes()
        .iter()
        .filter_map(|n| match n.kind {
            itala_note::parse::SyntaxKind::ListItem { ordered } => Some(ordered),
            _ => None,
        })
        .collect();
    // fixture: -, *, + bullets (4 incl. nested), then 1.-3. ordered, then 2 tasks
    assert_eq!(
        ordered,
        vec![
            false, false, false, // - one, - two, nested
            false, false, // * star, + plus
            true, true, true, // 1. 2. 3.
            false, false // task list items
        ]
    );
}
