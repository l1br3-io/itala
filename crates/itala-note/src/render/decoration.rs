//! The decoration model: overlays editors and panes contribute beside the
//! render IR, never inside it.
//!
//! A [`Decoration`] addresses the buffer by char span and carries meaning
//! only (what the overlay *is*) — never style; presentation is renderer
//! work, same doctrine as the tree. A [`DecorationSet`] is the span-sorted
//! collection plus the buffer length it was validated against, and
//! rebases deterministically across [`DocumentDelta`]s so editor
//! decorations survive typing.

use serde::Serialize;
use smol_str::SmolStr;

use crate::model::delta::{ensure_in_bounds, validate_edits};
use crate::model::{DocumentDelta, Edit, ModelError, Span};

/// What a decoration means. `#[non_exhaustive]` because the set grows with
/// editor features; consumers must keep a `_` arm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub enum DecorationKind {
    /// Draw a line under the span.
    Underline,
    /// Ghost text at the span (e.g. an inline-completion hint).
    Ghost {
        /// The hint text.
        hint: SmolStr,
    },
    /// A compact chip/label overlay (e.g. a tag badge).
    Chip,
    /// The span is folded away; [`Decoration::payload`] is its summary.
    Fold,
}

/// One overlay entry, contributed by an editor or pane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Decoration {
    /// Char span, end-exclusive, into the buffer the set addresses. An
    /// empty span is a pure position (e.g. a ghost hint at a caret).
    pub span: Span,
    /// What the overlay means — never style.
    pub kind: DecorationKind,
    /// Kind-dependent payload (fold summary, chip label, …); empty when
    /// unused.
    pub payload: SmolStr,
}

/// A span-sorted set of decorations over a buffer of known char length.
///
/// Constructed validating every span against that length, so a set never
/// references positions outside its buffer — the invariant
/// [`DecorationSet::rebase`] preserves across every edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DecorationSet {
    decorations: Vec<Decoration>,
    char_len: usize,
}

impl DecorationSet {
    /// Creates a set over a buffer of `char_len` chars.
    ///
    /// Decorations are sorted by ascending span start (stable, so equal
    /// starts keep their relative order).
    ///
    /// # Errors
    ///
    /// [`ModelError::InvalidSpan`] when any decoration's span is inverted
    /// (`start > end` — reachable because `Span`'s fields are public, so
    /// this re-validation is what keeps [`Self::rebase`]'s monotonicity
    /// premise sound), or [`ModelError::SpanOutOfBounds`] when any span
    /// ends past `char_len`.
    pub fn new(decorations: Vec<Decoration>, char_len: usize) -> Result<Self, ModelError> {
        for decoration in &decorations {
            if decoration.span.start > decoration.span.end {
                return Err(ModelError::InvalidSpan {
                    start: decoration.span.start,
                    end: decoration.span.end,
                });
            }
            if decoration.span.end > char_len {
                return Err(ModelError::SpanOutOfBounds {
                    span_end: decoration.span.end,
                    char_len,
                });
            }
        }
        let mut decorations = decorations;
        decorations.sort_by_key(|d| d.span.start);
        Ok(Self {
            decorations,
            char_len,
        })
    }

    /// The decorations, span-sorted.
    #[must_use]
    pub fn decorations(&self) -> &[Decoration] {
        &self.decorations
    }

    /// The char length of the buffer the set addresses.
    #[must_use]
    pub const fn char_len(&self) -> usize {
        self.char_len
    }

    /// Rebases every decoration across `delta`'s edits, deterministically
    /// (same inputs, same outputs).
    ///
    /// Endpoint mapping, the LSP-style rules:
    ///
    /// - an edit strictly inside a decoration grows it to cover the typed
    ///   text — decorations survive typing in their interior;
    /// - edits before a decoration shift it, edits after it do not (a
    ///   decoration ending at an edit's start keeps its end; one starting
    ///   at an edit's end shifts);
    /// - a position inside a replaced range lands at the end of the
    ///   replacement text, so partial overlaps shrink or grow to cover the
    ///   replacement;
    /// - a non-empty decoration whose span is fully deleted is dropped;
    ///   empty (position) decorations always survive, as empty spans.
    ///
    /// The result stays span-sorted — position mapping is monotonic over
    /// already-sorted starts — and its [`DecorationSet::char_len`] grows by
    /// the delta's net char change, matching
    /// [`apply`](crate::model::apply) on the underlying text.
    ///
    /// # Errors
    ///
    /// Same as [`apply`](crate::model::apply): a structurally invalid edit
    /// batch, or an edit ending past the buffer.
    #[expect(
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss,
        reason = "buffer lengths sit far below isize::MAX, and in-bounds edits keep the net non-negative"
    )]
    pub fn rebase(&self, delta: &DocumentDelta) -> Result<Self, ModelError> {
        validate_edits(&delta.edits)?;
        ensure_in_bounds(&delta.edits, self.char_len)?;
        let net: isize = delta.edits.iter().map(edit_delta).sum();
        let decorations = self
            .decorations
            .iter()
            .filter_map(|d| {
                let start = map_position(d.span.start, &delta.edits);
                let end = map_position(d.span.end, &delta.edits);
                (start != end || d.span.is_empty()).then(|| Decoration {
                    span: Span { start, end },
                    kind: d.kind.clone(),
                    payload: d.payload.clone(),
                })
            })
            .collect();
        Ok(Self {
            decorations,
            char_len: (self.char_len as isize + net).max(0) as usize,
        })
    }
}

/// Net char delta of one edit: inserted length minus replaced length.
#[expect(
    clippy::cast_possible_wrap,
    reason = "document lengths sit far below isize::MAX; the isize result tracks edit deltas"
)]
fn edit_delta(edit: &Edit) -> isize {
    edit.text.chars().count() as isize - edit.span.len() as isize
}

/// Maps a base-frame position through a span-ordered, non-overlapping edit
/// batch (all edits live in base-document coordinates).
///
/// Positions at or before an edit's start are unaffected by it and every
/// later edit; positions past an edit's end absorb its net delta; a
/// position strictly inside a replaced range lands at the end of the
/// replacement text. Monotonic: `a <= b` implies `map(a) <= map(b)`.
#[expect(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "document offsets sit far below isize::MAX; mapped positions of real offsets stay non-negative"
)]
fn map_position(pos: usize, edits: &[Edit]) -> usize {
    let mut shift: isize = 0;
    for edit in edits {
        if pos <= edit.span.start {
            break; // this and every later edit sit at/after pos
        }
        let new_len = edit.text.chars().count();
        if pos >= edit.span.end {
            shift += edit_delta(edit);
        } else {
            // Strictly inside the replaced range: end of the replacement.
            let landed = edit.span.start as isize + shift + new_len as isize;
            return landed.max(0) as usize;
        }
    }
    (pos as isize + shift).max(0) as usize
}
