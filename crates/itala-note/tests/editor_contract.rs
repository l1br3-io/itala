//! Editor-contract harness (M2, contract-only).
//!
//! Proves the frozen editor seam is implementable and useful by driving it
//! end-to-end over the real engine types. If the harness is awkward, the
//! contract is wrong — that is the test (SPEC-editor-contract).

use itala_note::buffer::{BufferError, DocBuffer};
use itala_note::editor::{DecorationContributor, DocHandle, EditorError, EditorSurface};
use itala_note::model::{DocumentDelta, Edit, History, Revision, Span};
use itala_note::parse::SyntaxModel;
use itala_note::render::{Decoration, DecorationKind, DecorationSet, RenderKind, RenderTree};

/// An insertion delta at `at`, computed against `rev`.
fn insertion(at: usize, text: &str, rev: Revision) -> DocumentDelta {
    DocumentDelta::new(
        rev,
        vec![Edit {
            span: Span::new(at, at).expect("tests build valid spans"),
            text: text.into(),
        }],
    )
    .expect("tests build valid batches")
}

/// The render tree of `text`, via the real parse pipeline.
fn render_tree_of(text: &str) -> RenderTree {
    let model = SyntaxModel::parse(text).expect("markdown parses");
    RenderTree::build(&model, text)
}

/// The mock editor: the shape a real shell takes over the frozen contract.
///
/// Engine truth lives behind the [`DocHandle`] (writes only as validated
/// deltas); the surface owns its undo stack ([`History`]) and its overlay
/// ([`DecorationSet`], rebased across every edit per the doc-render laws).
struct MockEditor {
    doc: Option<DocHandle>,
    history: History,
    decorations: DecorationSet,
    focused: bool,
}

impl MockEditor {
    fn new() -> Self {
        Self {
            doc: None,
            history: History::new(Revision {
                num: 0,
                checksum: [0; 32],
            }),
            decorations: DecorationSet::new(Vec::new(), 0).expect("empty set is valid"),
            focused: false,
        }
    }

    /// The open document's content (assertions read it; the harness always
    /// opens before reading).
    fn text(&self) -> String {
        self.doc
            .as_ref()
            .expect("harness opens before reading")
            .text()
    }

    /// Undoes the last edit. Undo is surface-owned: the engine just sees
    /// another validated delta. `Ok(false)` at the bottom of the stack.
    fn undo(&mut self) -> Result<bool, EditorError> {
        let Some(mut inverse) = self.history.undo() else {
            return Ok(false);
        };
        let doc = self.doc.as_mut().ok_or(EditorError::NoDocumentOpen)?;
        // Rebase the overlay across the inverse delta (expressed in the
        // current document frame) before anything mutates.
        let rebased = self
            .decorations
            .rebase(&inverse)
            .map_err(BufferError::from)?;
        // The algebra keeps the inverse's base_rev at the frame it was
        // recorded in; mapping revisions across the undo boundary is the
        // surface's job, so re-stamp to the engine's current revision.
        inverse.base_rev = doc.revision();
        doc.apply(&inverse)?;
        self.decorations = rebased;
        Ok(true)
    }
}

impl EditorSurface for MockEditor {
    fn open(&mut self, doc: DocHandle) -> Result<(), EditorError> {
        self.history = History::new(doc.revision());
        self.decorations =
            DecorationSet::new(Vec::new(), doc.len_chars()).map_err(BufferError::from)?;
        self.doc = Some(doc);
        Ok(())
    }

    fn apply_delta(&mut self, delta: &DocumentDelta) -> Result<(), EditorError> {
        let doc = self.doc.as_mut().ok_or(EditorError::NoDocumentOpen)?;
        let before = doc.text(); // undo records against the pre-state
        // Rebase-then-apply: on any error the document, history, and
        // overlay are all unchanged.
        let rebased = self.decorations.rebase(delta).map_err(BufferError::from)?;
        doc.apply(delta)?;
        // Record cannot fail after a successful apply: both validate the
        // same batch against the same content.
        self.history
            .record(delta.clone(), &before)
            .map_err(BufferError::from)?;
        self.decorations = rebased;
        Ok(())
    }

    fn decorations_mut(&mut self) -> &mut DecorationSet {
        &mut self.decorations
    }

    fn focus(&mut self) {
        self.focused = true;
    }
}

/// A contributor shaped like a real capability: underlines every wikilink
/// the render tree reports, reading the tree — never the surface.
struct WikilinkUnderliner;

impl DecorationContributor for WikilinkUnderliner {
    fn decorations_for(&self, _doc: &DocHandle, tree: &RenderTree) -> Vec<Decoration> {
        fn walk(node: &itala_note::render::RenderNode, out: &mut Vec<Decoration>) {
            if matches!(node.kind, RenderKind::WikiLink { .. }) {
                out.push(Decoration {
                    span: node.span,
                    kind: DecorationKind::Underline,
                    payload: "".into(),
                });
            }
            for child in &node.children {
                walk(child, out);
            }
        }
        let mut out = Vec::new();
        walk(tree.root(), &mut out);
        out
    }
}

#[test]
fn doc_handle_reads_engine_truth() {
    let doc = DocHandle::new(DocBuffer::new("héllo"));
    assert_eq!(doc.text(), "héllo");
    assert_eq!(doc.len_chars(), 5, "chars, not bytes");
    assert_eq!(doc.revision().num, 0);
}

#[test]
fn doc_handle_apply_advances_content_and_revision() {
    let mut doc = DocHandle::new(DocBuffer::new("ello"));
    let delta = insertion(0, "h", doc.revision());
    doc.apply(&delta).expect("fresh delta applies");
    assert_eq!(doc.text(), "hello");
    assert_eq!(doc.revision().num, 1);
}

