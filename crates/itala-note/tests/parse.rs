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
/// multibyte content, and the frontmatter hand-off. DP-3 adds the Itala
/// extension fixtures (wikilinks, embeds, tags, multibyte extensions).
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
    "wikilinks",
    "embeds",
    "tags",
    "extensions-multibyte",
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

// ---------------------------------------------------------------------------
// DP-3: Itala grammar extensions — wikilinks, embeds, tags
// ---------------------------------------------------------------------------

use itala_note::parse::SyntaxKind::{Embed as EmbedKind, Tag as TagKind, WikiLink as WikiLinkKind};

/// Wikilink variants (chunk acceptance set): bare, display, heading anchor,
/// block anchor, same-note anchor. Inner parts are verbatim — no trimming,
/// block anchors keep their `^` (lossless; consumers normalize).
#[test]
fn wikilink_variants_parse_target_display_anchor() {
    let (text, model) = parse_corpus("wikilinks");
    let links: Vec<_> = model
        .nodes()
        .iter()
        .filter_map(|n| match &n.kind {
            WikiLinkKind {
                target,
                display,
                anchor,
            } => {
                let _ = target;
                Some((
                    n.span,
                    target.as_str(),
                    display.as_deref(),
                    anchor.as_deref(),
                ))
            }
            _ => None,
        })
        .collect();

    let expected = [
        ("[[Note]]", "Note", None, None),
        (
            "[[Note|with display text]]",
            "Note",
            Some("with display text"),
            None,
        ),
        (
            "[[Note#Section Title]]",
            "Note",
            None,
            Some("Section Title"),
        ),
        ("[[Note#^block-id]]", "Note", None, Some("^block-id")),
        ("[[#local anchor]]", "", None, Some("local anchor")),
    ];
    assert_eq!(links.len(), expected.len(), "exactly the five variants");
    for ((span, target, display, anchor), (slice, t, d, a)) in links.iter().zip(expected) {
        assert_eq!(&char_slice(&text, span), slice);
        assert_eq!(*target, t);
        assert_eq!(*display, d);
        assert_eq!(*anchor, a);
    }
}

