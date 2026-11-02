//! Editor plugin seam (M2, contract-only).
//!
//! Modeled on the state/view/extension split that proved itself in
//! CodeMirror-class editors (research §A): the engine owns document truth;
//! the surface owns presentation and input; contributors overlay
//! decorations without touching either.
//!
//! Ownership, frozen here so every implementor keeps the same shape:
//!
//! - **The engine owns document truth.** A surface never edits a document
//!   in place: it receives a [`DocHandle`] in [`EditorSurface::open`] and
//!   submits every mutation as a validated [`DocumentDelta`] through
//!   [`DocHandle::apply`]. Revision checks are the engine's concurrency
//!   defense — a delta naming the wrong base revision is rejected, never
//!   merged. That defense presumes **one live handle per open document**:
//!   a cloned handle is an independent fork whose edits diverge from the
//!   original with no detection, which is why [`DocHandle`] is not
//!   `Clone` (sharing a handle means `Arc<DocHandle>` at the surface, an
//!   explicit decision rather than a silent fork).
//! - **The surface owns the undo stack.** Undo history is surface-local
//!   presentation state ([`History`](crate::model::History)); it never
//!   reaches the engine. The undo recipe, in full — the algebra keeps an
//!   inverse delta in the frame it was recorded in, so a naive apply
//!   fails the revision check:
//!   1. take the inverse from [`History::undo`](crate::model::History::undo);
//!   2. rebase the decoration overlay across it *before* anything mutates;
//!   3. re-stamp the inverse's `base_rev` to the engine's current revision;
//!   4. apply it through [`DocHandle::apply`] like any other delta.
//!
//!   Redo is symmetric. The mock-editor harness exercises exactly this
//!   sequence; a naive `apply(&inverse)` is a contract violation.
//! - **Contributors overlay decorations without touching either.**
//!   Decoration contribution reads the handle and the render tree; it
//!   never mutates the document or the surface.
//!
//! Methods are synchronous by design (ARCHITECTURE §6.4: keystroke
//! handling stays off async plumbing); revisit only when a real toolkit
//! implements the trait at MVP-β. No implementation ships in M2 — these
//! types are the contract shells implement against, and they never leak
//! toolkit or platform types; the harness's purity test enforces that by
//! grep.

use thiserror::Error as ThisError;

use crate::buffer::{BufferError, DocBuffer};
use crate::model::{DocumentDelta, Revision};
use crate::render::{Decoration, DecorationSet, RenderTree};

/// Errors raised when driving a surface through this contract.
///
/// Typed and `#[non_exhaustive]` so new failure modes can be added without
/// a semver break; callers must keep a `_` arm when matching exhaustively.
#[derive(Debug, ThisError)]
#[non_exhaustive]
pub enum EditorError {
    /// The surface was asked to edit or present before
    /// [`EditorSurface::open`] gave it a document.
    #[error("no document is open")]
    NoDocumentOpen,

    /// The engine rejected the edit: the delta's base revision diverged
    /// from the document, or the edit batch was invalid or out of bounds.
    /// The document is unchanged.
    #[error("engine rejected the edit: {0}")]
    Engine(#[from] BufferError),
}

/// The surface's handle onto an engine-owned document.
///
/// Reads content and revision; the only write path is
/// [`DocHandle::apply`], the engine's delta protocol — whole-batch
/// validated and revision-checked, so a rejected delta never mutates the
/// document. Constructed by the engine side (the host wiring buffer,
/// parser, and renderer together) and handed to a surface in
/// [`EditorSurface::open`]; surfaces never build one from raw content
/// themselves.
///
/// # Example
///
/// ```
/// use itala_note::buffer::DocBuffer;
/// use itala_note::editor::DocHandle;
/// use itala_note::model::{DocumentDelta, Edit, Span};
///
/// let mut doc = DocHandle::new(DocBuffer::new("ello"));
/// let delta = DocumentDelta::new(
///     doc.revision(),
///     vec![Edit { span: Span::new(0, 0).expect("valid"), text: "h".into() }],
/// )
/// .expect("valid batch");
///
/// doc.apply(&delta).expect("fresh delta applies");
/// assert_eq!(doc.text(), "hello");
/// assert_eq!(doc.revision().num, 1);
/// ```
/// Deliberately not `Clone`: a clone would fork document truth — two
/// handles accepting same-base deltas and diverging undetected —
/// defeating the revision defense the ownership docs describe. See the
/// module docs; share via `Arc<DocHandle>` when a surface needs aliasing.
#[derive(Debug)]
pub struct DocHandle {
    /// The engine document this handle reads. Wrapped, not aliased: the
    /// narrow method surface below is the whole handle API.
    buffer: DocBuffer,
}

impl DocHandle {
    /// Wraps an engine document as the handle to hand a surface in
    /// [`EditorSurface::open`].
    #[must_use]
    pub const fn new(buffer: DocBuffer) -> Self {
        Self { buffer }
    }

