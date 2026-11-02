//! Editor-contract harness (M2, contract-only).
//!
//! Proves the frozen editor seam is implementable and useful by driving it
//! end-to-end over the real engine types. If the harness is awkward, the
//! contract is wrong — that is the test (SPEC-editor-contract).

use itala_note::buffer::{BufferError, DocBuffer};
use itala_note::editor::{DocHandle, EditorError, EditorSurface};
use itala_note::model::{DocumentDelta, Edit, Revision, Span};
use itala_note::render::{Decoration, DecorationKind, DecorationSet};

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

/// A minimal surface for the EC-1 contract checks: opens a document,
/// submits deltas through the engine write protocol, owns its overlay.
struct Blank {
    doc: Option<DocHandle>,
    decorations: DecorationSet,
    focused: bool,
}

impl Blank {
    fn new() -> Self {
        Self {
            doc: None,
            decorations: DecorationSet::new(Vec::new(), 0).expect("empty set is valid"),
            focused: false,
        }
    }
}

impl EditorSurface for Blank {
    fn open(&mut self, doc: DocHandle) -> Result<(), EditorError> {
        self.doc = Some(doc);
        Ok(())
    }

    fn apply_delta(&mut self, delta: &DocumentDelta) -> Result<(), EditorError> {
        let doc = self.doc.as_mut().ok_or(EditorError::NoDocumentOpen)?;
        doc.apply(delta)?;
        Ok(())
    }

    fn decorations_mut(&mut self) -> &mut DecorationSet {
        &mut self.decorations
    }

    fn focus(&mut self) {
        self.focused = true;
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
    let mut surface = Blank::new();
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
    assert_eq!(surface.doc.as_ref().expect("opened").text(), "hello, world");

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

    let mut surface = Blank::new();
    surface
        .open(DocHandle::new(DocBuffer::new("doc")))
        .expect("opens");
    accepts_dyn(&surface);
}
