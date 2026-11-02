//! Rope-backed document buffer (M2 hot path).
//!
//! Synchronous and allocation-light by design (ARCHITECTURE §6.4): the
//! buffer applies [`DocumentDelta`]s over a [`ropey::Rope`] without ever
//! touching the event bus, so keystroke handling stays inside this module.
//!
//! Correctness is defined by oracle, not by assertion: for any delta
//! sequence, applying it to a [`DocBuffer`] yields the same content as the
//! model's naive string application ([`crate::model::apply`]). The rope is
//! an optimization of those semantics, never a second semantics.
//!
//! Offsets are char offsets everywhere; byte conversion happens at the
//! parse boundary (doc-parse), never here.

use ropey::Rope;
use thiserror::Error as ThisError;

use crate::model::delta::{ensure_in_bounds, validate_edits};
use crate::model::{DocumentDelta, ModelError, Revision};

/// Errors raised when applying a delta to a [`DocBuffer`].
///
/// Typed and `#[non_exhaustive]` so new failure modes can be added without
/// a semver break. A failed apply never mutates the buffer: the whole batch
/// is validated before the first rope edit.
#[derive(Debug, ThisError)]
#[non_exhaustive]
pub enum BufferError {
    /// The delta's `base_rev` is not the buffer's current revision: the
    /// delta was computed against other content (stale, diverged, or from
    /// the future). Rebuild the delta from [`DocBuffer::revision`].
    #[error("stale base revision {base:?}: buffer is at {current:?}")]
    StaleRevision {
        /// The revision the delta was computed against.
        base: Revision,
        /// The buffer's current revision.
        current: Revision,
    },

    /// The edit batch is structurally invalid (inverted, unordered, or
    /// overlapping spans) or a span ends past the current content.
    #[error(transparent)]
    Invalid(#[from] ModelError),
}

/// The hot-path text storage for the document engine: a [`ropey::Rope`]
/// plus the [`Revision`] it currently holds.
///
/// The rope makes single edits cheap on large documents; the revision makes
/// concurrent-looking writers detectable — every delta must name the
/// revision it was computed against, and anything else is
/// [`BufferError::StaleRevision`].
///
/// # Example
///
/// ```
/// use itala_note::buffer::DocBuffer;
/// use itala_note::model::{DocumentDelta, Edit, Span};
///
/// let mut buffer = DocBuffer::new("ello");
/// let delta = DocumentDelta::new(
///     buffer.revision(),
///     vec![Edit { span: Span::new(0, 0).expect("valid"), text: "h".into() }],
/// )
/// .expect("valid batch");
///
/// let rev = buffer.apply(&delta).expect("applies");
/// assert_eq!(rev.num, 1);
/// assert_eq!(buffer.text(), "hello");
/// ```
#[derive(Debug, Clone)]
pub struct DocBuffer {
    /// The rope holding the content; all offsets into it are char offsets.
    rope: Rope,
    /// The revision of the content currently held by the rope.
    rev: Revision,
}

impl DocBuffer {
    /// Creates a buffer holding `text` at revision 0.
    ///
    /// The initial checksum is the BLAKE3 hash of `text` (the [`Revision`]
    /// contract). Applies advance only the counter and carry the checksum
    /// unchanged — persistence boundaries refresh it, the same convention
    /// [`crate::model::History`] keeps.
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
            rev: Revision {
                num: 0,
                checksum: blake3::hash(text.as_bytes()).into(),
            },
        }
    }

    /// Number of chars in the buffer (never bytes).
    #[must_use]
    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    /// The buffer's current revision.
    #[must_use]
    pub const fn revision(&self) -> Revision {
        self.rev
    }

    /// The full content as an owned string.
    ///
    /// Copies the whole document; persistence paths and tests use this.
    /// Hot consumers (parser, renderer) read chunk-wise rather than
    /// materializing the document.
    #[must_use]
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// Applies `delta` to the buffer, returning the new revision.
    ///
    /// The batch's spans are validated in char offsets against the current
    /// content before any edit lands, so an error leaves the buffer exactly
    /// as it was. Edits apply back-to-front — the batch is span-ordered, so
    /// earlier offsets stay valid while later edits land first. The
    /// revision advances exactly once per applied delta, empty batches
    /// included.
    ///
    /// # Errors
    ///
    /// - [`BufferError::StaleRevision`] when `delta.base_rev` does not
    ///   equal the current revision
    /// - [`BufferError::Invalid`] when the batch is structurally invalid or
    ///   a span ends past the current content
    ///
    /// # Panics
    ///
    /// Never: every edit is validated before the rope is touched.
    pub fn apply(&mut self, delta: &DocumentDelta) -> Result<Revision, BufferError> {
        if delta.base_rev != self.rev {
            return Err(BufferError::StaleRevision {
                base: delta.base_rev,
                current: self.rev,
            });
        }
        validate_edits(&delta.edits)?;
        ensure_in_bounds(&delta.edits, self.rope.len_chars())?;

        // Back-to-front: later spans land first, so every span's offsets
        // are still valid when its turn comes. At equal positions this also
        // reproduces the model's left-to-right insertion order.
        for edit in delta.edits.iter().rev() {
            if !edit.span.is_empty() {
                self.rope.remove(edit.span.start..edit.span.end);
            }
            if !edit.text.is_empty() {
                self.rope.insert(edit.span.start, &edit.text);
            }
        }

        self.rev.num = self.rev.num.saturating_add(1);
        Ok(self.rev)
    }
}
