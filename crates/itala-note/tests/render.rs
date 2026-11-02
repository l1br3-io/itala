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

// ---------------------------------------------------------------------------
// DR-2: Decoration model — laws + rebase semantics
// ---------------------------------------------------------------------------

mod decoration {
    use itala_note::model::{DocumentDelta, Edit, Revision, Span};
    use itala_note::render::{Decoration, DecorationKind, DecorationSet};
    use proptest::prelude::*;

    const fn rev() -> Revision {
        Revision {
            num: 1,
            checksum: [0; 32],
        }
    }

    fn edit(start: usize, end: usize, text: &str) -> Edit {
        Edit {
            span: Span::new(start, end).expect("tests build valid spans"),
            text: text.into(),
        }
    }

    fn underline(start: usize, end: usize) -> Decoration {
        Decoration {
            span: Span::new(start, end).expect("tests build valid spans"),
            kind: DecorationKind::Underline,
            payload: "p".into(),
        }
    }

    /// Construction sorts by span start and keeps every span in-bounds.
    #[test]
    fn new_sorts_by_span_and_enforces_bounds() {
        let set =
            DecorationSet::new(vec![underline(10, 12), underline(0, 3)], 20).expect("constructs");
        let starts: Vec<usize> = set.decorations().iter().map(|d| d.span.start).collect();
        assert_eq!(starts, vec![0, 10]);
        assert_eq!(set.char_len(), 20);

        assert!(
            DecorationSet::new(vec![underline(10, 25)], 20).is_err(),
            "a span ending past the buffer must be rejected"
        );
    }

    /// Inverted spans are rejected too: `Span`'s fields are public, so
    /// literal construction bypasses [`Span::new`], and the set's own
    /// re-validation is what keeps `rebase`'s monotonicity argument
    /// sound (a set carrying `start > end` could rebase into garbage).
    #[test]
    fn new_rejects_inverted_span() {
        let inverted = Decoration {
            span: Span { start: 9, end: 3 },
            kind: DecorationKind::Underline,
            payload: "p".into(),
        };
        assert!(
            DecorationSet::new(vec![inverted], 20).is_err(),
            "an inverted span must be rejected, not stored"
        );
    }

    /// An edit strictly inside a decoration grows it to cover the typed
    /// text — decorations survive typing in their interior.
    #[test]
    fn insertion_inside_decoration_grows_it() {
        let set = DecorationSet::new(vec![underline(5, 10)], 20).expect("constructs");
        let delta = DocumentDelta::new(rev(), vec![edit(7, 7, "abc")]).expect("valid delta");
        let out = set.rebase(&delta).expect("rebase succeeds");
        assert_eq!(out.char_len(), 23);
        assert_eq!(out.decorations().len(), 1);
        assert_eq!(
            out.decorations()[0].span,
            Span::new(5, 13).expect("grew by 3")
        );
    }

    /// An edit before a decoration shifts it; an edit after it does not.
    #[test]
    fn edits_before_shift_and_edits_after_do_not() {
        let set = DecorationSet::new(vec![underline(10, 15)], 20).expect("constructs");
        let before = DocumentDelta::new(rev(), vec![edit(0, 0, "xyz")]).expect("valid delta");
        let shifted = set.rebase(&before).expect("rebase succeeds");
        assert_eq!(
            shifted.decorations()[0].span,
            Span::new(13, 18).expect("shifted by +3")
        );

        let after = DocumentDelta::new(rev(), vec![edit(17, 18, "k")]).expect("valid delta");
        let unshifted = set.rebase(&after).expect("rebase succeeds");
        assert_eq!(
            unshifted.decorations()[0].span,
            Span::new(10, 15).expect("unchanged"),
            "an edit after the decoration must not move it"
        );
    }

    /// A deletion that erases a decoration's entire span drops it; one that
    /// eats only the tail shrinks it.
    #[test]
    fn deletion_covering_decoration_drops_it_and_partial_shrinks_it() {
        let set = DecorationSet::new(vec![underline(4, 8)], 20).expect("constructs");

        let full = DocumentDelta::new(rev(), vec![edit(3, 9, "")]).expect("valid delta");
        let dropped = set.rebase(&full).expect("rebase succeeds");
        assert!(
            dropped.decorations().is_empty(),
            "a fully deleted decoration must not survive"
        );

        let partial = DocumentDelta::new(rev(), vec![edit(6, 12, "")]).expect("valid delta");
        let shrunk = set.rebase(&partial).expect("rebase succeeds");
        assert_eq!(
            shrunk.decorations()[0].span,
            Span::new(4, 6).expect("shrunk to its surviving prefix")
        );
    }

