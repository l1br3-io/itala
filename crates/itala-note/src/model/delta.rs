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

/// Collapses two sequential deltas into one.
///
/// `next` must be expressed against the document that results from applying
/// `base`; compose cannot check that (a delta carries its base revision,
/// not its chain), so sequencing is the caller's guarantee. The composed
/// delta is anchored at `base`'s revision and applies to the same original
/// content `base` does:
///
/// ```text
/// apply(&compose(a, b)?, doc) == apply(&b, &apply(&a, doc)?)
/// ```
///
/// # Errors
///
/// Same as [`apply`] for either input batch; the composed batch is
/// re-validated before it is returned.
pub fn compose(base: &DocumentDelta, next: &DocumentDelta) -> Result<DocumentDelta, ModelError> {
    validate_edits(&base.edits)?;
    validate_edits(&next.edits)?;

    let mut segments = segments_of(base);
    // `next`'s edits all live in the post-`base` frame; each splice changes
    // lengths before later edits, so translate every span by the length
    // changes of the edits already spliced — the same fixed-frame,
    // left-to-right semantics `apply` uses within a batch.
    let mut removed = 0; // chars consumed by spliced edits
    let mut added = 0; //   chars their texts contributed
    for edit in &next.edits {
        let bs = edit.span.start - removed + added;
        let be = edit.span.end - removed + added;
        splice(&mut segments, bs, be, &edit.text);
        removed += edit.span.len();
        added += edit.text.chars().count();
    }

    DocumentDelta::new(base.base_rev, edits_from(segments))
}

/// A piece of the original document in the composed frame.
#[derive(Debug, Clone)]
enum Segment {
    /// Original chars `[start, end)` copied through. `end == usize::MAX`
    /// means "through the end of the document" (the trailing keep).
    Keep { start: usize, end: usize },
    /// Original span `[start, end)` replaced by `text`.
    Replace {
        start: usize,
        end: usize,
        text: String,
    },
}

impl Segment {
    /// Output length in chars; the trailing keep is effectively infinite.
    fn out_len(&self) -> usize {
        match *self {
            Self::Keep { start, end } => {
                if end == usize::MAX {
                    usize::MAX
                } else {
                    end - start
                }
            }
            Self::Replace { ref text, .. } => text.chars().count(),
        }
    }
}

/// Splits `delta`'s span into the segments it implies over the original.
fn segments_of(delta: &DocumentDelta) -> Vec<Segment> {
    let mut segments = Vec::with_capacity(delta.edits.len() + 1);
    let mut pos = 0;
    for edit in &delta.edits {
        if edit.span.start > pos {
            segments.push(Segment::Keep {
                start: pos,
                end: edit.span.start,
            });
        }
        segments.push(Segment::Replace {
            start: edit.span.start,
            end: edit.span.end,
            text: edit.text.to_string(),
        });
        pos = edit.span.end;
    }
    // Trailing keep: through end-of-document.
    segments.push(Segment::Keep {
        start: pos,
        end: usize::MAX,
    });
    segments
}

/// Applies one edit — `[bs, be)` becomes `bt`, in the segment list's
/// current frame — by splitting keeps and splicing replacement texts.
///
/// An edit that crosses several segments places `bt` once, at its first
/// touch. Insertions (`bs == be`) attach to the first segment whose output
/// range starts at or after `bs`, which reproduces `apply`'s left-to-right
/// semantics at equal positions.
fn splice(segments: &mut Vec<Segment>, bs: usize, be: usize, bt: &str) {
    let insertion = bs == be;
    let mut out = Vec::with_capacity(segments.len() + 4);
    let mut op = 0usize; // frame position where the current segment starts
    let mut emitted = false; // bt placed into `out`
    let mut finished = false; // edit fully handled; copy the rest verbatim

    for seg in segments.drain(..) {
        if finished {
            out.push(seg);
            continue;
        }
        let s_start = op;
        let s_end = op.saturating_add(seg.out_len()); // trailing keep saturates

        let before = if insertion {
            bs < s_start
        } else {
            be <= s_start
        };
        let after = bs >= s_end;
        if before || after {
            out.push(seg);
            op = s_end;
            continue;
        }

        // The edit touches this segment. A crossing edit may already begin
        // before it; clamp to the segment's start.
        let eff_bs = bs.max(s_start);
        match seg {
            Segment::Keep { start, end } => {
                let cut = eff_bs - s_start; // kept prefix, in chars
                let stop = be.min(s_end); // where the edit's reach ends here
                let consumed = stop - eff_bs; // original chars covered
                if cut > 0 {
                    out.push(Segment::Keep {
                        start,
                        end: start + cut,
                    });
                }
                // First touch places the edit's text here; a crossing
                // continuation instead records the covered chars as a pure
                // deletion (the text already landed in an earlier segment).
                if !emitted || consumed > 0 {
                    out.push(Segment::Replace {
                        start: start + cut,
                        end: start + cut + consumed,
                        text: if emitted {
                            String::new()
                        } else {
                            bt.to_string()
                        },
                    });
                    emitted = true;
                }
                if stop < s_end {
                    out.push(Segment::Keep {
                        start: start + cut + consumed,
                        end,
                    });
                }
                if be <= s_end {
                    finished = true;
                }
            }
            Segment::Replace { start, end, text } => {
                let tlen = text.chars().count();
                let head = eff_bs - s_start; // chars of text before the edit
                let tail = (be - s_start).min(tlen); // chars from here on kept
                let mut new_text = String::with_capacity(text.len() + bt.len());
                new_text.extend(text.chars().take(head));
                if !emitted {
                    new_text.push_str(bt);
                    emitted = true;
                }
                new_text.extend(text.chars().skip(tail));
                out.push(Segment::Replace {
                    start,
                    end,
                    text: new_text,
                });
                if be <= s_end {
                    finished = true;
                }
            }
        }
        op = s_end;
    }
    *segments = out;
}

/// Rebuilds the edit batch from spliced segments: keeps contribute nothing,
/// no-op replaces are dropped.
fn edits_from(segments: Vec<Segment>) -> Vec<Edit> {
    segments
        .into_iter()
        .filter_map(|seg| match seg {
            Segment::Keep { .. } => None,
            Segment::Replace { start, end, text } => {
                let text: SmolStr = text.into();
                (start != end || !text.is_empty()).then_some(Edit {
                    span: Span { start, end },
                    text,
                })
            }
        })
        .collect()
}

/// Checks the batch invariants: well-formed spans, ascending starts,
/// non-overlap (`prev.end <= next.start`).
///
/// Crate-shared: the buffer re-validates hand-built deltas with the same
/// rule before touching the rope.
pub(crate) fn validate_edits(edits: &[Edit]) -> Result<(), ModelError> {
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
///
/// Crate-shared: the buffer checks this against its rope length so a
/// rejected batch never partially applies.
pub(crate) fn ensure_in_bounds(edits: &[Edit], char_len: usize) -> Result<(), ModelError> {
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
