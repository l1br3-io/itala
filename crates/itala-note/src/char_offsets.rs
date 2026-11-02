//! Char↔byte offset conversion for source slicing.
//!
//! Shared by the render tree builder and link extraction: ASCII sources
//! are identity (char offset == byte offset); otherwise a table of
//! char-start byte offsets is indexed directly. Bound checks are the
//! caller's (spans were validated in-bounds).

/// Char→byte offset table over one source text.
pub struct CharOffsets {
    ascii: bool,
    char_starts: Vec<usize>,
}

impl CharOffsets {
    /// Builds the converter for `text` (empty table when ASCII).
    pub fn new(text: &str) -> Self {
        let ascii = text.is_ascii();
        let char_starts = if ascii {
            Vec::new()
        } else {
            text.char_indices().map(|(b, _)| b).collect()
        };
        Self { ascii, char_starts }
    }

    /// Byte offset of `char_idx` in `text` (`text.len()` when past it).
    pub fn byte_of(&self, text: &str, char_idx: usize) -> usize {
        if self.ascii {
            char_idx.min(text.len())
        } else {
            self.char_starts
                .get(char_idx)
                .copied()
                .unwrap_or(text.len())
        }
    }

    /// Slices chars `[start, end)` of `text` (caller guarantees
    /// `end <= total chars`), verbatim.
    pub fn slice(&self, text: &str, start: usize, end: usize) -> smol_str::SmolStr {
        if self.ascii {
            return smol_str::SmolStr::from(&text[start..end]);
        }
        let from = self.char_starts[start];
        let to = if end == self.char_starts.len() {
            text.len()
        } else {
            self.char_starts[end]
        };
        smol_str::SmolStr::from(&text[from..to])
    }
}
