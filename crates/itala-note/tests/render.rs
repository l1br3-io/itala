//! doc-render tests (M2): IR snapshots over the shared corpus, span laws,
//! text-synthesis shape, and the CI-safe build-budget smoke.

use std::fs;

use itala_note::model::Span;
use itala_note::parse::SyntaxModel;
use itala_note::render::{RenderKind, RenderNode, RenderTree};

/// The same fixture set as doc-parse (the shared corpus): every construct
/// the grammar + extensions produce, including multibyte content.
const FIXTURES: &[&str] = &[
    "headings",
    "emphasis",
    "code",
    "lists",
    "blockquote",
    "table",
    "links-images",
    "links-extended",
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

fn render_corpus(name: &str) -> (String, RenderTree) {
    let text = corpus(name);
    let model = SyntaxModel::parse(&text).expect("parse must produce a tree");
    (text.clone(), RenderTree::build(&model, &text))
}

/// Slices `text` by char offsets, mirroring the crate-wide coordinate system.
fn char_slice(text: &str, span: &Span) -> String {
    text.chars().skip(span.start).take(span.len()).collect()
}

/// Pre-order walk over the IR, `f` receives each node.
fn walk<'a>(node: &'a RenderNode, f: &mut impl FnMut(&'a RenderNode)) {
    f(node);
    for child in &node.children {
        walk(child, f);
    }
}

/// One snapshot per corpus fixture: the full semantic tree, reviewed in PRs.
#[test]
fn corpus_snapshots() {
    for &name in FIXTURES {
        let (_, tree) = render_corpus(name);
        insta::assert_yaml_snapshot!(name, tree);
    }
}

/// Recursive span law: every node stays within the document, and every
/// child within its parent.
fn check_spans(node: &RenderNode, total: usize, path: &str) {
    assert!(
        node.span.end <= total,
        "{path}: node {:?} ends past the document ({total} chars)",
        node.kind
    );
    for child in &node.children {
        assert!(
            child.span.start >= node.span.start && child.span.end <= node.span.end,
            "{path}: child {:?} {:?} escapes parent {:?} {:?}",
            child.kind,
            child.span,
            node.kind,
            node.span
        );
        check_spans(child, total, path);
    }
}

/// The IR's root is a Document spanning the whole source; every nested span
/// stays within its parent and within the document (valid char offsets only).
#[test]
fn all_node_spans_valid_and_nested() {
    for name in FIXTURES {
        let (text, tree) = render_corpus(name);
        let total = text.chars().count();
        let root = tree.root();
        assert!(
            matches!(root.kind, RenderKind::Document),
            "{name}: root must be Document"
        );
        assert_eq!(
            (root.span.start, root.span.end),
            (0, total),
            "{name}: Document must span the whole source"
        );
        check_spans(root, total, name);
    }
}

/// Every synthesized Text node carries exactly the source slice its span
/// addresses — the verbatim-recoverability law (multibyte included).
#[test]
fn text_nodes_slice_back_verbatim() {
    for name in FIXTURES {
        let (text, tree) = render_corpus(name);
        walk(tree.root(), &mut |node| {
            if let RenderKind::Text { content } = &node.kind {
                assert_eq!(
                    content,
                    char_slice(&text, &node.span).as_str(),
                    "{name}: Text span {:?} does not slice back to its content",
                    node.span
                );
            }
        });
    }
}

/// Shape pin: within an inline container, Text is synthesized exactly
/// between consecutive construct children; leading/trailing text stays
/// recoverable from the parent span (not duplicated into nodes).
#[test]
fn inline_text_synthesized_between_constructs() {
    let text = "Plain with *em* and `code` here.\n";
    let model = SyntaxModel::parse(text).expect("parse must produce a tree");
    let tree = RenderTree::build(&model, text);

    let paragraph = tree
        .root()
        .children
        .iter()
        .find(|n| matches!(n.kind, RenderKind::Paragraph))
        .expect("document has a paragraph");
    let kinds: Vec<&RenderKind> = paragraph.children.iter().map(|n| &n.kind).collect();
    assert!(matches!(kinds.first(), Some(RenderKind::Emphasis)));
    assert!(matches!(kinds.last(), Some(RenderKind::CodeSpan)));
    assert_eq!(
        kinds.len(),
        3,
        "emphasis, synthesized Text, code span — in span order"
    );
    match &kinds[1] {
        RenderKind::Text { content } => assert_eq!(content, " and "),
        other => panic!("expected synthesized Text between constructs, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Build budget smoke (the real budget is benched in benches/render.rs)
// ---------------------------------------------------------------------------

mod budget_smoke {
    //! CI-safe mirror of the SPEC-doc-render budget at >= 10x the bench
    //! target: build the IR for a 10 KB note < 5 ms — so 50 ms here. Only
    //! catches order-of-magnitude regressions; `cargo bench -p itala-note`
    //! measures the real number.

    use std::hint::black_box;
    use std::time::{Duration, Instant};

    use itala_note::parse::SyntaxModel;
    use itala_note::render::RenderTree;

    /// Markdown-flavored lines (two with multibyte content), repeated to
    /// ~10.6 KB — same corpus as the render benches.
    const BLOCK: &str = "\
# Heading 見出し level two

Some *emphasis*, **strong**, `code span`, and a [link](https://example.com/page).

- 項目 one with [[Wiki Target|表示]] inline
- item 두 with #tag/中 and ![[embed.png]]

> quote 引用 with more text to pad the line out nicely
";

    #[test]
    fn build_ir_10kb_within_10x_of_5ms_budget() {
        let text = BLOCK.repeat(21);
        let model = SyntaxModel::parse(&text).expect("parse must produce a tree");
        let start = Instant::now();
        let tree = RenderTree::build(&model, &text);
        let elapsed = start.elapsed();
        black_box(&tree);
        assert!(
            elapsed < Duration::from_millis(50),
            "IR build took {elapsed:?}, over 10x the 5 ms budget"
        );
    }
}
