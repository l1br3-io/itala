//! Spans, edits, and document deltas (M2 doc-model).

use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

use crate::model::{ModelError, Revision};

/// A contiguous region of a document in char offsets, end-exclusive:
/// `[start, end)`.
///
/// Offsets count `char`s (never bytes). An empty span (`start == end`) is a
/// pure insertion point. The model validates spans at every constructor
/// that consumes them; [`Span::new`] is the checked way to build one.
///
/// # Example
///
/// ```
/// use itala_note::model::Span;
///
/// let span = Span::new(2, 5).expect("well-formed");
/// assert_eq!(span.len(), 3);
/// assert!(!span.is_empty());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Span {
    /// First char offset covered (inclusive).
    pub start: usize,
    /// One past the last char offset covered (exclusive).
    pub end: usize,
}

impl Span {
    /// Creates a span over `[start, end)`, rejecting `start > end`.
    ///
    /// # Errors
    ///
    /// [`ModelError::InvalidSpan`] when `start` lies past `end`.
    pub const fn new(start: usize, end: usize) -> Result<Self, ModelError> {
        if start > end {
            Err(ModelError::InvalidSpan { start, end })
        } else {
            Ok(Self { start, end })
        }
    }

    /// Number of chars the span covers.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.end - self.start
    }

    /// Whether the span covers no chars — a pure insertion point.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

/// A contiguous replacement in char offsets, end-exclusive.
///
/// # Example
///
/// ```
/// use itala_note::model::{Edit, Span};
///
/// // Empty span: pure insertion at offset 3.
/// let insert = Edit { span: Span::new(3, 3).unwrap(), text: "hello".into() };
/// assert!(insert.span.is_empty());
///
/// // Empty text: pure deletion of chars 0..5.
/// let delete = Edit { span: Span::new(0, 5).unwrap(), text: "".into() };
/// assert!(delete.text.is_empty());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Edit {
    /// Span being replaced; empty span = pure insertion.
    pub span: Span,
    /// Replacement text; empty = pure deletion.
    pub text: SmolStr,
}

/// A delta applies a batch of non-overlapping edits at a base revision.
///
/// Edits are ordered by ascending span start and non-overlapping: every
/// edit's span starts at or after the previous edit's span ends. The
/// validating constructor enforces both; edits are public data, so
/// hand-built deltas bypassing [`DocumentDelta::new`] are re-validated
/// wherever they are consumed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DocumentDelta {
    /// Revision this delta was computed against.
    pub base_rev: Revision,
    /// Edits, ordered by span, non-overlapping.
    pub edits: Vec<Edit>,
}

impl DocumentDelta {
    /// Creates a delta, validating every span and the batch ordering.
    ///
    /// # Errors
    ///
    /// - [`ModelError::InvalidSpan`] if any span has `start > end`
    /// - [`ModelError::EditsOutOfOrder`] if an edit starts before the
    ///   previous edit's span
    /// - [`ModelError::EditsOverlap`] if an edit starts strictly inside the
    ///   previous edit's span
    ///
    /// # Example
    ///
    /// Adjacent spans (`prev.end == next.start`) are fine:
    ///
    /// ```
    /// use itala_note::model::{DocumentDelta, Edit, Revision, Span};
    ///
    /// let rev = Revision { num: 0, checksum: [0; 32] };
    /// let edits = vec![
    ///     Edit { span: Span::new(0, 2).unwrap(), text: "ab".into() },
    ///     Edit { span: Span::new(2, 4).unwrap(), text: "cd".into() },
    /// ];
    /// assert!(DocumentDelta::new(rev, edits).is_ok());
    /// ```
    pub fn new(base_rev: Revision, edits: Vec<Edit>) -> Result<Self, ModelError> {
        validate_edits(&edits)?;
        Ok(Self { base_rev, edits })
    }
}

/// Checks the batch invariants: well-formed spans, ascending starts,
/// non-overlap (`prev.end <= next.start`).
fn validate_edits(edits: &[Edit]) -> Result<(), ModelError> {
    let mut prev: Option<(usize, usize)> = None;
    for (index, edit) in edits.iter().enumerate() {
        let (start, end) = (edit.span.start, edit.span.end);
        if start > end {
            return Err(ModelError::InvalidSpan { start, end });
        }
        if let Some((prev_start, prev_end)) = prev {
            if start < prev_start {
                return Err(ModelError::EditsOutOfOrder { index, start });
            }
            if start < prev_end {
                return Err(ModelError::EditsOverlap {
                    index,
                    start,
                    prev_end,
                });
            }
        }
        prev = Some((start, end));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rev() -> Revision {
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

    #[test]
    fn span_new_rejects_inverted_span() {
        assert!(matches!(
            Span::new(5, 3),
            Err(ModelError::InvalidSpan { start: 5, end: 3 })
        ));
    }

    #[test]
    fn delta_rejects_unordered_edits() {
        let edits = vec![edit(10, 12, ""), edit(5, 7, "")];
        assert!(matches!(
            DocumentDelta::new(rev(), edits),
            Err(ModelError::EditsOutOfOrder { index: 1, start: 5 })
        ));
    }

    #[test]
    fn delta_rejects_overlapping_edits() {
        let edits = vec![edit(0, 5, "a"), edit(3, 6, "b")];
        assert!(matches!(
            DocumentDelta::new(rev(), edits),
            Err(ModelError::EditsOverlap {
                index: 1,
                start: 3,
                prev_end: 5
            })
        ));
    }

    #[test]
    fn delta_rejects_insertion_inside_replaced_span() {
        let edits = vec![edit(3, 8, "a"), edit(5, 5, "b")];
        assert!(matches!(
            DocumentDelta::new(rev(), edits),
            Err(ModelError::EditsOverlap {
                index: 1,
                start: 5,
                prev_end: 8
            })
        ));
    }

    #[test]
    fn delta_rejects_inverted_span_in_batch() {
        let edits = vec![Edit {
            span: Span { start: 9, end: 4 },
            text: "".into(),
        }];
        assert!(matches!(
            DocumentDelta::new(rev(), edits),
            Err(ModelError::InvalidSpan { start: 9, end: 4 })
        ));
    }

    #[test]
    fn delta_accepts_adjacent_spans() {
        // prev.end == next.start is touching, not overlapping.
        let edits = vec![edit(0, 2, "ab"), edit(2, 4, "cd")];
        assert!(DocumentDelta::new(rev(), edits).is_ok());
    }

    #[test]
    fn delta_accepts_edge_spans() {
        // Empty edit batch (matches an empty document trivially).
        assert!(DocumentDelta::new(rev(), Vec::new()).is_ok());

        // Empty span = pure insertion, at offset 0 of an empty document.
        assert!(DocumentDelta::new(rev(), vec![edit(0, 0, "hello")]).is_ok());

        // Empty text = pure deletion.
        assert!(DocumentDelta::new(rev(), vec![edit(0, 5, "")]).is_ok());

        // Span ending at EOF; span bounds against content are checked at
        // apply time, not here.
        assert!(DocumentDelta::new(rev(), vec![edit(0, 12, "tail")]).is_ok());

        // Two insertions at the same point apply left to right.
        let edits = vec![edit(2, 2, "a"), edit(2, 2, "b")];
        assert!(DocumentDelta::new(rev(), edits).is_ok());
    }
}