    /// Insertion-point decorations (empty spans) survive edits as empty
    /// spans — they mark positions, not content.
    #[test]
    fn insertion_point_decorations_survive() {
        let set = DecorationSet::new(
            vec![Decoration {
                span: Span::new(6, 6).expect("tests build valid spans"),
                kind: DecorationKind::Ghost {
                    hint: "hint".into(),
                },
                payload: "p".into(),
            }],
            20,
        )
        .expect("constructs");
        let delta = DocumentDelta::new(rev(), vec![edit(4, 4, "ab")]).expect("valid delta");
        let out = set.rebase(&delta).expect("rebase succeeds");
        assert_eq!(out.decorations().len(), 1);
        assert_eq!(
            out.decorations()[0].span,
            Span::new(8, 8).expect("empty span shifted by +2")
        );
        assert_eq!(
            out.decorations()[0].kind,
            DecorationKind::Ghost {
                hint: "hint".into()
            }
        );
    }

    /// A multi-edit batch shifts each decoration by the net delta of the
    /// edits before it (all edits live in base-document coordinates).
    #[test]
    fn multi_edit_batches_shift_by_net_delta_before() {
        let set = DecorationSet::new(vec![underline(20, 25)], 40).expect("constructs");
        // -4 chars at 0..4, +2 at 10..10: the decoration at 20..25 shifts by -2.
        let delta =
            DocumentDelta::new(rev(), vec![edit(0, 4, ""), edit(10, 10, "ab")]).expect("valid");
        let out = set.rebase(&delta).expect("rebase succeeds");
        assert_eq!(
            out.decorations()[0].span,
            Span::new(18, 23).expect("shifted by net -2")
        );
    }

    /// Rebase re-validates its delta: edits past the buffer are rejected.
    #[test]
    fn rebase_rejects_out_of_bounds_delta() {
        let set = DecorationSet::new(vec![underline(0, 4)], 10).expect("constructs");
        let delta = DocumentDelta::new(rev(), vec![edit(11, 12, "x")]).expect("valid batch");
        assert!(set.rebase(&delta).is_err(), "edit past char_len must fail");
    }

    // -------------------------------------------------------------------------
    // Laws, proptest (>= 256 cases)
    // -------------------------------------------------------------------------

    /// Materializes in-bounds decorations against a buffer of `char_len`.
    fn materialize_decorations(
        char_len: usize,
        recipes: Vec<(u32, u32, u8, String)>,
    ) -> Vec<Decoration> {
        recipes
            .into_iter()
            .map(|(ratio, len, kind, payload)| {
                let start =
                    usize::try_from(u64::from(ratio) * char_len as u64 / u64::from(u32::MAX))
                        .expect("index into a buffer this small");
                let end = (start + len as usize).min(char_len);
                let kind = match kind {
                    0 => DecorationKind::Underline,
                    1 => DecorationKind::Ghost { hint: "h".into() },
                    2 => DecorationKind::Chip,
                    _ => DecorationKind::Fold,
                };
                Decoration {
                    span: Span::new(start, end).expect("in-bounds by construction"),
                    kind,
                    payload: payload.into(),
                }
            })
            .collect()
    }

