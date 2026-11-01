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

/// Applies a delta's edits to `content`, returning the new content.
///
/// The model is the semantic reference implementation; the buffer
/// (doc-buffer) optimizes the same semantics over a rope. Offsets are char
/// offsets. Deltas are re-validated here, so hand-built instances that
/// bypassed [`DocumentDelta::new`] are still rejected with typed errors.
///
/// # Errors
///
/// - [`ModelError::InvalidSpan`], [`ModelError::EditsOutOfOrder`], or
///   [`ModelError::EditsOverlap`] for a structurally invalid batch
/// - [`ModelError::SpanOutOfBounds`] when a span ends past the content
///
/// # Example
///
/// ```
/// use itala_note::model::{apply, DocumentDelta, Edit, Revision, Span};
///
/// let rev = Revision { num: 0, checksum: [0; 32] };
/// let delta = DocumentDelta::new(
///     rev,
///     vec![Edit { span: Span::new(0, 0).unwrap(), text: "h".into() }],
/// )
/// .unwrap();
/// assert_eq!(apply(&delta, "ello").unwrap(), "hello");
/// ```
pub fn apply(delta: &DocumentDelta, content: &str) -> Result<String, ModelError> {
    validate_edits(&delta.edits)?;
    let char_len = content.chars().count();
    ensure_in_bounds(&delta.edits, char_len)?;

    let mut out = String::with_capacity(content.len());
    let mut consumed = 0;
    for edit in &delta.edits {
        push_char_range(content, consumed, edit.span.start, &mut out);
        out.push_str(&edit.text);
        consumed = edit.span.end;
    }
    push_char_range(content, consumed, char_len, &mut out);
    Ok(out)
}

/// Builds the delta that undoes `delta` on content it was applied to.
///
/// Each edit is inverted by swapping roles: the replacement text becomes
/// the span, and the original text at the old span becomes the replacement.
/// Positions shift by the length changes of the earlier edits; the result
/// is ordered and non-overlapping whenever `delta` is.
///
/// The inverted delta carries `delta`'s base revision unchanged — mapping
/// revisions across the undo boundary is history's job, not the algebra's.
///
/// # Errors
///
/// Same as [`apply`]: a structurally invalid batch, or a span ending past
/// `original`.
///
/// # Example
///
/// The undo law in miniature:
///
/// ```
/// use itala_note::model::{apply, invert, DocumentDelta, Edit, Revision, Span};
///
/// let rev = Revision { num: 0, checksum: [0; 32] };
/// let delta = DocumentDelta::new(
///     rev,
///     vec![Edit { span: Span::new(0, 0).unwrap(), text: "h".into() }],
/// )
/// .unwrap();
/// let applied = apply(&delta, "ello").unwrap();
/// let undo = invert(&delta, "ello").unwrap();
/// assert_eq!(apply(&undo, &applied).unwrap(), "ello");
/// ```
pub fn invert(delta: &DocumentDelta, original: &str) -> Result<DocumentDelta, ModelError> {
    validate_edits(&delta.edits)?;
    let char_len = original.chars().count();
    ensure_in_bounds(&delta.edits, char_len)?;

    let mut removed = 0; // chars deleted by the edits processed so far
    let mut inserted = 0; // chars inserted by the edits processed so far
    let mut edits = Vec::with_capacity(delta.edits.len());
    for edit in &delta.edits {
        let new_start = edit.span.start - removed + inserted;
        edits.push(Edit {
            span: Span {
                start: new_start,
                end: new_start + edit.text.chars().count(),
            },
            text: char_range(original, edit.span.start, edit.span.end).into(),
        });
        removed += edit.span.len();
        inserted += edit.text.chars().count();
    }
    Ok(DocumentDelta {
        base_rev: delta.base_rev,
        edits,
    })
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

/// Rejects any edit whose span ends past `char_len`.
fn ensure_in_bounds(edits: &[Edit], char_len: usize) -> Result<(), ModelError> {
    for edit in edits {
        if edit.span.end > char_len {
            return Err(ModelError::SpanOutOfBounds {
                span_end: edit.span.end,
                char_len,
            });
        }
    }
    Ok(())
}

/// Copies chars `[from, to)` of `content` onto `out`. Caller guarantees
/// `from <= to <= content.chars().count()`.
fn push_char_range(content: &str, from: usize, to: usize, out: &mut String) {
    for c in content.chars().skip(from).take(to - from) {
        out.push(c);
    }
}

/// Returns chars `[from, to)` of `content` as an owned string. Caller
/// guarantees `from <= to <= content.chars().count()`.
fn char_range(content: &str, from: usize, to: usize) -> String {
    content.chars().skip(from).take(to - from).collect()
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
    fn apply_inserts_into_empty_document() {
        let delta = DocumentDelta::new(rev(), vec![edit(0, 0, "hi")]).unwrap();
        assert_eq!(apply(&delta, "").unwrap(), "hi");
    }

    #[test]
    fn apply_deletes_whole_document() {
        let delta = DocumentDelta::new(rev(), vec![edit(0, 3, "")]).unwrap();
        assert_eq!(apply(&delta, "abc").unwrap(), "");
    }

    #[test]
    fn apply_replaces_span_ending_at_eof() {
        // end == char_len is in bounds (end-exclusive).
        let delta = DocumentDelta::new(rev(), vec![edit(2, 4, "XY")]).unwrap();
        assert_eq!(apply(&delta, "abcd").unwrap(), "abXY");
    }

    #[test]
    fn apply_rejects_span_past_eof() {
        let delta = DocumentDelta::new(rev(), vec![edit(2, 5, "x")]).unwrap();
        assert!(matches!(
            apply(&delta, "abcd"),
            Err(ModelError::SpanOutOfBounds {
                span_end: 5,
                char_len: 4
            })
        ));
    }

    #[test]
    fn apply_applies_batch_in_span_order() {
        // Two insertions at the same point apply left to right: the first
        // edit's text lands first.
        let delta = DocumentDelta::new(rev(), vec![edit(2, 2, "a"), edit(2, 2, "b")]).unwrap();
        assert_eq!(apply(&delta, "xy").unwrap(), "xyab");
    }

    #[test]
    fn apply_counts_multibyte_chars_not_bytes() {
        // 'a漢b': the 漢 is char 1 (byte 1..4). Replacing span [1, 2)
        // replaces exactly that char.
        let delta = DocumentDelta::new(rev(), vec![edit(1, 2, "字")]).unwrap();
        assert_eq!(apply(&delta, "a漢b").unwrap(), "a字b");
    }

    #[test]
    fn apply_inverts_across_multibyte_boundaries() {
        // "héllo wörld": é is char 1, ö is char 7. Insert adjacent to the
        // é, replace the ö — offsets must count chars, not bytes.
        let doc = "héllo wörld";
        let delta = DocumentDelta::new(rev(), vec![edit(1, 1, "é"), edit(7, 8, "Ö")]).unwrap();
        let applied = apply(&delta, doc).unwrap();
        assert_eq!(applied, "hééllo wÖrld");
        let undo = invert(&delta, doc).unwrap();
        assert_eq!(apply(&undo, &applied).unwrap(), doc);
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
