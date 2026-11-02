//! Delta-driven incremental re-parse (DP-4).
//!
//! The block layer is incremental: edits are spliced into the owned text
//! and forwarded via `Tree::edit` (the tree-sitter contract: the old tree
//! must be edited to match the new text before being handed back to
//! `parse`), and the block parser reuses unchanged regions on re-parse.
//!
//! The inline layer is **re-parsed fresh for every inline node on every
//! apply**. This is a deliberate equivalence guarantee, not an omission:
//! `tree_sitter_md`'s own incremental path passes the old inline tree into
//! each inline re-parse, and sub-node reuse there can produce a different
//! (still valid) tree than a fresh parse — empirically pinned by a failing
//! case where `**strong**` split by an insert parsed with different
//! emphasis pairing than a full re-parse. Since the spec's trust property
//! is *incremental model == full re-parse, always*, Itala drives the same
//! two grammars itself: block parse with an old tree, inline parses
//! without one. The inline pass is the cheap half, and untouched blocks'
//! inline parses are deterministic repeats of the same work.
//!
//! Char↔byte conversion at the edit sites is the incremental counterpart
//! of the module's full-parse conversion point (ADR-0009).
//!
//! Edits touching the frontmatter block invalidate the body offset/shift;
//! such batches (and only those) fall back to a full re-parse, so the
//! shipped frontmatter parser stays authoritative and equivalence holds
//! by construction.

use crate::model::Edit;
use tree_sitter::{InputEdit, Parser, Point};

use super::{ParseError, ParsedBody, SyntaxModel, model_from_parts, parse_body_fresh};

/// A stateful incremental parser over one document.
///
/// Construct from the initial text, then feed edit batches through
/// [`apply`](Self::apply); each call returns the updated
/// [`SyntaxModel`] and updates the parser's view of the text.
pub struct IncrementalParser {
    block_parser: Parser,
    inline_parser: Parser,
    text: String,
    /// Byte offset of the body within `text`.
    body_start: usize,
    /// Char count of the frontmatter block (the model's span shift).
    shift: usize,
    body: ParsedBody,
}

// Manual impl: the engine parsers have no Debug of their own, and dumping
// the trees adds nothing over the document state.
impl std::fmt::Debug for IncrementalParser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IncrementalParser")
            .field("text", &self.text)
            .field("body_start", &self.body_start)
            .field("shift", &self.shift)
            .finish_non_exhaustive()
    }
}

impl IncrementalParser {
    /// Performs the initial full parse of `text` (frontmatter included).
    ///
    /// # Errors
    ///
    /// Returns [`ParseError::NoTree`] if the engine declines to produce a
    /// tree (unreachable without timeout/cancellation settings).
    ///
    /// # Panics
    ///
    /// Panics only if a tree-sitter grammar fails to load, which the
    /// grammar crate's own test suite rules out for the pinned rev.
    pub fn new(text: &str) -> Result<Self, ParseError> {
        let mut block_parser = Parser::new();
        block_parser
            .set_language(&tree_sitter_md::LANGUAGE.into())
            .expect("block grammar loads (validated by tree-sitter-md's own tests)");
        let mut inline_parser = Parser::new();
        inline_parser
            .set_language(&tree_sitter_md::INLINE_LANGUAGE.into())
            .expect("inline grammar loads (validated by tree-sitter-md's own tests)");

        let (body, body_start, shift) = parse_body_fresh(text)?;
        Ok(Self {
            block_parser,
            inline_parser,
            text: text.to_string(),
            body_start,
            shift,
            body,
        })
    }

    /// The current document text, after every applied edit.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Applies one batch of edits and returns the updated model.
    ///
    /// Edits use whole-document char coordinates and must be span-ordered,
    /// non-overlapping, and within the document — the same contract
    /// [`DocumentDelta`](crate::model::DocumentDelta) enforces.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError::InvalidEdits`] when that contract is
    /// violated, or [`ParseError::NoTree`] if the engine declines to
    /// produce a tree.
    pub fn apply(&mut self, edits: &[Edit]) -> Result<SyntaxModel, ParseError> {
        validate_edits(&self.text, edits)?;
        // Frontmatter-touching edits invalidate the shift: full re-parse.
        if edits.iter().any(|e| e.span.start < self.shift) {
            return self.reparse_from_scratch(edits);
        }
        // Frontmatter *created* by an edit (possible while `shift == 0`:
        // pasting a `--- … ---` block at the top, or completing an
        // unterminated opener) stays safe on the incremental path: the
        // grammar swallows the leading block into one childless
        // `minus_metadata` leaf that the typed walk drops — the same
        // region the split path strips — and both sides agree on
        // absolute char offsets. Pinned by the frontmatter-creation
        // equivalence tests; a grammar metadata change would break them.
        self.apply_incremental(edits)
    }

    /// The typed model of the current state.
    fn model(&self) -> SyntaxModel {
        model_from_parts(&self.body, &self.text[self.body_start..], self.shift)
    }

