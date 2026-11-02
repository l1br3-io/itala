//! doc-parse tests (M2): smoke, spike evidence, corpus snapshots,
//! incremental equivalence.

use itala_note::parse::ParsedDocument;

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