    /// The revision of the content currently held.
    #[must_use]
    pub const fn revision(&self) -> Revision {
        self.buffer.revision()
    }

    /// Number of chars in the document (never bytes).
    #[must_use]
    pub fn len_chars(&self) -> usize {
        self.buffer.len_chars()
    }

    /// The full content as an owned string.
    ///
    /// Copies the whole document; persistence paths and tests use this.
    #[must_use]
    pub fn text(&self) -> String {
        self.buffer.text()
    }

    /// Applies `delta` through the engine write protocol.
    ///
    /// The batch is validated whole before any edit lands, and the delta's
    /// base revision must equal the current one, so concurrent-looking
    /// writers are detected and rejected with the document untouched.
    ///
    /// # Errors
    ///
    /// [`BufferError::StaleRevision`] when the delta was computed against
    /// other content; [`BufferError::Invalid`] when the batch is
    /// structurally invalid or a span ends past the content.
    pub fn apply(&mut self, delta: &DocumentDelta) -> Result<Revision, BufferError> {
        self.buffer.apply(delta)
    }
}

/// The editor surface shells implement — MVP-β desktop first, a TUI later.
///
/// The surface owns presentation and input: it shows the document it
/// opened, turns user edits into [`DocumentDelta`]s, keeps its own undo
/// stack ([`History`](crate::model::History)), and exposes its decoration
/// overlay for hosts and contributors to extend. It stays dyn-compatible
/// so a host can hold `Box<dyn EditorSurface>`.
///
/// No implementation ships in M2; the mock-editor harness in
/// `tests/editor_contract.rs` proves the shape is implementable.
///
/// # Example
///
/// ```
/// use itala_note::buffer::DocBuffer;
/// use itala_note::editor::{DocHandle, EditorError, EditorSurface};
/// use itala_note::model::DocumentDelta;
/// use itala_note::render::DecorationSet;
///
/// /// A minimal surface: opens, echoes deltas into the handle, owns its
/// /// overlay.
/// struct Echo {
///     doc: Option<DocHandle>,
///     decorations: DecorationSet,
/// }
///
/// impl EditorSurface for Echo {
///     fn open(&mut self, doc: DocHandle) -> Result<(), EditorError> {
///         self.doc = Some(doc);
///         Ok(())
///     }
///
///     fn apply_delta(&mut self, delta: &DocumentDelta) -> Result<(), EditorError> {
///         let doc = self.doc.as_mut().ok_or(EditorError::NoDocumentOpen)?;
///         doc.apply(delta)?;
///         Ok(())
///     }
///
///     fn decorations_mut(&mut self) -> &mut DecorationSet {
///         &mut self.decorations
///     }
///
///     fn focus(&mut self) {}
/// }
///
/// let mut surface = Echo {
///     doc: None,
///     decorations: DecorationSet::new(Vec::new(), 0).expect("empty set is valid"),
/// };
/// surface
///     .open(DocHandle::new(DocBuffer::new("hello")))
///     .expect("opens");
/// assert_eq!(surface.doc.as_ref().expect("opened").text(), "hello");
/// ```
pub trait EditorSurface {
    /// Opens `doc` as the surface's document.
    ///
    /// Reopening replaces the current document and resets surface-local
    /// state (undo stack, decorations) — a surface presents exactly one
    /// document at a time.
    ///
    /// # Errors
    ///
    /// When the surface cannot present the document (unsupported shape,
    /// exhausted resources, …).
    fn open(&mut self, doc: DocHandle) -> Result<(), EditorError>;