    /// Body-only edits: splice text, block-edit per edit, reparse the
    /// block tree against the edited tree (unchanged regions reused),
    /// then reuse or rebuild the inline trees (see [`reuse_inlines`]).
    #[expect(
        clippy::cast_possible_wrap,
        reason = "byte offsets of real documents sit far below 2^63; the i64                   arithmetic tracks edit deltas only"
    )]
    fn apply_incremental(&mut self, edits: &[Edit]) -> Result<SyntaxModel, ParseError> {
        // Char coordinates refer to the base state, so convert every span
        // to base byte offsets up front; splice and tree-edit in span
        // order, tracking the accumulated byte delta (earlier edits only
        // ever shift later positions).
        let base_spans: Vec<(usize, usize)> = edits
            .iter()
            .map(|e| {
                (
                    char_to_byte(&self.text, e.span.start),
                    char_to_byte(&self.text, e.span.end),
                )
            })
            .collect();

        let mut state = std::mem::take(&mut self.text);
        let mut delta: i64 = 0;
        let mut input_edits: Vec<InputEdit> = Vec::new();
        let mut edit_regions: Vec<std::ops::Range<usize>> = Vec::new();
        for ((base_start, base_end), e) in base_spans.iter().zip(edits) {
            let start = offset(*base_start as i64 + delta);
            let old_end = offset(*base_end as i64 + delta);
            let new_len = e.text.len();

            // Tree coordinates are body-relative.
            let b_start = start - self.body_start;
            let b_old_end = old_end - self.body_start;
            let start_pos = point_at(&state[self.body_start..], b_start);
            let old_end_pos = point_at(&state[self.body_start..], b_old_end);

            state.replace_range(start..old_end, &e.text);
            let b_new_end = b_start + new_len;
            let new_end_pos = point_at(&state[self.body_start..], b_new_end);

            let input_edit = InputEdit {
                start_byte: b_start,
                old_end_byte: b_old_end,
                new_end_byte: b_new_end,
                start_position: start_pos,
                old_end_position: old_end_pos,
                new_end_position: new_end_pos,
            };
            self.body.block.edit(&input_edit);
            input_edits.push(input_edit);
            // The affected interval spans both the removed and the
            // inserted extents (conservative, in new-body coordinates).
            let region_end = b_old_end.max(b_new_end);
            edit_regions.push(b_start..region_end);
            delta += new_len as i64 - (old_end - start) as i64;
        }

        let body_bytes = &state.as_bytes()[self.body_start..];
        let block = self
            .block_parser
            .parse(body_bytes, Some(&self.body.block))
            .ok_or(ParseError::NoTree)?;
        let mut old_inlines = std::mem::take(&mut self.body.inlines);
        let inlines = super::reuse_inlines(
            &block,
            body_bytes,
            &mut self.inline_parser,
            &mut old_inlines,
            &input_edits,
            &edit_regions,
        )?;
        self.body = ParsedBody { block, inlines };
        self.text = state;
        Ok(self.model())
    }

    /// Frontmatter-touching batches: splice everything, re-split, parse
    /// fresh. Correctness over reuse — such edits are rare in an editor
    /// session.
    fn reparse_from_scratch(&mut self, edits: &[Edit]) -> Result<SyntaxModel, ParseError> {
        let base_spans: Vec<(usize, usize)> = edits
            .iter()
            .map(|e| {
                (
                    char_to_byte(&self.text, e.span.start),
                    char_to_byte(&self.text, e.span.end),
                )
            })
            .collect();
        let mut state = std::mem::take(&mut self.text);
        // Back-to-front: later splices cannot invalidate earlier offsets.
        for ((start, end), e) in base_spans.iter().zip(edits).rev() {
            state.replace_range(start..end, &e.text);
        }

        let (body, body_start, shift) = parse_body_fresh(&state)?;
        self.body = body;
        self.body_start = body_start;
        self.shift = shift;
        self.text = state;
        Ok(self.model())
    }
}

/// Checks the edit-batch contract: well-formed spans (`start <= end`),
/// span-ordered, non-overlapping, in bounds against `text`. Span fields
/// are public, so literal construction bypasses `Span::new` — this
/// re-validation is the model layer's documented convention.
fn validate_edits(text: &str, edits: &[Edit]) -> Result<(), ParseError> {
    let len = text.chars().count();
    let mut last_end = 0;
    for e in edits {
        if e.span.start > e.span.end || e.span.start < last_end || e.span.end > len {
            return Err(ParseError::InvalidEdits);
        }
        last_end = e.span.end;
    }
    Ok(())
}

/// Byte offset of `char_idx` in `text` (the text length when past it).
fn char_to_byte(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(b, _)| b)
}

/// tree-sitter `Point` (row, byte-column) of a byte offset in `body`.
///
/// `byte` always sits on a char boundary: it derives from
/// [`char_to_byte`] or from `start + replacement.len()` on a boundary.
fn point_at(body: &str, byte: usize) -> Point {
    let prefix = &body[..byte];
    let row = prefix.bytes().filter(|b| *b == b'\n').count();
    let column = prefix.rfind('\n').map_or(byte, |nl| byte - (nl + 1));
    Point { row, column }
}

/// Offsets stay non-negative: the delta reflects earlier edits, which are
/// entirely before the current edit's span.
fn offset(value: i64) -> usize {
    usize::try_from(value).expect("ordered edits keep byte offsets non-negative")
}
