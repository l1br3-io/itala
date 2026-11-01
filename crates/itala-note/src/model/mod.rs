//! Document revision and delta model (M2).
//!
//! Markdown on disk stays canonical (ADR-0006); revisions and deltas are
//! subordinate working representations that must always project back.
//!
//! This module is pure: no I/O, no parsing — types and the laws they obey.
//! Offsets are char offsets; spans are end-exclusive; edit batches within a
//! delta are span-ordered and non-overlapping, always.

pub mod delta;
pub mod history;
pub mod revision;

pub use delta::{DocumentDelta, Edit, Span, apply, compose, invert};
pub use history::History;
pub use revision::Revision;

use thiserror::Error as ThisError;

/// Errors raised when constructing or validating doc-model values.
///
/// Typed and `#[non_exhaustive]` so new failure modes can be added without a
/// semver break; callers must keep a `_` arm when matching exhaustively.
///
/// ```
/// use itala_note::model::{DocumentDelta, Edit, ModelError, Revision, Span};
///
/// let rev = Revision { num: 0, checksum: [0; 32] };
/// let edits = vec![
///     Edit { span: Span { start: 0, end: 5 }, text: "a".into() },
///     Edit { span: Span { start: 3, end: 6 }, text: "b".into() },
/// ];
/// assert!(matches!(
///     DocumentDelta::new(rev, edits),
///     Err(ModelError::EditsOverlap { index: 1, .. })
/// ));
/// ```
#[derive(Debug, ThisError)]
#[non_exhaustive]
pub enum ModelError {
    /// A span's start offset was past its end offset.
    #[error("invalid span: start {start} is past end {end}")]
    InvalidSpan {
        /// The offending start offset (char positions).
        start: usize,
        /// The offending end offset (char positions).
        end: usize,
    },

    /// Edits within a batch were not sorted by ascending span start.
    #[error("unordered edits: edit {index} starts at {start}, before the previous edit's span")]
    EditsOutOfOrder {
        /// Index of the offending edit within the batch.
        index: usize,
        /// Start offset of the offending edit.
        start: usize,
    },

    /// An edit's span began strictly inside the previous edit's span.
    #[error(
        "overlapping edits: edit {index} starts at {start}, inside the previous span ending at {prev_end}"
    )]
    EditsOverlap {
        /// Index of the offending edit within the batch.
        index: usize,
        /// Start offset of the offending edit.
        start: usize,
        /// End offset of the previous edit's span.
        prev_end: usize,
    },

    /// An edit's span extended past the end of the content it was applied to.
    #[error("span end {span_end} is past the end of the {char_len}-char content")]
    SpanOutOfBounds {
        /// The offending span end (char position).
        span_end: usize,
        /// The char length of the content being edited.
        char_len: usize,
    },
}