    /// Submits `delta` to the open document through the engine write
    /// protocol.
    ///
    /// The engine applies the batch atomically — revision-checked,
    /// whole-batch validated — so an error leaves the document unchanged.
    /// Implementations keep their [`DecorationSet`] addressed to the new
    /// content (rebase per the doc-render laws) so overlays survive the
    /// edit.
    ///
    /// # Errors
    ///
    /// [`EditorError::NoDocumentOpen`] before [`EditorSurface::open`];
    /// [`EditorError::Engine`] when the engine rejects the delta.
    fn apply_delta(&mut self, delta: &DocumentDelta) -> Result<(), EditorError>;

    /// The surface's decoration overlay, mutable.
    ///
    /// Hosts and contributors add overlays through this seam; decorations
    /// address the open document by char span, and implementations keep
    /// them valid across edits (see [`EditorSurface::apply_delta`]).
    fn decorations_mut(&mut self) -> &mut DecorationSet;

    /// Input-focus notification.
    ///
    /// Presentation-only: the surface should take keyboard focus. No
    /// document effect.
    fn focus(&mut self);
}

/// How other capabilities extend the editor without reaching into it —
/// the `registerEditorExtension` analog.
///
/// A contributor computes overlays from the document handle and the
/// semantic render tree, read-only: it never mutates the document, the
/// surface, or the undo stack. Hosts gather contributions and install
/// them through [`EditorSurface::decorations_mut`]. Surfaced through
/// `itala-plugin-api` at M5, when the Renderer/Editor plugin surfaces
/// open — the trait itself is frozen here.
///
/// # Example
///
/// ```
/// use itala_note::buffer::DocBuffer;
/// use itala_note::editor::{DecorationContributor, DocHandle};
/// use itala_note::parse::SyntaxModel;
/// use itala_note::render::{
///     Decoration, DecorationKind, RenderKind, RenderNode, RenderTree,
/// };
///
/// /// Underlines the document's emphasized spans, as a spell-checker
/// /// or lint capability might.
/// struct EmphasisMarker;
///
/// impl DecorationContributor for EmphasisMarker {
///     fn decorations_for(&self, _doc: &DocHandle, tree: &RenderTree) -> Vec<Decoration> {
///         tree.root()
///             .children
///             .iter()
///             .flat_map(|block| &block.children)
///             .filter(|node| matches!(node.kind, RenderKind::Emphasis))
///             .map(|node: &RenderNode| Decoration {
///                 span: node.span,
///                 kind: DecorationKind::Underline,
///                 payload: "".into(),
///             })
///             .collect()
///     }
/// }
///
/// let text = "plain and *emphasized* text";
/// let model = SyntaxModel::parse(text).expect("parses");
/// let tree = RenderTree::build(&model, text);
/// let doc = DocHandle::new(DocBuffer::new(text));
///
/// let overlays = EmphasisMarker.decorations_for(&doc, &tree);
/// assert_eq!(overlays.len(), 1);
/// assert_eq!(doc.text().chars().skip(overlays[0].span.start).take(overlays[0].span.len()).collect::<String>(), "*emphasized*");
/// ```
pub trait DecorationContributor {
    /// The decorations this contributor overlays for `doc`, given the
    /// render tree of its current content.
    ///
    /// Contributions are pure reads: same document and tree, same
    /// decorations. Spans address `doc` by char offset and must stay
    /// within [`DocHandle::len_chars`]; hosts validate when installing the
    /// resulting [`DecorationSet`].
    fn decorations_for(&self, doc: &DocHandle, tree: &RenderTree) -> Vec<Decoration>;
}
