//! Undo/redo history over document deltas (M2 doc-model).

use crate::model::{DocumentDelta, ModelError, Revision, invert};

/// Undo/redo stacks over deltas, with monotonically advancing revisions.
///
/// Each recorded delta is stored together with its precomputed inverse, so
/// undoing never needs the document content — only recording and redoing
/// do, exactly when the caller still holds the pre-state in hand. Recording
/// new work clears the redo stack (the usual editor semantics).
///
/// Every operation — record, undo, redo — advances the revision counter.
/// The checksum field rides along unchanged and is refreshed at persistence
/// boundaries (see [`Revision`]).
///
/// # Example
///
/// ```
/// use itala_note::model::{apply, DocumentDelta, Edit, History, Revision, Span};
///
/// let rev = Revision { num: 0, checksum: [0; 32] };
/// let delta = DocumentDelta::new(
///     rev,
///     vec![Edit { span: Span::new(0, 0).unwrap(), text: "hi ".into() }],
/// )
/// .unwrap();
///
/// let mut history = History::new(rev);
/// assert!(!history.can_undo());
///
/// history.record(delta, "world").unwrap();
/// assert!(history.can_undo());
///
/// let undo = history.undo().unwrap();
/// assert_eq!(apply(&undo, "hi world").unwrap(), "world");
/// ```
#[derive(Debug, Clone)]
pub struct History {
    /// Current revision; the counter advances on every operation.
    revision: Revision,
    /// Deltas that led here, each with its precomputed inverse.
    undo: Vec<Entry>,
    /// Forward deltas available to re-apply, most recent last.
    redo: Vec<DocumentDelta>,
}

#[derive(Debug, Clone)]
struct Entry {
    forward: DocumentDelta,
    inverse: DocumentDelta,
}

impl History {
    /// Creates an empty history at `initial`.
    #[must_use]
    pub const fn new(initial: Revision) -> Self {
        Self {
            revision: initial,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// The current revision.
    #[must_use]
    pub const fn revision(&self) -> Revision {
        self.revision
    }

    /// Whether an undo is available.
    #[must_use]
    pub const fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether a redo is available.
    #[must_use]
    pub const fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Records `delta`, which transformed `original` into the current
    /// content, precomputing its inverse for undo. New work clears the
    /// redo stack and advances the revision.
    ///
    /// # Errors
    ///
    /// Propagates [`invert`](crate::model::invert()): a structurally invalid
    /// delta, or one whose spans lie outside `original`. Nothing is
    /// recorded when this fails.
    pub fn record(&mut self, delta: DocumentDelta, original: &str) -> Result<(), ModelError> {
        let inverse = invert(&delta, original)?;
        self.undo.push(Entry {
            forward: delta,
            inverse,
        });
        self.redo.clear();
        self.revision.num = self.revision.num.saturating_add(1);
        Ok(())
    }

    /// Pops the most recent record and returns the inverse delta to apply.
    /// `None` at the bottom of the stack. Advances the revision.
    ///
    /// The returned inverse keeps the `base_rev` of the frame it was
    /// recorded in, so the consumer must re-stamp it against the current
    /// document revision before applying (see the editor-contract undo
    /// recipe — a naive apply fails the revision check).
    pub fn undo(&mut self) -> Option<DocumentDelta> {
        let entry = self.undo.pop()?;
        self.redo.push(entry.forward);
        self.revision.num = self.revision.num.saturating_add(1);
        Some(entry.inverse)
    }

    /// Returns the delta to re-apply, or `None` when nothing was undone.
    /// `original` is the content the returned delta will be applied to (the
    /// undone state), used to precompute the redo's own inverse. Advances
    /// the revision.
    ///
    /// # Errors
    ///
    /// Propagates [`invert`](crate::model::invert()) when the redo delta does
    /// not fit `original`. Nothing is consumed when this fails.
    pub fn redo(&mut self, original: &str) -> Result<Option<DocumentDelta>, ModelError> {
        let Some(forward) = self.redo.pop() else {
            return Ok(None);
        };
        let inverse = invert(&forward, original)?;
        self.undo.push(Entry {
            forward: forward.clone(),
            inverse,
        });
        self.revision.num = self.revision.num.saturating_add(1);
        Ok(Some(forward))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, Span};

    fn rev() -> Revision {
        Revision {
            num: 0,
            checksum: [0; 32],
        }
    }

    fn insertion(at: usize, text: &str) -> DocumentDelta {
        DocumentDelta::new(
            rev(),
            vec![Edit {
                span: Span::new(at, at).unwrap(),
                text: text.into(),
            }],
        )
        .unwrap()
    }

    #[test]
    fn undo_at_bottom_returns_none() {
        let mut history = History::new(rev());
        assert!(history.undo().is_none());
        assert!(!history.can_undo());
    }

    #[test]
    fn redo_without_undo_returns_none() {
        let mut history = History::new(rev());
        assert!(history.redo("content").unwrap().is_none());
    }

    #[test]
    fn record_clears_redo_stack() {
        let mut history = History::new(rev());
        history.record(insertion(0, "a"), "").unwrap();
        assert!(history.undo().is_some());
        assert!(history.can_redo());

        history.record(insertion(0, "b"), "").unwrap();
        assert!(!history.can_redo(), "new work clears the redo stack");
    }

    #[test]
    fn record_failure_leaves_history_untouched() {
        let mut history = History::new(rev());
        // Span [3, 4) does not fit the empty original.
        let bad = DocumentDelta::new(
            rev(),
            vec![Edit {
                span: Span::new(3, 4).unwrap(),
                text: "".into(),
            }],
        )
        .unwrap();
        assert!(history.record(bad, "").is_err());
        assert!(!history.can_undo());
        assert_eq!(history.revision().num, 0);
    }

    #[test]
    fn revisions_advance_monotonically_through_every_path() {
        let mut history = History::new(rev());
        assert_eq!(history.revision().num, 0);

        history.record(insertion(0, "a"), "").unwrap();
        assert_eq!(history.revision().num, 1);

        history.undo();
        assert_eq!(history.revision().num, 2);

        history.redo("a").unwrap();
        assert_eq!(history.revision().num, 3);
    }
}