    /// Materializes span-ordered, non-overlapping, in-bounds edits.
    fn materialize_edits(char_len: usize, recipes: &[(u32, u32, String)]) -> Vec<Edit> {
        let mut edits: Vec<Edit> = recipes
            .iter()
            .map(|(ratio, len, repl)| {
                let start =
                    usize::try_from(u64::from(*ratio) * char_len as u64 / u64::from(u32::MAX))
                        .expect("index into a buffer this small");
                let end = (start + usize::try_from(*len).expect("len fits usize")).min(char_len);
                edit(start, end, repl)
            })
            .collect();
        edits.sort_by_key(|e| e.span.start);
        let mut out = Vec::new();
        let mut last_end = 0;
        for e in edits {
            if e.span.start >= last_end {
                last_end = e.span.end;
                out.push(e);
            }
        }
        out
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn decoration_laws_hold_across_edit_sequences(
            text in "[a-z \n]{50,400}",
            decoration_recipes in prop::collection::vec(
                (any::<u32>(), 0u32..8, 0u8..4, "[a-z]{0,4}"), 0..=12),
            batches in prop::collection::vec(
                prop::collection::vec((any::<u32>(), 0u32..6, "[a-z文]{0,6}"), 1..=3), 1..=4),
        ) {
            let mut current = text;
            let mut set = DecorationSet::new(
                materialize_decorations(current.chars().count(), decoration_recipes),
                current.chars().count(),
            ).expect("in-bounds by construction");

            // Laws on construction: span-sorted, never out of bounds.
            prop_assert!(set.decorations().windows(2).all(|w| w[0].span.start <= w[1].span.start));
            prop_assert!(set.decorations().iter().all(|d| d.span.end <= set.char_len()));

            for batch in &batches {
                let n = current.chars().count();
                let edits = materialize_edits(n, batch);
                if edits.is_empty() {
                    continue;
                }
                let delta = DocumentDelta::new(rev(), edits).expect("sorted, non-overlapping");
                let next_text = itala_note::model::apply(&delta, &current).expect("apply oracle");
                let before = set.clone();
                let out = set.rebase(&delta).expect("in-bounds delta");

                // Law: deterministic — same inputs, same outputs.
                let redone = before.rebase(&delta).expect("rebase succeeds");
                prop_assert_eq!(out.decorations(), redone.decorations());
                // Law: still span-sorted.
                prop_assert!(out.decorations().windows(2).all(|w| w[0].span.start <= w[1].span.start));
                // Law: never references spans outside the new buffer, whose
                // length matches the doc-model apply oracle.
                prop_assert_eq!(out.char_len(), next_text.chars().count());
                prop_assert!(out.decorations().iter().all(|d| d.span.end <= out.char_len()));

                // Oracle: decorations entirely before all edits survive
                // unchanged; ones entirely after all edits shift by the net.
                let first_start = delta.edits[0].span.start;
                let last_end = delta.edits.last().expect("non-empty").span.end;
                let net: isize = delta.edits.iter()
                    .map(|e| e.text.chars().count().cast_signed() - e.span.len().cast_signed())
                    .sum();
                for old in before.decorations() {
                    if old.span.end <= first_start {
                        prop_assert!(
                            out.decorations().iter().any(|d| d.span == old.span && d.kind == old.kind && d.payload == old.payload),
                            "decoration before all edits must survive unchanged: {old:?}"
                        );
                    } else if old.span.start > last_end {
                        // Strictly after: a decoration starting exactly at an
                        // insertion point stays before the inserted text.
                        let shifted = Span {
                            start: (old.span.start.cast_signed() + net).max(0).cast_unsigned(),
                            end: (old.span.end.cast_signed() + net).max(0).cast_unsigned(),
                        };
                        prop_assert!(
                            out.decorations().iter().any(|d| d.span == shifted && d.kind == old.kind && d.payload == old.payload),
                            "decoration after all edits must survive shifted by net {net}: {old:?}"
                        );
                    }
                }

                set = out;
                current = next_text;
            }
        }
    }

    // -------------------------------------------------------------------------
    // Rebase budget smoke (real budget benched in benches/render.rs)
    // -------------------------------------------------------------------------

    mod budget_smoke {
        //! CI-safe mirror at >= 10x the bench target: rebase a ~165-entry
        //! decoration set on a 1-char edit < 1 ms — so 10 ms here.

        use std::hint::black_box;
        use std::time::{Duration, Instant};

        use super::super::render_corpus;
        use itala_note::model::{DocumentDelta, Edit, Revision, Span};
        use itala_note::render::{Decoration, DecorationKind, DecorationSet};

        #[test]
        fn rebase_1char_within_10x_of_1ms_budget() {
            let (text, _) = render_corpus("multibyte");
            let n = text.chars().count();
            let decorations: Vec<Decoration> = (0..n)
                .step_by(64)
                .map(|i| Decoration {
                    span: Span::new(i, (i + 16).min(n)).expect("in-bounds by construction"),
                    kind: DecorationKind::Underline,
                    payload: "p".into(),
                })
                .collect();
            let set = DecorationSet::new(decorations, n).expect("in-bounds by construction");
            let mid = n / 2;
            let delta = DocumentDelta::new(
                Revision {
                    num: 0,
                    checksum: [0; 32],
                },
                vec![Edit {
                    span: Span::new(mid, mid).expect("in-bounds by construction"),
                    text: "x".into(),
                }],
            )
            .expect("valid batch");

            let start = Instant::now();
            for _ in 0..10 {
                black_box(set.rebase(&delta).expect("in-bounds delta"));
            }
            let per = start.elapsed() / 10;
            assert!(
                per < Duration::from_millis(10),
                "rebase took {per:?}, over 10x the 1 ms budget"
            );
        }
    }
}