/// Embeds carry the verbatim inner target; `![[x]]` never doubles as a
/// wikilink (the `!` is consumed).
#[test]
fn embed_variants_parse_targets() {
    let (text, model) = parse_corpus("embeds");
    let embeds: Vec<_> = model
        .nodes()
        .iter()
        .filter_map(|n| match &n.kind {
            EmbedKind { target } => Some((n.span, target.as_str())),
            _ => None,
        })
        .collect();

    let expected = [
        ("![[Note.png]]", "Note.png"),
        ("![[Note#Section]]", "Note#Section"),
        ("![[media/video.mp4]]", "media/video.mp4"),
    ];
    assert_eq!(embeds.len(), expected.len());
    for ((span, target), (slice, t)) in embeds.iter().zip(expected) {
        assert_eq!(&char_slice(&text, span), slice);
        assert_eq!(*target, t);
    }

    // The last fixture line is a plain wikilink, not an embed.
    let wiki_targets: Vec<_> = model
        .nodes()
        .iter()
        .filter_map(|n| match &n.kind {
            WikiLinkKind { target, .. } => Some(target.as_str().to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(wiki_targets, vec!["Note.png"]);
}

/// Tag scope rule: a tag starts at `#` only at line start or after
/// whitespace, needs at least one tag character (letters incl. Unicode,
/// digits, `_`, `-`, `/`), and terminates at the first non-tag character.
/// The tag text is recoverable from the span (leading `#` included).
#[test]
fn tag_rules_allow_unicode_and_path_separators() {
    let (text, model) = parse_corpus("tags");
    let tags: Vec<String> = model
        .nodes()
        .iter()
        .filter(|n| n.kind == TagKind)
        .map(|n| char_slice(&text, &n.span))
        .collect();

    assert_eq!(
        tags,
        vec![
            "#inbox",
            "#project/active",
            "#中文标签",
            "#tag_with_underscore",
            "#tag-with-dash",
        ]
    );
}

/// Tag scope rule: `#…` inside code spans and inside links is *not* a tag
/// (mirrors Obsidian's observable behavior). Expressed by asserting the
/// exhaustive positive set on a fixture that also contains the negatives.
#[test]
fn tags_inside_code_spans_and_links_are_not_tags() {
    let (_, model) = parse_corpus("tags");
    // `#in_code_span` and `#in_link` appear in the fixture (see corpus/tags.md
    // line 4); the positive-set assertion in tag_rules_allow_unicode… proves
    // they produced no Tag nodes. Here the negatives are pinned directly:
    // no Tag node's span may fall strictly inside a CodeSpan or Link.
    let code_and_links: Vec<_> = model
        .nodes()
        .iter()
        .filter(|n| {
            matches!(
                n.kind,
                itala_note::parse::SyntaxKind::CodeSpan | itala_note::parse::SyntaxKind::Link
            )
        })
        .map(|n| n.span)
        .collect();
    for node in model.nodes().iter().filter(|n| n.kind == TagKind) {
        for outer in &code_and_links {
            assert!(
                !(node.span.start > outer.start && node.span.end < outer.end),
                "tag {node:?} must not live inside span {outer:?}"
            );
        }
    }
}

/// Tag scope rule: `#` glued to a preceding word is not a tag
/// (`mid#word`, `a#b`), and a lone `#` followed by whitespace is not a tag.
#[test]
fn tags_require_leading_boundary_and_content() {
    let (_, model) = parse_corpus("tags");
    let count = model.nodes().iter().filter(|n| n.kind == TagKind).count();
    assert_eq!(count, 5, "only the five well-formed tags in the fixture");
}

/// Tree-sitter shapes `[[x]]` fragments as `shortcut_link` nodes and
/// `![[x]]` as `image` nodes (the Obsidian rules are compiled out — see
/// ADR-0009). Those phantoms must not surface as real `Link`/`Image`
/// nodes: any such node contained in (or equal to) an extension's span is
/// suppressed by the model.
#[test]
fn phantom_links_inside_extensions_are_suppressed() {
    for name in ["wikilinks", "embeds", "extensions-multibyte"] {
        let (_, model) = parse_corpus(name);
        let ext: Vec<Span> = model
            .nodes()
            .iter()
            .filter(|n| matches!(n.kind, WikiLinkKind { .. } | EmbedKind { .. }))
            .map(|n| n.span)
            .collect();
        assert!(!ext.is_empty(), "{name} should contain extensions");
        for node in model.nodes() {
            if matches!(
                node.kind,
                itala_note::parse::SyntaxKind::Link | itala_note::parse::SyntaxKind::Image
            ) {
                for e in &ext {
                    assert!(
                        !(node.span.start >= e.start && node.span.end <= e.end),
                        "{name}: phantom {node:?} inside extension {e:?}"
                    );
                }
            }
        }
    }
}

/// Multibyte extensions: wikilink parts, embed targets, and tags slice back
/// to their exact source text after both the frontmatter shift and the
/// byte→char conversion.
#[test]
fn multibyte_extensions_slice_back_to_source() {
    let (text, model) = parse_corpus("extensions-multibyte");
    let wiki: Vec<_> = model
        .nodes()
        .iter()
        .filter_map(|n| match &n.kind {
            WikiLinkKind {
                target,
                display,
                anchor,
            } => Some((
                n.span,
                target.as_str(),
                display.as_deref(),
                anchor.as_deref(),
            )),
            _ => None,
        })
        .collect();
    let expected = [
        ("[[日本語ノート]]", "日本語ノート", None, None),
        (
            "[[中国語ノート#見出し|表示テキスト]]",
            "中国語ノート",
            Some("表示テキスト"),
            Some("見出し"),
        ),
        ("[[한국어 노트#제목]]", "한국어 노트", None, Some("제목")),
    ];
    assert_eq!(wiki.len(), expected.len());
    for ((span, target, display, anchor), (slice, t, d, a)) in wiki.iter().zip(expected) {
        assert_eq!(&char_slice(&text, span), slice);
        assert_eq!(*target, t);
        assert_eq!(*display, d);
        assert_eq!(*anchor, a);
    }

    let embeds: Vec<_> = model
        .nodes()
        .iter()
        .filter_map(|n| match &n.kind {
            EmbedKind { target } => Some((n.span, target.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(embeds.len(), 1);
    assert_eq!(char_slice(&text, &embeds[0].0), "![[画像.png]]");
    assert_eq!(embeds[0].1, "画像.png");

    let tags: Vec<String> = model
        .nodes()
        .iter()
        .filter(|n| n.kind == TagKind)
        .map(|n| char_slice(&text, &n.span))
        .collect();
    assert_eq!(tags, vec!["#日本語タグ", "#project/進行中"]);
}