#[test]
fn doc_handle_rejects_stale_delta() {
    let mut doc = DocHandle::new(DocBuffer::new("ello"));
    let stale = insertion(0, "h", doc.revision());

    let delta = insertion(4, "!", doc.revision());
    doc.apply(&delta).expect("fresh delta applies");

    // The stale delta names the pre-apply revision; the engine refuses it.
    assert!(matches!(
        doc.apply(&stale),
        Err(BufferError::StaleRevision { .. })
    ));
    assert_eq!(doc.text(), "ello!");
}

#[test]
fn surface_drives_open_apply_decorate_focus_through_the_contract() {
    let mut surface = MockEditor::new();
    assert!(matches!(
        surface.apply_delta(&insertion(
            0,
            "x",
            Revision {
                num: 0,
                checksum: [0; 32]
            }
        )),
        Err(EditorError::NoDocumentOpen)
    ));

    let doc = DocHandle::new(DocBuffer::new("hello world"));
    let rev = doc.revision();
    surface.open(doc).expect("opens");
    surface.focus();
    assert!(surface.focused);

    surface
        .apply_delta(&insertion(5, ",", rev))
        .expect("delta applies through the surface");
    assert_eq!(surface.text(), "hello, world");

    // Decorations flow in through the mutable overlay the contract exposes.
    *surface.decorations_mut() = DecorationSet::new(
        vec![Decoration {
            span: Span::new(0, 5).expect("valid"),
            kind: DecorationKind::Underline,
            payload: "".into(),
        }],
        surface.doc.as_ref().expect("opened").len_chars(),
    )
    .expect("in-bounds set");
    assert_eq!(surface.decorations_mut().decorations().len(), 1);
}

#[test]
fn editor_surface_is_dyn_compatible() {
    // Shells are hosted behind trait objects; the frozen shape must stay
    // dyn-compatible (no generic methods, no associated types).
    fn accepts_dyn(_: &dyn EditorSurface) {}

    let mut surface = MockEditor::new();
    surface
        .open(DocHandle::new(DocBuffer::new("doc")))
        .expect("opens");
    accepts_dyn(&surface);
}

#[test]
fn harness_drives_open_edit_decorate_undo_through_the_contract() {
    let source = "See [[target]] here.\n";
    let mut surface = MockEditor::new();
    surface
        .open(DocHandle::new(DocBuffer::new(source)))
        .expect("opens");

    // Contribute: extract the wikilink span from the render tree and
    // install it through the contract's overlay seam.
    let tree = render_tree_of(source);
    let doc = surface.doc.as_ref().expect("opened");
    let contributed = WikilinkUnderliner.decorations_for(doc, &tree);
    assert_eq!(contributed.len(), 1, "one wikilink in the source");
    let link = contributed[0].span;
    *surface.decorations_mut() =
        DecorationSet::new(contributed, doc.len_chars()).expect("in-bounds set");

    // Edit: type a prefix strictly before the wikilink.
    let doc = surface.doc.as_ref().expect("opened");
    let prefix = insertion(0, "Note: ", doc.revision());
    surface.apply_delta(&prefix).expect("applies");
    let shifted = Span::new(link.start + 6, link.end + 6).expect("valid");
    assert_eq!(
        surface.decorations_mut().decorations()[0].span,
        shifted,
        "edits before a decoration shift it (doc-render rebase law)"
    );

    // Fresh extraction from the post-edit tree agrees with the rebased
    // overlay — the rebase law, checked end-to-end.
    let after_edit = surface.text();
    let tree_after = render_tree_of(&after_edit);
    let doc = surface.doc.as_ref().expect("opened");
    let fresh = WikilinkUnderliner.decorations_for(doc, &tree_after);
    assert_eq!(fresh[0].span, shifted);

    // Edit inside the wikilink: the decoration grows to cover the typing.
    let doc = surface.doc.as_ref().expect("opened");
    let inside = insertion(shifted.start + 2, "X", doc.revision());
    surface.apply_delta(&inside).expect("applies");
    let grown = Span::new(shifted.start, shifted.end + 1).expect("valid");
    assert_eq!(
        surface.decorations_mut().decorations()[0].span,
        grown,
        "edits strictly inside a decoration grow it (doc-render rebase law)"
    );

    // Undo: content round-trips through doc-model's algebra, and the
    // overlay rebases back across the inverse delta.
    assert!(surface.undo().expect("undo works"));
    assert_eq!(surface.text(), after_edit);
    assert_eq!(surface.decorations_mut().decorations()[0].span, shifted);

    // Undo again: all the way back to the opened source and span.
    assert!(surface.undo().expect("undo works"));
    assert_eq!(surface.text(), source);
    assert_eq!(surface.decorations_mut().decorations()[0].span, link);

    // Bottom of the stack: undo reports empty-handed.
    assert!(!surface.undo().expect("undo at bottom is a no-op"));
}

#[test]
fn contract_source_carries_no_toolkit_or_platform_types() {
    // The spec's grep-verifiable criterion, automated: the editor contract
    // stays renderer-agnostic. Tokens are matched inside identifiers too
    // (camelCase, snake_case), so the file cannot even mention them.
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/editor.rs"))
        .expect("editor.rs ships with the crate");
    let banned = [
        "iced", "gpui", "tauri", "winit", "dom", "html", "css", "color",
    ];
    let hits: Vec<String> = src
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|token| banned.iter().any(|b| token.contains(b)))
        .collect();
    assert!(
        hits.is_empty(),
        "toolkit/platform identifiers in the editor contract source: {hits:?}"
    );
}
